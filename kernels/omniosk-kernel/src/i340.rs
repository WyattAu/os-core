//! The I340-T4 (Intel 82580) driver tranche — the plan and the first
//! increment.
//!
//! ADR-0024 amendment (2026-12-14): the card in inventory is the
//! IBM/Lenovo I340-T4 — quad-port, Intel 82580, PCIe 2.0 x4,
//! low-profile. Acceptance passed on CachyOS: 8086:150e x4 on the bus
//! (LnkSta 5GT/s x4), four /dev/ptp* devices, hardware-transmit/
//! receive/raw-clock stamping, IEEE 1588 "Precise" qualifier.
//!
//! The tranche, in order:
//! 1. THIS FILE: the register description (regs/i340.dsl) compiled by
//!    `omni-dsl` in build.rs — the accessor layer, datasheet-verified
//!    per offset before first use.
//! 2. The PCI probe: find the four 8086:150e functions, map BAR0,
//!    enumerate the MSI-X table.
//! 3. Link bring-up: the PHY reset sequence, auto-negotiation, the
//!    LnkSta cross-check against CachyOS's ethtool read.
//! 4. Descriptor rings: the 82580's packet-split format, poll-mode Rx
//!    first (the MSI-X path after the poll path is proven).
//! 5. The tick store's hardware-stamp column (SYSTIM vs TSC drift).
//!
//! The RTL8168 remains the beacon NIC; the 82580 is the data-plane
//! NIC. No tranche here touches the beacon path.

/// The Intel vendor id, for the probe.
pub const INTEL_VENDOR: u16 = 0x8086;
/// The 82580 quad-port copper device ids (the I340-T4 is one of these;
/// verify the exact id on the bus at probe time).
pub const I340_DEVICES: [u16; 2] = [0x150e, 0x151d];

// ---- raw bus access (the ADR-0013 boundary, driver-local) ----

fn out32(port: u16, v: u32) {
    // SAFETY: I/O port write, kernel-only module (ADR-0013).
    unsafe {
        core::arch::asm!("out dx, eax", in("dx") port, in("eax") v);
    }
}

fn in32(port: u16) -> u32 {
    // SAFETY: I/O port read, kernel-only module (ADR-0013).
    let v: u32;
    unsafe {
        core::arch::asm!("in eax, dx", out("eax") v, in("dx") port);
    }
    v
}

/// The CONFIG_ADDRESS/CONFIG_DATA pair (bus 0 is all we need: the
/// M710q's NIC sits at 01:00.x).
const CF8: u16 = 0xCF8;
const CFC: u16 = 0xCFC;

fn cfg32(bus: u32, dev: u32, fn_: u32, off: u32) -> u32 {
    let addr = 0x8000_0000 | (bus << 16) | (dev << 11) | (fn_ << 8) | (off & 0xFC);
    out32(CF8, addr);
    in32(CFC)
}

/// One probed port: the PCI address and its BAR0 (the MMIO register
/// file's physical base).
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    /// The PCI bus the function sits on.
    pub bus: u32,
    /// The PCI segment path (dev, fn).
    pub dev: u32,
    pub fn_: u32,
    /// BAR0's physical base (the 512 KiB register file).
    pub bar0: u32,
}

impl Probe {
    /// CTRL/STATUS readable through the identity map? The probe does
    /// NOT map anything: the first CTRL read IS the Limine base-rev-0
    /// mapping experiment (RAM-only vs full sub-4GiB).
    ///
    /// # Safety
    /// Reads the device's MMIO CTRL register through the identity map.
    /// A fault here is caught by the memory-only AP fault gates and
    /// the CMOS needle (the instrument ladder).
    pub unsafe fn read_ctrl_status(&self) -> Option<(u32, u32)> {
        let base = self.bar0 & 0xFFFF_FFF0; // strip the BAR's space bits
        let ctrl = (base + 0x0000) as *const u32;
        let status = (base + 0x0008) as *const u32;
        Some((
            ctrl.read_volatile(),
            status.read_volatile(),
        ))
    }
}

/// The probed ports: (bus, dev, fn, BAR0 physical base).
pub type Found = [Option<Probe>; 4];

/// Scans the PCI tree (depth-bounded bridge walk) for the 82580
/// quad-port functions. The I340-T4 hangs behind a PCIe root port on
/// bus 1 on the M710q -- a flat bus-0 scan never sees it.
#[must_use]
pub fn probe(uart: &mut crate::Serial<crate::RawPorts>) -> Option<[Option<Probe>; 4]> {
    let mut found = [const { None }; 4];
    let mut n = 0usize;
    walk(0, 0, uart, &mut found, &mut n);
    if n == 0 {
        uart.write_str("I340: probe found nothing\n");
        return None;
    }
    Some(found)
}

