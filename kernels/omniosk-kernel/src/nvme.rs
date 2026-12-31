//! Emulated NVMe access (ADR-0011 first device step).
//!
//! QEMU's `-device nvme` (Red Hat 1b36:0010) sits on PCI bus 0; SeaBIOS
//! assigned its BAR0 before the handoff, covered by the boot identity map
//! (512 GiB of 1 GiB pages). The driver speaks raw NVMe over MMIO:
//! disable controller, program the admin queues, Identify (model printed
//! over COM1), create I/O queues, read LBA 0, write a pattern to LBA 1,
//! read it back, and verify the drive's data actually round-tripped.
//!
//! Everything here is `unsafe` by package policy (ADR-0013 boundary).

use omniosk::serial::{PortIo, Serial, COM1};
use units::bytes;

/// Page-aligned scratch: admin queues, identify data, I/O queues, read data.
#[repr(C, align(4096))]
/// The six DMA pages the smoke needs, supplied by the caller (the
/// microcore heap — REQ-OS-007). All addresses must be 4 KiB-aligned
/// and the pages zeroed before `smoke` runs.
pub struct NvmePages {
    pub asq: usize,
    pub acq: usize,
    pub ident: usize,
    pub readb: usize,
    pub iosq: usize,
    pub iocq: usize,
    /// DMA page for the HMB descriptor list (outside the HMB region —
    /// the drive reads it once at enable; overlap is untested).
    pub desc: usize,
    /// Reserve I/O CQ (qid 2) for the exit persist's fresh queue pair.
    pub cq2: usize,
    /// Reserve I/O SQ (qid 2) for the exit persist's fresh queue pair.
    pub sq2: usize,
}

#[allow(dead_code)] // queue capacity contract; doorbells use the runtime qsize
const QSIZE: usize = 4;
/// I/O queue capacity. DISCOVERY (2026-11-14): QEMU rejects an SQ/CQ
/// doorbell value >= queue size (`new_tail >= sq->size` in
/// nvme_process_db) — with 4-entry I/O queues the 4th submission's
/// doorbell (4) is rejected and the queue never completes again.
/// 64 entries give a session ample submission headroom (MQES is 255+).
pub const IO_QSIZE: usize = 64;
pub const MAGIC: &[u8] = b"OMNIOSK-NVME-OK!";

/// The NSZE parsed from Identify-Namespace (diagnostics surface).
pub static LAST_NSZE: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

#[inline]
pub(crate) fn mmio32(base: usize, off: usize) -> u32 {
    unsafe { core::ptr::read_volatile((base + off) as *const u32) }
}

#[inline]
fn mmio32w(base: usize, off: usize, v: u32) {
    unsafe { core::ptr::write_volatile((base + off) as *mut u32, v) }
}

#[inline]
fn mmio64w(base: usize, off: usize, v: u64) {
    mmio32w(base, off, v as u32);
    mmio32w(base, off + 4, (v >> 32) as u32);
}

#[inline]
fn vbyte(base: usize, off: usize) -> u8 {
    unsafe { core::ptr::read_volatile((base + off) as *const u8) }
}

/// Exit-path byte write into a DMA page (the persist's raw canary).
pub fn wbyte_pub(base: usize, off: usize, v: u8) {
    wbyte(base, off, v)
}

/// Exit-path raw submission (the persist's raw canary).
pub fn submit_pub(
    bar: usize,
    sq: usize,
    tail: usize,
    sq_db_off: usize,
    qsize: usize,
    entry: &[u8; 64],
) {
    submit(bar, sq, tail, sq_db_off, qsize, entry)
}

/// Exit-path raw completion wait (the persist's raw canary).
pub fn wait_cqe_pub(
    bar: usize,
    cq: usize,
    idx: usize,
    phase: u32,
    cq_hd_off: usize,
    qsize: usize,
) -> Option<u32> {
    wait_cqe(bar, cq, idx, phase, cq_hd_off, qsize)
}

#[inline]
fn wbyte(base: usize, off: usize, v: u8) {
    unsafe { core::ptr::write_volatile((base + off) as *mut u8, v) }
}

/// 32-bit PCI configuration read through 0xCF8/0xCFC (bus 0).
pub(crate) fn cfg32_fn(bus: u32, dev: u32, f: u32, off: u32) -> u32 {
    // The CF8 CONFIG ADDRESS packs the function at bits [10:8]; the
    // register window is [7:2]. The fn-free `cfg32` below is the fn0
    // wrapper — calling it with an fn offset multiplied in silently
    // aliases fn0 (measured: the quad probe read fn0's vendor ID for
    // every function and fn0's BAR0 for every BAR).
    let addr = 0x8000_0000 | (bus << 16) | (dev << 11) | (f << 8) | (off & 0xFC);
    let mut ports = RawPorts;
    ports.out32(0xCF8, addr);
    ports.in32(0xCFC)
}

pub(crate) fn cfg32(bus: u32, dev: u32, off: u32) -> u32 {
    cfg32_fn(bus, dev, 0, off)
}

/// The fn-aware config-space WRITE (same CF8/CFC window as `cfg32_fn`).
pub(crate) fn cfg32_fn_wr(bus: u32, dev: u32, f: u32, off: u32, v: u32) {
    let addr = 0x8000_0000 | (bus << 16) | (dev << 11) | (f << 8) | (off & 0xFC);
    let mut ports = RawPorts;
    ports.out32(0xCF8, addr);
    ports.out32(0xCFC, v);
}

/// Writes a 64-byte NVMe command entry at SQ `tail`, then rings the SQ
/// tail doorbell with the NEW tail pointer (entry count after submission).
fn submit(
    bar: usize,
    sq: usize,
    tail: usize,
    sq_db_off: usize,
    qsize: usize,
    entry: &[u8; 64],
) {
    let slot = sq + tail * 64;
    for (i, chunk) in entry.chunks_exact(4).enumerate() {
        let v = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        mmio32w(slot, i * 4, v);
    }
    // THE STORE FENCE: the SQE stores are cacheable (WB) writes that
    // sit in the store buffer; the doorbell is an uncacheable (UC)
    // MMIO store that can drain BEFORE them on real silicon. Without
    // the fence the device fetches a partial/empty SQE — commands
    // silently never execute, nondeterministically, worse under
    // cache pressure (QEMU never reproduces it; real hardware did,
    // 2026-12-28). sfence orders all prior stores before all later
    // stores, making the SQE globally visible before the ring.
    unsafe { core::arch::asm!("sfence", options(nomem)) };
    // The doorbell is the new tail INDEX, wrapped by the queue depth —
    // a raw tail+1 at the last slot rings `qsize`, which the device
    // rejects as beyond the queue (found by the OTA gate: the 64th
    // staged-read I/O hung). The shadow head disambiguates full/empty.
    mmio32w(bar, sq_db_off, ((tail as u32) + 1) % qsize as u32);
}