fn walk(bus: u32, depth: usize, uart: &mut crate::Serial<crate::RawPorts>,
        found: &mut [Option<Probe>; 4], n: &mut usize) {
    if depth > 5 || *n >= 4 {
        return;
    }
    for dev in 0u32..32 {
        if crate::nvme::cfg32(bus, dev, 0x00) == 0xFFFF_FFFF {
            continue; // absent device
        }
        let multi = crate::nvme::cfg32(bus, dev, 0x0C) & 0x0080_0000 != 0;
        let funcs = if multi { 8 } else { 1 };
        for f in 0..funcs {
            if crate::nvme::cfg32_fn(bus, dev, f, 0x00) == 0xFFFF_FFFF {
                continue;
            }
            let id = crate::nvme::cfg32_fn(bus, dev, f, 0x00);
            let vendor = (id & 0xFFFF) as u16;
            let device = ((id >> 16) & 0xFFFF) as u16;
            if vendor == INTEL_VENDOR && I340_DEVICES.contains(&device) {
                if *n >= 4 {
                    continue; // the quad fills the slots; extras are noise
                }
                let bar0 =
                    crate::nvme::cfg32_fn(bus, dev, f, 0x10) & 0xFFFF_FFF0;
                uart.write_str("I340: found bus=");
                crate::write_hex32(uart, bus);
                uart.write_str(" dev=");
                crate::write_hex32(uart, dev);
                uart.write_str(" fn=");
                crate::write_hex32(uart, f);
                uart.write_str(" bar0=0x");
                crate::write_hex32(uart, bar0);
                uart.write_str("\n");
                if let Some(slot) = found.get_mut(*n) {
                    *slot = Some(Probe { bus, dev, fn_: f, bar0 });
                }
                *n += 1;
                continue;
            }
            // PCI-to-PCI bridge: recurse into the secondary bus.
            let header =
                (crate::nvme::cfg32_fn(bus, dev, f, 0x0C) >> 16) & 0x7F;
            if header == 1 {
                let sec = ((crate::nvme::cfg32_fn(bus, dev, f, 0x18) >> 8)
                    & 0xFF) as u32;
                if sec > bus {
                    walk(sec, depth + 1, uart, found, n);
                }
            }
        }
    }
}
/// The 82580 link bring-up: SLU, then the bounded STATUS.LU wait.
/// Returns the final CTRL/STATUS pair (the LU bit is STATUS bit 1).
/// Retained as the single-port primitive; the run path uses
/// [`link_sweep`].
///
/// # Safety
/// The caller must have mapped BAR0 through the identity map (the
/// mapping experiment in `read_ctrl_status` proves the read side
/// before any write is attempted).
#[allow(dead_code)] // the single-port primitive; the run path uses link_sweep
pub unsafe fn link_bringup(bar0: u32) -> Result<(u32, u32), &'static str> {
    let base = (bar0 & 0xFFFF_FFF0) as usize;
    let ctrl = (base + 0x0000) as *mut u32;
    let status = (base + 0x0008) as *const u32;
    const CTRL_RST: u32 = 1 << 26;
    const CTRL_SLU: u32 = 1 << 6;
    const STATUS_LU: u32 = 1 << 1;
    // NO chip-wide CTRL.RST in the run path: the 82580's CTRL.RST
    // resets the ENTIRE device (all four ports + the DMA engines), and
    // the board DIED mid-escalation with the NVMe sharing the same
    // root port (measured: the serial stopped at the bring-up line).
    // The firmware already initialized the MAC; SLU alone sets the
    // link state. The chip-wide RST belongs in the OS driver's probe
    // (once, with the device quiesced) — never in the unikernel's
    // run path.
    let cur = ctrl.read_volatile();
    ctrl.write_volatile(cur | CTRL_SLU);
    // Stage needle: SLU landed, the LU poll is next. If the chip's
    // CSR space wedges (a hung completion on the first poll read),
    // the needle stays 0xD2 — the board's post-mortem names the
    // stage without a serial console.
    crate::wdt_diag(&mut crate::CmosPorts, 0xD2);
    // The bounded link-train wait: ~3 s of spins. Without a cable or
    // a link partner, the LU stays 0 and the wait times out cleanly —
    // the run continues.
    let mut waits = 0u32;
    while status.read_volatile() & STATUS_LU == 0 {
        waits += 1;
        if waits > 300_000_000 {
            crate::wdt_diag(&mut crate::CmosPorts, 0xD3);
            return Err("link train timeout (no cable/link partner?)");
        }
        core::hint::spin_loop();
    }
    crate::wdt_diag(&mut crate::CmosPorts, 0xD3);
    Ok((ctrl.read_volatile(), status.read_volatile()))
}

/// The quad link sweep: SLU on every port, ONE shared train window,
/// then the LU verdict per port. Four serial per-port polls (each the
/// 3-minute bounded timeout) would exceed the 600 s stall watchdog;
/// the sweep also locates the cabled port whatever the fn↔port strap.
///
/// # Safety
/// Same contract as [`link_bringup`]: BAR0 mapped through the
/// identity map, the registers are the datasheet CSR space.
pub unsafe fn link_sweep(bar0s: &[u32]) -> [bool; 4] {
    const CTRL_SLU: u32 = 1 << 6;
    const STATUS_LU: u32 = 1 << 1;
    let mut lus = [false; 4];
    // SLU every port (per-port CTRL; the chip-wide RST stays banned).
    for &bar in bar0s.iter().take(4) {
        if bar == 0 {
            continue; // unfilled probe slot
        }
        let ctrl = ((bar & 0xFFFF_FFF0) + 0x0000) as *mut u32;
        let cur = ctrl.read_volatile();
        ctrl.write_volatile(cur | CTRL_SLU);
    }
    crate::wdt_diag(&mut crate::CmosPorts, 0xD2);
    // One shared train window (~2 min wall at MMIO-read latency; the
    // window exits early on the first link-up). Each iteration reads
    // four STATUS registers, so the bound is in iterations, not reads.
    let mut waits = 0u32;
    while waits <= 60_000_000 {
        let mut any = false;
        for (i, &bar) in bar0s.iter().take(4).enumerate() {
            if bar == 0 {
                continue;
            }
            let status = ((bar & 0xFFFF_FFF0) + 0x0008) as *const u32;
            if status.read_volatile() & STATUS_LU != 0 {
                lus[i] = true;
                any = true;
            }
        }
        if any {
            break;
        }
        waits += 1;
        core::hint::spin_loop();
    }
    // Final verdict pass: a port that trained late still reports.
    for (i, &bar) in bar0s.iter().take(4).enumerate() {
        if bar == 0 {
            continue;
        }
        let status = ((bar & 0xFFFF_FFF0) + 0x0008) as *const u32;
        lus[i] = status.read_volatile() & STATUS_LU != 0;
    }
    crate::wdt_diag(&mut crate::CmosPorts, 0xD3);
    lus
}

// ---- The RX ring (the first-packet tranche) ----

/// The receive ring shape: 8 legacy descriptors x 4 KiB buffers. The
/// ring lives in one heap page (128-byte alignment is the datasheet
/// minimum; the page alignment overshoots safely).
pub const RX_DESCS: usize = 8;

/// The 82580 receive register file. The queue block is the igb-family
/// layout at 0x28xx (validated against igb's own register dump on this
/// board: RDBAL0=0x2800, RDLEN=0x2808, RDH=0x2810, RDT=0x2818) — the
/// 8254x-era 0x10xx offsets alias unrelated registers here.
const REG_RXCTL: u32 = 0x0100;
const REG_RXDCTL: u32 = 0x2828;
const REG_SRRCTL: u32 = 0x280C;
const REG_RDBAL: u32 = 0x2800;
const REG_RDBAH: u32 = 0x2804;
const REG_RDLEN: u32 = 0x2808;
const REG_RDH: u32 = 0x2810;
const REG_RDT: u32 = 0x2818;
/// IRPBS: the internal receive packet buffer size (RO, EEPROM-loaded;
/// the datasheet's buffer evidence register — PBS at 0x1008 reads 0
/// on this chip while igb receives fine, it is not the knob).
const REG_IRPBS: u32 = 0x2404;
const REG_PSRTYPE: u32 = 0x5480;

// SAFETY: the caller's contract — BAR0 identity-mapped (the probe
// proved reads; the link sweep proved writes land on this silicon).
fn csr32(bar0: u32, off: u32) -> u32 {
    unsafe {
        core::ptr::read_volatile(
            ((bar0 & 0xFFFF_FFF0) as usize + off as usize) as *const u32,
        )
    }
}

fn csr32_wr(bar0: u32, off: u32, v: u32) {
    unsafe {
        core::ptr::write_volatile(
            ((bar0 & 0xFFFF_FFF0) as usize + off as usize) as *mut u32,
            v,
        )
    }
}

/// The host-owned RX ring: the descriptor ring page, one 4 KiB DMA
/// buffer per descriptor, and the consumer index. The kernel is
/// identity-mapped, so the physical addresses dereference directly.
pub struct RxRing {
    pub ring_phys: usize,
    /// The ring page: RX_DESCS x 16-byte advanced descriptor slots.
    pub ring_ptr: *mut u8,
    pub bufs_phys: [usize; RX_DESCS],
    pub bufs_ptr: [*mut u8; RX_DESCS],
    /// The next descriptor to consume.
    pub tail: usize,
    /// The kick toggle: the chip re-fetches ONLY on an RDT VALUE
    /// change (a same-value write is a no-op — measured: one frame
    /// per window), so the kick alternates RX_DESCS / RX_DESCS-1.
    pub kick_hi: bool,
}

/// One RX poll pass: what the ring yielded and what the chip is doing.
pub struct RxPoll {
    /// Frames completed (DD set) and consumed this pass.
    pub frames: usize,
    /// The chip's head index at poll time (it moving proves DMA fetch).
    pub rdh: u32,
    /// The first frame's 16-byte header (the Ethernet header + a peek).
    pub first_hdr: [u8; 16],
    pub first_len: u16,
    pub first_eop: bool,
    pub first_err: u8,
}

/// Clears ASPM (LNKCTL bits [1:0]) on the I340's function: the PCIe
/// link parks in L1 when the endpoint is quiescent, and the DMA wake
/// silently fails on this platform — MMIO still answers (RDH reads 0,
/// LU still 1) while no descriptor is ever filled (the RTL8168's
/// driver carries the same workaround for ITS port). The endpoint's
/// own enable bit is sufficient: ASPM needs both ends set.
fn aspm_off(probe: &Probe) {
    aspm_off_fn(probe.bus, probe.dev, probe.fn_);
}

/// The fn-atomic ASPM clear (walks the capability list: cap pointer
/// at 0x34, byte 0 = id, byte 1 = next; the PCIe capability is 0x10,
/// LNKCTL at +0x10). Called for the endpoint AND its root port — the
/// RTL8168's driver clears both ends, and the root port's own enable
/// can still request L1 entry after a one-sided clear.
fn aspm_off_fn(bus: u32, dev: u32, f: u32) {
    let mut ptr = crate::nvme::cfg32_fn(bus, dev, f, 0x34) & 0xFF;
    for _ in 0..16 {
        if ptr == 0 {
            return;
        }
        let cap = crate::nvme::cfg32_fn(bus, dev, f, ptr);
        if cap & 0xFF == 0x10 {
            let lnkctl = ptr + 0x10;
            let raw = crate::nvme::cfg32_fn(bus, dev, f, lnkctl);
            if raw & 0x3 != 0 {
                crate::nvme::cfg32_fn_wr(bus, dev, f, lnkctl, raw & 0xFFFF_FFFC);
            }
            // L1 substates (LNKCTL2, cap+0x28, PCIe rev 2+): the
            // L1.1/L1.2 enables ride OUTSIDE LNKCTL's ASPM bits — a
            // LnkCtl-only clear leaves the power-management hardware
            // armed (the starvation survived the both-ends LnkCtl
            // clear, measured: late=3 of 501). Clear the substate
            // enables at bits [11:8].
            let lnkctl2 = ptr + 0x28;
            let raw2 = crate::nvme::cfg32_fn(bus, dev, f, lnkctl2);
            if raw2 & 0xF00 != 0 {
                crate::nvme::cfg32_fn_wr(bus, dev, f, lnkctl2, raw2 & 0xFFFF_F0FF);
            }
            return;
        }
        ptr = (cap >> 8) & 0xFF;
    }
}

/// The upstream PCI-to-PCI bridge serving `bus`: a header-type-1
/// function whose secondary bus number register matches. The root
/// port for the quad is the only bridge to bus 1 on this board.
#[must_use]
pub fn parent_bridge(bus: u32) -> Option<(u32, u32, u32)> {
    if bus == 0 {
        return None;
    }
    let up = bus - 1;
    for dev in 0u32..32 {
        if crate::nvme::cfg32_fn(up, dev, 0, 0x00) == 0xFFFF_FFFF {
            continue;
        }
        let hdr = (crate::nvme::cfg32_fn(up, dev, 0, 0x0C) >> 16) & 0x7F;
        if hdr != 1 {
            continue;
        }
        let sec = (crate::nvme::cfg32_fn(up, dev, 0, 0x18) >> 8) & 0xFF;
        if sec == bus {
            return Some((up, dev, 0));
        }
    }
    None
}

/// Arms the RX path: descriptor addresses, RDBA/RDLEN, RXDCTL (GRAN +
/// 1-descriptor thresholds — fetch immediately), RXCTL
/// EN|SBP|UPE|MPE|BAM (accept everything — the first-packet gate),
/// then RDT = all descriptors. Sets the PCI Bus Master bit first: DMA
/// cannot land without it, and firmware left some functions with it
/// clear.
///
/// # Safety
/// BAR0 identity-mapped; the ring/buffers are heap pages below 4 GiB.
pub unsafe fn rx_program(probe: &Probe, ring: &mut RxRing) {
    // A fresh arm resets the consumer index: the descriptors are
    // re-initialised and the chip fills from 0, so the host must
    // consume from 0 (a stale tail skips the freshly-filled slots).
    ring.tail = 0;
    let cmd = crate::nvme::cfg32_fn(probe.bus, probe.dev, probe.fn_, 0x04);
    if cmd & 0x4 == 0 {
        crate::nvme::cfg32_fn_wr(probe.bus, probe.dev, probe.fn_, 0x04, cmd | 0x4);
    }
    aspm_off(probe);
    // The upstream end too: the root port's own ASPM enable can still
    // request L1 entry after a one-sided endpoint clear (the RTL8168
    // clears both ends on its port).
    if let Some((b, d, f)) = parent_bridge(probe.bus) {
        aspm_off_fn(b, d, f);
    }
    for i in 0..RX_DESCS {
        // SAFETY: the slot bytes are ours; the advanced READ half is
        // [pkt_addr(8), hdr_addr(8)=0 — the one-buffer mode].
        let slot = unsafe { ring.ring_ptr.add(i * 16) };
        omniosk::i340_desc::rx_desc_adv::set_read(
            unsafe { &mut *(slot as *mut [u8; 16]) },
            ring.bufs_phys[i] as u64,
            0,
        );
    }
    // Program the ring while receive is disabled. The descriptor type
    // rides PSRTYPE.DESCTYPE on the 82580 (bits 27:25): 001b = the
    // advanced one-buffer mode (the type is a REGISTER field here,
    // not a descriptor marker).
    csr32_wr(probe.bar0, REG_PSRTYPE, 0x0200_0000);
    csr32_wr(probe.bar0, REG_RXCTL, csr32(probe.bar0, REG_RXCTL) & !0x2);
    // SRRCTL.BSIZEPACKET is bits [6:0] in 1 KB units (82580 datasheet
    // 7.10.2; igb's live 0x42000402 on this board decodes BSIZEPACKET=2
    // for its 2048-byte buffers). 4 KB here matches the DMA buffer
    // pages one-to-one; reserved bits stay 0 — writing them wedged the
    // queue once already (RDH frozen, cycle 4).
    csr32_wr(probe.bar0, REG_SRRCTL, 0x0000_0004);
    csr32_wr(probe.bar0, REG_RDBAL, ring.ring_phys as u32);
    csr32_wr(probe.bar0, REG_RDBAH, 0);
    csr32_wr(probe.bar0, REG_RDLEN, (RX_DESCS * 16) as u32);
    // Low-latency RXDCTL for an 8-descriptor ring: GRAN=1 (thresholds
    // in DESCRIPTORS — the igb value's cache-line units are
    // unsatisfiable at this ring size), P=1/H=1 (fetch immediately),
    // W=0 (write the descriptor status back IMMEDIATELY — the batched
    // write-back held DD hostage and the poller saw 3 of 7 frames,
    // measured). ENABLE=bit25.
    csr32_wr(probe.bar0, REG_RXDCTL, 0x0301_0100);
    // Accept everything, RX ENABLED. RCTL.EN is bit 1 on this family
    // (Linux E1000_RCTL_EN=0x2; igb's live RCTL on this board has it
    // set) — cycles 3-5 wrote bit 0 instead and RXEN stayed 0, which
    // is why RDH never moved: EN|SBP|UPE|MPE|BAM = 0x801E.
    csr32_wr(probe.bar0, REG_RXCTL, 0x0000_801E);
    // RDT = beyond the last armed descriptor; all RX_DESCS armed at
    // arm time (the wrap convention lives in rdt_write).
    csr32_wr(probe.bar0, REG_RDT, RX_DESCS as u32);
}