/// Polls the CQE at `idx` until its phase bit matches `phase` (bounded);
/// returns Some(dw3) on completion, None on timeout. Rings the CQ head
/// doorbell (`cq_hd_off`) for the consumed entry — wrapped by `qsize`,
/// the RING'S OWN size (admin 32, I/O 64): wrapping against the wrong
/// queue's size rewinds the head and corrupts the device's accounting.
///
/// CQE DW3 layout (per Linux nvme_completion / QEMU NvmeCqe — verified
/// against QEMU 11.1.3 hw/nvme): DW3[15:0] = CID, DW3[31:16] = status
/// u16 with SF<<1 | P. The phase bit is therefore bit 16 of DW3, NOT
/// bit 0. Reading bit 0 reads the CID's LSB: odd CIDs (identify, CID=1)
/// appear to complete, even CIDs (create-cq, CID=2) never do.
fn wait_cqe(
    bar: usize,
    cq: usize,
    idx: usize,
    phase: u32,
    cq_hd_off: usize,
    qsize: usize,
) -> Option<u32> {
    let mut spins = 0usize;
    let dw3 = loop {
        let v = mmio32(cq, idx * 16 + 12);
        if wire::cqe_phase_of(v) == phase {
            break v;
        }
        spins += 1;
        if spins % 1_000_000 == 0 {
            // Pet the iTCO through long waits: the PIT ISR pets only
            // while MAIN_LOOP_PROGRESS advances, and a single slow
            // completion (>5 s of MMIO spins) otherwise hard-resets
            // the board mid-command (2026-12-27: the exit persist
            // died stuck at B6 — the first timeout never returned).
            crate::MAIN_LOOP_PROGRESS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        if spins > 50_000_000 {
            return None;
        }
    };
    mmio32w(bar, cq_hd_off, ((idx + 1) % qsize) as u32);
    Some(dw3)
}

pub fn cq_hd_off(qid: u32, stride: u32) -> usize {
    0x1000 + ((2 * qid + 1) as usize) * (stride as usize)
}

pub fn sq_db_off(qid: u32, stride: u32) -> usize {
    0x1000 + ((2 * qid) as usize) * (stride as usize)
}

fn write_hex(uart: &mut Serial<RawPorts>, v: u32) {
    const HEX: &[u8] = b"0123456789ABCDEF";
    for shift in [28, 24, 20, 16, 12, 8, 4, 0] {
        uart.write_byte(HEX[((v >> shift) & 0xF) as usize]);
    }
}

/// Live device state after `init`: the BAR, the DMA pages, and the
/// queue cursors the I/O operations advance. Built by `smoke` once the
#[allow(dead_code)] // asq/acq echo fields are discovery-documented wire
/// I/O queues exist; consumed by `read_lba`/`write_lba`.
pub struct NvmeSession {
    pub bar: usize,
    /// Device-reported LBA count (NSZE from Identify-Namespace).
    pub lbas: u64,
    pub asq: usize,
    pub acq: usize,
    pub iosq: usize,
    pub iocq: usize,
    pub readb: usize,
    pub(crate) stride: u32,
    /// Next I/O submission-queue slot.
    pub(crate) iosq_tail: usize,
    /// Next I/O completion-queue entry to poll.
    pub(crate) cqe_idx: usize,
    /// Completion phase bit for `cqe_idx`.
    pub(crate) cqe_phase: u32,
    /// Next command ID for I/O submissions. The historical CID-less
    /// SQEs (CID=0 for EVERY command) correlate 1:1 with writes that
    /// complete status-0 but never commit at exit (2026-12-27: raw
    /// submits with unique CIDs commit; trait-path CID=0 writes don't).
    /// Sequential-after-completion CID reuse is legal, so this is
    /// belt-and-suspenders — but the drive's duplicate-CID handling
    /// across thousands of commands is exactly the kind of firmware
    /// corner the spec leaves undefined.
    pub(crate) next_cid: u16,
    /// Reserve I/O queue pages for the exit persist's FRESH queue
    /// pair (qid 2): the session's qid-1 cursors desync from the
    /// drive's fetch state across thousands of heartbeat commands
    /// (the exit persist's doorbells then address stale slots and
    /// nothing executes), so the persist re-queues on virgin pages
    /// with virgin cursors.
    pub cq2: usize,
    pub sq2: usize,
}

/// Next unique CID (skips 0: the historical CID-less SQEs).
fn next_cid(s: &mut NvmeSession) -> u16 {
    s.next_cid = s.next_cid.wrapping_add(1);
    if s.next_cid == 0 {
        s.next_cid = 1;
    }
    s.next_cid
}

/// Submits an I/O read of `lba` into the session's read page and waits
/// for the completion. False on timeout or status error.
fn io_read_lba(s: &mut NvmeSession, lba: u64) -> bool {
    let mut sqe = [0u8; 64];
    sqe[0] = 0x02; // Read
    sqe[2..4].copy_from_slice(&next_cid(s).to_le_bytes()); // CID: unique
    sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(s.readb as u64)).to_le_bytes()); // PRP1
    sqe[40..44].copy_from_slice(&(lba as u32).to_le_bytes()); // CDW10: SLBA lo
    sqe[44..48].copy_from_slice(&((lba >> 32) as u32).to_le_bytes()); // CDW11: SLBA hi
    sqe[48..52].copy_from_slice(&0u32.to_le_bytes()); // CDW12: NLB-1 = 0
    let tail = s.iosq_tail;
    submit(s.bar, s.iosq, tail, sq_db_off(1, s.stride), IO_QSIZE, &sqe);
    s.iosq_tail = (tail + 1) % IO_QSIZE;
    let dw3 = wait_cqe(s.bar, s.iocq, s.cqe_idx, s.cqe_phase, cq_hd_off(1, s.stride), IO_QSIZE);
    s.cqe_idx += 1;
    if s.cqe_idx >= IO_QSIZE {
        s.cqe_idx = 0;
        s.cqe_phase = s.cqe_phase.wrapping_add(1) & 1;
    }
    matches!(dw3, Some(v) if (v >> 17 & 0x7FFF) == 0)
}

/// Submits an I/O write of the session's read page to `lba` and waits
/// for the completion. False on timeout or status error. Every write
/// carries FUA (CDW12 bit 30): the SN720's volatile cache accepts
/// plain writes and a status-0 FLUSH still failed to commit them to
/// NAND before the post-run power cycle (evidence 2026-12-27: LBA
/// 4000 zeros after a B8 cycle). FUA requires the data on
/// non-volatile media BEFORE the completion, per spec.
fn io_write_lba(s: &mut NvmeSession, lba: u64) -> bool {
    let mut sqe = [0u8; 64];
    sqe[0] = 0x01; // Write
    sqe[2..4].copy_from_slice(&next_cid(s).to_le_bytes()); // CID: unique
    sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(s.readb as u64)).to_le_bytes()); // PRP1
    sqe[40..44].copy_from_slice(&(lba as u32).to_le_bytes()); // CDW10: SLBA lo
    sqe[44..48].copy_from_slice(&((lba >> 32) as u32).to_le_bytes()); // CDW11: SLBA hi
    sqe[48..52].copy_from_slice(&0x4000_0000u32.to_le_bytes()); // CDW12: FUA, NLB-1 = 0
    let tail = s.iosq_tail;
    submit(s.bar, s.iosq, tail, sq_db_off(1, s.stride), IO_QSIZE, &sqe);
    s.iosq_tail = (tail + 1) % IO_QSIZE;
    let dw3 = wait_cqe(s.bar, s.iocq, s.cqe_idx, s.cqe_phase, cq_hd_off(1, s.stride), IO_QSIZE);
    s.cqe_idx += 1;
    if s.cqe_idx >= IO_QSIZE {
        s.cqe_idx = 0;
        s.cqe_phase = s.cqe_phase.wrapping_add(1) & 1;
    }
    matches!(dw3, Some(v) if (v >> 17 & 0x7FFF) == 0)
}

/// Submits an NVMe Flush (opcode 0x00) for namespace 1 and waits for
/// the completion, checking the status. This is the durability point:
/// the SN720's volatile write cache accepts every write and answers
/// read-backs from cache, so WITHOUT a flush all data evaporates at
/// the post-run reboot (evidence 2026-12-27: the whole-disk magic
/// search found zero receipts on media despite the 0xB8 verdicts,
/// and LBA 1 still held "EFI PART" after the smoke's LBA-1 write).
pub(crate) fn io_flush(s: &mut NvmeSession) -> bool {
    let mut sqe = [0u8; 64];
    sqe[0] = 0x00; // Flush
    sqe[2..4].copy_from_slice(&next_cid(s).to_le_bytes()); // CID: unique
    sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
    let tail = s.iosq_tail;
    submit(s.bar, s.iosq, tail, sq_db_off(1, s.stride), IO_QSIZE, &sqe);
    s.iosq_tail = (tail + 1) % IO_QSIZE;
    let dw3 = wait_cqe(s.bar, s.iocq, s.cqe_idx, s.cqe_phase, cq_hd_off(1, s.stride), IO_QSIZE);
    // The flush trace: THIS command is the persist's durability point
    // and the 2026-12-27 panic site — in/out/status on the UART.
    {
        let mut uart = Serial::new(RawPorts, COM1);
        uart.write_str("FLUSH idx=");
        write_hex(&mut uart, s.cqe_idx as u32);
        uart.write_str(" done=");
        match dw3 {
            Some(v) => {
                uart.write_byte(b'1');
                uart.write_str(" st=");
                write_hex(&mut uart, v >> 17 & 0x7FFF);
            }
            None => uart.write_byte(b'0'),
        }
        uart.write_str("\n");
    }
    s.cqe_idx += 1;
    if s.cqe_idx >= IO_QSIZE {
        s.cqe_idx = 0;
        s.cqe_phase = s.cqe_phase.wrapping_add(1) & 1;
    }
    matches!(dw3, Some(v) if (v >> 17 & 0x7FFF) == 0)
}

use omni_block::{wire, BlockDevice, BlockError};

impl NvmeSession {
    /// Flushes the namespace's volatile write cache to media. See
    /// `io_flush` for why this is load-bearing for every persist.
    pub fn flush(&mut self) -> bool {
        io_flush(self)
    }

    /// The controller status register (CSTS): RDY/CFS/SHST — the
    /// exit-persist failure path prints it to distinguish a fatal-
    /// errored controller from a silently-non-completing one.
    pub fn csts(&self) -> u32 {
        mmio32(self.bar, 0x1C)
    }

    /// Forces the active power state (PS0): Set-Features FID 0x10
    /// (Power State), CDW11 bits [4:0] = 0. APST-disable is NOT
    /// honored on this firmware (the WD bug class — the autonomous
    /// PS3/PS4 transitions continue after the Set-Features
    /// "accepts" the disable), so the host forces the operational
    /// state directly: writes in PS0 reach NAND; writes in the
    /// non-operational states complete status-0 into a cache that
    /// never writes back (the no-commit root cause, 2026-12-28).
    pub fn force_ps0(&mut self) -> bool {
        let mut sqe = [0u8; 64];
        sqe[0] = 0x09; // Set-Features (admin)
        sqe[2..4].copy_from_slice(&30u16.to_le_bytes()); // CID 30
        sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
        sqe[40..44].copy_from_slice(&0x10u32.to_le_bytes()); // CDW10: FID
        sqe[44..48].copy_from_slice(&0u32.to_le_bytes()); // CDW11: PS = 0
        submit(self.bar, self.asq, 8, sq_db_off(0, self.stride), 32, &sqe);
        let dw3 = wait_cqe(self.bar, self.acq, 8, 1, cq_hd_off(0, self.stride), 32);
        matches!(dw3, Some(v) if (v >> 17 & 0x7FFF) == 0)
    }

    /// Reads the current power state (Get-Features FID 0x10): the
    /// result's bits [4:0] = the active PS. 0 = operational.
    pub fn get_power_state(&mut self) -> u32 {
        let mut sqe = [0u8; 64];
        sqe[0] = 0x0A; // Get-Features (admin)
        sqe[2..4].copy_from_slice(&31u16.to_le_bytes()); // CID 31
        sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
        sqe[40..44].copy_from_slice(&0x10u32.to_le_bytes()); // FID
        submit(self.bar, self.asq, 9, sq_db_off(0, self.stride), 32, &sqe);
        let dw3 = wait_cqe(self.bar, self.acq, 9, 1, cq_hd_off(0, self.stride), 32);
        dw3.map_or(0xFFFF_FFFF, |v| v & 0xFFFF_FFFF)
    }

    /// Clean shutdown: CC.SHN = 01 (normal shutdown notification),
    /// then poll CSTS.SHST until the controller reports completion
    /// (bounded; pets the stall watchdog through the wait). The drive
    /// commits its FTL snapshot and EVERY cached write before setting
    /// SHST — the durability guarantee the surprise CF9 reset cannot
    /// provide (Linux's shutdown is why its control marker survived).
    /// Returns the final CSTS (SHST=bit1 set on success).
    pub fn shutdown_notify(&mut self) -> u32 {
        let cc = mmio32(self.bar, 0x14);
        mmio32w(self.bar, 0x14, (cc & 0xFFFF_3FFF) | 0x4000);
        let mut w = 0usize;
        let mut csts = 0u32;
        while w < 30_000_000 {
            csts = mmio32(self.bar, 0x1C);
            if csts & 0x2 != 0 {
                break;
            }
            w += 1;
            if w % 100_000 == 0 {
                crate::MAIN_LOOP_PROGRESS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            }
            core::hint::spin_loop();
        }
        csts
    }

    /// Fills the session's DMA page with `v`. Used by the DMA-truth
    /// probe: a poisoned page that still reads back poisoned proves no
    /// transfer happened.
    pub fn poison_page(&mut self, v: u8) {
        for i in 0..512usize {
            wbyte(self.readb, i, v);
        }
    }

    /// Disables the volatile write cache (SET-FEATURES, FID 0x02,
    /// CDW11 bit 0 = 0). With WCE off every write must reach media
    /// before its completion — the durability lever that does not
    /// depend on the drive honoring FLUSH (which the SN720 ignored:
    /// status-0 flush, cache contents gone at the next power event).
    pub fn set_write_cache_off(&mut self) -> bool {
        let mut sqe = [0u8; 64];
        sqe[0] = 0x09; // Set-Features
        sqe[2..4].copy_from_slice(&next_cid(self).to_le_bytes()); // CID: unique
        sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
        sqe[40..44].copy_from_slice(&0x02u32.to_le_bytes()); // CDW10: FID = VWC
        sqe[44..48].copy_from_slice(&0u32.to_le_bytes()); // CDW11: enable=0
        let tail = self.iosq_tail;
        submit(self.bar, self.iosq, tail, sq_db_off(1, self.stride), IO_QSIZE, &sqe);
        self.iosq_tail = (tail + 1) % IO_QSIZE;
        let dw3 = wait_cqe(self.bar, self.iocq, self.cqe_idx, self.cqe_phase, cq_hd_off(1, self.stride), IO_QSIZE);
        self.cqe_idx += 1;
        if self.cqe_idx >= IO_QSIZE {
            self.cqe_idx = 0;
            self.cqe_phase = self.cqe_phase.wrapping_add(1) & 1;
        }
        matches!(dw3, Some(v) if (v >> 17 & 0x7FFF) == 0)
    }

    /// Reads the OTA update header from LBA 66 and validates it.
    /// Returns the staged ELF size when an update is present.
    /// The read is safe on any disk (live GPT included — the header
    /// LBA sits in the alignment gap no filesystem owns).
    pub fn check_update(&mut self) -> Option<u32> {
        let mut hdr = [0u8; 512];
        let read = self.read_lba(update_channel::HEADER_LBA, &mut hdr);
        if read.is_err() {
            return None;
        }
        let magic = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        if magic != update_channel::MAGIC {
            return None;
        }
        if size == 0 || size > update_channel::MAX_SIZE {
            return None;
        }
        Some(size)
    }

    /// GPT scan: find the `omniosk-scratch` partition by its UTF-16LE
    /// name in the partition array (the primary header's entry list).
    /// Returns (start LBA, sector count). The name is the discovery
    /// key on purpose: it survives GUID churn from re-partitioning and
    /// cannot collide with the operator's partitions.
    pub fn find_scratch_partition(&mut self) -> Option<(u64, u64)> {
        const NAME: &[u8] = b"omniosk-scratch";
        fn name_eq(raw: &[u8], want: &[u8]) -> bool {
            for (i, &c) in want.iter().enumerate() {
                let lo = raw.get(i * 2).copied().unwrap_or(0);
                let hi = raw.get(i * 2 + 1).copied().unwrap_or(0);
                if lo != c || hi != 0 {
                    return false;
                }
            }
            let lo = raw.get(want.len() * 2).copied().unwrap_or(0);
            let hi = raw.get(want.len() * 2 + 1).copied().unwrap_or(0);
            lo == 0 && hi == 0
        }

        let mut dbg = Serial::new(RawPorts, COM1);
        let mut sec = [0u8; 512];
        self.read_lba(1, &mut sec).ok()?;
        if &sec[0..8] != b"EFI PART" {
            dbg.write_str("gpt: no EFI PART sig\n");
            return None;
        }
        let arr_lba = u64::from_le_bytes(sec[72..80].try_into().ok()?);
        let num = u32::from_le_bytes(sec[80..84].try_into().ok()?) as u64;
        let esz = u32::from_le_bytes(sec[84..88].try_into().ok()?) as u64;
        dbg.write_str("gpt: arr=");
        write_hex(&mut dbg, arr_lba as u32);
        dbg.write_str(" num=");
        write_hex(&mut dbg, num as u32);
        dbg.write_str(" esz=");
        write_hex(&mut dbg, esz as u32);
        dbg.write_str("\n");
        if num == 0 || esz == 0 || esz > 512 || num > 512 {
            dbg.write_str("gpt: insane geometry\n");
            return None;
        }
        for i in 0..num {
            let off = (i * esz) as usize;
            let lba = arr_lba + (off / 512) as u64;
            let o = off % 512;
            self.read_lba(lba, &mut sec).ok()?;
            let e = &sec[o..o + (esz as usize)];
            if e[0..16].iter().all(|&b| b == 0) {
                continue; // empty slot
            }
            dbg.write_str("gpt: ent ");
            write_hex(&mut dbg, i as u32);
            dbg.write_str(" type=");
            write_hex(&mut dbg, u32::from_le_bytes(e[0..4].try_into().unwrap_or([0; 4])));
            dbg.write_str(" name=");
            for k in 0..16usize {
                let c = e[56 + k * 2];
                if c != 0 {
                    dbg.write_byte(c);
                }
            }
            dbg.write_str("\n");
            if name_eq(&e[56..128], NAME) {
                let first = u64::from_le_bytes(e[32..40].try_into().ok()?);
                let last = u64::from_le_bytes(e[40..48].try_into().ok()?);
                return Some((first, last - first + 1));
            }
        }
        dbg.write_str("gpt: no scratch match\n");
        None
    }