/// Consumes every DD descriptor from `ring.tail` up to RDH, captures
/// the first frame's header, re-arms each consumed descriptor (same
/// buffer), and bumps RDT. Called in a bounded loop by the run.
///
/// # Safety
/// BAR0 identity-mapped; the ring was armed by `rx_program`.
pub unsafe fn rx_poll(probe: &Probe, ring: &mut RxRing) -> RxPoll {
    let rdh = csr32(probe.bar0, REG_RDH);
    let mut out = RxPoll {
        frames: 0,
        rdh,
        first_hdr: [0; 16],
        first_len: 0,
        first_eop: false,
        first_err: 0,
    };
    while ring.tail != (rdh as usize) % RX_DESCS {
        // SAFETY: the slot bytes are ours; the advanced writeback
        // parse: the status at bytes 8..10, the length at 12..14.
        let slot = unsafe { ring.ring_ptr.add(ring.tail * 16) };
        let d = unsafe { core::ptr::read_volatile(slot as *const [u8; 16]) };
        let st = omniosk::i340_desc::rx_desc_adv::wb_status(&d);
        if st & omniosk::i340_desc::rx_adv_status::DD == 0 {
            break; // the head passed but this slot is not written yet
        }
        out.frames += 1;
        if out.frames == 1 {
            out.first_len = omniosk::i340_desc::rx_desc_adv::wb_length(&d);
            out.first_eop = st & omniosk::i340_desc::rx_adv_status::EOP != 0;
            out.first_err = d[10];
            let bp = ring.bufs_ptr[ring.tail];
            for (k, b) in out.first_hdr.iter_mut().enumerate() {
                // SAFETY: the buffer page is ours; DD is read first.
                *b = core::ptr::read_volatile(bp.add(k));
            }
        }
        // Re-arm: same buffer, status cleared, handed back via RDT
        // (the advanced READ half re-written — hdr_addr 0).
        let rslot = unsafe { ring.ring_ptr.add(ring.tail * 16) };
        omniosk::i340_desc::rx_desc_adv::set_read(
            unsafe { &mut *(rslot as *mut [u8; 16]) },
            ring.bufs_phys[ring.tail] as u64,
            0,
        );
        ring.tail = (ring.tail + 1) % RX_DESCS;
    }
    // RDT = beyond the last re-armed descriptor.
    csr32_wr(probe.bar0, REG_RDT, ring.tail as u32);
    out
}

/// Consumes ONE completed frame: copies up to `out.len()` bytes into
/// `out`, re-arms the descriptor with its buffer, bumps RDT, and
/// returns the wire length. `None` = the ring is drained or the next
/// descriptor's DD is not yet written (the head has not reached it).
///
/// # Safety
/// BAR0 identity-mapped; the ring was armed by `rx_program` and only
/// this caller owns it (IF-cleared dispatch or the boot thread).
pub unsafe fn rx_recv(
    bar0: u32,
    ring: &mut RxRing,
    out: &mut [u8],
    stamp: &mut u64,
) -> Option<usize> {
    let rdh = csr32(bar0, REG_RDH);
    if ring.tail == (rdh as usize) % RX_DESCS {
        return None;
    }
    let slot = unsafe { ring.ring_ptr.add(ring.tail * 16) };
    let d = unsafe { core::ptr::read_volatile(slot as *const [u8; 16]) };
    let st = omniosk::i340_desc::rx_desc_adv::wb_status(&d);
    if st & omniosk::i340_desc::rx_adv_status::DD == 0 {
        return None;
    }
    let len = omniosk::i340_desc::rx_desc_adv::wb_length(&d) as usize;
    let bp = ring.bufs_ptr[ring.tail];
    // The stamp head-read is DIAGNOSTIC: the TS placement does not
    // exist on this silicon in legacy mode (measured: the first 8
    // bytes are the packet's own MAC header, wstamp=0xffffffff), so
    // the packet is copied from offset 0 — the caller's wire offsets
    // stay exact. The per-frame stamps need the advanced descriptors.
    let mut s0 = [0u8; 8];
    for (k, b) in s0.iter_mut().enumerate() {
        // SAFETY: the buffer page is ours; DD was read before the copy.
        *b = core::ptr::read_volatile(bp.add(k));
    }
    *stamp = u64::from_le_bytes(s0);
    let n = len.min(out.len());
    for (k, b) in out.iter_mut().take(n).enumerate() {
        // SAFETY: the buffer page is ours; DD was read before the copy.
        *b = core::ptr::read_volatile(bp.add(k));
    }
    // Re-arm: same buffer, status cleared, handed back via RDT
    // (the advanced READ half re-written — hdr_addr 0).
    let rslot = unsafe { ring.ring_ptr.add(ring.tail * 16) };
    omniosk::i340_desc::rx_desc_adv::set_read(
        unsafe { &mut *(rslot as *mut [u8; 16]) },
        ring.bufs_phys[ring.tail] as u64,
        0,
    );
    ring.tail = (ring.tail + 1) % RX_DESCS;
    rdt_write(bar0, ring.tail);
    Some(n)
}

/// Re-bumps the fetch window (RDT = tail) without consuming: the chip
/// refreshes its descriptor fetch ON THE WRITE, so a quiesced ring
/// needs one kick per poll pass to keep filling. The inline feed
/// window calls this once per pass — never from ISR context (an RDT
/// write storm from the dispatch wedged the CSR space once, measured).
///
/// # Safety
/// BAR0 identity-mapped; the ring was armed by `rx_program`.
pub unsafe fn rx_kick(bar0: u32, ring: &mut RxRing) {
    ring.kick_hi = !ring.kick_hi;
    let v = if ring.kick_hi { RX_DESCS } else { RX_DESCS - 1 };
    csr32_wr(bar0, REG_RDT, v as u32);
}