    /// Reads `lbas` consecutive LBAs starting at `start` into `dst`
    /// (which must be `lbas * 512` bytes). One LBA per trait read,
    /// copied out of the session's DMA page per iteration.
    /// Returns None on success, or the first failing LBA.
    pub fn read_lbas_into(&mut self, start: u64, lbas: u32, dst: *mut u8) -> Option<u64> {
        let mut buf = [0u8; 512];
        for i in 0..lbas {
            let lba = start + u64::from(i);
            if self.read_lba(lba, &mut buf).is_err() {
                return Some(lba);
            }
            // SAFETY: the caller sized dst for `lbas` LBAs; the copy
            // stays inside it.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    buf.as_ptr(),
                    dst.add(i as usize * 512),
                    512,
                );
            }
        }
        None
    }
}

/// The `omni-block` contract over the NVMe I/O queues (REQ layer).
impl BlockDevice for NvmeSession {
    fn capacity_lbas(&self) -> u64 {
        self.lbas
    }

    fn read_lba(&mut self, lba: u64, out: &mut [u8; 512]) -> Result<(), BlockError> {
        if lba >= self.capacity_lbas() {
            return Err(BlockError::OutOfRange);
        }
        if !io_read_lba(self, lba) {
            return Err(BlockError::Io);
        }
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = vbyte(self.readb, i);
        }
        Ok(())
    }

    fn write_lba(&mut self, lba: u64, data: &[u8; 512]) -> Result<(), BlockError> {
        if lba >= self.capacity_lbas() {
            return Err(BlockError::OutOfRange);
        }
        for (i, b) in data.iter().enumerate() {
            wbyte(self.readb, i, *b);
        }
        if !io_write_lba(self, lba) {
            return Err(BlockError::Io);
        }
        Ok(())
    }
}

/// Full device bring-up + smoke. Serial carries per-stage progress and the
/// controller's model number. Returns the live session on success (the
/// caller may then use `read_lba`/`write_lba`); None on any failure.
/// Depth-first PCI enumeration: every function of every device on
/// `bus`, recursing into PCI-to-PCI bridges (header type 1) via their
/// secondary bus. Bounded by depth against broken-hardware bus loops.
/// Returns (bus, device, function) of the first NVMe (class 0x0108)
/// found, or `None`.
/// Clears the bus-master bit on EVERY Ethernet-class (0x0200) device
/// found on the bus: the RTL8168 beacon DMA and the I340 loopback DMA
/// storms co-reside on the PCIe link with the NVMe for the whole run,
/// and the drive's background commit pipeline starves behind them —
/// exit-time writes then sit in the drive's volatile cache forever
/// (2026-12-27: init-time writes commit, exit-time writes don't, in
/// every FUA/CID/queue/flush combination). Called at persist entry;
/// the NICs are done transmitting by then.
pub fn nic_dmas_off() -> usize {
    let mut n = 0usize;
    for b in 0..256u32 {
        for d in 0..32u32 {
            for f in 0..8u32 {
                let id = cfg32_fn(b, d, f, 0x00);
                if id == 0xFFFF_FFFF {
                    continue;
                }
                let class = cfg32_fn(b, d, f, 0x08) >> 8; // rev:classid:subclass:progIF
                if (class >> 8) == 0x0200 {
                    let cmd = cfg32_fn(b, d, f, 0x04);
                    if cmd & 0x4 != 0 {
                        cfg32_fn_wr(b, d, f, 0x04, cmd & 0xFFFF_FFFB);
                        n += 1;
                    }
                }
            }
            // skip multi-function walk gaps cheaply: function 0 absent = device absent
            if cfg32_fn(b, d, 0, 0x00) == 0xFFFF_FFFF {
                break;
            }
        }
        if b > 8 {
            break; // the depth bound: the NICs hang within the first buses
        }
    }
    n
}

/// Disables PCIe ASPM (L0s + L1) for ONE device: walks its capability
/// list and clears the Active State Power Management bits in every
/// Link Control register found.
fn aspm_off_one(b: u32, d: u32, f: u32) {
    let mut cp = cfg32_fn(b, d, f, 0x34) & 0xFF;
    for _ in 0..16 {
        if cp == 0 {
            break;
        }
        let cap = cfg32_fn(b, d, f, cp);
        if cap & 0xFF == 0x10 {
            // The PCIe capability: the Link Control at +0x10, the
            // ASPM field at bits [1:0].
            let lctl = cp + 0x10;
            let raw = cfg32_fn(b, d, f, lctl);
            if raw & 0x3 != 0 {
                cfg32_fn_wr(b, d, f, lctl, raw & 0xFFFF_FFFC);
            }
            return;
        }
        cp = (cap >> 8) & 0xFF;
    }
}

/// Disables PCIe ASPM for the NVMe device AND every root port /
/// downstream bridge on the early buses: the drive's link enters
/// L1.2 after ~10 minutes of light traffic, its DMA wake then fails
/// (the #MC machine-check + the write-data mismatch evidence,
/// 2026-12-28), and the drive's commit pipeline wedges — exit-time
/// writes complete status-0 and never reach NAND. The boot's ASPM
/// config comes from the firmware; the kernel clears it for the
/// NVMe's subtree and leaves everything else alone.
pub fn aspm_off() -> usize {
    let mut n = 0usize;
    // The NVMe device itself.
    if let Some((b, d, f)) = scan_bus_for_class(0, 0, 0x0108) {
        aspm_off_one(b, d, f);
        n += 1;
    }
    // The bridges (the class 0x0604): the root ports and the
    // downstream ports — the NVMe hangs behind one of them.
    for b in 0..8u32 {
        for d in 0..32u32 {
            for f in 0..8u32 {
                if cfg32_fn(b, d, f, 0x00) == 0xFFFF_FFFF {
                    continue;
                }
                let class = cfg32_fn(b, d, f, 0x08) >> 8;
                if (class >> 8) == 0x0604 {
                    aspm_off_one(b, d, f);
                    n += 1;
                }
            }
            if cfg32_fn(b, d, 0, 0x00) == 0xFFFF_FFFF {
                break;
            }
        }
        if b > 4 {
            break;
        }
    }
    n
}

pub fn scan_bus_for_class(bus: u32, depth: usize, want: u32) -> Option<(u32, u32, u32)> {
    if depth > 5 {
        return None;
    }
    for dev in 0u32..32 {
        let id = cfg32(bus, dev, 0x00);
        if id == 0xFFFF_FFFF {
            continue; // absent device
        }
        let multi = cfg32(bus, dev, 0x0C) & 0x0080_0000 != 0;
        let funcs = if multi { 8 } else { 1 };
        for f in 0..funcs {
            let base = f * 0x800;
            if cfg32(bus, dev, base) == 0xFFFF_FFFF {
                continue; // absent function
            }
            let fcc = (cfg32(bus, dev, base + 0x08) >> 16) & 0xFFFF;
            if fcc == want {
                return Some((bus, dev, f));
            }
            let ftype = (cfg32(bus, dev, base + 0x0C) >> 16) & 0x7F;
            if ftype == 1 {
                // PCI-to-PCI bridge: the secondary bus rides config
                // offset 0x19 (byte 2 of the dword at 0x18).
                let sec = (cfg32(bus, dev, base + 0x18) >> 8) & 0xFF;
                if sec > 0 {
                    if let Some(found) = scan_bus_for_class(sec, depth + 1, want) {
                        return Some(found);
                    }
                }
            }
        }
    }
    None
}

/// Caps the NVMe's Max Read Request Size to 128 bytes (DevCtl.MRRS
/// = 0): the NVMe's long DMA bursts share the root port with the
/// I340, and the late feed window starves to 3-4 frames of 501 after
/// the NVMe smoke (measured, twice). Shortening the bursts gives the
/// I340's DMA requests interleave room — the instrument for the
/// root-port arbitration tranche: the A/B window's late count is the
/// judge. Must run while the NVMe is quiesced (no DMA in flight).
pub fn mrrs_cap_128() {
    let mut uart = Serial::new(RawPorts, COM1);
    if let Some((b, d, f)) = scan_bus_for_class(0, 0, 0x0108) {
        let mut p = cfg32_fn(b, d, f, 0x34) & 0xFF;
        for _ in 0..16 {
            if p == 0 {
                break;
            }
            let cap = cfg32_fn(b, d, f, p);
            if cap & 0xFF == 0x10 {
                let devctl = p + 0x08;
                let raw = cfg32_fn(b, d, f, devctl);
                let mrrs = (raw >> 12) & 0x7;
                if mrrs != 0 {
                    cfg32_fn_wr(b, d, f, devctl, raw & 0xFFFF_8FFF);
                    let after = (cfg32_fn(b, d, f, devctl) >> 12) & 0x7;
                    uart.write_str("NVME: MRRS 0x");
                    write_hex(&mut uart, mrrs);
                    uart.write_str("->0x");
                    write_hex(&mut uart, after);
                    uart.write_str(" (128B cap)\n");
                }
                return;
            }
            p = (cap >> 8) & 0xFF;
        }
        uart.write_str("NVME: MRRS cap skipped (no PCIe cap)\n");
    } else {
        uart.write_str("NVME: MRRS cap skipped (device not found)\n");
    }
}