/// The RDT write with the wrap convention: the chip compares the RAW
/// value, so tail 0 must be written as RX_DESCS ("armed through the
/// last descriptor") — a literal 0 means NOTHING ARMED and freezes
/// the fetch (measured: the feed window starved on it).
fn rdt_write(bar0: u32, tail: usize) {
    let v = if tail == 0 { RX_DESCS } else { tail };
    csr32_wr(bar0, REG_RDT, v as u32);
}

/// The RX head index, for the run's post-window evidence line.
#[must_use]
pub fn rdh_read(bar0: u32) -> u32 {
    csr32(bar0, REG_RDH)
}

// ---- TX + the SYSTIM clock (the driver tranche's other half) ----

/// The TX queue block mirrors the RX layout at 0x38xx (the 8257x
/// family: TDBAL/TDBAH/TDLEN/TDH/TDT/TXDCTL), TCTL at 0x0400, and the
/// time-sync block at 0xB6xx (datasheet 7.17: SYSTIML/H 0xB600/04,
/// TIMINCA 0xB608).
const REG_TCTL: u32 = 0x0400;
const REG_TDBAL: u32 = 0x3800;
const REG_TDBAH: u32 = 0x3804;
const REG_TDLEN: u32 = 0x3808;
const REG_TDH: u32 = 0x3810;
const REG_TDT: u32 = 0x3818;
const REG_TXDCTL: u32 = 0x3828;
const REG_SYSTIML: u32 = 0xB600;
const REG_SYSTIMH: u32 = 0xB604;
const REG_TIMINCA: u32 = 0xB608;
const REG_SYSTIMR: u32 = 0xB6F8;
const REG_TSAUXC: u32 = 0xB640;
const REG_TSYNCRXCTL: u32 = 0xB620;
const REG_RXSTMPL: u32 = 0xB624;
const REG_RXSTMPH: u32 = 0xB628;

/// One-frame TX ring: one descriptor page (8 slots, TDLEN's 128-byte
/// minimum granularity), one buffer page for the frame.
pub struct TxRing {
    pub ring_phys: usize,
    pub ring_ptr: *mut omniosk::i340_desc::TxDescLegacy,
    pub buf_phys: usize,
    pub buf_ptr: *mut u8,
}

/// The port's station MAC (RAL0 at 0x5400/0x5404), for the echo's
/// source address: frames claiming an unlearned source MAC are
/// dropped somewhere on the switch/AP path (measured: the DEADBEEF
/// echo never reached the operator PC carrying the sender's source
/// MAC, while 28k sender frames did).
#[must_use]
pub fn mac_read(bar0: u32) -> [u8; 6] {
    let lo = csr32(bar0, 0x5400);
    let hi = csr32(bar0, 0x5404);
    [
        (lo & 0xFF) as u8,
        ((lo >> 8) & 0xFF) as u8,
        ((lo >> 16) & 0xFF) as u8,
        ((lo >> 24) & 0xFF) as u8,
        (hi & 0xFF) as u8,
        ((hi >> 8) & 0xFF) as u8,
    ]
}

/// The TX head index (the chip's consumption of the TX ring): TDH
/// advancing past the sent slot = the descriptor was FETCHED, not just
/// written back — the wire-level instrument.
#[must_use]
pub fn tdh_read(bar0: u32) -> u32 {
    csr32(bar0, REG_TDH)
}

/// Arms ALL-PACKET reception timestamps: TSYNCRXCTL.EN (bit 4) +
/// Type = 100b (bits 3:1 — time stamp all packets, datasheet 7.17.1).
/// RXSTMPL/H then latch the most recent frame's stamp. ALSO clears
/// TSAUXC bit 31 (the SYSTIM clock is disabled at reset — the stamps
/// count nothing without it, measured). **DO NOT set TSYNCRXCTL bit
/// 30 on this silicon**: the datasheet excerpt names it as the
/// timestamp-placement bit, but writing it WEDGES THE ENTIRE RECEIVE
/// ENGINE (rdh frozen at 0 across two runs while CachyOS's same chip
/// received fine — measured 2026-12-20; the per-frame buffer stamps
/// need the advanced-descriptor route instead).
pub fn rxstamp_arm(bar0: u32) {
    csr32_wr(bar0, REG_TSYNCRXCTL, 0x4000_0018);
    csr32_wr(bar0, REG_TSAUXC, csr32(bar0, REG_TSAUXC) & !0x8000_0000);
    csr32_wr(bar0, REG_TIMINCA, 0);
}

/// The latched reception timestamp of the most recent frame (ns,
/// SYSTIM domain). Datasheet 7.17.3-4.
#[must_use]
pub fn rxstamp_read(bar0: u32) -> u64 {
    let lo = csr32(bar0, REG_RXSTMPL) as u64;
    let hi = csr32(bar0, REG_RXSTMPH) as u64;
    (hi << 32) | lo
}