pub fn smoke(p: &NvmePages, hw: bool) -> Option<NvmeSession> {
    let mut uart = Serial::new(RawPorts, COM1);

    // ---- PCI: find the NVMe by class code, across all buses ----
    // Match by CLASS CODE (0x0108 NVMe, mass-storage base 0x01), not by
    // vendor/device: the hardware target's controller is a WDC SN720
    // (vendor 0x15B7), and the QEMU vendor constants mean nothing on
    // real silicon. The walk recurses through PCI-to-PCI bridges (a
    // modern board hangs the NVMe and the NIC behind root ports), with
    // a depth bound against broken-hardware bus loops.
    let mut bar = 0usize;
    let mut raw_bar_lo = 0u32;
    let mut raw_bar_hi = 0u32;
    let mut where_found = (0u32, 0u32, 0u32);
    if let Some((b, d, f)) = scan_bus_for_class(0, 0, 0x0108) {
        // BAR0 of the NVMe is a 64-bit BAR: OVMF assigns it above 4 GiB
        // (low dword alone can read 0, which used to print "device not
        // found" on the mb2/OVMF path). Read both halves.
        let lo = (cfg32(b, d + f, 0x10) & 0xFFFF_FFF0) as u64;
        let hi = cfg32(b, d + f, 0x14) as u64;
        bar = (lo | (hi << 32)) as usize;
        raw_bar_lo = cfg32(b, d + f, 0x10);
        raw_bar_hi = cfg32(b, d + f, 0x14);
        where_found = (b, d, f);
    }
    if bar == 0 {
        uart.write_str("NVME: device not found (class 0x0108 scan)\n");
        return None;
    }
    uart.write_str("NVME: found at bus/dev/fn ");
    write_hex(&mut uart, where_found.0);
    uart.write_byte(b'/');
    write_hex(&mut uart, where_found.1);
    uart.write_byte(b'/');
    write_hex(&mut uart, where_found.2);
    uart.write_str(" rawlo=");
    write_hex(&mut uart, raw_bar_lo);
    uart.write_str(" rawhi=");
    write_hex(&mut uart, raw_bar_hi);
    uart.write_str(" bar=");
    write_hex(&mut uart, (bar >> 32) as u32);
    write_hex(&mut uart, bar as u32);
    uart.write_str("\n");
    let _ = where_found;

    // Doorbell stride = 4 bytes (SeaBIOS-verified: CQ0HDBL @ 0x1004).
    // The CAP[2:0] read of 0x7 does not reflect the effective stride
    // for this QEMU/SeaBIOS pair. The 512B stride broke the CQ head
    // doorbell, preventing the controller from advancing past the
    // identify completion (the admin CQ appeared full).
    let stride = 4u32;
    let cq0_hd = cq_hd_off(0, stride); // = 0x1004

    // ---- controller disable + queue programming ----
    mmio32w(bar, 0x14, 0); // CC.EN = 0
    let mut spins = 0usize;
    while mmio32(bar, 0x1C) & 1 != 0 {
        spins += 1;
        if spins > 100_000_000 {
            uart.write_str("NVME: disable timeout\n");
            return None;
        }
    }

    // SAFETY (package boundary, ADR-0013): DMA target buffers, statics.
    let (asq, acq) = (p.asq, p.acq);
    let (ident, readb) = (p.ident, p.readb);
    let (iosq, iocq) = (p.iosq, p.iocq);

    // AQA: 32-entry admin queues (DISCOVERY 2026-11-14: QEMU rejects
    // doorbell values >= queue size — 4-entry admin queues would die on
    // the 4th admin submission, the Identify-Namespace below).
    const ADMIN_QSIZE: u32 = 32;
    mmio32w(bar, 0x24, ((ADMIN_QSIZE - 1) << 16) | (ADMIN_QSIZE - 1)); // AQA
    mmio64w(bar, 0x28, crate::limine::va_to_phys(asq as u64)); // ASQ
    mmio64w(bar, 0x30, crate::limine::va_to_phys(acq as u64)); // ACQ
    // CC: IOSQES = 6 (64B SQEs), IOCQES = 4 (16B CQEs), EN = 1.
    mmio32w(bar, 0x14, (6 << 16) | (4 << 20) | 1);
    spins = 0;
    while mmio32(bar, 0x1C) & 1 == 0 {
        spins += 1;
        if spins > 100_000_000 {
            uart.write_str("NVME: enable timeout\n");
            return None;
        }
    }

    // ---- admin: Identify Controller (op 06, CNS 1) ----
    // SQE layout (QEMU NvmeCmd): opcode 0, flags 1, cid 2, nsid 4,
    // mptr 16, prp1 24, prp2 32, cdw10 40, cdw11 44, cdw12 48.
    let mut sqe = [0u8; 64];
    sqe[0] = 0x06; // opcode
    sqe[2..4].copy_from_slice(&1u16.to_le_bytes()); // CID 1
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(ident as u64)).to_le_bytes()); // PRP1
    sqe[40..44].copy_from_slice(&1u32.to_le_bytes()); // CDW10: CNS = 1
    submit(bar, asq, 0, sq_db_off(0, stride), ADMIN_QSIZE as usize, &sqe);
    let dw3 = match wait_cqe(bar, acq, 0, 1, cq0_hd, ADMIN_QSIZE as usize) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: identify CQE timeout\n");
            return None;
        }
    };
    if (dw3 >> 17 & 0x7FFF) != 0 {
        uart.write_str("NVME: identify status=0x");
        write_hex(&mut uart, dw3);
        uart.write_str("\n");
        return None;
    }

    // Model number: bytes 24..88, printed trimmed.
    uart.write_str("NVME model: ");
    let mut started = false;
    for i in 24..88 {
        let c = vbyte(ident, i);
        if c == 0 {
            break;
        }
        if c != b' ' || started {
            started = true;
            uart.write_byte(c);
        }
    }
    uart.write_str("\nNVME IDENT PASS\n");

    // HMB requirements live in the controller ident (hmpre 0xCC,
    // hmmin 0xD0 — 4096-byte units; hmmaxd 0x10C, u16 count). Stash
    // them NOW: the namespace identify below overwrites this page.
    let hmpre = u32::from_le_bytes([
        vbyte(ident, 0xCC), vbyte(ident, 0xCD), vbyte(ident, 0xCE), vbyte(ident, 0xCF),
    ]);
    let hmmin = u32::from_le_bytes([
        vbyte(ident, 0xD0), vbyte(ident, 0xD1), vbyte(ident, 0xD2), vbyte(ident, 0xD3),
    ]);

    // ---- admin: Identify Namespace (op 06, CNS 0, NSID 1) ----
    // NSZE (bytes 0-7 of the namespace data) is the device-reported
    // LBA count: the honest capacity for the omni-block trait.
    let mut sqe = [0u8; 64];
    sqe[0] = 0x06; // opcode
    sqe[2..4].copy_from_slice(&4u16.to_le_bytes()); // CID 4
    sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(ident as u64)).to_le_bytes()); // PRP1
    sqe[40..44].copy_from_slice(&0u32.to_le_bytes()); // CDW10: CNS = 0
    submit(bar, asq, 1, sq_db_off(0, stride), ADMIN_QSIZE as usize, &sqe);
    let dw3 = match wait_cqe(bar, acq, 1, 1, cq0_hd, ADMIN_QSIZE as usize) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: identify-ns CQE timeout\n");
            return None;
        }
    };
    if (dw3 >> 17 & 0x7FFF) != 0 {
        uart.write_str("NVME: identify-ns status=0x");
        write_hex(&mut uart, dw3);
        uart.write_str("\n");
        return None;
    }
    let nsze = u64::from_le_bytes([
        vbyte(ident, 0),
        vbyte(ident, 1),
        vbyte(ident, 2),
        vbyte(ident, 3),
        vbyte(ident, 4),
        vbyte(ident, 5),
        vbyte(ident, 6),
        vbyte(ident, 7),
    ]);
    LAST_NSZE.store(nsze, core::sync::atomic::Ordering::Relaxed);

    // ---- HMB: the DRAM-less controller's FTL lives in host memory ----
    // The SN720 is DRAM-less: it uses the Host Memory Buffer feature to
    // hold its FTL translation tables in RAM the host provides. Linux
    // sets this up on every boot; the omniosk never did, so the drive's
    // writes completed status-0 into a cache with no FTL behind it and
    // nothing ever reached NAND (2026-12-27: FUA, FLUSH, WCE-off all
    // "accepted", media byte-identical). Carve a contiguous region from
    // the largest usable memmap entry (HHDM maps all usable RAM), build
    // the descriptor in its first page, and enable via admin
    // SET-FEATURES 0x0D. Non-fatal: the canary at LBA 4000 tests the
    // outcome, not this status.
    let mut hmb_done = false;
    // The admin SQ tail: 2 after the two identifies; the HMB command
    // (when the drive wants HMB) takes slot 2 and bumps the tail. A
    // skipped HMB must NOT leave an empty SQ slot — a doorbell jump
    // over a zeroed slot makes the drive fetch+execute garbage (an
    // all-zero admin SQE decodes as Delete-IOSQ).
    let mut a_tail = 2usize;
    if hmpre > 0 {
        let want = u64::from(hmpre) * 4096;
        let need_min = u64::from(hmmin) * 4096;
        let mut carve = want.min(256 * bytes::MIB);
        if need_min > carve {
            carve = need_min.min(256 * bytes::MIB);
        }
        if carve > 8192 {
            if let Some((entries, count)) = crate::limine::memmap() {
                let mut best = (0u64, 0u64); // (base, len) of the largest usable region
                for i in 0..count {
                    let e = entries + i * 24;
                    let rd = |off: u64| -> u64 {
                        let mut v = [0u8; 8];
                        for (k, b) in v.iter_mut().enumerate() {
                            *b = unsafe { core::ptr::read_volatile((e + off + k as u64) as *const u8) };
                        }
                        u64::from_le_bytes(v)
                    };
                    let (base, len, typ) = (rd(0), rd(8), rd(16));
                    if typ == 0 && len > best.1 {
                        best = (base, len);
                    }
                }
                if best.1 >= carve * 2 {
                    let hmb_phys = ((best.0 + best.1 - carve) / 4096) * 4096;
                    // Collision guard: our DMA pages must not sit in the carve.
                    let qp = crate::limine::va_to_phys(p.asq as u64);
                    let ip = crate::limine::va_to_phys(ident as u64);
                    let hit = |x: u64| x >= hmb_phys && x < hmb_phys + carve;
                    if !hit(qp) && !hit(ip) {
                        // The descriptor list lives in its own DMA page
                        // (p.desc) — NOT inside the HMB region: the
                        // drive reads it once at enable, and overlap is
                        // untested territory.
                        let dv = p.desc;
                        let daddr = hmb_phys;
                        let dsize = (carve / 4096) as u32;
                        for i in 0..16usize {
                            unsafe { core::ptr::write_volatile((dv + i) as *mut u8, 0) };
                        }
                        for (i, b) in daddr.to_le_bytes().iter().enumerate() {
                            unsafe { core::ptr::write_volatile((dv + i) as *mut u8, *b) };
                        }
                        for (i, b) in dsize.to_le_bytes().iter().enumerate() {
                            unsafe { core::ptr::write_volatile((dv + 8 + i) as *mut u8, *b) };
                        }
                        let desc_phys = crate::limine::va_to_phys(dv as u64);
                        let mut sqe = [0u8; 64];
                        sqe[0] = 0x09; // Set-Features (admin)
                        sqe[2..4].copy_from_slice(&5u16.to_le_bytes()); // CID 5
                        sqe[40..44].copy_from_slice(&0x0Du32.to_le_bytes()); // FID = HMB
                        sqe[44..48].copy_from_slice(&1u32.to_le_bytes()); // CDW11: enable
                        sqe[48..52].copy_from_slice(&dsize.to_le_bytes()); // CDW12: HSIZE (4K units)
                        sqe[52..56].copy_from_slice(&(desc_phys as u32).to_le_bytes()); // CDW13: desc list lo
                        sqe[56..60].copy_from_slice(&((desc_phys >> 32) as u32).to_le_bytes()); // CDW14: desc list hi
                        sqe[60..64].copy_from_slice(&1u32.to_le_bytes()); // CDW15: 1 descriptor
                        submit(bar, asq, a_tail, sq_db_off(0, stride), ADMIN_QSIZE as usize, &sqe);
                        let dw3 = match wait_cqe(bar, acq, a_tail, 1, cq0_hd, ADMIN_QSIZE as usize) {
                            Some(v) => v,
                            None => {
                                uart.write_str("NVME: HMB CQE timeout\n");
                                0xFFFF_FFFF
                            }
                        };
                        let st = dw3 >> 17 & 0x7FFF;
                        hmb_done = dw3 != 0xFFFF_FFFF && st == 0;
                        uart.write_str("NVME HMB: hmpre=");
                        write_hex(&mut uart, hmpre);
                        uart.write_str(" carve=");
                        write_hex(&mut uart, (carve / bytes::MIB) as u32);
                        uart.write_str("MB status=");
                        write_hex(&mut uart, dw3);
                        uart.write_str("\n");
                        a_tail += 1;
                    } else {
                        uart.write_str("NVME HMB: carve collides with DMA pages, skipped\n");
                    }
                } else {
                    uart.write_str("NVME HMB: no region large enough, skipped\n");
                }
            }
        }
    }
    let _ = hmb_done;

    // ---- I/O queues: CQ1 then SQ1 ----
    let mut sqe = [0u8; 64];
    sqe[0] = 0x05; // Create IOCQ
    sqe[2..4].copy_from_slice(&2u16.to_le_bytes()); // CID 2
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(iocq as u64)).to_le_bytes()); // PRP1
    let cdw10 = wire::create_q_cdw10(1, (IO_QSIZE as u16) - 1);
    sqe[40..44].copy_from_slice(&cdw10.to_le_bytes()); // CQID[15:0] | QSIZE0[31:16]
    sqe[44..46].copy_from_slice(&3u16.to_le_bytes()); // flags: PC + IEN
    sqe[46..48].copy_from_slice(&0u16.to_le_bytes()); // IRQ vector = 0
    submit(bar, asq, a_tail, sq_db_off(0, stride), ADMIN_QSIZE as usize, &sqe);
    let dw3 = match wait_cqe(bar, acq, a_tail, 1, cq0_hd, ADMIN_QSIZE as usize) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: IOCQ create timeout\n");
            uart.write_str("CC=");
            write_hex(&mut uart, mmio32(bar, 0x14));
            uart.write_str(" CSTS=");
            write_hex(&mut uart, mmio32(bar, 0x1C));
            uart.write_str(" acq[16..32]: ");
            for i in 16..32 {
                write_hex(&mut uart, vbyte(acq, i) as u32);
            }
            uart.write_str(" sq[64..96]: ");
            for i in 64..96 {
                write_hex(&mut uart, vbyte(asq, i) as u32);
            }
            uart.write_str("\n");
            return None;
        }
    };
    if (dw3 >> 17 & 0x7FFF) != 0 {
        uart.write_str("NVME: IOCQ status=0x");
        write_hex(&mut uart, dw3);
        uart.write_str("\n");
        return None;
    }

    let mut sqe = [0u8; 64];
    sqe[0] = 0x01; // Create IOSQ
    sqe[2..4].copy_from_slice(&3u16.to_le_bytes()); // CID 3
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(iosq as u64)).to_le_bytes()); // PRP1
    let cdw10 = wire::create_q_cdw10(1, (IO_QSIZE as u16) - 1);
    sqe[40..44].copy_from_slice(&cdw10.to_le_bytes()); // SQID[15:0] | QSIZE0[31:16]
    sqe[44..46].copy_from_slice(&1u16.to_le_bytes()); // SQ_FLAGS: PC
    sqe[46..48].copy_from_slice(&1u16.to_le_bytes()); // CQID = 1
    a_tail += 1;
    submit(bar, asq, a_tail, sq_db_off(0, stride), ADMIN_QSIZE as usize, &sqe);
    let dw3 = match wait_cqe(bar, acq, a_tail, 1, cq0_hd, ADMIN_QSIZE as usize) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: IOSQ create timeout\n");
            return None;
        }
    };
    if (dw3 >> 17 & 0x7FFF) != 0 {
        uart.write_str("NVME: IOSQ status=0x");
        write_hex(&mut uart, dw3);
        uart.write_str("\n");
        return None;
    }

    // ---- APST off: the durability root cause on real hardware ----
    // With the controller left at firmware power-state defaults, the
    // drive idles into a non-operational state during the long run
    // (nothing touches NVMe between init and the exit persist). Writes
    // issued there complete status-0 into SRAM and never reach NAND —
    // flush and FUA included (2026-12-27: the init-time canary LANDED,
    // the exit-time persist never did, same session). Disable the
    // autonomous transitions: SET-FEATURES FID 0x0C, CDW11 = 0.
    a_tail += 1;
    let mut sqe = [0u8; 64];
    sqe[0] = 0x09; // Set-Features (admin)
    sqe[2..4].copy_from_slice(&7u16.to_le_bytes()); // CID 7
    sqe[40..44].copy_from_slice(&0x0Cu32.to_le_bytes()); // FID = APST
    sqe[44..48].copy_from_slice(&0u32.to_le_bytes()); // CDW11 = 0: disabled
    submit(bar, asq, a_tail, sq_db_off(0, stride), ADMIN_QSIZE as usize, &sqe);
    let dw3 = match wait_cqe(bar, acq, a_tail, 1, cq0_hd, ADMIN_QSIZE as usize) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: APST-off timeout\n");
            return None;
        }
    };
    uart.write_str("NVME APST: disabled status=");
    write_hex(&mut uart, dw3 >> 17 & 0x7FFF);
    uart.write_str("\n");

    // ---- I/O: read LBA 0 into the read buffer ----
    let mut sqe = [0u8; 64];
    sqe[0] = 0x02; // Read
    sqe[2..4].copy_from_slice(&4u16.to_le_bytes()); // CID 4
    sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(readb as u64)).to_le_bytes()); // PRP1
    sqe[40..44].copy_from_slice(&0u32.to_le_bytes()); // CDW10: SLBA = 0
    sqe[48..52].copy_from_slice(&0u32.to_le_bytes()); // CDW12: NLB-1 = 0
    submit(bar, iosq, 0, sq_db_off(1, stride), IO_QSIZE, &sqe);
    let dw3 = match wait_cqe(bar, iocq, 0, 1, cq_hd_off(1, stride), IO_QSIZE) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: read timeout\n");
            return None;
        }
    };
    if (dw3 >> 17 & 0x7FFF) != 0 {
        uart.write_str("NVME: read status=0x");
        write_hex(&mut uart, dw3);
        uart.write_str("\n");
        return None;
    }

    if hw {
        // Hardware mode: the disk carries a live GPT/filesystem, so the
        // magic compare and the write test are both unsafe here. The
        // read-consistency check IS the silicon claim: a second read
        // (slot 1) must match the first byte-for-byte.
        let mut first = [0u8; 16];
        for (i, b) in first.iter_mut().enumerate() {
            *b = vbyte(readb, i);
        }
        let mut sqe = [0u8; 64];
        sqe[0] = 0x02; // Read
        sqe[2..4].copy_from_slice(&7u16.to_le_bytes()); // CID 7
        sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
        sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(readb as u64)).to_le_bytes()); // PRP1
        sqe[40..44].copy_from_slice(&0u32.to_le_bytes()); // CDW10: SLBA = 0
        sqe[48..52].copy_from_slice(&0u32.to_le_bytes()); // CDW12: NLB-1 = 0
        submit(bar, iosq, 1, sq_db_off(1, stride), IO_QSIZE, &sqe);
        let dw3 = match wait_cqe(bar, iocq, 1, 1, cq_hd_off(1, stride), IO_QSIZE) {
            Some(v) => v,
            None => {
                uart.write_str("NVME: consistency-read timeout\n");
                return None;
            }
        };
        if (dw3 >> 17 & 0x7FFF) != 0 {
            uart.write_str("NVME: consistency-read status=0x");
            write_hex(&mut uart, dw3);
            uart.write_str("\n");
            return None;
        }
        for (i, b) in first.iter().enumerate() {
            if vbyte(readb, i) != *b {
                uart.write_str("NVME: read not consistent\n");
                return None;
            }
        }
        uart.write_str("NVME READ CONSISTENT (hw)\n");

        // ---- hw write canary: LBA 4000 (the free gap, 34..4095) ----
        // The write test is LOAD-BEARING on hardware: every verify in
        // this driver passes cache-coherently, so the ONLY honest
        // question is whether the write reaches media — answered
        // post-run from CachyOS by reading this sector back. The
        // historical skip left the hw write path permanently untested
        // while every receipt hunt chased ghosts (2026-12-27).
        const WRT_MAGIC: &[u8] = b"OMNIOSK-WRT-OK!";
        for (i, b) in WRT_MAGIC.iter().enumerate() {
            wbyte(readb, i, *b);
        }
        let mut sqe = [0u8; 64];
        sqe[0] = 0x01; // Write
        sqe[2..4].copy_from_slice(&5u16.to_le_bytes()); // CID 5
        sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
        sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(readb as u64)).to_le_bytes()); // PRP1
        sqe[40..44].copy_from_slice(&4000u32.to_le_bytes()); // CDW10: SLBA lo = 4000
        sqe[44..48].copy_from_slice(&0u32.to_le_bytes()); // CDW11: SLBA hi
        sqe[48..52].copy_from_slice(&0x4000_0000u32.to_le_bytes()); // CDW12: FUA, NLB-1 = 0
        submit(bar, iosq, 2, sq_db_off(1, stride), IO_QSIZE, &sqe);
        let dw3 = match wait_cqe(bar, iocq, 2, 1, cq_hd_off(1, stride), IO_QSIZE) {
            Some(v) => v,
            None => {
                uart.write_str("NVME: hw write timeout\n");
                return None;
            }
        };
        if (dw3 >> 17 & 0x7FFF) != 0 {
            uart.write_str("NVME: hw write status=0x");
            write_hex(&mut uart, dw3);
            uart.write_str("\n");
            return None;
        }
        for i in 0..WRT_MAGIC.len() {
            wbyte(readb, i, 0);
        }
        let mut sqe = [0u8; 64];
        sqe[0] = 0x02; // Read
        sqe[2..4].copy_from_slice(&6u16.to_le_bytes()); // CID 6
        sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
        sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(readb as u64)).to_le_bytes()); // PRP1
        sqe[40..44].copy_from_slice(&4000u32.to_le_bytes()); // CDW10: SLBA lo = 4000
        sqe[44..48].copy_from_slice(&0u32.to_le_bytes()); // CDW11: SLBA hi
        sqe[48..52].copy_from_slice(&0u32.to_le_bytes()); // CDW12: NLB-1 = 0
        submit(bar, iosq, 3, sq_db_off(1, stride), IO_QSIZE, &sqe);
        let dw3 = match wait_cqe(bar, iocq, 3, 1, cq_hd_off(1, stride), IO_QSIZE) {
            Some(v) => v,
            None => {
                uart.write_str("NVME: hw write-verify read timeout\n");
                return None;
            }
        };
        if (dw3 >> 17 & 0x7FFF) != 0 {
            uart.write_str("NVME: hw write-verify status=0x");
            write_hex(&mut uart, dw3);
            uart.write_str("\n");
            return None;
        }
        for (i, expected) in WRT_MAGIC.iter().enumerate() {
            if vbyte(readb, i) != *expected {
                uart.write_str("NVME: hw write data mismatch\n");
                return None;
            }
        }
        uart.write_str("NVME WRITE PASS (hw canary LBA4000)\n");
        // The caller (kernel_main) records the markers into CMOS —
        // this module owns NVMe, not the evidence channel.
        return Some(NvmeSession {
            bar,
            asq,
            acq,
            iosq,
            iocq,
            readb,
            lbas: nsze,
            next_cid: 7,
            cq2: p.cq2,
            sq2: p.sq2,
            stride,
            iosq_tail: 4, // slots 0..3 consumed by the two reads + canary w/r
            cqe_idx: 4,
            cqe_phase: 1,
        });
    }

    for (i, expected) in MAGIC.iter().enumerate() {
        if vbyte(readb, i) != *expected {
            uart.write_str("NVME: data mismatch\n");
            return None;
        }
    }

    // ---- I/O: WRITE a pattern to LBA 4000, read it back, verify (REQ-OS-006) ----
    // Fill the scratch page with a known pattern, write one block to
    // LBA 4000, zero the page, read it back, compare. Proves the full
    // block path: data flows device-ward through the I/O SQ and back.
    // LBA 4000 sits in the free gap between the GPT entry array and
    // the ESP (LBAs 34..4095) — the historical LBA 1 target was the
    // GPT header sector, and any later flush would commit the smoke's
    // garbage straight over "EFI PART".
    const WRT_MAGIC: &[u8] = b"OMNIOSK-WRT-OK!";
    for (i, b) in WRT_MAGIC.iter().enumerate() {
        wbyte(readb, i, *b);
    }
    // THE DATE STAMP: the tick count at write time — the identical
    // bytes across runs made the init commits unfalsifiable; the
    // nonce at [15..23] dates every canary landing.
    let nonce = crate::TIMER_TICKS.load(core::sync::atomic::Ordering::Relaxed) as u64;
    for (j, b) in nonce.to_le_bytes().iter().enumerate() {
        wbyte(readb, 15 + j, *b);
    }
    let mut sqe = [0u8; 64];
    sqe[0] = 0x01; // Write
    sqe[2..4].copy_from_slice(&5u16.to_le_bytes()); // CID 5
    sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(readb as u64)).to_le_bytes()); // PRP1
    sqe[40..44].copy_from_slice(&4000u32.to_le_bytes()); // CDW10: SLBA lo = 4000
    sqe[48..52].copy_from_slice(&0u32.to_le_bytes()); // CDW12: NLB-1 = 0
    submit(bar, iosq, 1, sq_db_off(1, stride), IO_QSIZE, &sqe);
    let dw3 = match wait_cqe(bar, iocq, 1, 1, cq_hd_off(1, stride), IO_QSIZE) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: write timeout\n");
            return None;
        }
    };
    if (dw3 >> 17 & 0x7FFF) != 0 {
        uart.write_str("NVME: write status=0x");
        write_hex(&mut uart, dw3);
        uart.write_str("\n");
        return None;
    }

    // Zero the scratch page, then read LBA 1 back and compare.
    for i in 0..WRT_MAGIC.len() {
        wbyte(readb, i, 0);
    }
    let mut sqe = [0u8; 64];
    sqe[0] = 0x02; // Read
    sqe[2..4].copy_from_slice(&6u16.to_le_bytes()); // CID 6
    sqe[4..8].copy_from_slice(&1u32.to_le_bytes()); // NSID 1
    sqe[24..32].copy_from_slice(&(crate::limine::va_to_phys(readb as u64)).to_le_bytes()); // PRP1
    sqe[40..44].copy_from_slice(&4000u32.to_le_bytes()); // CDW10: SLBA lo = 4000
    sqe[48..52].copy_from_slice(&0u32.to_le_bytes()); // CDW12: NLB-1 = 0
    submit(bar, iosq, 2, sq_db_off(1, stride), IO_QSIZE, &sqe);
    let dw3 = match wait_cqe(bar, iocq, 2, 1, cq_hd_off(1, stride), IO_QSIZE) {
        Some(v) => v,
        None => {
            uart.write_str("NVME: write-verify read timeout\n");
            return None;
        }
    };
    if (dw3 >> 17 & 0x7FFF) != 0 {
        uart.write_str("NVME: write-verify status=0x");
        write_hex(&mut uart, dw3);
        uart.write_str("\n");
        return None;
    }
    for (i, expected) in WRT_MAGIC.iter().enumerate() {
        if vbyte(readb, i) != *expected {
            uart.write_str("NVME: write data mismatch\n");
            return None;
        }
    }
    uart.write_str("NVME WRITE PASS\n");
    Some(NvmeSession {
        bar,
        asq,
        acq,
        iosq,
        iocq,
        readb,
        lbas: nsze,
        stride,
        iosq_tail: 3,  // slots 0..2 consumed by the smoke's I/O ops
        next_cid: 7,
        cqe_idx: 3,
        cqe_phase: 1,
        cq2: p.cq2,
        sq2: p.sq2,
    })
}