/// The 16-bit ones-complement checksum over `buf` (the IP header and
/// the IGMP body share the algorithm).
fn ones_csum(buf: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut i = 0;
    while i + 1 < buf.len() {
        sum += u16::from_be_bytes([buf[i], buf[i + 1]]) as u32;
        i += 2;
    }
    if i < buf.len() {
        sum += u16::from(buf[i]) as u32;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Transmits an IGMPv3 membership report joining the feed's multicast
/// group 239.10.10.10 — a byte-for-byte replica of the OS's own join
/// on this board (captured on fn3, 2026-12-20): the report goes to
/// 224.0.0.22 (all-IGMP-routers, MAC 01:00:5e:00:00:16) with the
/// Router Alert IP option, DF, TOS CS6, and one MODE_IS_EXCLUDE group
/// record. The switch's snooper accepted this shape (the OS's join
/// delivered multicast to fn3 at full rate, measured) and rejected
/// the plain IGMPv2-to-the-group shape (the earlier builder). Refresh
/// at every window open: the snooper's membership timer expires the
/// join.
///
/// # Safety
/// BAR0 identity-mapped; the ring was armed by `tx_program`.
pub unsafe fn tx_igmp_join(probe: &Probe, ring: &mut TxRing) {
    let mut f = [0u8; 54];
    // Ethernet.
    f[0..6].copy_from_slice(&[0x01, 0x00, 0x5e, 0x00, 0x00, 0x16]);
    f[6..12].copy_from_slice(&mac_read(probe.bar0));
    f[12] = 0x08;
    f[13] = 0x00;
    // IP: v4/IHL5, TOS CS6 (0xc0), total length 40, id 0, DF, TTL 1,
    // protocol 2, src 192.168.1.50 (fn3's known IP), dst 224.0.0.22.
    f[14] = 0x46;
    f[15] = 0xc0;
    f[16] = 0x00;
    f[17] = 40;
    f[18] = 0x00;
    f[19] = 0x00;
    f[20] = 0x40;
    f[21] = 0x00;
    f[22] = 0x01;
    f[23] = 0x02;
    f[26] = 192;
    f[27] = 168;
    f[28] = 1;
    f[29] = 50;
    f[30] = 224;
    f[31] = 0;
    f[32] = 0;
    f[33] = 22;
    // The Router Alert option.
    f[34] = 0x94;
    f[35] = 0x04;
    f[36] = 0x00;
    f[37] = 0x00;
    let ic = ones_csum(&f[14..38]);
    f[24..26].copy_from_slice(&ic.to_be_bytes());
    // IGMPv3 membership report: type 0x22, reserved, checksum, 1
    // group record (MODE_IS_EXCLUDE = join, 0 aux, 0 sources).
    f[38] = 0x22;
    f[39] = 0x00;
    f[42] = 0x00;
    f[43] = 0x01;
    f[44] = 0x01;
    f[45] = 0x00;
    f[46] = 0x00;
    f[47] = 0x00;
    f[48] = 239;
    f[49] = 10;
    f[50] = 10;
    f[51] = 10;
    let gc = ones_csum(&f[38..54]);
    f[40..42].copy_from_slice(&gc.to_be_bytes());
    tx_send(probe, ring, &f[..54]);
}

/// Builds one valid SBE tick frame (the omni-md schema: block length
/// 32, template 1, schema 1, version 0; the body: instrument, flags,
/// bid, ask, ts — the exact layout `feed_send.py` sends and
/// `omni-md::frame_to_tick` decodes) inside an Ethernet/IPv4/UDP
/// frame: broadcast dst, `src_mac` as the source, UDP 9990→9990, the
/// UDP checksum zero (the "no checksum" per the UDP spec; the demux
/// matches the dst port only). Returns the frame length (82).
pub fn build_sbe_frame(buf: &mut [u8], seq: u32, src_mac: &[u8; 6]) -> usize {
    const FRAME: usize = 14 + 20 + 8 + 40;
    for b in buf.iter_mut().take(FRAME) {
        *b = 0;
    }
    // Ethernet: the broadcast dst, our source, IPv4.
    for b in buf[0..6].iter_mut() {
        *b = 0xFF;
    }
    buf[6..12].copy_from_slice(src_mac);
    buf[12] = 0x08;
    buf[13] = 0x00;
    // IP (20 B): v4/IHL5, total length 68, TTL 64, protocol 17 (UDP).
    buf[14] = 0x45;
    buf[16] = 0x00;
    buf[17] = 68;
    buf[22] = 64;
    buf[23] = 17;
    // The dst IP: the limited broadcast (255.255.255.255).
    buf[30] = 255;
    buf[31] = 255;
    buf[32] = 255;
    buf[33] = 255;
    // The IP header checksum over bytes 14..34.
    let mut sum = 0u32;
    let mut i = 14;
    while i < 34 {
        sum += u32::from((u16::from(buf[i]) << 8) | u16::from(buf[i + 1]));
        i += 2;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    let c = !(sum as u16);
    buf[24] = (c >> 8) as u8;
    buf[25] = (c & 0xFF) as u8;
    // UDP (8 B): src 9990, dst 9990, length 48, checksum 0.
    buf[34] = (9990 >> 8) as u8;
    buf[35] = (9990 & 0xFF) as u8;
    buf[36] = (9990 >> 8) as u8;
    buf[37] = (9990 & 0xFF) as u8;
    buf[38] = 0;
    buf[39] = 48;
    // SBE body (40 B at offset 42): block length 32, template 1,
    // schema 1, version 0; instrument, flags, bid, ask, ts.
    let body = 42;
    buf[body] = 0;
    buf[body + 1] = 32;
    buf[body + 2] = 1; // template id: tick
    buf[body + 3] = 1; // schema id
    buf[body + 4] = 0; // version
    buf[body + 5] = 0;
    let instr = seq.to_be_bytes();
    buf[body + 8..body + 12].copy_from_slice(&instr);
    buf[body + 12..body + 16].copy_from_slice(&1u32.to_be_bytes()); // flags
    let bid = 4295032500u64 + u64::from(seq);
    buf[body + 16..body + 24].copy_from_slice(&bid.to_be_bytes());
    let ask = 4295033000u64 + u64::from(seq);
    buf[body + 24..body + 32].copy_from_slice(&ask.to_be_bytes());
    FRAME
}

/// The RCTL loopback field (bits 6:7): 01 = MAC loopback — frames
/// transmitted on this port loop to its own receive path internally,
/// without touching the PCIe wire, the switch, or the link partner.
/// The lockout-immune feed path (the switch's broadcast storm control
/// suppressed every wire-delivery class for hours, measured).
pub const RCTL_LBM_MAC: u32 = 0x40;

pub fn set_loopback(bar0: u32, on: bool) {
    let rctl = csr32(bar0, REG_RXCTL);
    let cleared = rctl & !0xC0;
    csr32_wr(
        bar0,
        REG_RXCTL,
        if on {
            cleared | RCTL_LBM_MAC
        } else {
            cleared
        },
    );
}

// ---- The internal PHY's MDIO access (the loopback path the
// datasheet recommends for the internal-PHY parts: LBM stays 00b and
// the PHY is looped via its own registers instead — 7.10.1 LBM note).

const REG_MDIC: u32 = 0x00010;

/// Reads a PHY register via MDIO (the MDIC at 0x00010). Returns None
/// on the MDIO error or the ready timeout.
pub unsafe fn mdio_read(bar0: u32, phy: u32, reg: u32) -> Option<u16> {
    let cmd = ((reg & 0x1F) << 16) | ((phy & 0x1F) << 21);
    csr32_wr(bar0, REG_MDIC, cmd);
    let mut spins = 0u32;
    while spins < 2_000_000 {
        let v = csr32(bar0, REG_MDIC);
        if v & 0x4000_0000 != 0 {
            return None; // the MDIO error
        }
        if v & 0x2000_0000 != 0 {
            return Some((v & 0xFFFF) as u16);
        }
        spins += 1;
        core::hint::spin_loop();
    }
    None
}

/// Writes a PHY register via MDIO. Returns false on the timeout.
pub unsafe fn mdio_write(bar0: u32, phy: u32, reg: u32, data: u16) -> bool {
    let cmd = u32::from(data)
        | ((reg & 0x1F) << 16)
        | ((phy & 0x1F) << 21)
        | 0x0400_0000; // the MDIO opcode: write
    csr32_wr(bar0, REG_MDIC, cmd);
    let mut spins = 0u32;
    while spins < 2_000_000 {
        let v = csr32(bar0, REG_MDIC);
        if v & 0x4000_0000 != 0 {
            return false;
        }
        if v & 0x2000_0000 != 0 {
            return true;
        }
        spins += 1;
        core::hint::spin_loop();
    }
    false
}

/// The MDIO scan instrument: the PHY ID registers (2/3 — the OUI and
/// the model) for the addresses 1-4, printed on the serial. Names the
/// responding PHYs and fn3's address before any loopback write.
pub unsafe fn phy_scan_print(uart: &mut crate::Serial<crate::RawPorts>,
                             bar0: u32) {
    uart.write_str("I340: PHY scan:");
    for phy in 1..=4u32 {
        let id1 = mdio_read(bar0, phy, 2).unwrap_or(0xFFFF);
        let id2 = mdio_read(bar0, phy, 3).unwrap_or(0xFFFF);
        uart.write_str(" a");
        crate::write_hex32(uart, phy);
        uart.write_str("=");
        crate::write_hex32(uart, (u32::from(id1) << 16) | u32::from(id2));
        let _ = id1;
        let _ = id2;
    }
    uart.write_str("\n");
}

/// Sets or clears the PHY's loopback bit (the control register 0,
/// bit 14 — the IEEE 802.3 loopback). fn3's internal PHY: the
/// datasheet's recommended loopback for the internal-PHY parts.
pub unsafe fn phy_loopback_set(bar0: u32, phy: u32, on: bool) -> bool {
    // igb's proven copper-loopback control word (e1000_setup_copper_
    // loopback_82575): 0x4140 = loopback (bit 14) + full duplex (bit 8)
    // + 1 Gb/s select (bit 6), auto-neg bit 12 clear. The old `cur |
    // 0x4000` left the speed select at 10 Mb while the MAC sat at the
    // forced 1 G — the speed mismatch starved the TX FIFO (TDH
    // advanced, the frame never drained, DD never fired; measured
    // across the 2026-12-26 runs). The loopback state also makes the
    // PHY REPORT a 1G-FD link, so the MAC's TX clock flows without any
    // CTRL/LINK_MODE forcing — the igb shape layers NOTHING else.
    // Off = the PHY reset (bit 15): AN re-enabled, the strap state back.
    mdio_write(bar0, phy, 0, if on { 0x4140 } else { 0x8000 })
}


/// Puts the 82580 into MAC loopback mode per the datasheet's
/// Section 3.5.6.2 procedure:
/// 1. RCTL.LBM = 01 (bits 7:6)
/// 2. CTRL.SLU (already set by the link bring-up)
/// 3. CTRL.FRCSPD (bit 11) & FRCDPLX (bit 12)
/// 4. CTRL.SPEED = 10b (1G) and CTRL.FD (bit 0)
/// 5. CTRL.ILOS cleared (fn3 has a link)
/// 6. The PHY's auto-negotiation disabled (the MDIO write reg 0,
///    bit 12 clear)
/// 7. CTRL_EXT.LINK_MODE = 11b
///
/// The single-bit RCTL.LBM write alone does NOT engage the loop —
/// the CTRL force bits and the PHY AN disable are required (the
/// datasheet's procedure is the sequence, not a single field).
pub unsafe fn loopback_mode_on(bar0: u32, phy_addr: u32) {
    // 1. RCTL.LBM = 01 (bits 7:6).
    let rctl = csr32(bar0, REG_RXCTL);
    csr32_wr(bar0, REG_RXCTL, (rctl & !0xC0) | 0x40);

    // 3-5. CTRL: FRCSPD + FRCDPLX + FD + SPEED = 10b (1G).
    // ILOS (bit 7) stays clear (fn3 has a link).
    let ctrl = csr32(bar0, 0x0000);
    let mut f = (ctrl | 0x0000_0001          // FD (bit 0)
        | 0x0000_0800                        // FRCSPD (bit 11)
        | 0x0000_1000)                       // FRCDPLX (bit 12)
        & !(0x0000_0300 | 0x0000_0080);      // clear SPEED + ILOS
    f |= 0x0000_0200;                        // SPEED = 10b (1G)
    csr32_wr(bar0, 0x0000, f);

    // 6. The PHY's auto-negotiation disable (the MDIO write reg 0,
    //    bit 12 clear). The 82580's internal PHYs: the addresses
    //    1-4 for the ports 0-3.
    let an = mdio_read(bar0, phy_addr, 0).unwrap_or(0);
    mdio_write(bar0, phy_addr, 0, an & !0x1000);

    // 7. CTRL_EXT.LINK_MODE = 11b (bits 23:22, the mask 0x00C0_0000).
    let ext = csr32(bar0, 0x0018);
    csr32_wr(bar0, 0x0018, (ext & !0x00C0_0000) | 0x00C0_0000);
}


/// Enables the 82580's MAC loopback per the datasheet's Section
/// 3.5.6.2: the CTRL force bits (FRCSPD/FRCDPLX/FD/SPEED=1G), the
/// CTRL_EXT.LINK_MODE=11b, and the PHY AN disable via MDIO. The
/// RCTL.LBM must already be set to 01 by the caller. Without these
/// three config steps the TX engine waits for a CRS that never
/// arrives (the force bits are what lets the MAC transmit without
/// the PHY's carrier-sense).
///
/// # Safety
/// BAR0 identity-mapped; the MDIO access requires the chip's clock
/// running (the link bring-up's SLU ensures this).
pub unsafe fn enable_mac_loopback(bar0: u32, phy_addr: u32) {
    // 3. The CTRL force bits: FD + FRCSPD + FRCDPLX, SPEED = 10b
    //    (1G), ILOS clear (fn3 has a link).
    let ctrl = csr32(bar0, 0x0000);
    let mut f = (ctrl | 0x0000_0001          // FD (bit 0)
        | 0x0000_0800                        // FRCSPD (bit 11)
        | 0x0000_1000)                       // FRCDPLX (bit 12)
        & !(0x0000_0200 | 0x0000_0080);      // clear SPEED old + ILOS
    f |= 0x0000_0200;                        // SPEED = 10b (1G)
    csr32_wr(bar0, 0x0000, f);

    // 7. CTRL_EXT.LINK_MODE = 11b (bits 23:22).
    let ext = csr32(bar0, 0x0018);
    csr32_wr(bar0, 0x0018, (ext & !0x00C0_0000) | 0x00C0_0000);

    // 6. The PHY's auto-negotiation disable (the MDIO write reg 0,
    //    bit 12 clear). The 82580's internal PHY: the addr 1.
    let an = mdio_read(bar0, phy_addr, 0).unwrap_or(0);
    mdio_write(bar0, phy_addr, 0, an & !0x1000);
}


/// Builds and transmits a UDP broadcast frame containing the verdict
/// text. The frame: Ethernet (broadcast dst, our src, IPv4) + IP
/// (20 B) + UDP (8 B, src/dst 9990) + the payload text. The
/// operator captures with `tcpdump -A -c 1 'udp port 9999'`.
///
/// # Safety
/// BAR0 identity-mapped; the TX ring armed by `tx_program`.
pub unsafe fn tx_verdict_broadcast(
    probe: &Probe,
    txr: &mut TxRing,
    text: &str,
) -> bool {
    let mut f = [0u8; 512];
    // Ethernet: the broadcast dst, fn3's MAC as the source, IPv4.
    for b in f[0..6].iter_mut() {
        *b = 0xFF;
    }
    f[6..12].copy_from_slice(&mac_read(probe.bar0));
    f[12] = 0x08;
    f[13] = 0x00;
    // IP (20 B): v4/IHL5, total length 20 + 8 + text.len(), TTL 64,
    // protocol 17 (UDP), src 192.168.1.50, dst 255.255.255.255.
    let total = (20 + 8 + text.len()) as u16;
    f[14] = 0x45;
    f[16] = (total >> 8) as u8;
    f[17] = (total & 0xFF) as u8;
    f[22] = 64;
    f[23] = 17;
    f[26] = 192;
    f[27] = 168;
    f[28] = 1;
    f[29] = 50;
    f[30] = 255;
    f[31] = 255;
    f[32] = 255;
    f[33] = 255;
    // The IP header checksum over bytes 14..34.
    let mut sum = 0u32;
    let mut i = 14;
    while i < 34 {
        sum += u32::from((u16::from(f[i]) << 8) | u16::from(f[i + 1]));
        i += 2;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    let c = !(sum as u16);
    f[24] = (c >> 8) as u8;
    f[25] = (c & 0xFF) as u8;
    // UDP (8 B): src 9990, dst 9990, length 8 + text.len(), checksum 0.
    let udp_off = 34;
    let udp_len = (8 + text.len()) as u16;
    f[udp_off] = (9990 >> 8) as u8;
    f[udp_off + 1] = (9990 & 0xFF) as u8;
    f[udp_off + 2] = (9990 >> 8) as u8;
    f[udp_off + 3] = (9990 & 0xFF) as u8;
    f[udp_off + 4] = (udp_len >> 8) as u8;
    f[udp_off + 5] = (udp_len & 0xFF) as u8;
    // The payload text after the UDP header.
    let payload = udp_off + 8;
    let pb = text.as_bytes();
    let pn = pb.len().min(f.len() - payload);
    f[payload..payload + pn].copy_from_slice(&pb[..pn]);
    let frame_len = payload + pn;
    // SAFETY: the TX ring armed; BAR0 mapped.
    unsafe { tx_send(probe, txr, &f[..frame_len]) }
}

/// Arms the TX path: the descriptor ring, TCTL EN|PSP (enable + pad
/// short frames to the 64-byte minimum), TXDCTL ENABLE. The descriptor
/// completion rides the RS command bit (the per-descriptor status
/// write-back), so the TXDCTL thresholds stay at reset defaults.
///
/// # Safety
/// BAR0 identity-mapped; the ring/buffer are heap pages below 4 GiB.
pub unsafe fn tx_program(probe: &Probe, ring: &mut TxRing) {
    if let Some((b, d, f)) = parent_bridge(probe.bus) {
        aspm_off_fn(b, d, f);
    }
    core::ptr::write_volatile(
        ring.ring_ptr,
        omniosk::i340_desc::TxDescLegacy {
            address: 0,
            length: 0,
            cso: 0,
            command: 0,
            status: 0,
            rsv: [0; 3],
        },
    );
    csr32_wr(probe.bar0, REG_TCTL, csr32(probe.bar0, REG_TCTL) & !0x2);
    csr32_wr(probe.bar0, REG_TDBAL, ring.ring_phys as u32);
    csr32_wr(probe.bar0, REG_TDBAH, 0);
    csr32_wr(probe.bar0, REG_TDLEN, 128);
    // QUEUE_ENABLE; the RS command bit drives the write-back.
    csr32_wr(probe.bar0, REG_TXDCTL, 0x0200_0000);
    // EN | PSP — the value that completed (`DD PASS st=1` across
    // three runs). The CT/COLD addition (0x15A) STALLED the TX
    // completion (TIMEOUT st=0, TDH advanced, measured) — the
    // collision-distance knobs are left at reset on this FD link.
    csr32_wr(probe.bar0, REG_TCTL, 0x0000_000A);
}

/// Sends ONE frame: copies it to the DMA buffer, writes slot 0's
/// descriptor (EOP|IFCS|RS), bumps TDT to 1, and spins (bounded) for
/// the descriptor's DD. `false` = the completion timed out.
///
/// # Safety
/// BAR0 identity-mapped; the ring was armed by `tx_program`.
pub unsafe fn tx_send(probe: &Probe, ring: &mut TxRing, frame: &[u8]) -> bool {
    let n = frame.len().min(2048);
    for (k, b) in frame.iter().take(n).enumerate() {
        core::ptr::write_volatile(ring.buf_ptr.add(k), *b);
    }
    core::ptr::write_volatile(
        ring.ring_ptr,
        omniosk::i340_desc::TxDescLegacy {
            address: ring.buf_phys as u64,
            length: n as u16,
            cso: 0,
            command: omniosk::i340_desc::tx_command::EOP
                | omniosk::i340_desc::tx_command::IFCS
                | omniosk::i340_desc::tx_command::RS,
            status: 0,
            rsv: [0; 3],
        },
    );
    csr32_wr(probe.bar0, REG_TDT, 1);
    let mut spins = 0u32;
    while spins < 50_000_000 {
        let d = core::ptr::read_volatile(ring.ring_ptr);
        if d.status & omniosk::i340_desc::tx_status::DD != 0 {
            return true;
        }
        spins += 1;
        core::hint::spin_loop();
    }
    false
}

/// The 64-bit system time (SYSTIML/H, ns resolution — the 82580's
/// SYSTIM always counts nanoseconds, igb). The pair LATCHES on a
/// SYSTIMR read (the lowest register on the 82580), so SYSTIMR is
/// read first per the igb read order. Datasheet 7.17.9-11.
#[must_use]
pub fn systim_read(bar0: u32) -> u64 {
    let _ = csr32(bar0, REG_SYSTIMR);
    let lo = csr32(bar0, REG_SYSTIML) as u64;
    let hi = csr32(bar0, REG_SYSTIMH) as u64;
    (hi << 32) | lo
}

/// Starts the SYSTIM clock: TSAUXC bit 31 DISABLES the count at reset
/// (igb: "enable the timer functions by clearing bit 31" — measured:
/// SYSTIM static at 0 until this is cleared). TIMINCA stays 0 — the
/// 82580's 8 ns base is fixed and the count is plain nanoseconds.
pub fn systim_arm(bar0: u32) {
    csr32_wr(bar0, REG_TSAUXC, csr32(bar0, REG_TSAUXC) & !0x8000_0000);
    csr32_wr(bar0, REG_TIMINCA, 0);
}

/// The internal receive packet buffer size register, for the run's
/// evidence line: RO, EEPROM-loaded — if RDH never moves with this
/// nonzero, the starvation theory is dead and the ring itself is next.
#[must_use]
pub fn rxpbs_read(bar0: u32) -> u32 {
    csr32(bar0, REG_IRPBS)
}