/// Raw x86_64 byte-port I/O — scoped to this module; the single `unsafe`
/// boundary of the program is documented in main.rs (ADR-0013).
struct RawPorts;

impl PortIo for RawPorts {
    fn out(&mut self, port: u16, value: u8) {
        // The VGA mirror (main.rs's RawPorts does the same): COM1's
        // data port is the console byte stream.
        if port == COM1 && value != 0 {
            crate::vga::vga_write_byte(value);
        }
        // SAFETY: kernel-only module; see main.rs.
        unsafe {
            core::arch::asm!("out dx, al", in("dx") port, in("al") value);
        }
    }

    fn inp(&mut self, port: u16) -> u8 {
        let value: u8;
        // SAFETY: see `out`.
        unsafe {
            core::arch::asm!("in al, dx", out("al") value, in("dx") port);
        }
        value
    }
}

impl RawPorts {
    fn out32(&mut self, port: u16, value: u32) {
        // SAFETY: kernel-only module; see main.rs.
        unsafe {
            core::arch::asm!("out dx, eax", in("dx") port, in("eax") value);
        }
    }

    fn in32(&mut self, port: u16) -> u32 {
        let value: u32;
        // SAFETY: see `out32`.
        unsafe {
            core::arch::asm!("in eax, dx", out("eax") value, in("dx") port);
        }
        value
    }
}

/// The OTA update channel: reserved LBAs 34+ in the GPT-to-first-
/// partition alignment gap (nothing owns them; reads are always safe,
/// writes land only in this gap — never LBA 0/1). See docs/OTA-UPDATE.md.
pub mod update_channel {
    /// The update header LBA: magic `OMUP` u32 + the ELF size u32.
    /// LBA 66 sits in the alignment gap BEYOND the primary GPT
    /// partition array (LBAs 34-65, 128 entries x 128 bytes) and
    /// before the first partition at 2048 — a real GPT disk owns
    /// LBA 34, which the QEMU gate's bare test disk never shows.
    pub const HEADER_LBA: u64 = 66;
    /// The ELF file bytes start at this LBA, contiguous. With the
    /// 512 KiB channel cap the payload spans LBAs 67-1087, inside
    /// the gap (first partition at 2048).
    pub const DATA_LBA: u64 = 67;
    /// The header magic, little-endian on the wire.
    pub const MAGIC: u32 = 0x5055_4D4F; // "OMUP" LE
    /// The maximum accepted update size (512 KiB).
    pub const MAX_SIZE: u32 = 512 * 1024;
}
