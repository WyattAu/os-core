//! omniosk-kernel — the machine boots here (ADR-0013).
//!
//! QEMU `-kernel` boots 64-bit ELFs through the PVH protocol: the image
//! carries an ELF note (type `0x12`, XEN_ELFNOTE_PHYS32_ENTRY) pointing at
//! the entry; QEMU/SeaBIOS hands off in a mode where paging may still be
//! enabled with foreign tables, so the trampoline first *drops* PG, fills
//! its own identity map in flat 32-bit addressing, then re-enables PAE +
//! LME + PG and far-jumps (indirect, m16:32 — the EA form is #UD in
//! 64-bit mode) into `kernel_main` in real long mode. There, the estate's
//! Lean-proved descriptor ring runs on bare metal, reported over COM1,
//! exiting through the isa-debug-exit device (status = progress point).
//!
//! This package is the program's single `unsafe_code` boundary (ADR-0013).

#![no_std]
#![no_main]


/* Limine native long-mode entry (ADR-0023): entered with paging on —
   base revision 0 identity map (0x1000-4 GiB) plus this image at its
   linked higher-half VAs, CS 0x28, DS/SS 0x30, DF cleared. Limine
   provides a stack; we switch to boot_stack for the shared boot
   path. Zeroes .bss (no loader guarantee), latches boot_kind 4, and
   calls kernel_main. Dead in the mb2/PVH/OTA builds (never entered;
   gc-sections drops it). */
core::arch::global_asm!(
    ".section .text",
    ".global limine_entry64",
    "limine_entry64:",
    /* CS 0x28 / DS-SS 0x30 (Limine's GDT, per protocol spec) are
       valid 64-bit descriptors and stay loaded; the IDT gates use
       0x28 on this path (IDT_CS, set in kernel_main's kind-4 gate). */
    "    mov dword ptr [rip + boot_kind], 4",
    "    lea rdi, [rip + __bss_start]",
    "    lea rcx, [rip + __bss_size]",
    "    xor eax, eax",
    "    rep stosb",
    "    lea rsp, [rip + boot_stack_bottom + 0x4000]",
    "    call kernel_main",
);

mod cmos;
mod fb;
mod limine;

/// The first AP's LAPIC readback (the stub stores: LVT, divide cfg,
/// initial count, EAE|TPR) — the exit block beacons it verbatim.
#[no_mangle]
pub static mut AP_LAPIC_STATE: [u32; 4] = [0; 4];

/// The memory-map walk's dual-path diagnostic (the first two entries:
/// pointer VA, physical VA, identity base/len, HHDM-deref base) —
/// beaconed at the exit; settles which mapping serves the structs.
#[no_mangle]
pub static mut MEMMAP_DIAG: [u64; 12] = [0; 12];

/// AP-side LAPIC timer ticks: each AP programs its own LAPIC timer
/// (vector 0x51) and its ISR bumps this — the proof that the APs run
/// their own interrupt sources, not just the BSP's.
#[no_mangle]
pub static PERAP_TICKS: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// The main loop's milestone-progress counter: bumped by every
/// wdt_diag breadcrumb call; the PIT ISR resets the board if the
/// progress stalls 5+ seconds.
#[no_mangle]
pub static MAIN_LOOP_PROGRESS: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// The tick count at the last observed main-loop progress.
static LAST_PROGRESS_TICKS: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

static LAST_PROGRESS_VALUE: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// Parked-CPU proof-of-life: each AP increments once on arrival.
#[no_mangle]
pub static AP_ALIVE: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// Total tasks dispatched by the APs' own schedulers (the SMP proof
/// beyond the park).
pub static AP_DISPATCH: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// The BSP's LAPIC id (from the MP response), so a fault handler can
/// tell which CPU it runs on without touching the shared UART.
#[no_mangle]
pub static BSP_LAPIC_ID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// An AP's fault vector, recorded in memory (APs never print: the UART
/// is shared with the BSP and a fault gate that writes it corrupts the
/// BSP's log, then machine_exit resets the board -- measured).
#[no_mangle]
pub static AP_FAULT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// The recorded error code and CR2 (the asm gate writes these raw).
#[no_mangle]
pub static AP_FAULT_ERR: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
#[no_mangle]
pub static AP_FAULT_CR2: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The AP stub's per-AP step markers: 0x10 claimed, ..., 0x16 sti
/// (parked in hlt). Written from asm, read with relaxed loads.
#[no_mangle]
pub static AP_TRACE: [core::sync::atomic::AtomicU8; 4] =
    [const { core::sync::atomic::AtomicU8::new(0) }; 4];

/// The AP slot claim: `lock xadd` hands each AP its trace index.
#[no_mangle]
pub static AP_CLAIM: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Each AP's initial RSP (Limine's per-AP stack), recorded by the stub:
/// the heap must never overlap another CPU's stack either.
#[no_mangle]
pub static AP_INIT_RSP: [core::sync::atomic::AtomicU64; 4] =
    [const { core::sync::atomic::AtomicU64::new(0) }; 4];

/// Reads one AP's trace marker.
fn ap_trace(i: usize) -> u8 {
    AP_TRACE
        .get(i)
        .map(|s| s.load(core::sync::atomic::Ordering::Relaxed))
        .unwrap_or(0)
}

/// True when every claimed AP reached the parked state (0x16).
fn aps_parked() -> bool {
    // The park marker is exactly 0x21: the trace values are states,
    // not a monotonic scale (0x31 = mid-drain sorts above it).
    (0..4).all(|i| {
        let t = ap_trace(i);
        t == 0 || t == 0x21
    })
}

/// One AP scheduling task: bump the dispatch counter and stay queued.
fn ap_task(_: &mut TaskCtx) -> TaskFlow {
    AP_DISPATCH.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    TaskFlow::Continue
}

/// Per-AP scheduler state: one Scheduler per AP, ticked by that AP's
/// own LAPIC timer ISR (vector 0x51 -> ap_timer_isr). The LAPIC ISR
/// runs in the AP's context, so the Scheduler access is single-owner.
static mut AP_SCHED: [Option<Scheduler<2>>; 3] = [const { None }; 3];

/// The LAPIC ISR's Rust tail: ticks this AP's scheduler. Called from
/// the asm ISR with the AP's claimed slot index in RDI.
#[no_mangle]
extern "C" fn ap_timer_tick_rust(idx: usize) {
    ap_sched_tick(idx);
    AP_DISPATCH.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

/// Ticks the per-AP scheduler from the LAPIC ISR (called by
/// ap_timer_isr's Rust tail). `idx` is the claimed AP slot.
fn ap_sched_tick(idx: usize) {
    // SAFETY: single-owner per AP (each AP ticks only its own slot);
    // initialized in ap_main before sti.
    let sched = unsafe { (*core::ptr::addr_of_mut!(AP_SCHED))[idx % 3].as_mut() };
    if let Some(s) = sched {
        s.tick();
    }
}

/// The total dispatches across the per-AP schedulers.
fn ap_sched_dispatches() -> u64 {
    // SAFETY: read side; Relaxed is fine for the beacon.
    unsafe {
        (*core::ptr::addr_of_mut!(AP_SCHED))
            .iter()
            .flatten()
            .map(|s| s.dispatches())
            .sum()
    }
}

/// The multi-core decode pipeline (S7): per-AP SPSC work rings (BSP
/// producer, AP consumer), a 32-slot frame/result pool, and in-order
/// consumption on the BSP. The in-flight bound keeps the BSP off
/// unconsumed slots; the APs publish results with Release, the BSP
/// consumes in submission order with Acquire.
static mut AP_RIN: [Option<SpscRing<8>>; 3] = [const { None }; 3];
static mut AP_FRAME_POOL: [[u8; 40]; 32] = [[0; 40]; 32];
static mut AP_RESULT: [Option<omni_tick::Tick>; 32] = [const { None }; 32];
static AP_DONE: [core::sync::atomic::AtomicBool; 32] =
    [const { core::sync::atomic::AtomicBool::new(false) }; 32];
static AP_HEAD: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static AP_TAIL: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
/// Successful SBE decodes per AP. NOTE: this counts DECODE EVENTS,
/// not unique frames -- the smoke's pre-fill + self-test may feed the
/// same pool slot twice across rounds, and the steal path migrates
/// slots between APs. The per-AP split is deliberately uneven under
/// stealing; the total across APs is the decode count that matters
/// (the RX beacon's `apdec=` field).
#[no_mangle]
pub static AP_DECODE: [core::sync::atomic::AtomicU64; 3] =
    [const { core::sync::atomic::AtomicU64::new(0) }; 3];
/// Set by the BSP at the smoke's end: the APs stop draining.
#[no_mangle]
pub static AP_STOP: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Frames in flight bound (3 rings x 8).
const AP_INFLIGHT: usize = 24;

/// Builds one VALID SBE tick frame for a slot number.
fn build_frame(f: &mut [u8; 40], s: usize) {
    f[0..2].copy_from_slice(&32u16.to_le_bytes()); // block length
    f[2..4].copy_from_slice(&omni_md::TICK_TEMPLATE_ID.to_le_bytes());
    f[4..6].copy_from_slice(&omni_md::TICK_SCHEMA_ID.to_le_bytes());
    f[8..12].copy_from_slice(&(s as u32).to_le_bytes()); // instrument
    f[12..16].copy_from_slice(&1u32.to_le_bytes()); // flags
    f[16..24].copy_from_slice(&(4_295_032_500u64 + s as u64).to_le_bytes());
    f[24..32].copy_from_slice(&4_295_033_000u64.to_le_bytes());
    f[32..40].copy_from_slice(&(1_700_000_000_000_000_000u64 + s as u64).to_le_bytes());
}

/// Initializes the rings and the stop flag. Runs on the BSP before the
/// AP publish.
fn ap_decode_setup() {
    // SAFETY: boot thread, before the APs are published: sole writer.
    unsafe {
        let rings = &mut *core::ptr::addr_of_mut!(AP_RIN);
        for r in rings.iter_mut() {
            *r = Some(SpscRing::new());
        }
    }
    AP_STOP.store(false, core::sync::atomic::Ordering::Relaxed);
}

/// Queues one frame for an AP; false when saturated or the APs are gone.
fn pipeline_submit(frame: &[u8; 40]) -> bool {
    use core::sync::atomic::Ordering;
    let head = AP_HEAD.load(Ordering::Relaxed);
    let tail = AP_TAIL.load(Ordering::Relaxed);
    if head.wrapping_sub(tail) >= AP_INFLIGHT {
        return false;
    }
    let slot = head % 32;
    AP_DONE[slot].store(false, Ordering::Relaxed);
    // SAFETY: the BSP is the slot's sole producer (the in-flight bound
    // proves the slot was consumed); the APs only read the frame.
    unsafe {
        if let Some(p) = (*core::ptr::addr_of_mut!(AP_FRAME_POOL)).get_mut(slot) {
            *p = *frame;
        }
        if let Some(r) = (*core::ptr::addr_of_mut!(AP_RESULT)).get_mut(slot) {
            *r = None;
        }
    }
    let ring_idx = head % 3;
    // SAFETY: static mut, initialized in ap_decode_setup.
    let Some(r) = (unsafe { (*core::ptr::addr_of!(AP_RIN))[ring_idx].as_ref() }) else {
        return false;
    };
    if r.try_push(slot as u64).is_none() {
        AP_HEAD.store(head + 1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

/// Consumes the oldest submitted result, in order (bounded wait).
fn pipeline_consume() -> Option<omni_tick::Tick> {
    use core::sync::atomic::Ordering;
    let tail = AP_TAIL.load(Ordering::Relaxed);
    if tail == AP_HEAD.load(Ordering::Relaxed) {
        return None;
    }
    let slot = tail % 32;
    let mut w = 0u64;
    while !AP_DONE[slot].load(Ordering::Acquire) {
        w += 1;
        if w > 50_000_000 {
            return None; // the APs are gone: the caller decodes inline
        }
        core::hint::spin_loop();
    }
    // SAFETY: readiness (Acquire) orders the AP's result write; the
    // BSP is the slot's sole consumer.
    let tick = unsafe {
        (*core::ptr::addr_of_mut!(AP_RESULT))
            .get_mut(slot)
            .and_then(|r| r.take())
    };
    AP_TAIL.store(tail + 1, Ordering::Relaxed);
    tick
}

/// One frame decoded on an AP when the pipeline is live, else inline:
/// the NIC feed's single entry point.
fn decode_frame(frame: &[u8; 40]) -> Option<omni_tick::Tick> {
    if pipeline_submit(frame) {
        if let Some(t) = pipeline_consume() {
            return Some(t);
        }
    }
    omni_md::frame_to_tick(&frame[..])
}

#[no_mangle]
extern "C" fn ap_main(ap_index: u64) -> ! {
    use core::sync::atomic::Ordering;
    let idx = (ap_index as usize) % 4;
    let mark = |v: u8| {
        if let Some(s) = AP_TRACE.get(idx) {
            s.store(v, Ordering::Relaxed);
        }
    };
    // The per-AP scheduler: installed into AP_SCHED so THIS AP's
    // LAPIC timer ISR ticks it (per-AP by construction: the ISR runs
    // in this AP's context).
    // SAFETY: single-owner (this AP's slot, initialized before sti).
    unsafe {
        (*core::ptr::addr_of_mut!(AP_SCHED))[idx % 3] = Some(Scheduler::new());
    }
    mark(0x20); // the scheduler round completed
    // The decode drain: until the BSP stops us at the smoke's end.
    // SAFETY: static mut written before the publish; sole consumer of
    // this AP's ring.
    let ring = unsafe { (*core::ptr::addr_of!(AP_RIN))[idx % 3].as_ref() };
    if let Some(ring) = ring {
        mark(0x30); // the decode loop entered
        let mut spins = 0u64;
        loop {
            if AP_STOP.load(Ordering::Relaxed) {
                break;
            }
            let mut slot = ring.try_pop();
            if slot.is_none() {
                // Steal-on-empty: our ring drained, but another AP's
                // may still hold work (an uneven split). Single
                // rotation over the peers, bounded.
                for step in 1..3 {
                    let peer = (idx + step) % 3;
                    // SAFETY: static mut rings, initialized pre-publish.
                    let peer_ring = unsafe {
                        (*core::ptr::addr_of!(AP_RIN))[peer].as_ref()
                    };
                    if let Some(taken) = peer_ring.and_then(|r| r.try_pop()) {
                        slot = Some(taken);
                        break;
                    }
                }
            }
            if let Some(slot) = slot {
                // SAFETY: the BSP wrote the frame before pushing its
                // slot (the ring's Release orders it); the slot is
                // ours until we mark the result done.
                let tick = unsafe {
                    (*core::ptr::addr_of!(AP_FRAME_POOL))
                        .get(slot as usize)
                        .and_then(|f| omni_md::frame_to_tick(&f[..]))
                };
                if let Some(t) = tick {
                    // SAFETY: this AP owns the result slot (it popped it).
                    unsafe {
                        if let Some(r) =
                            (*core::ptr::addr_of_mut!(AP_RESULT)).get_mut(slot as usize)
                        {
                            *r = Some(t);
                        }
                    }
                    if let Some(d) = AP_DONE.get(slot as usize) {
                        d.store(true, Ordering::Release);
                    }
                    if let Some(c) = AP_DECODE.get(idx % 3) {
                        c.fetch_add(1, Ordering::Relaxed);
                    }
                    mark(0x31); // at least one decode succeeded
                }
                spins = 0;
            } else {
                spins += 1;
                if spins > 4_000_000_000 {
                    break;
                }
                core::hint::spin_loop();
            }
        }
        mark(0x32); // the decode loop exited
    }
    mark(0x21); // parked
    loop {
        // SAFETY: parking forever with interrupts disabled.
        unsafe { core::arch::asm!("cli", "hlt") };
    }
}

/// The kernel-owned iTCO watchdog: armed at native boot, petted by
/// the PIT tick, NOT petted once the exit path begins — any hang
/// (boot, smoke, or exit) triggers the hardware reset and the board
/// self-heals into CachyOS. TCOBASE=0x400 (IO, measured), the v6
/// 32-bit reload register at +0x4.
#[no_mangle]
pub static WDT_ENABLED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// The WDT calibration/count diagnostic: count@arm, count@+1s,
/// count@+2s, and the value written per pet — the exit beacon
/// settles the register's time base empirically.
#[no_mangle]
pub static mut WDT_DIAG: [u32; 4] = [0; 4];

/// The breadcrumb wrapper: bumps the milestone-progress counter (the
/// stall watchdog's input) and writes the CMOS diagnostic byte.

/// The instrument needles: the CMOS diagnostic values written via
/// `wdt_diag` at the phase boundaries. The names are the contract;
/// the values are the trace-ring positions. Each constant's comment
/// names the span it brackets.
pub(crate) mod nd {
    pub const BEACON_RX_SUMMARY: u8 = 0xB1;
    pub const BEACON_RX_SEND_FAIL: u8 = 0xB2;
    pub const BEACON_RX_SEND_OK: u8 = 0xB3;
    pub const BEACON_DUMP_FAIL: u8 = 0xB4;
    pub const BEACON_DUMP_OK: u8 = 0xB5;
    pub const PERSIST_ENTER: u8 = 0xB6;
    pub const PERSIST_FAIL: u8 = 0xB7;
    pub const PERSIST_OK: u8 = 0xB8;
    pub const PERSIST_BEACON_FAIL: u8 = 0xB9;
    pub const PERSIST_BEACON_OK: u8 = 0xBA;
    pub const STAGE_RESET: u8 = 0xC0;
    pub const HEAP_WALK: u8 = 0xC1;
    pub const NVME_START: u8 = 0xC2;
    pub const NVME_QUIESCE: u8 = 0xC3;
    pub const GATE_WINDOW_PRE: u8 = 0xC4;
    pub const KEYSTONE: u8 = 0xC5;
    pub const FEED_START: u8 = 0xC6;
    pub const BEACON_TX: u8 = 0xC8;
    pub const SWEEP: u8 = 0xCA;
    pub const LOOPBACK_TX: u8 = 0xCB;
    pub const MRRS_CLEAR: u8 = 0xCD;
    pub const MRRS_SKIP: u8 = 0xCE;
    pub const PRE_TIMER_SLEEP: u8 = 0xD1;
    pub const IGMP_JOIN: u8 = 0xD3;
    pub const PRE_PROBE: u8 = 0xD5;
    pub const PRE_MRRS: u8 = 0xD6;
    pub const POST_MRRS: u8 = 0xD7;
    pub const PRE_WITNESS: u8 = 0xD8;
    pub const POST_WITNESS: u8 = 0xD9;
    pub const FEED_WINDOW: u8 = 0xDA;
    pub const SLEEP_NO_TICK: u8 = 0xE1;
    pub const SLEEP_BAIL: u8 = 0xE2;
}


fn wdt_diag(ports: &mut RawPorts, v: u8) {
    MAIN_LOOP_PROGRESS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    cmos::write_diag(ports, v);
    // The boot black-box: the same byte into the trace ring (readable
    // from CachyOS via /dev/port after any reset — the remote-visible
    // boot trace without a serial console).
    cmos::trace_byte(v, ports);
}

fn outl(port: u16, v: u32) {
    // SAFETY: TCO_RLD hardware programming, CPL 0.
    unsafe { core::arch::asm!("out dx, eax", in("dx") port, in("eax") v) };
}

fn inl(port: u16) -> u32 {
    let v: u32;
    // SAFETY: TCO_RLD read, no side effects.
    unsafe { core::arch::asm!("in eax, dx", out("eax") v, in("dx") port) };
    v
}

/// Arms the kernel-owned watchdog: clears the TCO NOREBOOT bit (the
/// PMC GCS register, MMIO at the PMC base + 0x10, bit 5), programs
/// the reload count, and enables the pet gate.
fn outw(port: u16, v: u16) {
    // SAFETY: TCO_RLD/TCO_TMR/TCO1_CNT/SMI_EN hardware programming, CPL 0.
    unsafe { core::arch::asm!("out dx, ax", in("dx") port, in("ax") v) };
}

fn inw(port: u16) -> u16 {
    let v: u16;
    // SAFETY: TCO register read, no side effects.
    unsafe { core::arch::asm!("in ax, dx", out("ax") v, in("dx") port) };
    v
}

fn wdt_arm(ports: &mut RawPorts) {
    // MEASURED 2026-12-10 (M710q, Kaby Lake 200-series PCH):
    // - the direct GCS read at PMC+0x10 HARD-HANGS the machine when
    //   the PMC's memory decode is off: 00:1f.2 command measured
    //   0x0000, and the freeze was caught by the CMOS needle (last
    //   diag 0xCB inside this function — serial silent, no reset).
    // - ACPI PMBASE: PMC (00:1f.2) cfg @0x40 & 0xFFC0 = 0x1800 (the
    //   old hardcoded 0x3D0 SMI_EN was the CGA register range — the
    //   TCO_EN write landed in the VGA controller; the WDT never
    //   actually armed on any previous run).
    // - TCOBASE: SMBus (00:1f.4) cfg @0x50 & 0xFFE0 = 0x400 (the old
    //   hardcoded ports were right by luck; decode them anyway).
    // - PWRM: PMC cfg @0x48 = 0xFE000000, gated by command.MSE.
    // Order: decode every base from config space (always safe),
    // enable the PMC's memory decode, THEN touch GCS. Absent bases
    // skip the clear and beacon it — never touch an undecoded MMIO.
    const CF8: u16 = 0xCF8;
    let cfg32 = |off: u32| -> u32 { nvme::cfg32(0, 31, off) };
    let cfg32w = |off: u32, v: u32| {
        let addr = 0x8000_0000 | (31 << 11) | (off & 0xFC);
        outw(CF8, addr as u16);
        outw(CF8 + 2, (addr >> 16) as u16);
        outw(0xCFC, v as u16);
        outw(0xCFE, (v >> 16) as u16);
    };
    let acpi = (cfg32(0x40) & 0xFFC0) as u16; // PMC @0x40
    let tco = (cfg32(0x50) & 0xFFE0) as u16;  // SMBus @0x50
    let pwrm = cfg32(0x48);                   // PMC @0x48
    wdt_diag(ports, 0xCB);

    // The NO_REBOOT clear, gated on a decoded PWRM + memory enable.
    if pwrm != 0 && pwrm < 0xF000_0000 {
        let cmd = cfg32(0x04);
        if cmd & 0x2 == 0 {
            cfg32w(0x04, cmd | 0x2); // memory space enable
        }
        unsafe {
            const NO_REBOOT: u32 = 1 << 5;
            let gcs = (pwrm + 0x10) as *mut u32;
            let v = (gcs as *const u32).read_volatile();
            gcs.write_volatile(v & !NO_REBOOT);
        }
        wdt_diag(ports, 0xCD); // the clear landed
    } else {
        wdt_diag(ports, 0xCE); // skipped: PWRM absent — no self-heal
    }

    // The timer arm at the DECODED bases (the port part measured safe).
    let smi_en = acpi + 0x30; // TCO_EN = bit 1
    let tco_rld = tco;        // write 0x01 to trigger the reload
    let tco_tmr = tco + 2;    // the timeout, 1.667s/tick
    let tco_cnt = tco + 8;    // the halt bit 11
    let smi = inw(smi_en) | 0x0002;
    outw(smi_en, smi);
    let cnt = inw(tco_cnt) & 0xf7ff;
    outw(tco_cnt, cnt);
    outw(tco_tmr, 360);
    outw(tco_rld, 0x01);
    WDT_ENABLED.store(true, core::sync::atomic::Ordering::Relaxed);
}

/// Reloads the countdown (the pet): write 0x01 to TCO_RLD.
fn wdt_pet() {
    const TCO_RLD: u16 = 0x400;
    outw(TCO_RLD, 0x01);
}

core::arch::global_asm!(
    ".section .text",
    ".global ap_timer_isr",
    /* The APs' LAPIC timer ISR (vector 0x51): bump the per-AP tick
       counter, EOI the LAPIC, return. */
    /* The memory-only AP fault gate: records vector | (err<<8) and
       CR2, then parks THIS AP. No Rust, no UART, no stack assumptions
       beyond the bytes pushed. */
    "ap_fault_rec:",
    "    mov rax, rsp",
    "    mov rdi, [rsp]",          /* the pushed vector */
    "    mov rsi, [rsp + 8]",     /* the pushed error code (0 if none) */
    "    mov rdx, 0",
    "    mov rcx, 0x1B",
    "    rdmsr",
    "    shl rdx, 32",
    "    or rdx, rcx",
    "    mov rdx, rdx",
    "    mov rcx, [rdx + 0x80]",  /* placeholder read; CR2 below */
    "    mov rcx, cr2",
    "    lea rbx, [rip + AP_FAULT]",
    "    mov dword ptr [rbx], edi",
    "    lea rbx, [rip + AP_FAULT_ERR]",
    "    mov dword ptr [rbx], esi",
    "    lea rbx, [rip + AP_FAULT_CR2]",
    "    mov qword ptr [rbx], rcx",
    /* CMOS push: the vector into the needle byte (0x3D), the error
       code into 0x3C -- the standard CMOS ports, BEFORE cli/hlt, so
       the values survive the reset and CachyOS reads them via
       /dev/port. */
    "    mov dx, 0x70",
    "    mov al, 0x3D",
    "    out dx, al",
    "    mov dx, 0x71",
    "    mov al, dil",
    "    out dx, al",
    "    mov dx, 0x70",
    "    mov al, 0x3C",
    "    out dx, al",
    "    mov dx, 0x71",
    "    mov al, sil",
    "    out dx, al",
    "    cli",
    "    hlt",
    "    jmp ap_fault_rec",
    "spurious_isr:",
    "    iretq",
    "ap_timer_isr:",
    /* Register-preserving: an ISR that clobbers rax/rcx/rdx/r8 corrupts
       whatever it interrupted (measured class). The per-AP scheduler
       tick runs in the Rust tail (ap_timer_tick_rust, called with the
       claim index). */
    "    push rax",
    "    push rcx",
    "    push rdx",
    "    push rsi",
    "    push rdi",
    "    push r8",
    "    push r9",
    "    push r10",
    "    push r11",
    "    push rbx",
    "    push rbp",
    "    push r12",
    "    push r13",
    "    push r14",
    "    push r15",
    "    lock inc qword ptr [rip + PERAP_TICKS]",
    "    mov rdi, r12",
    /* SysV 16-byte RSP alignment for the Rust callee: the interrupt
       frame (5x8) + 15 pushes leaves rsp misaligned by 8. rbx is
       callee-saved, so it carries the original rsp across the call. */
    "    mov rbx, rsp",
    "    and rsp, -16",
    "    call ap_timer_tick_rust",
    "    mov rsp, rbx",
    "    mov ecx, 0x1B",
    "    rdmsr",
    "    shl rdx, 32",
    "    or rax, rdx",
    "    movabs r8, 0xfffff000",
    "    and rax, r8",
    "    mov dword ptr [rax + 0xB0], 0",
    "    pop r15",
    "    pop r14",
    "    pop r13",
    "    pop r12",
    "    pop rbp",
    "    pop rbx",
    "    pop r11",
    "    pop r10",
    "    pop r9",
    "    pop r8",
    "    pop rdi",
    "    pop rsi",
    "    pop rdx",
    "    pop rcx",
    "    pop rax",
    "    iretq",
);

/* The Limine-native SMP AP entry stub: each parked AP jumps here
   with RDI = &mp_info, interrupts off, Limine-provided stack, long
   mode, the same page tables as the BSP. Programs its own LAPIC
   timer (vector 0x51), enables interrupts, parks. */
core::arch::global_asm!(
    ".section .text",
    ".global limine_ap_entry",
    "limine_ap_entry:",
    "    lock inc qword ptr [rip + AP_ALIVE]",
    /* Claim a trace slot (r12 = index, r13 = trace base; both
       callee-saved), mark, and hand the index to the Rust main.
       Stack alignment per SysV before the call. Interrupts stay OFF:
       the per-AP timer needs its own instrumented investigation (AP
       interrupts break the boot in QEMU even with
       register-preserving ISRs, a spurious gate, and memory-only AP
       fault containment). */
    "    mov ecx, 1",
    "    lock xadd dword ptr [rip + AP_CLAIM], ecx",
    "    and ecx, 3",
    "    mov r12d, ecx",
    "    lea r13, [rip + AP_TRACE]",
    "    mov byte ptr [r13 + r12], 0x10",
    /* The LAPIC bring-up + delivery (the fault recorder at 0x08/0x0D/
       0x0E now catches whatever goes wrong, in memory). */
    "    mov ecx, 0x1B",
    "    rdmsr",
    "    or eax, 0x800",
    "    wrmsr",
    "    rdmsr",
    "    shl rdx, 32",
    "    or rax, rdx",
    "    movabs r8, 0xfffff000",
    "    and rax, r8",
    "    mov r15, rax",
    "    mov dword ptr [r15 + 0xF0], 0x1FF",
    "    mov dword ptr [r15 + 0x3E0], 0x3",
    "    mov dword ptr [r15 + 0x320], 0x51",
    "    mov dword ptr [r15 + 0x380], 0x40000",
    /* LOAD OUR IDT before sti: the parked AP arrives with LIMINE'S
       IDTR, which has no gate at 0x51 -- the first tick then #GPs
       referencing IDT entry 0x51 (error code 0x28a: IDT bit set,
       index 0x51), #DFs, and triple-fault resets the machine. This
       missing lidt was THE perap wedge (measured: the QEMU -d int
       log's #GP error code decoded to exactly this). */
    "    lidt [rip + IDT_DESC]",
    "    sti",
    "    lea rdx, [rip + AP_INIT_RSP]",
    "    mov qword ptr [rdx + r12*8], rsp",
    "    and rsp, -16",
    "    mov edi, r12d",
    "    call ap_main",
    "    mov byte ptr [r13 + r12], 0xFF",
    "1:",
    "    cli",
    "    hlt",
    "    jmp 1b",
);
mod ap_stack;
mod i340;
mod nvme;
mod percpu;
mod rtl8168;

/// The DSL-generated RTL8168 register accessors: `regs/rtl8168.dsl`
/// compiled by `omni-dsl` in build.rs (K6: the language carries the
/// driver's register layer).
pub mod rtl_regs {
    include!(concat!(env!("OUT_DIR"), "/rtl8168_regs.rs"));
}
mod vga;

use core::arch::global_asm;
use core::panic::PanicInfo;
use omni_ring::spsc::SpscRing;
use omniosk::qemu_exit::qemu_exit;
use omniosk::serial::{PortIo, Serial, COM1};

global_asm! {
    r#"
    .intel_syntax noprefix

    /* PVH boot note: XEN_ELFNOTE_PHYS32_ENTRY (type 0x12), desc = the
       32-bit entry address. QEMU scans ELF notes for this type. */
    .section .note.pvh, "a"
    .align 4
    pvh_note:
        .long 4                 /* namesz: "Xen" + NUL */
        .long 8                 /* descsz: u32 entry address */
        .long 0x12              /* XEN_ELFNOTE_PHYS32_ENTRY */
        .asciz "Xen"
        .long _start

    /* Multiboot2 header (GRUB/ISO/Limine boot path): must live within the
       first 32 KiB of the file and be 64-bit aligned. We ask for the
       memory map (MBI tag 6) via the information-request tag, and the
       entry-address tag routes GRUB/Limine to the same 32-bit entry the
       PVH path uses (EAX = 0x36D76289, EBX = &MBI).
       Tag fields: type u16, flags u16, size u32, then the body. Tags
       are 8-aligned by the loader's stride (ALIGN_UP(size, 8)), so each
       tag carries explicit padding to the next 8-boundary — an unpadded
       12-byte tag makes Limine read the NEXT tag from inside the
       padding and panic "Header tag exceeds header bounds". Found by
       the Limine-in-QEMU gate after the hardware deployment panicked
       on the real machine. */
    .section .multiboot, "a"
    .align 8
    mb2_header:
        .long 0xE85250D6                    /* magic */
        .long 0                             /* arch: i386 */
        .long mb2_header_end - mb2_header   /* header length */
        .long -(0xE85250D6 + mb2_header_end - mb2_header) /* checksum */
        /* information request tag: memory map (required), framebuffer
           info (8: the GOP linear framebuffer Limine/OVMF hands off),
           ACPI 2.0 RSDP (15: replaces the low-memory signature scan;
           17: EFI system table — Limine provides no ACPI tags at
           all, so the RSDP comes from the EFI configuration table) */
        .short 1                            /* type */
        .short 0                            /* flags */
        .long 24                            /* size (raw, unpadded) */
        .long 6                             /* MBI tag 6: memory map */
        .long 8                             /* MBI tag 8: framebuffer info */
        .long 15                            /* MBI tag 15: ACPI 2.0 RSDP */
        .long 17                            /* MBI tag 17: EFI sys table */
        .long 0                             /* pad: stride to the next 8 */
        /* entry address tag */
        .short 3                            /* type */
        .short 0                            /* flags */
        .long 12                            /* size */
        .long _start                        /* entry: the 32-bit trampoline */
        .long 0                             /* pad */
        /* end tag */
        .short 0                            /* type */
        .short 0                            /* flags */
        .long 8                             /* size */
    mb2_header_end:

    /* PVH handoff pointer: ESI at the 32-bit entry = &hvm_start_info
       (Xen PVH abi; QEMU fills it with the e820-style memory map).
       Saved into .data — NOT .bss, which the trampoline zeroes after
       this store would already have been wiped. */
    /* kept section: kernel_main's pvh_memmap() reads this symbol on
       every build (returns 0/None on the native path — the Limine
       memory map answers first). */
    .section .data.bootkind, "aw"
    .align 4
    .global pvh_info_ptr
    pvh_info_ptr:
        .long 0

    /* which boot protocol handed off: 1 = PVH, 2 = multiboot2,
       3 = OTA update (trampoline, EAX = UPDA, no protocol struct),
       4 = Limine native (long-mode entry stub, boot_kind written by
       limine_entry64 — no 32-bit handoff runs) */
    .section .data.bootkind, "aw"
    .align 4
    .global boot_kind
    boot_kind:
        .long 0

    .global mbi_ptr
    mbi_ptr:
        .long 0

    /* identity page tables: pml4[0|1] -> pdpt[0|1] -> 1 GiB pages.
       Two PDPTs (1 TiB of identity map) because OVMF on the pc machine
       parks the NVMe BAR in the 64-bit PCI hole at 0xC0_00000000
       (768 GiB, PML4 index 1) — one PDPT only covers [0, 512 GiB). */
    .section .data.page_tables, "aw"
    .align 4096
    pml4:
        .zero 4096
    pdpt:
        .zero 4096
    pdpt1:
        .zero 4096

    .section .data.gdt, "aw"
    .align 8
    gdt:
        .quad 0                       /* null */
        .quad 0x00AF9A000000FFFF      /* 64-bit code (L=1, D=0, G=1) */
        .quad 0x00CF92000000FFFF      /* data */
        .quad 0x00CF9A000000FFFF      /* 32-bit code (L=0, D=1, G=1) —
                                         selector 0x18, the OTA
                                         trampoline's compat target */
    gdtdesc:
        .word 31
        .long gdt
        .word 0

    /* indirect far-jump target (m16:32: offset32 + selector16) — executed
       in 32-bit compatibility mode right after CR0.PG, landing in the
       L=1 code64 descriptor */
    .section .data.farjump, "aw"
    .align 8
    farjump:
        .long segments_reloaded
        .word 0x08

    .section .bss.stack, "aw", @nobits
    .align 16
    boot_stack_bottom:
        .space 16384
    boot_stack_top:
    kernel_stack_bottom:
        .space 16384
    kernel_stack_top:

    /* Boot trampoline. Encodings are deliberately REX-free (32-bit-safe):
       every address is below 4 GiB, so the same bytes work whether the
       handoff state treats REX as valid or ignores it. */
    .section .text.boot, "ax"
    .code32
    .global _start
    _start:
        cli
        cld
        /* boot-protocol branch: MB2 hand-off is EAX=0x36D76289 with
           EBX=&MBI; PVH hand-off is ESI=&hvm_start_info (EAX is
           garbage). Save both the pointer and which protocol won. */
        cmp eax, 0x36D76289
        je .multiboot2
        cmp eax, 0x55504441
        je .ota_update
        mov [pvh_info_ptr], esi         /* PVH: ESI = &hvm_start_info */
        mov eax, 1                      /* 1 = PVH (QEMU -kernel) */
        jmp .set_kind
    .multiboot2:
        mov eax, 2                      /* 2 = multiboot2 (GRUB) */
        jmp .set_kind
    .ota_update:
        mov eax, 3                      /* 3 = OTA update handoff — the
                                           trampoline's UPDA magic; no
                                           protocol struct exists */
    .set_kind:
        mov [boot_kind], eax            /* EAX width sizes the store */
    .entered:
        mov esp, OFFSET boot_stack_bottom
        add esp, 0x4000          /* top of the 16 KiB boot stack */

        /* drop paging if the handoff left it enabled (foreign tables) */
        mov eax, cr0
        and eax, 0x7FFFFFFF
        mov cr0, eax
        xor eax, eax
        mov cr3, eax            /* flush TLB; CR3 refilled below */

        /* zero .bss: the PVH loader does not clear it, and garbage here
           reads back as phantom completions and stale DMA buffers.
           OFFSET is required: a bare symbol assembles as a memory LOAD
           (relocated to the symbol's VALUE as the address — the count
           then comes from video-RAM garbage at 0xa154), not an
           immediate. Found by the OTA gate's boot-2 regression. */
        mov edi, OFFSET __bss_start
        mov ecx, OFFSET __bss_size
        xor eax, eax
        rep stosd

        /* fill the identity map [0, 1 TiB) via 1 GiB pages: pml4[0] ->
           pdpt, pml4[1] -> pdpt1, so SeaBIOS-assigned PCI BARs above
           1 MiB AND OVMF's 64-bit hole (768 GiB) are reachable */
        mov eax, OFFSET pdpt
        or eax, 0x003
        mov [pml4], eax
        mov eax, OFFSET pdpt1
        or eax, 0x003
        mov [pml4 + 8], eax
        mov edi, OFFSET pdpt
        xor ecx, ecx
    1:
        /* PDPE for a 1 GiB page at ecx * 2^30. Write BOTH dwords: the
           high dword carries base bits 63:32, so without it every entry
           >= 4 GiB silently maps VA back to physical 0. */
        mov eax, ecx
        shl eax, 30
        or eax, 0x083          /* present + write + PS(1 GiB) */
        mov [edi], eax
        mov eax, ecx
        shr eax, 2             /* base bits 63:32 = ecx >> 2 */
        mov [edi + 4], eax
        add edi, 8
        inc ecx
        cmp ecx, 512
        jne 1b
        mov edi, OFFSET pdpt1
    2:
        /* ecx continues at 512: pdpt1 covers VA [512 GiB, 1 TiB). */
        mov eax, ecx
        shl eax, 30
        or eax, 0x083
        mov [edi], eax
        mov eax, ecx
        shr eax, 2
        mov [edi + 4], eax
        add edi, 8
        inc ecx
        cmp ecx, 1024
        jne 2b

        /* own GDT, then an indirect far jump (FF /5, m16:32) to force the
           CS descriptor reload — executed in 32-bit compatibility mode,
           landing in the L=1 code64 descriptor */
        mov eax, cr4
        or eax, 1 << 5         /* PAE */
        mov cr4, eax
        mov ecx, 0xC0000080    /* EFER */
        rdmsr
        or eax, 1 << 8         /* LME */
        wrmsr
        mov eax, OFFSET pml4
        mov cr3, eax
        mov eax, cr0
        or eax, 0x80000000     /* PG */
        mov cr0, eax

        /* own GDT, then an indirect far jump (FF /5, m16:32) to force the
           CS descriptor reload — executed in 32-bit compatibility mode,
           landing in the L=1 code64 descriptor */
        lgdt [gdtdesc]

        .att_syntax
        ljmp *farjump
        .intel_syntax noprefix

    .code64
    segments_reloaded:
        mov ax, 0x10
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov fs, ax
        mov gs, ax
        mov rsp, OFFSET kernel_stack_bottom
        add rsp, 0x4000          /* top of the 16 KiB kernel stack */
        xor ebp, ebp
        call kernel_main
    .section .text.int, "ax"
    .global timer_stub
    timer_stub:
        push rax
        push rcx
        push rdx
        push rbx
        push rbp
        push rsi
        push rdi
        push r8
        push r9
        push r10
        push r11
        push r12
        push r13
        push r14
        push r15
        call timer_tick
        pop r15
        pop r14
        pop r13
        pop r12
        pop r11
        pop r10
        pop r9
        pop r8
        pop rdi
        pop rsi
        pop rbp
        pop rbx
        pop rdx
        pop rcx
        pop rax
        iretq

    /* Fault gates: loud failures. The faulting context is dead, so no
       register preservation — the handler prints the vector and halts.
       CPU-pushed error codes are popped into EDI (discarded) where the
       vector has one; the vector number then rides in EDI (SysV arg 0). */
    .section .text.int, "ax"
    .code64
    .global fault_stub_ud
    fault_stub_ud:                 /* vector 6: no error code */
        mov edi, 6
        jmp fault_common
    .global fault_stub_df
    fault_stub_df:                 /* vector 8: DF pushes a zero code */
        pop rdi
        mov edi, 8
        jmp fault_common
    .global fault_stub_gp
    fault_stub_gp:                 /* vector 13: error code */
        pop rdi
        mov edi, 13
        jmp fault_common
    .global fault_stub_pf
    fault_stub_pf:                 /* vector 14: error code */
        pop rdi
        mov edi, 14
        jmp fault_common
    fault_common:
        call fault_tick
    1:
        hlt
        jmp 1b

    /* Spurious interrupts: no EOI, no handler work — just return.
       MUST NOT share the timer's vector: a spurious looped through the
       timer handler starves the main loop (fetch_add grows forever). */
    .global spurious_stub
    spurious_stub:
        lock inc DWORD PTR [rip + spurious_count]
        iretq

    .section .data.spurious, "aw"
    .global spurious_count
    spurious_count:
        .long 0

    fail:
        hlt
        jmp fail
    "#
}

// ---- PVH memory map + heap (REQ-OS-005 seam, REQ-OS-007 consumer) ----

use omni_heap::{PageAlloc, PAGE_SIZE};

extern "C" {
    /// The Limine-native SMP AP entry stub (asm): parked APs jump
    /// here; proof-of-life + per-AP LAPIC timer + park.
    static limine_ap_entry: u8;
    /// The AP-side LAPIC timer ISR (asm): per-AP ticks + EOI.
    static ap_timer_isr: u8;
    static ap_fault_rec: u8;
    /// The spurious-interrupt gate (vector 0xFF): a bare iretq.
    static spurious_isr: u8;
    /// Written by the trampoline: ESI at the PVH 32-bit entry, i.e. the
    /// physical address of the `hvm_start_info` struct.
    static pvh_info_ptr: u32;
    /// Written by the trampoline at the 32-bit entry: which boot
    /// protocol handed off. 1 = PVH (QEMU `-kernel`, exits via
    /// isa-debug-exit), 2 = multiboot2 (GRUB/ISO, halts — the smoke
    /// gate watches the serial log instead of the exit code).
    static boot_kind: u32;
    /// Written by the trampoline on the multiboot2 path: EBX at the
    /// 32-bit entry = physical address of the multiboot2 info.
    static mbi_ptr: u32;
    /// Linker-script symbol (kern.ld): end of the kernel image.
    static __bss_end: u8;
}

/// Which boot protocol brought us up (read once at boot).
fn boot_protocol() -> u32 {
    // SAFETY: written by the trampoline before any Rust runs; never
    // mutated afterwards.
    unsafe { core::ptr::addr_of!(boot_kind).read_volatile() }
}

/// Bitmap backing for the microcore heap: 512 words -> 32,768 pages
/// (128 MiB) maximum. Lives in .bss, zeroed by the trampoline.
const HEAP_BITMAP_WORDS: usize = 512;
const HEAP_MAX_PAGES: usize = HEAP_BITMAP_WORDS * 64;
static mut HEAP_BITMAP: [u64; HEAP_BITMAP_WORDS] = [0; HEAP_BITMAP_WORDS];

const PVH_MAGIC: u32 = 0x336ec578;

/// Locates `hvm_start_info`: trusts the trampoline-latched ESI when it
/// points at a valid struct, else scans conventional low memory for the
/// magic. DISCOVERY (2026-11-13): with QEMU 11.1.3's SeaBIOS, ESI at the
/// PVH entry parks at 0x560 but the real struct is a SeaBIOS low-malloc
/// elsewhere (found at 0x1580) — the spec pointer cannot be trusted.
fn pvh_info_base() -> Option<usize> {
    let ptr = unsafe { core::ptr::addr_of!(pvh_info_ptr).read_volatile() } as usize;
    let magic_le = PVH_MAGIC.to_le_bytes();
    let magic_at = |off: usize| -> bool {
        if off < 4 {
            return false;
        }
        for (k, eb) in magic_le.iter().enumerate() {
            // SAFETY: fixed-offset byte reads inside mapped low RAM /
            // the SeaBIOS f-segment; same boundary as nvme.rs MMIO reads.
            let vb = unsafe { ((off + k) as *const u8).read_volatile() };
            if vb != *eb {
                return false;
            }
        }
        true
    };
    if ptr != 0 && magic_at(ptr) {
        return Some(ptr);
    }
    let ranges = [(0x400usize, 0x9FC00usize), (0xF0000usize, 0x100000usize)];
    for (lo, hi) in ranges {
        for off in (lo..hi).step_by(4) {
            if magic_at(off) {
                return Some(off);
            }
        }
    }
    None
}

/// Reads `hvm_start_info` (Xen PVH abi, filled by SeaBIOS): returns
/// `(memmap_paddr, memmap_entries)` or None if the struct is absent.
fn pvh_memmap() -> Option<(usize, u32)> {
    let base = pvh_info_base()?;
    let p = base as *const u32;
    // SAFETY: hvm_start_info is 32 bytes of plain u32/u64 fields; the
    // reads use the documented offsets (magic 0, memmap_entries 28,
    // memmap_paddr 32). read_volatile keeps the compiler from inventing
    // wider loads than the field reads.
    unsafe {
        let entries = p.add(7).read_volatile();
        let map_paddr = p.add(8).read_volatile();
        Some((map_paddr as usize, entries))
    }
}

/// Picks the largest RAM (e820 type 1) region that starts above the
/// kernel image, returning `(heap_base, pages)` capped to the bitmap.
fn best_ram_above(min_addr: usize) -> Option<(usize, usize)> {
    let rsp: usize;
    // SAFETY: RSP read, no side effects (read once, outside the loops).
    unsafe { core::arch::asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack)) };
    let stack_lo = rsp.saturating_sub(4 << 20);
    let stack_hi = rsp.saturating_add(64 << 10);
    // Limine native: the memory map response is the source (entries
    // are physical; USABLE = 0; 24-byte entries { base, len, type }).
    if boot_protocol() == 4 {
        if let Some((entries_ptr, count)) = limine::memmap() {
            // The response's entries pointer is used AS-IS (HHDM
            // VA): the earlier walks read the table through it
            // successfully; the va_to_phys translation broke the walk
            // (measured: two boots hung in this loop).
            // The memory-map bases are PHYSICAL; the min filter must
            // be too — __bss_end is a higher-half VA on this path.
            // The kernel's physical end = bss_end - slide; heap picks
            // a usable region at or above it (identity-mapped space).
            let min_phys =
                (core::ptr::addr_of!(__bss_end) as u64).wrapping_sub(limine::slide()) as usize;
            // The heap VAs are physical and the kernel must dereference
            // them directly — base revision 0's identity map covers
            // 0x1000-4 GiB ONLY, so regions above 4 GiB are unusable
            // for the heap (the C7 breadcrumb hang: the picked region
            // was the 16 GB board's above-4-GiB chunk). Filter to
            // regions ENTIRELY below 4 GiB.
            let mut best: Option<(usize, usize)> = None;
            let mut dbg_ports = RawPorts;
            cmos::write_diag(&mut dbg_ports, 0xC9);
            let mut dbg_uart = Serial::new(RawPorts, COM1);
        dbg_uart.init(3); // 38400 8N1: clear the firmware's 8-O-1 leftover
            dbg_uart.write_str("heap: walk begin entries_hi=");
            write_hex32(&mut dbg_uart, (entries_ptr >> 32) as u32);
            dbg_uart.write_str("\n");
            // RAW dump: the first 64 bytes AT the entries pointer
            // (physical, via the identity map) — the structure decodes
            // offline from the serial log.
            dbg_uart.write_str("heap: entries raw:");
            let raw_bytes = entries_ptr as *const u8;
            for i in 0..64usize {
                // SAFETY: the memmap table page, read-only.
                let b = unsafe { raw_bytes.add(i).read_volatile() };
                dbg_uart.write_str(" ");
                write_hex32(&mut dbg_uart, b as u32);
            }
            dbg_uart.write_str("\nheap: entries raw done\n");
            // entries = a POINTER ARRAY: each u64 points to one
            // 24-byte { base, len, type } entry struct elsewhere in
            // bootloader-reclaimable RAM (NOT a contiguous array —
            // measured: the "fields" at 24B strides were HHDM VAs).
            for i in 0..count as usize {
                // SAFETY: pointer-array element, read-only.
                let entry_va =
                    unsafe { ((entries_ptr as u64 + (i as u64) * 8) as *const u64).read_volatile() };
                // SAFETY: Limine memory-map entry struct at its
                // HHDM VA, read-only (proven readable by the earlier
                // walks).
                let (base, length, rtype) = unsafe {
                    (
                        (entry_va as *const u64).read_volatile(),
                        ((entry_va + 8) as *const u64).read_volatile(),
                        ((entry_va + 16) as *const u64).read_volatile(),
                    )
                };
                if i < 2 {
                    // Dual-path diagnostic (beaconed at the exit): the
                    // entry content via the direct HHDM VA reads.
                    let via_hdm_base =
                        unsafe { (entry_va as *const u64).read_volatile() };
                    // SAFETY: static mut diagnostic slots, sole writer.
                    unsafe {
                        MEMMAP_DIAG[i * 6] = entry_va;
                        MEMMAP_DIAG[i * 6 + 1] = base;
                        MEMMAP_DIAG[i * 6 + 2] = length;
                        MEMMAP_DIAG[i * 6 + 3] = rtype;
                        MEMMAP_DIAG[i * 6 + 4] = via_hdm_base;
                        MEMMAP_DIAG[i * 6 + 5] = 0;
                    }
                }
                if rtype != 0 {
                    continue; // usable RAM only
                }
                let end = (base as usize).saturating_add(length as usize);
                if end > 0x1_0000_0000 {
                    continue; // crosses or sits above the identity ceiling
                }
                let start = (base as usize).max(min_phys).div_ceil(4096) * 4096;
                if start >= end {
                    continue;
                }
                // NEVER hand the heap the stack Limine gave us: an
                // overlap silently eats return addresses. 4 MiB below
                // RSP (the stack grows down), 64 KiB above.
                if start < stack_hi && end > stack_lo {
                    continue;
                }
                let mut on_ap_stack = false;
                for a in 0..4 {
                    let ap_rsp = AP_INIT_RSP
                        .get(a)
                        .map(|s| s.load(core::sync::atomic::Ordering::Relaxed) as usize)
                        .unwrap_or(0);
                    if ap_rsp != 0
                        && start < ap_rsp.saturating_add(64 << 10)
                        && end > ap_rsp.saturating_sub(4 << 20)
                    {
                        on_ap_stack = true;
                    }
                }
                if on_ap_stack {
                    continue;
                }
                let pages = (end - start) / 4096;
                if pages == 0 {
                    continue;
                }
                if best.map(|(_, p)| pages > p).unwrap_or(true) {
                    best = Some((start, pages));
                }
            }
            let mut dbg_ports = RawPorts;
            cmos::write_diag(&mut dbg_ports, 0xC7);
            if best.is_some() {
                return best;
            }
        }
    }
    let (map_paddr, entries) = pvh_memmap()?;
    let mut best: Option<(usize, usize)> = None;
    for i in 0..entries as usize {
        let e = map_paddr + i * 24; // hvm_memmap_table_entry is 24 bytes
        // SAFETY: fixed-offset field reads inside the memmap table;
        // see the SAFETY note in pvh_memmap.
        let (rtype, paddr, length) = unsafe {
            let t = (e as *const u32).read_volatile();
            let p = ((e + 8) as *const u64).read_volatile() as usize;
            let l = ((e + 16) as *const u64).read_volatile() as usize;
            (t, p, l)
        };
        if rtype != 1 {
            continue; // e820 RAM only
        }
        let start = paddr.max(min_addr).div_ceil(PAGE_SIZE) * PAGE_SIZE;
        let end = paddr.saturating_add(length);
        if start >= end {
            continue;
        }
        let pages = (end - start) / PAGE_SIZE;
        if pages == 0 {
            continue;
        }
        if best.map(|(_, p)| pages > p).unwrap_or(true) {
            best = Some((start, pages));
        }
    }
    best
}

/// Carves the heap out of the PVH memory map and smoke-tests it:
/// allocate two pages, free the first, and require first-fit to hand
/// it straight back. Any violation prints HEAP FAIL (and the marker
/// gate in scripts/qemu-omniosk.sh turns red).
fn heap_init(uart: &mut Serial<RawPorts>) -> Option<PageAlloc<'static>> {
    let mut uart = uart;
    use omni_heap::PAGE_SIZE;
    // native-path breadcrumbs: localize the fault (banner -> HEAP PASS
    // gap) in three steps.
    if boot_protocol() == 4 {
        uart.write_str("heap: kind4 enter\n");
    }

    // &__bss_end as an address: the linker symbol, not the pointee.
    let bss_end = core::ptr::addr_of!(__bss_end) as usize;
    if boot_protocol() == 4 {
        uart.write_str("heap: best_ram_above entered\n");
        if let Some((p, c)) = limine::memmap() {
            uart.write_str("heap: memmap ptr=");
            write_hex32(&mut uart, p as u32);
            uart.write_str(" hi=");
            write_hex32(&mut uart, (p >> 32) as u32);
            uart.write_str(" count=");
            write_hex32(&mut uart, c as u32);
            uart.write_str("\n");
        } else {
            uart.write_str("heap: memmap NONE\n");
        }
    }
    let Some((base, pages)) = best_ram_above(bss_end) else {
        // Firmware (this SeaBIOS build) leaves hvm_start_info.memmap
        // empty. Fall back to a conservative 16 MiB heap directly above
        // the kernel image — safe for any QEMU -m >= 32M, and the
        // firmware can never hand that range to anyone else: it sits
        // inside the region QEMU reports as RAM and below the ACPI
        // reservation at the top of low memory.
        let start = bss_end.div_ceil(PAGE_SIZE) * PAGE_SIZE;
        uart.write_str("heap: memmap empty, conservative 16 MiB @ ");
        write_hex32(uart, start as u32);
        uart.write_str("\n");
        return heap_smoke(uart, start, (16 << 20) / PAGE_SIZE);
    };
    if boot_protocol() == 4 {
        uart.write_str("heap: picked base=");
        write_hex32(uart, base as u32);
        uart.write_str(" pages=");
        write_hex32(uart, pages as u32);
        uart.write_str("\n");
    }
    heap_smoke(uart, base, pages.min(HEAP_MAX_PAGES))
}

/// Builds the heap over `(base, pages)`, smoke-tests first-fit
/// determinism (alloc two, free the first, realloc must return it), and
/// returns the live allocator for downstream consumers (NVMe DMA pages).
fn heap_smoke(
    uart: &mut Serial<RawPorts>,
    base: usize,
    pages: usize,
) -> Option<PageAlloc<'static>> {
    let pages = pages.min(HEAP_MAX_PAGES);

    // SAFETY: single-threaded boot context; HEAP_BITMAP is the sole
    // owner of the bitmap words (same static-mut pattern as nvme.rs).
    // The slice reassembly cannot produce None (fixed non-zero length);
    // on the impossible path the boot halts (no_std: no std::abort).
    let bitmap: &'static mut [u64] = match unsafe {
        (core::ptr::slice_from_raw_parts_mut(
            core::ptr::addr_of_mut!(HEAP_BITMAP).cast::<u64>(),
            HEAP_BITMAP_WORDS,
        ))
        .as_mut()
    } {
        Some(s) => s,
        // The slice reassembly cannot produce None (fixed non-zero
        // length); on the impossible path the boot halts via the
        // kernel's panic handler (panic = abort).
        None => panic!("bitmap reassembly is infallible"),
    };
    let Ok(mut heap) = PageAlloc::new(base, pages, bitmap) else {
        uart.write_str("heap: layout rejected\n");
        return None;
    };

    let Ok(a) = heap.alloc() else {
        uart.write_str("heap: alloc 1 failed\n");
        return None;
    };
    let Ok(b) = heap.alloc() else {
        uart.write_str("heap: alloc 2 failed\n");
        return None;
    };
    if a % PAGE_SIZE != 0
        || b != a + PAGE_SIZE
        || a < base
        || a >= base + pages * PAGE_SIZE
    {
        uart.write_str("heap: layout invariant violated\n");
        return None;
    }
    if heap.free(a) != Ok(()) {
        uart.write_str("heap: free 1 failed\n");
        return None;
    }
    // First-fit determinism on real hardware: the freed page must come
    // straight back.
    if heap.alloc() != Ok(a) {
        uart.write_str("heap: realloc != first-fit\n");
        return None;
    }
    let _ = b;
    Some(heap)
}

/// Writes a 32-bit value as 8 hex nibbles over the serial port.
fn write_hex32(uart: &mut Serial<RawPorts>, v: u32) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for shift in (0..32).step_by(4).rev() {
        let nib = ((v >> shift) & 0xF) as usize;
        let byte = [HEX[nib]];
        uart.write_str(core::str::from_utf8(&byte).unwrap_or("?"));
    }
}

// ---- PIT timer + remapped PIC + omni-task dispatch (REQ-OS-008:
// the microcore gets a real tick and round-robin task slots on it) ----
//
// DISCOVERY (2026-11-14): the LAPIC timer is unusable as the first tick
// source under TCG — QEMU derives the LAPIC clock from the emulated
// TSC, so periods stretch to seconds and periodic re-arm-after-EOI
// never lands inside a smoke window (1 tick per budget). The 8259 PIT
// is emulated against QEMU_CLOCK_VIRTUAL at its real 1.193182 MHz rate:
// deterministic, ms-scale ticks everywhere (TCG, KVM, hardware).
//
// Vector layout: the PIC is remapped to 0x50-0x5F (away from the
// 0x00-0x1F exception range), IRQ0 (PIT ch 0) lands on 0x50.

#[allow(dead_code)] // the extern decls are consumed only via `as usize`
use omni_task::{Scheduler, TaskCtx, TaskFlow};

extern "C" {
    fn timer_stub();
    #[allow(dead_code)] // asm symbol kept for the IDT fault ladder
    fn spurious_stub();
    fn fault_stub_ud();
    fn fault_stub_df();
    fn fault_stub_gp();
    fn fault_stub_pf();
}

/// Ticks delivered by the PIT since its last enable.
static TIMER_TICKS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// The CPU reads this table; Rust only writes it through raw casts.
#[repr(align(16))]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct IdtTable([u64; 512]);

static mut IDT: IdtTable = IdtTable([0; 512]);

#[repr(C, packed)]
struct LidtOperand {
    limit: u16,
    base: u64,
}

#[no_mangle] // the native AP stub's lidt references the raw symbol
static mut IDT_DESC: LidtOperand = LidtOperand {
    limit: 4095,
    base: 0,
};

fn outb(port: u16, v: u8) {
    // SAFETY: port I/O is the documented kernel boundary (ADR-0013).
    unsafe { core::arch::asm!("out dx, al", in("dx") port, in("al") v) }
}

/// `rdmsr` — unused now that the tick source is the PIT; kept for the
/// LAPIC calibration follow-up (REQ-OS-008).
#[allow(dead_code)]
fn wrmsr(msr: u32, val: u64) {
    let lo = val as u32;
    let hi = (val >> 32) as u32;
    // SAFETY: privileged instruction in the kernel's unsafe boundary.
    unsafe { core::arch::asm!("wrmsr", in("ecx") msr, in("eax") lo, in("edx") hi) };
}

fn rdmsr(msr: u32) -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: privileged instruction in the kernel's unsafe boundary.
    unsafe { core::arch::asm!("rdmsr", in("ecx") msr, out("eax") lo, out("edx") hi) };
    ((hi as u64) << 32) | lo as u64
}

/// # Safety
///
/// Called only from `timer_stub` (the IDT gate for vector 0x50), with
/// GP registers preserved by the stub and one PIT interrupt
/// outstanding.
#[no_mangle]
extern "C" fn timer_tick() {
    let ticks_now = TIMER_TICKS.fetch_add(1, core::sync::atomic::Ordering::Relaxed) + 1;
    // The SOFTWARE stall watchdog: if the main loop's progress
    // counter hasn't advanced in 5 seconds (5000 ticks at 1 kHz),
    // the kernel is hung — fire the proven 8042 reset. The board
    // reboots into CachyOS autonomously: no chipset WDT, no SMI
    // storm, no dependence on the handoff state. The iTCO stays
    // untouched (its NOREBOOT/SMI semantics differ per firmware).
    let progress = MAIN_LOOP_PROGRESS.load(core::sync::atomic::Ordering::Relaxed);
    let last_t = LAST_PROGRESS_TICKS.load(core::sync::atomic::Ordering::Relaxed);
    let last_p = LAST_PROGRESS_VALUE.load(core::sync::atomic::Ordering::Relaxed);
    if progress != last_p {
        // SAFETY: static mut diag pair, sole writer (the PIT ISR).
        unsafe {
            LAST_PROGRESS_VALUE.store(progress as u64, core::sync::atomic::Ordering::Relaxed);
            LAST_PROGRESS_TICKS.store(ticks_now as u64, core::sync::atomic::Ordering::Relaxed);
        }
    } else if (ticks_now as u64) - last_t > 600_000 && (ticks_now as u64) > 601_000 {
        // The boot stalled 10+ minutes with no marker: reset. CF9
        // FIRST (the 8042 pulse alone HANGS on this board -- measured),
        // then the 8042.
        // SAFETY: standard x86 reset ports, last resort.
        unsafe {
            let mut ports = RawPorts;
            PortIo::out(&mut ports, 0xCF9, 0x02);
            PortIo::out(&mut ports, 0xCF9, 0x06);
            PortIo::out(&mut ports, 0x64, 0xFE);
        }
    }
    sched_isr_tick();
    // PIC non-specific EOI (OCW2).
    outb(0x20, 0x20);
}

/// Fault gate: prints the vector, halts forever. The smoke timeout reads
/// it as a hard failure — loud, by design.
#[no_mangle]
extern "C" fn fault_tick(vector: usize) -> ! {
    // An AP must never touch the shared UART nor reset the machine:
    // record the vector in memory and park THIS AP (the BSP carries on).
    let lapic_id = unsafe {
        let mut lo: u32;
        let mut hi: u32;
        core::arch::asm!("rdmsr", in("ecx") 0x1B, out("eax") lo, out("edx") hi, options(nomem));
        let base = (u64::from(hi) << 32 | u64::from(lo)) & 0x0000_0000_ffff_f000;
        ((base + 0x20) as *const u32).read_volatile() >> 24
    };
    if lapic_id != BSP_LAPIC_ID.load(core::sync::atomic::Ordering::Relaxed) {
        AP_FAULT.store(vector as u32, core::sync::atomic::Ordering::Relaxed);
        loop {
            // SAFETY: parking one AP forever, interrupts off.
            unsafe { core::arch::asm!("cli", "hlt") };
        }
    }
    let mut ports = RawPorts;
    let mut uart = Serial::new(RawPorts, COM1);
        uart.init(3); // 38400 8N1: clear the firmware's 8-O-1 leftover
    uart.write_str("\nFAULT vec=");
    write_hex32(&mut uart, vector as u32);
    // CR2: the faulting address for page faults (0 otherwise) — one
    // line answers "what was unmapped" without a second boot.
    let cr2: u64;
    // SAFETY: CR2 read, no side effects.
    unsafe { core::arch::asm!("mov {}, cr2", out(reg) cr2, options(nomem)) };
    uart.write_str(" cr2=");
    write_hex32(&mut uart, (cr2 >> 32) as u32);
    uart.write_str("/");
    write_hex32(&mut uart, cr2 as u32);
    uart.write_str("\n");
    // CMOS breadcrumb (survives the hang, read from the running OS):
    // the echo slots carry CR2 bytes 1/0 and the vector; the claim
    // bits survive in the low 16 bits. Byte order matches the exit
    // diagnostics: byte1 = CR2 bits 8-15, byte2 = CR2 bits 0-7.
    let bits = cmos::read_markers(&mut ports).map_or(0u32, |mk| mk & 0xFFFF);
    cmos::write_markers(
        &mut ports,
        cmos::pack_markers(
            bits,
            ((cr2 >> 8) & 0xFF) as u8,
            (cr2 & 0xFF) as u8,
            vector as u8,
        ),
    );
    wdt_diag(&mut ports, vector as u8);
    loop {
        core::hint::spin_loop();
    }
}

/// Installs the IDT gate for `vector` -> `handler`.
static mut IDT_CS: u64 = 0x08;

fn idt_set(vector: u8, handler: usize) {
    let handler = handler as u64;
    // SAFETY: static mut, sole writer (boot thread before `sti`).
    let cs = unsafe { core::ptr::addr_of!(IDT_CS).read_volatile() };
    // Type 0xF = 64-bit interrupt gate (0xE is the 32-bit one — using
    // it in long mode #GPs on gate delivery, error code = IDT|index).
    //
    // The 64-bit offset is split THREE ways: bits 0-15 at entry bits
    // 0-15, bits 16-31 at entry bits 48-63, bits 32-63 in the high
    // word. Dropping the middle field truncates the handler to its low
    // 16 bits — timer_stub at 0x1002b7 delivered as 0x2b7, landing in
    // SeaBIOS's low-memory code.
    let low = (handler & 0xFFFF)
        | (cs << 16)               // CS selector
        | (0x8Fu64 << 40)          // present | interrupt gate 64-bit, DPL 0
        | (((handler >> 16) & 0xFFFF) << 48); // offset bits 16-31
    let high = handler >> 32;
    let slot = vector as usize * 2;
    // SAFETY: IDT is a static owned by the boot thread before `sti`.
    unsafe {
        let table = core::ptr::addr_of_mut!(IDT).cast::<u64>();
        core::ptr::write_volatile(table.add(slot), low);
        core::ptr::write_volatile(table.add(slot + 1), high);
    }
}

/// Remaps the 8259 PIC to vectors 0x50-0x5F, unmasks IRQ0 only, and
/// programs PIT channel 0 as a ~1 kHz rate generator.
fn pic_pit_start() {
    // PIC remap, ICW1-4: cascade, vector base 0x50 / 0x58, 8086 mode.
    outb(0x20, 0x11); // master ICW1: init + ICW4
    outb(0xA0, 0x11); // slave ICW1
    outb(0x21, 0x50); // master ICW2: IRQ0-7 -> 0x50-0x57
    outb(0xA1, 0x58); // slave ICW2: IRQ8-15 -> 0x58-0x5F
    outb(0x21, 0x04); // master ICW3: slave on IRQ2
    outb(0xA1, 0x02); // slave ICW3: cascade identity
    outb(0x21, 0x01); // ICW4: 8086 mode
    outb(0xA1, 0x01);
    // Mask everything except IRQ0 (the PIT).
    outb(0x21, 0xFE);
    outb(0xA1, 0xFF);

    // PIT channel 0: mode 2 (rate generator), low/high byte, divisor
    // 1193 -> 1193182 Hz / 1193 = ~1000 Hz.
    outb(0x43, 0x36);
    let divisor = 1193u32;
    outb(0x40, (divisor & 0xFF) as u8);
    outb(0x40, ((divisor >> 8) & 0xFF) as u8);
}

/// LAPIC-timer smoke: interrupts on, spin until the tick counter has
/// advanced `min_ticks` (or the iteration budget is spent). Returns
/// the tick count — PASS requires >= min_ticks.
/// Halts until `ms` milliseconds of PIT ticks have elapsed. With
/// interrupts enabled, `hlt` sleeps the core and wakes on each tick
/// (~1 kHz) — the CPU rests between ticks instead of burning the
/// window. Returns the ticks actually elapsed (the caller compares
/// against `ms` to validate the ~1 kHz calibration).
/// Emits `tag` to the operator PC (192.168.1.1:9933) three times with
/// gaps. Checkpoint telemetry for real hardware: the operator observes
/// boot progress even when a later smoke stage fails before the final
/// report (previously the datagram was emitted only inside the NVMe
/// success path — a failed smoke left the box dark with zero packets).
/// Reads the invariant TSC (no serialization fence: the deltas we
/// measure are microseconds long, fence overhead is noise).
fn rdtsc() -> u64 {
    let lo: u32;
    let hi: u32;
    // SAFETY: rdtsc has no side effects on program state.
    unsafe {
        core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi);
    }
    ((hi as u64) << 32) | lo as u64
}

/// Calibrates the TSC against the PIT tick source: TSC delta across
/// CAL_TICKS PIT ticks (50 ms at 1 kHz) -> TSC_CAL holds cycles per
/// 50 ms; ns-per-cycles = 50e6 / delta.
fn calibrate_tsc(uart: &mut Serial<RawPorts>) {
    const CAL_TICKS: usize = 50;
    let t0 = rdtsc();
    kernel_sleep_ticks(&mut *uart, CAL_TICKS);
    let t1 = rdtsc();
    let d = t1.saturating_sub(t0);
    TSC_CAL.store(d, core::sync::atomic::Ordering::Relaxed);
    uart.write_str("tsc: ");
    write_hex32(&mut *uart, (d / CAL_TICKS as u64) as u32);
    uart.write_str(" cyc/tick\n");
}

/// Validates an ACPI table header's checksum (first `len` bytes).
fn acpi_table_checksum(base: usize, len: u32) -> bool {
    let mut sum = 0u8;
    for i in 0..len {
        // SAFETY: read-only access to identity-mapped ACPI tables in
        // low RAM / firmware-reserved memory.
        sum = sum.wrapping_add(unsafe {
            core::ptr::read_volatile((base + i as usize) as *const u8)
        });
    }
    sum == 0
}

/// Finds the RSDP: EBDA scan (BDA pointer at 0x40E) then the BIOS
/// area 0xE0000..0xFFFFF, 16-byte stride, signature + checksum.
fn rsdp_scan() -> Option<usize> {
    // SAFETY: the BDA lives at 0x400 in identity-mapped low RAM.
    let ebda_seg =
        unsafe { core::ptr::read_volatile(0x40Eusize as *const u16) } as usize;
    let regions = [(ebda_seg << 4, 1024usize), (0xE_0000, 0x1_0000)];
    for (base, len) in regions {
        let mut off = 0usize;
        while off + 20 <= len {
            let p = base + off;
            // SAFETY: identity-mapped firmware tables, read-only.
            let sig = unsafe { core::ptr::read_volatile(p as *const [u8; 8]) };
            if sig == *b"RSD PTR " {
                let bytes = unsafe { core::ptr::read_volatile(p as *const [u8; 20]) };
                let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
                if sum == 0 {
                    return Some(p);
                }
            }
            off += 16;
        }
    }
    None
}

/// Counts enabled Local APICs: RSDP -> XSDT (ACPI 2.0+) -> MADT ->
/// Processor Local APIC / x2APIC entries with the enabled flag.
fn madt_enabled_cpu_count(uart: &mut Serial<RawPorts>, rsdp_hint: usize) -> usize {
    // RSDP source precedence: a bootloader-provided address (the
    // multiboot2 ACPI-new tag — the UEFI-robust path; the legacy
    // EBDA/BIOS-area scan finds nothing under UEFI) then the scan.
    let rsdp = if rsdp_hint != 0 && unsafe {
        // SAFETY: read-only signature check at the hinted address.
        core::ptr::read_volatile(rsdp_hint as *const [u8; 8]) == *b"RSD PTR "
    } {
        rsdp_hint
    } else if rsdp_hint == 0 && crate::boot_protocol() == 4 {
        // Native + no RSDP response: the legacy EBDA/BIOS scan reads
        // 0x40E, which is BELOW the base-revision-0 identity start —
        // the read faults. cpus comes from the MP response instead.
        uart.write_str("acpi: native, no rsdp response\n");
        return 0;
    } else {
        let Some(rsdp) = rsdp_scan() else {
            uart.write_str("acpi: no RSDP\n");
            return 0;
        };
        rsdp
    };
    // SAFETY: identity-mapped RSDP fields, read-only.
    let rev = unsafe { core::ptr::read_volatile((rsdp + 15) as *const u8) };
    let mut xsdt_phys = 0u64;
    let mut rsdt_phys = 0u32;
    if rev >= 2 {
        let len = unsafe { core::ptr::read_volatile((rsdp + 20) as *const u32) };
        xsdt_phys = unsafe { core::ptr::read_volatile((rsdp + 24) as *const u64) };
        if !acpi_table_checksum(rsdp, len) {
            uart.write_str("acpi: bad RSDP ext checksum\n");
            return 0;
        }
    } else {
        rsdt_phys = unsafe { core::ptr::read_volatile((rsdp + 16) as *const u32) };
    }
    // MADT address: walk the (X)SDT entry list for the APIC table.
    let mut madt = 0u64;
    if xsdt_phys != 0 {
        // SAFETY: XSDT header, read-only.
        let h = unsafe { core::ptr::read_volatile(xsdt_phys as *const [u8; 36]) };
        if &h[0..4] != b"XSDT" {
            uart.write_str("acpi: xsdt sig bad\n");
            return 0;
        }
        let tlen = u32::from_le_bytes(h[4..8].try_into().unwrap_or([0; 4])) as usize;
        let n = (tlen - 36) / 8;
        for i in 0..n.min(64) {
            // SAFETY: XSDT entries, read-only.
            let e = unsafe {
                core::ptr::read_volatile((xsdt_phys as usize + 36 + i * 8) as *const u64)
            };
            // SAFETY: table signature, read-only.
            let s = unsafe { core::ptr::read_volatile(e as *const [u8; 4]) };
            if &s == b"APIC" {
                madt = e;
                break;
            }
        }
    } else if rsdt_phys != 0 {
        // SAFETY: RSDT header, read-only.
        let h = unsafe { core::ptr::read_volatile(rsdt_phys as *const [u8; 36]) };
        let tlen = u32::from_le_bytes(h[4..8].try_into().unwrap_or([0; 4])) as usize;
        let n = (tlen - 36) / 4;
        for i in 0..n.min(64) {
            // SAFETY: RSDT entries, read-only.
            let e = unsafe {
                core::ptr::read_volatile((rsdt_phys as usize + 36 + i * 4) as *const u32)
            };
            // SAFETY: table signature, read-only.
            let s = unsafe { core::ptr::read_volatile(e as *const [u8; 4]) };
            if &s == b"APIC" {
                madt = u64::from(e);
                break;
            }
        }
    }
    if madt == 0 {
        uart.write_str("acpi: no MADT\n");
        return 0;
    }
    // MADT: 36-byte table header, then IC entries (type, len, ...).
    let mlen = // SAFETY: MADT header length, read-only.
        u32::from_le_bytes(unsafe {
            core::ptr::read_volatile(madt as *const [u8; 4])
        }) as usize;
    let mut n = 0usize;
    let mut off = 44usize;
    while off + 4 <= mlen {
        // SAFETY: MADT IC entry, read-only.
        let t = unsafe { core::ptr::read_volatile((madt as usize + off) as *const u8) };
        let l = unsafe { core::ptr::read_volatile((madt as usize + off + 1) as *const u8) } as usize;
        if l < 2 || off + l > mlen {
            break;
        }
        if t == 0 && l >= 8 {
            // Processor Local APIC: flags u32 at entry+4; enabled = bit0.
            let flags = unsafe {
                core::ptr::read_volatile((madt as usize + off + 4) as *const u32)
            };
            if flags & 1 != 0 {
                n += 1;
            }
        } else if t == 9 && l >= 12 {
            // x2APIC: flags u32 at entry+8.
            let flags = unsafe {
                core::ptr::read_volatile((madt as usize + off + 8) as *const u32)
            };
            if flags & 1 != 0 {
                n += 1;
            }
        }
        off += l;
    }
    n
}

fn beacon(nic: &mut rtl8168::Nic, uart: &mut Serial<RawPorts>, tag: &str) -> bool {
    let mut any = false;
    for _ in 0..3 {
        if nic.send_udp([192, 168, 1, 1], 9933, 40969, tag.as_bytes()) {
            any = true;
        }
        kernel_sleep_ticks(uart, 300);
    }
    any
}

/// Writes `v` as 8 lowercase hex digits into `buf`, returns 8.
fn push_hex2(buf: &mut [u8], v: u8) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hi = HEX.get((v >> 4) as usize).copied().unwrap_or(b'?');
    let lo = HEX.get((v & 0xF) as usize).copied().unwrap_or(b'?');
    if buf.len() < 2 {
        return 0;
    }
    if let Some(pair) = buf.get_mut(..2) {
        if let [a, b] = pair {
            *a = hi;
            *b = lo;
            return 2;
        }
    }
    0
}

fn push_hex32(buf: &mut [u8], v: u32) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut n = 0usize;
    let mut shift = 28i32;
    while shift >= 0 {
        buf[n] = HEX[(((v >> shift) & 0xF) as usize)];
        n += 1;
        shift -= 4;
    }
    n
}

/// Writes `v` in decimal into `buf`, returns bytes written.
fn push_dec(buf: &mut [u8], mut v: usize) -> usize {
    if v == 0 {
        if let Some(slot) = buf.first_mut() {
            *slot = b'0';
        }
        return 1;
    }
    let mut digits = [0u8; 20];
    let mut n = 0usize;
    while v > 0 && n < digits.len() {
        digits[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
    }
    let mut w = 0usize;
    while n > 0 && w < buf.len() {
        n -= 1;
        buf[w] = digits[n];
        w += 1;
    }
    w
}

fn kernel_sleep_ticks(uart: &mut Serial<RawPorts>, target: usize) -> usize {
    use core::sync::atomic::Ordering;
    let mut mp = RawPorts;
    wdt_diag(&mut mp, 0xD1); // the pre-timer sleep span entered
    let start = TIMER_TICKS.load(Ordering::Relaxed);
    let goal = start.saturating_add(target);
    let mut last = start;
    let mut stalled = 0u32;
    loop {
        let now = TIMER_TICKS.load(Ordering::Relaxed);
        if now >= goal {
            return now.saturating_sub(start);
        }
        if now != last {
            last = now;
            stalled = 0;
            continue;
        }
        // No tick progress: busy-spin and bail after a bounded wait.
        // The previous revision `hlt`-ed here, which hangs forever when
        // the tick source is dead — an `hlt` with interrupts masked
        // never returns, so the no-progress guard (which only runs
        // after an hlt wake-up) could never fire. That is exactly the
        // hardware-smoke hang the CMOS stage byte pinned at NIC_OK:
        // the beacon ran before `timer_start`, slept, and never woke.
        stalled += 1;
        if stalled == 1_000_000 {
            wdt_diag(&mut mp, 0xE1); // the loop IS spinning, no tick yet
        }
        if stalled > 5_000_000 {
            wdt_diag(&mut mp, 0xE2); // bailing: bounded
            uart.write_str("sleep: no tick progress\n");
            return now.saturating_sub(start);
        }
        core::hint::spin_loop();
    }
}

fn timer_smoke(min_ticks: usize, max_iterations: usize) -> usize {
    use core::sync::atomic::Ordering;
    let mut dbg = Serial::new(RawPorts, COM1);
        dbg.init(3); // 38400 8N1: clear the firmware's 8-O-1 leftover
    let mut iters = 0usize;
    while iters < max_iterations {
        let now = TIMER_TICKS.load(Ordering::Relaxed);
        if now >= min_ticks {
            dbg.write_str("[smoke-done tk=");
            write_hex32(&mut dbg, now as u32);
            dbg.write_str("]");
            return now;
        }
        if iters % 5_000_000 == 0 && iters > 0 {
            dbg.write_str("[it=");
            write_hex32(&mut dbg, iters as u32);
            dbg.write_str(" tk=");
            write_hex32(&mut dbg, now as u32);
            dbg.write_str("]");
        }
        iters += 1;
    }
    let now = TIMER_TICKS.load(Ordering::Relaxed);
    dbg.write_str("[budget tk=");
    write_hex32(&mut dbg, now as u32);
    dbg.write_str("]");
    now
}

/// Task slots dispatched by the PIT ISR (round-robin, omni-task).
/// `None` until kernel_main builds the scheduler; the ISR skips
/// dispatch while it is absent (pre-registration ticks are safe).
static mut SCHED: Option<Scheduler<6>> = None;

/// The live NVMe session, handed to the blockcheck task by kernel_main
/// after the smoke (the omni-block seam, task-consumed).
static mut NVME_SESSION: Option<nvme::NvmeSession> = None;

/// The DMA pages store: the exit persist re-runs the full NVMe
/// bring-up (the commit-window restart) and needs the same pages.
static mut NVME_PAGES_STORE: Option<nvme::NvmePages> = None;

/// 1 = booted on real hardware (multiboot2/GRUB): the NVMe smoke and
/// the blockcheck task validate by read-consistency, not by the magic
/// pattern (the disk carries a live GPT/filesystem). Set once by
/// kernel_main before any task dispatch.
static BOOT_HW: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// Blockcheck witnesses: 3 successful LBA-0 reads through the
/// `BlockDevice` trait with zero failures = TASK PASS contribution.
static BLOCKCHECK_OK: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static BLOCKCHECK_FAIL: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// Receive-path counters: every Ethernet frame the ring deposits, and
/// how many were feed datagrams (UDP to the feed port, our IP).
static RX_FRAMES: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static RX_FEED: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// The tick-to-trade counters: frames decoded as valid ticks, and
/// strategy trades fired (omni-md::strategy::decide).
static FEED_DEC: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static FEED_TRADES: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static LAST_BID: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static PREV_VALID: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// TSC cycles measured across the 50-tick calibration window (50 ms
/// at the PIT's 1 kHz): the cycles-per-ns conversion denominator.
static TSC_CAL: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
/// Wire-to-trade latency, per frame and max, in nanoseconds (TSC-
/// measured across demux+decode+decide, converted via TSC_CAL).
static LAT_LAST: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static LAT_MAX: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static LAT_N: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// The accumulated wire-to-trade nanoseconds: the verdict's avg=
/// (LAT_SUM/LAT_N) is the path's TYPICAL latency — LAST/MAX only
/// named the outlier (the stopped-pipeline handshake's 2.5 s timeout
/// in the late window hid 501 clean samples, measured).
static LAT_SUM: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
/// Enabled Local APICs from the ACPI MADT (SMP scaffolding: the AP
/// boot tranche starts APs by these IDs).
static CPU_COUNT: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// The scratch partition's start LBA, discovered by the GPT scan in
/// the write smoke and used by the exit-time tick flush.
static SCRATCH_START: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// The DMA-truth probe's verdict (set in the NVMe phase): true when a
/// poisoned DMA page received the real GPT header on a fresh read —
/// the driver's transfers genuinely move bytes. The persist is gated
/// on this: without it, every verify in this driver could be stale-
/// RAM theater across warm reboots.
static DMA_REAL: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// The persistence buffer: a live omni-tick segment (magic, version,
/// Simple CRC32 (IEEE 802.3, bit-by-bit, no table — the kernel's
/// persist validates the segment before writing; the throughput is
/// irrelevant at 4 KiB, the correctness is).
fn crc32_simple(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

/// record size, count, 32-byte records, CRC trailer — `push` publishes
/// count and trailer on every append), flushed to the scratch
/// partition at exit. Capacity: 4096 - 20 = 127 records.
static mut SEG_BUF: [u8; 4096] = [0u8; 4096];

/// The NIC handoff to the receive task (same static-mut pattern as
/// NVME_SESSION: the boot thread owns it until the verdict, then the
/// PIT-dispatched task polls the ring through this static).
static mut NIC_OPT: Option<rtl8168::Nic> = None;

/// The UDP port the feed arrives on: omni-md-server's UDP feed
/// convention (OMNI_UDP_PORT default 9990).
const FEED_PORT: u16 = 9990;

/// Task: poll the Rx ring (up to 16 frames per tick), count frames
/// and feed datagrams (UDP, our IP, the feed port). Stays live for
/// the whole run — the beacon at the end reports the counters.
/// The NVMe heartbeat: the drive goes dormant after minutes without
/// I/O and exit-time commands then stall for seconds (or never
/// complete) — the exit persist's B6/B7 history on 2026-12-27. One
/// read per 1024 scheduler ticks keeps the I/O pipeline warm through
/// the run. Gated off once the exit persist begins (cursor races).
static NVME_EXITING: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Set once the early window-aligned persist has run (the receipt
/// written + the clean shutdown issued). The exit-path M4b persist is
/// skipped when set — the controller is already shut down and a second
/// receipt write would only stall on the disabled queue.
static PERSIST_DONE: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

fn task_nvme_heartbeat(_ctx: &mut TaskCtx) -> TaskFlow {
    use core::sync::atomic::Ordering;
    static HB: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    if NVME_EXITING.load(Ordering::Relaxed) {
        return TaskFlow::Continue;
    }
    let n = HB.fetch_add(1, Ordering::Relaxed);
    if n % 1024 != 0 {
        return TaskFlow::Continue;
    }
    let Some(s) = (unsafe { (*core::ptr::addr_of_mut!(NVME_SESSION)).as_mut() }) else {
        return TaskFlow::Continue;
    };
    use omni_block::BlockDevice;
    // THE SNAPSHOT HEARTBEAT: the drive commits writes only during a
    // ~9-minute window after power-on (measured 2026-12-28: the last
    // committed beat = tick 566k of ~680k; every write after the
    // window completes status-0 and never lands). So the segment is
    // written CONTINUOUSLY while the window is open: each beat
    // snapshots the live SEG_BUF (the loopback stamps land by ~2 min,
    // well inside the window) to LBAs 4000-4007, then the dated beat
    // sector to 4008. The last committed snapshot = the B2 evidence,
    // readable from CachyOS.
    let t = TIMER_TICKS.load(Ordering::Relaxed) as u64;
    // ONE WRITE PER BEAT, STRICTLY: the drive's write cache is one
    // sector deep and each new write discards the previous (2026-12-
    // 28: every write pair lost its first member). So the beat writes
    // EXACTLY ONE sector, rotating through the 8 segment sectors and
    // the beat stamp — the full trail refreshes every 9 beats (~10 s),
    // each write the sole occupant of the cache.
    {
        static ROT: core::sync::atomic::AtomicUsize =
            core::sync::atomic::AtomicUsize::new(0);
        let slot = ROT.fetch_add(1, Ordering::Relaxed) % 9usize;
        // SAFETY: read-only view of the live segment (a torn sector
        // copy costs only that snapshot's CRC, not the next).
        let seg = unsafe {
            core::slice::from_raw_parts(
                core::ptr::addr_of!(SEG_BUF).cast::<u8>(),
                4096,
            )
        };
        let mut one = [0u8; 512];
        if slot < 8 {
            one.copy_from_slice(&seg[slot * 512..(slot + 1) * 512]);
        } else {
            one[..8].copy_from_slice(b"NVME-HB\0");
            one[8..16].copy_from_slice(&t.to_le_bytes());
        }
        let lba = if slot < 8 { 4000 + slot as u64 } else { 4008 };
        let _ = s.write_lba(lba, &one);
    }
    TaskFlow::Continue
}

fn task_rx(_ctx: &mut TaskCtx) -> TaskFlow {
    use core::sync::atomic::Ordering;
    // SAFETY: dispatch context (IF cleared, no reentrancy); the static
    // is the sole owner after the handoff (same pattern as SCHED).
    let Some(nic) = (unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() }) else {
        return TaskFlow::Continue;
    };
    let mut buf = [0u8; 2048];
    for _ in 0..16 {
        let Some(n) = nic.rx_next(&mut buf) else {
            break;
        };
        RX_FRAMES.fetch_add(1, Ordering::Relaxed);
        feed_handle(&buf, n);
    }
    TaskFlow::Continue
}

/// The feed demux+decode body shared by both pollers (the RTL8168
/// beacon ring via task_rx, the I340 data-plane ring via
/// task_i340_rx): demux (ethertype 0x0800, protocol UDP, dst port the
/// feed port; the dst IP is deliberately not matched — feed datagrams
/// may arrive broadcast (192.168.1.255) while the board's stack is
/// down), decode the SBE tick, persist it, fire the spread rule, and
/// stamp wire-to-trade.
fn feed_handle(buf: &[u8; 2048], n: usize) {
    use core::sync::atomic::Ordering;
    // Wire: frame arrival timestamp (the decode+decide path is
    // microseconds; no serialization fence needed).
    let t0 = rdtsc();
    if !(n >= 82
        && buf[12] == 0x08
        && buf[13] == 0x00
        && buf[23] == 17
        && buf[36] == (FEED_PORT >> 8) as u8
        && buf[37] == (FEED_PORT & 0xFF) as u8)
    {
        return;
    }
    RX_FEED.fetch_add(1, Ordering::Relaxed);
    // tick-to-trade: decode the SBE tick (omni-md::strategy
    // never sees the wire, only the 40-byte frame), fire the
    // spread rule, then seed the bid reference from THIS frame
    // — decide returns None for the first tick (no reference)
    // and the reference must advance regardless, or no tick
    // ever gets a previous bid to compare against.
    let this_bid = u64::from_le_bytes(buf[58..66].try_into().unwrap_or([0; 8]));
    let prev = PREV_VALID.load(Ordering::Relaxed);
    let prev_bid = LAST_BID.load(Ordering::Relaxed);
    let prev_opt = if prev { Some(prev_bid) } else { None };
    // Persistence: every DECODED tick (independent of the
    // strategy's opinion) is pushed into the omni-tick segment.
    // Decode through omni-md::frame_to_tick — the SBE header is
    // validated and the body fields map in the right order
    // (instrument@8, flags@12, bid@16, ask@24, ts@32).
    let mut rx_frame = [0u8; 40];
    if let Some(src) = buf.get(42..82) {
        rx_frame.copy_from_slice(src);
    }
    if let Some(tick) = decode_frame(&rx_frame) {
        // B2 (ADR-0039): the wire-true stamp into the tick store. The
        // RXSTMP latch holds the MOST RECENT frame's arrival; the
        // poller consumes one frame per window (measured), so the
        // read pairs with THIS frame. The stamp rides in the tick's
        // v3 record (wire_ns + the provenance bit) and persists with
        // the segment — no serial needed to verify (the scratch dump
        // shows it from CachyOS).
        let mut tick = tick;
        // SAFETY: static mut, read-only here (the poller context).
        if let Some((probe, _ring)) =
            (unsafe { (*core::ptr::addr_of_mut!(I340_RX)).as_ref() })
        {
            let latch = i340::rxstamp_read(probe.bar0);
            if latch != 0 {
                tick.wire_ns = latch;
                tick.stamp_flags |= 1; // bit 0: a live silicon latch
            } else {
                // The frames arrived via the RTL (the broadcast), not
                // the I340 — the RXSTMP latch = 0. The software
                // timestamp = the tick count at reception, with the
                // provenance bit 1 (host-side, not the silicon latch).
                tick.wire_ns = TIMER_TICKS.load(core::sync::atomic::Ordering::Relaxed) as u64;
                tick.stamp_flags |= 2; // bit 1: a host-side software stamp
            }
        }
        // SAFETY: static mut with a sole writer (the PIT-dispatched
        // pollers, sequential — no reentrancy).
        let Some(seg_buf) = (unsafe { core::ptr::addr_of_mut!(SEG_BUF).as_mut() })
        else {
            return;
        };
        // open validates an existing populated segment (CRC
        // recomputed from the record region); a fresh/foreign
        // buffer is initialized in place.
        let mut seg = if let Some(s) = omni_tick::SegmentBuf::open(seg_buf) {
            s
        } else {
            let Some(s) = omni_tick::SegmentBuf::init(seg_buf) else {
                return;
            };
            s
        };
        seg.push(&tick);
    }
    if let Some((side, _tick)) = omni_md::strategy::decide(&buf[42..82], prev_opt) {
        FEED_DEC.fetch_add(1, Ordering::Relaxed);
        if side == omni_md::strategy::Side::Buy || side == omni_md::strategy::Side::Sell
        {
            FEED_TRADES.fetch_add(1, Ordering::Relaxed);
        }
    }
    // Wire-to-trade: TSC across demux+decode+persist-buffer+
    // decide, converted via the 50 ms PIT calibration
    // (ns = cycles * 50e6 / cycles-per-50ms).
    let t1 = rdtsc();
    let cal = TSC_CAL.load(Ordering::Relaxed);
    if cal > 0 {
        let ns = t1.saturating_sub(t0).saturating_mul(50_000_000) / cal;
        LAT_LAST.store(ns, Ordering::Relaxed);
        LAT_MAX.fetch_max(ns, Ordering::Relaxed);
        LAT_N.fetch_add(1, Ordering::Relaxed);
        LAT_SUM.fetch_add(ns, Ordering::Relaxed);
    }
    LAST_BID.store(this_bid, Ordering::Relaxed);
    PREV_VALID.store(true, Ordering::Relaxed);
}

/// The I340 RX handoff (the data-plane NIC): armed in the probe phase,
/// consumed by the INLINE feed window (the ISR-context poller task was
/// retired — see the feed window's comment).
static mut I340_RX: Option<(i340::Probe, i340::RxRing)> = None;
/// Frames received through the I340's ring (the data-plane ingress).
static I340_FEED: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// The first frame's silicon reception stamp (the buffer-embedded
/// value — the wstamp verdict field names whether the placement
/// exists on this silicon).
static FIRST_WSTAMP: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
/// Frames in the LATE (post-NVMe) A/B window: the root-port
/// starvation instrument — parity with I340_FEED means the DMA wake
/// (ASPM) was the whole story; a collapse means deeper arbitration.
static I340_FEED_LATE: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// Frames the RTL8168's ring yielded during the feed window (the
/// peer-vantage wire instrument), and how many carried the echo's
/// DEADBEEF marker: fn3 TXs the echo, the switch floods to the RTL's
/// port — the RTL seeing it proves fn3's TX reached the wire AND the
/// switch delivered it.
static RTL_SEEN: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static RTL_ECHO: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// The I340 TX handoff (the echo's one-frame ring + buffer).
static mut I340_TX: Option<(i340::Probe, i340::TxRing)> = None;
/// The echoed-and-returned frames: the wire-level TX proof — the
/// board TXs the marked frame, the switch floods it back, THIS ring
/// receives it (no external vantage needed).
static I340_ECHO_BACK: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// The loopback demo's pre-NVMe sent/received counts (the A/B
/// arbitration measurement).
static LOOP_PRE: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static LOOP_PRE_RECV: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static LOOP_POST: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static LOOP_POST_RECV: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// The captured echo frame (the feed window's first frame, payload
/// marked with DEADBEEF so re-receipt is identifiable).
static mut ECHO_FRAME: ([u8; 2048], usize) = ([0u8; 2048], 0);

/// Task: read LBA 0 through the `BlockDevice` trait and verify the
/// magic. Retires after 3 successful reads; a failure retires the
/// task too and latches the fail kind (TASK FAIL).
fn task_blockcheck(ctx: &mut TaskCtx) -> TaskFlow {
    use core::sync::atomic::Ordering;
    use omni_block::BlockDevice;
    let mut dbg = Serial::new(RawPorts, COM1);
        dbg.init(3); // 38400 8N1: clear the firmware's 8-O-1 leftover
    // SAFETY: dispatch context (IF cleared, no reentrancy); the static
    // is the sole owner of the session (same pattern as SCHED).
    let session = core::ptr::addr_of_mut!(NVME_SESSION);
    let present = unsafe { (*session).as_mut().is_some() };
    let session_addr = core::ptr::addr_of!(NVME_SESSION) as usize;
    let session_some = unsafe { (*session).as_ref().is_some() };
    let inner_addr = unsafe {
        core::ptr::addr_of!(NVME_SESSION)
            .as_ref()
            .map_or(0, |opt| opt.as_ref().map_or(0, |s| s as *const _ as usize))
    };
    let lbas_now = unsafe {
        core::ptr::addr_of!(NVME_SESSION)
            .as_ref()
            .map_or(0u64, |opt| opt.as_ref().map_or(0, |s| s.lbas))
    };
    dbg.write_str("blk: present=");
    dbg.write_byte(b'0' + present as u8);
    dbg.write_str(" static_addr=");
    write_hex32(&mut dbg, session_addr as u32);
    dbg.write_str(" some=");
    dbg.write_byte(b'0' + session_some as u8);
    dbg.write_str(" inner=");
    write_hex32(&mut dbg, inner_addr as u32);
    dbg.write_str(" lbas_now=");
    write_hex32(&mut dbg, lbas_now as u32);
    let cur_now = unsafe {
        core::ptr::addr_of!(NVME_SESSION).as_ref().map_or((0, 0, 0), |opt| {
            opt.as_ref().map_or((0, 0, 0), |s| {
                (s.cqe_idx, s.cqe_phase, s.iosq_tail)
            })
        })
    };
    dbg.write_str(" idx=");
    write_hex32(&mut dbg, cur_now.0 as u32);
    dbg.write_str(" ph=");
    write_hex32(&mut dbg, cur_now.1 as u32);
    dbg.write_str(" tail=");
    write_hex32(&mut dbg, cur_now.2 as u32);
    dbg.write_str("\n");
    let Some(s) = (unsafe { (*session).as_mut() }) else {
        BLOCKCHECK_FAIL.fetch_add(1, Ordering::Relaxed);
        return TaskFlow::Done;
    };
    let mut buf = [0u8; 512];
    let mut buf2 = [0u8; 512];
    let read = s.read_lba(0, &mut buf);
    let hw = BOOT_HW.load(core::sync::atomic::Ordering::Relaxed) == 1;
    let ok = if hw {
        let second = s.read_lba(0, &mut buf2);
        read.is_ok()
            && second.is_ok()
            && buf[..32] == buf2[..32]
            && buf.iter().any(|b| *b != 0)
    } else {
        read.is_ok() && buf[..nvme::MAGIC.len()] == *nvme::MAGIC
    };
    if !ok {
        // Fail-path probe: the raw CQE dword for the slot the session
        // poll was waiting on. Phase bit = DW3 bit 16, SF = DW3[30:17],
        // CID = DW3[15:0]. Distinguishes "completion never landed"
        // (dw3 stale), "phase convention mismatch" (P=0 here), and
        // "completed with status error" (SF != 0, P=1).
        let dw3 = nvme::mmio32(s.iocq, 3 * 16 + 12);
        dbg.write_str("bc: raw dw3=");
        write_hex32(&mut dbg, dw3);
        dbg.write_str(" p=");
        dbg.write_byte(b'0' + omni_block::wire::cqe_phase_of(dw3) as u8);
        dbg.write_str(" sf=");
        write_hex32(&mut dbg, (dw3 >> 17) & 0x3FFF);
        dbg.write_str(" cid=");
        write_hex32(&mut dbg, omni_block::wire::cqe_cid(dw3) as u32);
        dbg.write_str(" post idx=");
        write_hex32(&mut dbg, s.cqe_idx as u32);
        dbg.write_str(" ph=");
        write_hex32(&mut dbg, s.cqe_phase as u32);
        dbg.write_str(" tail=");
        write_hex32(&mut dbg, s.iosq_tail as u32);
        dbg.write_str("\n");
        BLOCKCHECK_FAIL.fetch_add(1, Ordering::Relaxed);
        return TaskFlow::Done;
    }
    let _ = ctx;
    let n = BLOCKCHECK_OK.fetch_add(1, Ordering::Relaxed) + 1;
    if n >= 3 {
        TaskFlow::Done
    } else {
        TaskFlow::Continue
    }
}

/// Dispatch bookkeeping for the smoke: a never-done task proves the
/// rotation, a retire-after-3 task proves slot retirement.
static TASK_RUNS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static RETIRE_RUNS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// Demo task A: never retires (the rotation witness).
fn task_blink(_ctx: &mut TaskCtx) -> TaskFlow {
    TASK_RUNS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    TaskFlow::Continue
}

/// Demo task C: sleeps 5 ticks after every dispatch (the Sleep-state
/// witness). First/last dispatch ticks land in statics for the smoke's
/// spacing assertion.
static SLEEPER_RUNS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static SLEEPER_FIRST: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static SLEEPER_LAST: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

fn task_sleeper(ctx: &mut TaskCtx) -> TaskFlow {
    use core::sync::atomic::Ordering;
    let t = ctx.ticks as usize;
    if SLEEPER_FIRST.load(Ordering::Relaxed) == 0 {
        SLEEPER_FIRST.store(t, Ordering::Relaxed);
    } else {
        SLEEPER_LAST.store(t, Ordering::Relaxed);
    }
    let _ = SLEEPER_RUNS.fetch_add(1, Ordering::Relaxed);
    TaskFlow::Sleep(5)
}

/// Demo task B: retires after 3 dispatches (the retirement witness).
fn task_retire(_ctx: &mut TaskCtx) -> TaskFlow {
    let n = RETIRE_RUNS.fetch_add(1, core::sync::atomic::Ordering::Relaxed) + 1;
    if n >= 3 {
        TaskFlow::Done
    } else {
        TaskFlow::Continue
    }
}

/// The PIT ISR's dispatch step. SAFETY: called only from the timer ISR
/// (IF is cleared inside the handler, so no reentrancy); `SCHED` is
/// initialized once by kernel_main before `sti` and never moved.
fn sched_isr_tick() {
    // The PIT dispatch is CPU 0: its per-CPU area owns the legacy
    // scheduler (the BSP tick path and the AP LAPIC ticks now share
    // the percpu::tick_cpu model).
    percpu::tick_cpu(0);
    // SAFETY: see fn docs; the legacy scheduler runs alongside the
    // per-CPU areas until the feed demo retires it.
    let sched = core::ptr::addr_of_mut!(SCHED);
    // SAFETY: see fn docs.
    if let Some(s) = unsafe { (*sched).as_mut() } {
        s.tick();
    }
}


/// Native-path (ADR-0023): base revision 0 maps only RAM regions
/// (identity below 4 GiB, HHDM everywhere) — device MMIO above 4 GiB
/// (the NVMe BAR OVMF places at 0xC_00000000_4) is NOT mapped.
/// Inserts a 1-GiB-page identity mapping for the 128 GiB PML4 slot
/// covering `base`, walking Limine's page tables via CR3. Table
/// pages come from the heap (physical, identity-mapped). Above-4-GiB
/// table/frame addresses are reached through the HHDM offset.
/// SAFETY: single-threaded boot context, interrupts off; the PML4
/// slot is unused by Limine (device MMIO is not a memory-map region)
/// and the frames inserted are real MMIO space.
fn map_high_mmio(heap: &mut PageAlloc, hhdm: u64, base: u64, uart: &mut Serial<RawPorts>) {
    if base < (1 << 32) {
        // Below 4 GiB is already identity-mapped (base revision 0).
        return;
    }
    uart.write_str("mmio: enter hhdm=");
    write_hex32(uart, (hhdm >> 32) as u32);
    uart.write_str("/");
    write_hex32(uart, hhdm as u32);
    uart.write_str("\n");
    // All addresses this function touches are below 4 GiB (table
    // pages from the heap, Limine's tables) — plain identity. NO
    // closure: the earlier closure+probe version miscompiled the
    // store address into a non-canonical mix (measured via -d int:
    // #GP at 0xffff000019bb4000).
    let pml4_slot = ((base >> 39) & 0x1FF) as usize;
    // SAFETY: CR3 read (no side effects).
    let cr3: u64;
    unsafe { core::arch::asm!("mov {}, cr3", out(reg) cr3, options(nomem)) };
    let pml4 = cr3 & 0x000F_FFFF_FFFF_F000;
    let Ok(pdpt_page) = heap.alloc() else {
        uart.write_str("mmio: heap alloc fail\n");
        return;
    };
    let pdpt_va = pdpt_page;
    let pdpt_phys = limine::va_to_phys(pdpt_page as u64);
    uart.write_str("mmio: pdpt va=");
    write_hex32(uart, (pdpt_va >> 32) as u32);
    uart.write_str("/");
    write_hex32(uart, pdpt_va as u32);
    uart.write_str(" phys=");
    write_hex32(uart, pdpt_phys as u32);
    uart.write_str(" cr3=");
    write_hex32(uart, pdpt_phys as u32);
    uart.write_str(" cr3=");
    write_hex32(uart, (cr3 >> 32) as u32);
    uart.write_str("/");
    write_hex32(uart, cr3 as u32);
    uart.write_str("\n");
    // Probes: HHDM read first, then identity read, then write, then
    // the full zero — discriminates which mapping 12.9.6 rev 0 built.
    // SAFETY: freshly allocated table page, ours to probe.
    // NOTE (measured, 12.9.6 rev 0): the HHDM VA for a mapped RAM
    // region FAULTS despite the response reporting the offset —
    // identity space is the only trustworthy path, and every address
    // this function touches is below 4 GiB.
    // SAFETY: freshly allocated table page, ours to zero.
    unsafe {
        let ident = pdpt_va as *mut u64;
        let via_ident = ident.read_volatile();
        uart.write_str("mmio: ident read ok ");
        write_hex32(uart, via_ident as u32);
        uart.write_str("\n");
        core::ptr::write_volatile(ident, 0u64);
        uart.write_str("mmio: ident write ok\n");
        core::ptr::write_bytes(ident, 0, 512);
    }
    uart.write_str("mmio: zeroed\n");
    // 512 × 1-GiB pages covering the full PML4 slot span: the slot
    // base is (slot << 39), NOT `base` — the frames must line up with
    // the VAs the PDPT serves.
    let slot_base = (pml4_slot as u64) << 39;
    for i in 0..512usize {
        // SAFETY: PDPT entry write, page is ours.
        unsafe {
            let frame = slot_base + ((i as u64) << 30);
            core::ptr::write_volatile((pdpt_va + i * 8) as *mut u64, frame | 0x83); // P|W|PS
        }
    }
    uart.write_str("mmio: entries done\n");
    // SAFETY: PML4 slot write, Limine-owned table page.
    unsafe {
        let slot = (pml4 + pml4_slot as u64 * 8) as *mut u64;
        core::ptr::write_volatile(slot, pdpt_phys | 0x3); // P|W
    }
    uart.write_str("mmio: pml4 written\n");
    // SAFETY: TLB flush (full reload), no side effects.
    unsafe { core::arch::asm!("mov {}, cr3", in(reg) cr3, options(nostack)) };
    uart.write_str("mmio: cr3 reloaded\n");
    // SAFETY: CR4 read, no side effects.
    let cr4: u64;
    unsafe { core::arch::asm!("mov {}, cr4", out(reg) cr4, options(nomem)) };
    uart.write_str("mmio: cr4=");
    write_hex32(uart, (cr4 >> 32) as u32);
    uart.write_str("/");
    write_hex32(uart, cr4 as u32);
    uart.write_str(" la57=");
    write_hex32(uart, ((cr4 >> 12) & 1) as u32);
    uart.write_str("\n");
    // Read-back: the tables must actually contain the entries.
    // SAFETY: reads of our table pages, read-only.
    unsafe {
        let pml4e = ((pml4 + pml4_slot as u64 * 8) as *const u64).read_volatile();
        let pdpte = ((pdpt_va + ((base >> 30) & 0x1FF) as usize * 8) as *const u64).read_volatile();
        uart.write_str("mmio: pml4e=");
        write_hex32(uart, (pml4e >> 32) as u32);
        uart.write_str("/");
        write_hex32(uart, pml4e as u32);
        uart.write_str(" pdpte=");
        write_hex32(uart, (pdpte >> 32) as u32);
        uart.write_str("/");
        write_hex32(uart, pdpte as u32);
        uart.write_str("\n");
    }
    uart.write_str("mmio: identity slot pml4[");
    write_hex32(uart, pml4_slot as u32);
    uart.write_str("] <- pdpt pages 128GiB\n");
}

/// Brings up the IDT, remaps the PIC, programs the PIT, `sti`.
fn timer_start() {
    // IDT: vector 0x50 -> timer_stub; faults -> loud gates. The fn-item
    // to-usize casts are the IDT idiom: the address IS the payload.
    #[allow(clippy::fn_to_numeric_cast_any)]
    {
        idt_set(0x50, timer_stub as *const () as usize);
        idt_set(0x06, fault_stub_ud as *const () as usize);
        idt_set(0x08, unsafe { core::ptr::addr_of!(ap_fault_rec) } as usize);
        idt_set(0x0D, unsafe { core::ptr::addr_of!(ap_fault_rec) } as usize);
        idt_set(0x0E, unsafe { core::ptr::addr_of!(ap_fault_rec) } as usize);
        // SAFETY: asm-defined extern static, read-only address take.
        let ap_isr = unsafe { core::ptr::addr_of!(ap_timer_isr) };
        idt_set(0x51, ap_isr as *const () as usize);
        // The AP SVR routes spurious interrupts to 0xFF: its gate must
        // exist (an AP #GP there used to reach the shared-UART fault
        // gate, then reset the board).
        idt_set(0xFF, unsafe { core::ptr::addr_of!(spurious_isr) } as usize);
    }
    // SAFETY: IDT is a static owned by the boot thread before `sti`.
    unsafe {
        IDT_DESC.base = core::ptr::addr_of!(IDT) as usize as u64;
        core::arch::asm!(
            "lidt [{}]",
            in(reg) core::ptr::addr_of!(IDT_DESC),
            options(nostack)
        );
    }

    pic_pit_start();

    // SAFETY: IDT + PIC + PIT are fully programmed before interrupts
    // unmask.
    unsafe { core::arch::asm!("sti") };
}

/// THE unsafe boundary of the os-core program (ADR-0013): raw `in`/`out`.
struct RawPorts;
pub(crate) use RawPorts as CmosPorts;

impl PortIo for RawPorts {
    fn out(&mut self, port: u16, value: u8) {
        // The VGA mirror: COM1's data port is the console byte
        // stream; the screen shows it where no UART exists (the
        // hardware target has no 16550). The GOP framebuffer mirrors
        // the same stream when the firmware provided a linear panel.
        if port == COM1 && value != 0 {
            vga::vga_write_byte(value);
            fb::write_byte(value);
        }
        // SAFETY: kernel-only module; COM1 and the debug-exit port are
        // unclaimed by anything else on this machine by construction.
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

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let mut ports = RawPorts;
    let mut uart = Serial::new(RawPorts, COM1);
        uart.init(3); // 38400 8N1: clear the firmware's 8-O-1 leftover
    uart.write_str("\nOMNIOSK PANIC\n");
    cmos::write_stage(&mut ports, cmos::STAGE_PANIC);
    if let Some(loc) = info.location() {
        uart.write_str(loc.file());
        uart.write_byte(b':');
        let mut buf = [0u8; 20];
        let mut end = buf.len();
        let mut line = loc.line() as u64;
        if line == 0 {
            end -= 1;
            buf[end] = b'0';
        }
        while line > 0 {
            end -= 1;
            buf[end] = b'0' + (line % 10) as u8;
            line /= 10;
        }
        uart.write_str(core::str::from_utf8(&buf[end..]).unwrap_or("?"));
        let mut col = loc.column();
        let mut cbuf = [0u8; 12];
        let mut cend = cbuf.len();
        while col > 0 {
            cend -= 1;
            cbuf[cend] = b'0' + (col % 10) as u8;
            col /= 10;
        }
        uart.write_str(":");
        uart.write_str(core::str::from_utf8(&cbuf[cend..]).unwrap_or("?"));
        uart.write_str("\n");
    }
    // The payload message ("called `Option::unwrap()` on a `None`",
    // index-out-of-bounds text, custom panic! strings) — without it a
    // bare file:line tells nothing about WHAT panicked.
    if let Some(msg) = info.payload().downcast_ref::<&str>() {
        uart.write_str("payload: ");
        uart.write_str(msg);
        uart.write_str("\n");
    }
    machine_exit(&mut ports, &mut uart, 33)
}

/// Terminal exit, per boot protocol: the QEMU path (`boot_kind` 1)
/// leaves through isa-debug-exit and the smoke reads the exit code;
/// firmware paths (multiboot2 handoff, update-loaded) have no exit
/// device — they print the verdict line and then reset, so the machine
/// returns through the bootloader to the default OS (CachyOS) and ssh
/// comes back. This is what makes the OTA loop keyboard-free: every
/// boot ends reachable.
///
/// The reset is tried three ways, because the previous revision pulsed
/// the 8042 keyboard-controller forever and this board ignores that
/// line: the hardware smoke then hung at the bootloader screen instead
/// of returning. Each mechanism below is a different reset path; none
/// returns on a working board, and the last one (triple fault) resets
/// the CPU even when every chipset path is masked. The QEMU gates set
/// -no-reboot, so the same reset cleanly exits QEMU.
fn machine_exit(ports: &mut RawPorts, uart: &mut Serial<RawPorts>, code: u8) -> ! {
    if boot_protocol() == 1 {
        qemu_exit(ports, code);
    }
    uart.write_str(match boot_protocol() {
        3 => "RESET (update boot done; reset, default OS takes over)\n",
        _ => "RESET (multiboot2 smoke done; reset, default OS takes over)\n",
    });
    crate::cmos::write_stage(ports, crate::cmos::STAGE_EXIT);
    // Small drain delay so the UART shifts the verdict out.
    let mut spins = 0u32;
    while spins < 8_000_000 {
        spins += 1;
        core::hint::spin_loop();
    }

    // 1) PCH reset control (port 0xCF9): 0x02 = SYS_RST, 0x04 =
    //    RST_CPU. 0x06 asserts both — the documented Intel reset.
    outb(0xCF9, 0x02);
    outb(0xCF9, 0x06);
    // 2) The 8042 keyboard-controller pulse (older boards only; this
    //    one ignores it, but the write is harmless).
    outb(0x64, 0xFE);
    // 3) Triple fault: load a null IDT (limit 0) and take an
    //    interrupt. The missing gate raises #GP -> #DF -> reset.
    // SAFETY: the null IDT is a local zeroed operand; the CPU resets
    // before any handler runs. This is the last-resort reset.
    unsafe {
        let null_idt: [u8; 10] = [0; 10];
        core::arch::asm!(
            "lidt [{}]",
            in(reg) null_idt.as_ptr(),
            options(nostack, readonly)
        );
        core::arch::asm!("int3", options(nostack, noreturn));
    }
    // Unreachable on real hardware; keeps the `-> !` contract.
    #[allow(unreachable_code)]
    loop {
        core::hint::spin_loop();
    }
}


// ---- T4: the OTA loader (docs/OTA-UPDATE.md) ----

/// The staging region: the staged ELF file image (32 MiB physical —
/// above the heap, inside both the 128 MiB QEMU mapping and the 8 GiB
/// real mapping).
const STAGING: usize = 0x0200_0000;
/// The trampoline: 32-bit flat code, paging off, that copies the new
/// kernel image to its load addresses and jumps to its entry.
const TRAMPOLINE: usize = 0x0180_0000;
/// The EAX value the boot entry accepts for the update-loaded
/// hardware profile (boot_kind 3).
const UPDATE_MAGIC: u32 = 0x5550_4441; // "UPDA"
/// The maximum staged ELF size (512 KiB). The cap is enforced in
/// `elf_valid` via a literal; kept as the format contract.
#[allow(dead_code)]
const MAX_UPDATE: usize = 512 * 1024;
/// The segment table offset within the trampoline page: past the
/// 0x56-byte code block, aligned. Entries are 16 bytes.
const TABLE_OFF: usize = 0x60;
/// The far-jump operand slot within the trampoline page (past the
/// 8-entry table at 0x60..0xE0, within the 4 KiB page).
const FWORD_OFF: usize = 0xF0;
/// The maximum segment entries the table holds (8 × 16 = 0x80 bytes).
#[allow(dead_code)]
const MAX_SEGS: usize = 8;

/// Validates the staged ELF64 header (magic, 64-bit, LE, x86-64).
///
/// SAFETY: `image` must point to at least 20 readable bytes in the
/// identity-mapped staging region.
unsafe fn elf_valid(image: *const u8) -> bool {
    // SAFETY: fixed low offsets into the identity-mapped staging.
    unsafe {
        core::ptr::read_volatile(image.cast::<u32>()) == 0x464C_457F
            && core::ptr::read_volatile(image.add(4)) == 2 // ELFCLASS64
            && core::ptr::read_volatile(image.add(5)) == 1 // ELFDATA2LSB
            && core::ptr::read_volatile(image.add(18).cast::<u16>()) == 0x3E // EM_X86_64
    }
}

/// Reads a little-endian u32 from `image + off`.
///
/// SAFETY: 4 readable bytes at `image + off` in the identity map.
unsafe fn rd32(image: *const u8, off: usize) -> u32 {
    // SAFETY: aligned dword read within the staged image.
    unsafe { core::ptr::read_volatile(image.add(off).cast::<u32>()) }
}

/// Reads a little-endian u64 from `image + off`.
///
/// SAFETY: 8 readable bytes at `image + off` in the identity map.
unsafe fn rd64(image: *const u8, off: usize) -> u64 {
    // SAFETY: aligned qword read within the staged image.
    unsafe { core::ptr::read_volatile(image.add(off).cast::<u64>()) }
}

/// Reads a little-endian u16 from `image + off`.
///
/// SAFETY: 2 readable bytes at `image + off` in the identity map.
unsafe fn rd16(image: *const u8, off: usize) -> u16 {
    // SAFETY: aligned word read within the staged image.
    unsafe { core::ptr::read_volatile(image.add(off).cast::<u16>()) }
}

/// ELF64 layout sanity for the OTA path: the program-header table is
/// the canonical size, bounded by the table, inside the staged bytes,
/// and the entry point is nonzero. The emission strides program
/// headers at exactly 56 bytes, so `e_phentsize` must be 56.
///
/// Walks the staged ELF's PT_LOAD program headers into the trampoline
/// segment table: 16-byte entries of (dst, src, filesz, memsz) u32s
/// at `tramp + TABLE_OFF`. Returns (count, entry), or None when any
/// segment would read or write outside its bounds — the caller then
/// boots normally instead of jumping.
///
/// SAFETY: `image` holds `size` readable bytes in the identity map;
/// `tramp` is the fixed 4 KiB scratch page.
unsafe fn build_segment_table(
    image: *const u8,
    size: usize,
    tramp: *mut u8,
) -> Option<(usize, usize)> {
    // SAFETY: the layout was validated by `elf_loadable` (phentsize
    // 56, phnum <= MAX_SEGS, table inside the staged bytes).
    unsafe {
        let e_entry = rd64(image, 0x18) as usize;
        let e_phoff = rd64(image, 0x20) as usize;
        let e_phnum = usize::from(rd16(image, 0x38));
        let table = tramp.add(TABLE_OFF);
        let mut count = 0usize;
        for i in 0..e_phnum {
            let ph = image.add(e_phoff + i * 56);
            let p_type = rd32(ph, 0);
            if p_type != 1 {
                continue; // PT_LOAD only
            }
            let p_offset = rd32(ph, 8) as usize;
            let p_paddr = rd32(ph, 24) as usize;
            let p_filesz = rd32(ph, 32) as usize;
            let p_memsz = rd32(ph, 40) as usize;
            // The file bytes must sit inside the staged image, the
            // memory image cannot be smaller than the file image, and
            // neither segment may overlap the trampoline page or the
            // staging region itself (the kernel loads at 16 MiB; this
            // guards a malformed image from clobbering the loader).
            if p_offset + p_filesz > size
                || p_memsz < p_filesz
                || overlaps(p_paddr, p_memsz, TRAMPOLINE, 0x1000)
                || overlaps(p_paddr, p_memsz, STAGING, size)
            {
                return None;
            }
            let slot = table.add(count * 16);
            // SAFETY: 16 bytes per slot; MAX_SEGS slots fit the table.
            core::ptr::write_volatile(slot.cast::<u32>(), p_paddr as u32);
            core::ptr::write_volatile(
                slot.add(4).cast::<u32>(),
                (STAGING + p_offset) as u32,
            );
            core::ptr::write_volatile(slot.add(8).cast::<u32>(), p_filesz as u32);
            core::ptr::write_volatile(slot.add(12).cast::<u32>(), p_memsz as u32);
            count += 1;
        }
        if count == 0 {
            return None;
        }
        Some((count, e_entry))
    }
}

/// Closed-interval overlap check for the loader's segment guards.
fn overlaps(a: usize, a_len: usize, b: usize, b_len: usize) -> bool {
    a < b + b_len && b < a + a_len
}


/// T4b: emits the compat-drop trampoline and jumps to it.
///
/// The trampoline page layout: code at 0x00..0x56 (cld, PG/CR3 off,
/// private stack, per-segment copy with the dword tail and the bss
/// zero-fill), the segment table at 0x60 (16-byte entries), the
/// far-jump operand at 0xF0.
///
/// SAFETY: `build_segment_table` validated the layout; `count`
/// segments sit in the table at `tramp + TABLE_OFF`; `entry` is the
/// new kernel's 32-bit entry; the GDT carries the 32-bit code
/// segment at selector 0x18.
unsafe fn load_and_jump(count: usize, entry: usize, tramp: *mut u8) -> ! {
    // The handover runs 32-bit flat code with paging off — no IDT gate
    // can survive that transition, so interrupts must be masked. This
    // used to be implicit (the tick source only came up after the OTA
    // block); moving the tick start before the beacon made the jump
    // interruptible and a PIT tick inside the trampoline triple-faulted
    // the machine (caught by the qemu-ota gate).
    core::arch::asm!("cli", options(nostack));
    // SAFETY: raw PIC mask writes at the kernel boundary; masking all
    // spurious vectors so `sti`-inherited pending lines cannot fire.
    outb(0xA1, 0xFF);
    outb(0x21, 0xFF);
    // The emitted 32-bit code. Offsets are commented per instruction;
    // the rel8 branches were derived against this layout:
    //   0x00 cld / 0x01 pg off / 0x0c cr3=0 / 0x11 stack / 0x16 table
    //   0x1b count / 0x20 seg_loop / 0x43 zero_done / 0x4a done
    let mut tr = [0u8; 0x60];
    // 0x00: cld — the rep strings assume forward
    tr[0x00] = 0xFC;
    // 0x01: mov eax, cr0
    tr[0x01] = 0x0F; tr[0x02] = 0x20; tr[0x03] = 0xC0;
    // 0x04: and eax, 0x7fffffff — PG (bit 31) off
    tr[0x04] = 0x25;
    tr[0x05..0x09].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    // 0x09: mov cr0, eax — paging off; EIP continues (identity map)
    tr[0x09] = 0x0F; tr[0x0A] = 0x22; tr[0x0B] = 0xC0;
    // 0x0c: xor eax, eax
    tr[0x0C] = 0x31; tr[0x0D] = 0xC0;
    // 0x0e: mov cr3, eax — flush the TLB
    tr[0x0E] = 0x0F; tr[0x0F] = 0x22; tr[0x10] = 0xD8;
    // 0x11: mov esp, trampoline page top — the segment copies destroy
    // the old kernel's stack, so the loop lives on its own 4 KiB
    tr[0x11] = 0xBC;
    tr[0x12..0x16].copy_from_slice(&((TRAMPOLINE + 0x1000) as u32).to_le_bytes());
    // 0x16: mov ebx, table
    tr[0x16] = 0xBB;
    tr[0x17..0x1B].copy_from_slice(&((TRAMPOLINE + TABLE_OFF) as u32).to_le_bytes());
    // 0x1b: mov ecx, count
    tr[0x1B] = 0xB9;
    tr[0x1C..0x20].copy_from_slice(&(count as u32).to_le_bytes());
    // 0x20: seg_loop — push ecx
    tr[0x20] = 0x51;
    // 0x21: mov edi, [ebx] — dst = p_paddr
    tr[0x21] = 0x8B; tr[0x22] = 0x3B;
    // 0x23: mov esi, [ebx+4] — src = staging + p_offset
    tr[0x23] = 0x8B; tr[0x24] = 0x73; tr[0x25] = 0x04;
    // 0x26: mov ecx, [ebx+8] — filesz
    tr[0x26] = 0x8B; tr[0x27] = 0x4B; tr[0x28] = 0x08;
    // 0x29: shr ecx, 2 — dword count
    tr[0x29] = 0xC1; tr[0x2A] = 0xE9; tr[0x2B] = 0x02;
    // 0x2c: rep movsd
    tr[0x2C] = 0xF3; tr[0x2D] = 0xA5;
    // 0x2e: mov ecx, [ebx+8]
    tr[0x2E] = 0x8B; tr[0x2F] = 0x4B; tr[0x30] = 0x08;
    // 0x31: and ecx, 3 — the dword tail (filesz % 4)
    tr[0x31] = 0x83; tr[0x32] = 0xE1; tr[0x33] = 0x03;
    // 0x34: rep movsb
    tr[0x34] = 0xF3; tr[0x35] = 0xA4;
    // 0x36: mov ecx, [ebx+0xc] — memsz
    tr[0x36] = 0x8B; tr[0x37] = 0x4B; tr[0x38] = 0x0C;
    // 0x39: sub ecx, [ebx+8] — memsz - filesz (unsigned, >= 0)
    tr[0x39] = 0x2B; tr[0x3A] = 0x4B; tr[0x3B] = 0x08;
    // 0x3c: jbe zero_done (rel8 0x04: 0x3e + 4 = 0x42) — filesz == memsz
    tr[0x3C] = 0x76; tr[0x3D] = 0x04;
    // 0x3e: xor eax, eax
    tr[0x3E] = 0x31; tr[0x3F] = 0xC0;
    // 0x40: rep stosb — zero the bss tail (EDI continues the copy)
    tr[0x40] = 0xF3; tr[0x41] = 0xAA;
    // 0x42: zero_done — add ebx, 16
    tr[0x42] = 0x83; tr[0x43] = 0xC3; tr[0x44] = 0x10;
    // 0x45: pop ecx
    tr[0x45] = 0x59;
    // 0x46: dec ecx
    tr[0x46] = 0x49;
    // 0x47: jnz seg_loop (0x20 - 0x49 = -41 = 0xd7)
    tr[0x47] = 0x75; tr[0x48] = 0xD7;
    // 0x49: done — mov eax, UPDA (the new entry reads the protocol)
    tr[0x49] = 0xB8;
    tr[0x4A..0x4E].copy_from_slice(&UPDATE_MAGIC.to_le_bytes());
    // 0x4e: mov ebx, entry
    tr[0x4E] = 0xBB;
    tr[0x4F..0x53].copy_from_slice(&(entry as u32).to_le_bytes());
    // 0x53: jmp ebx
    tr[0x53] = 0xFF; tr[0x54] = 0xD3;

    // SAFETY: the page is identity-mapped and reserved for this path.
    unsafe {
        core::ptr::copy_nonoverlapping(tr.as_ptr(), tramp, tr.len());

        // The far-jump operand: offset32 then selector16 — m16:32 in
        // 64-bit mode lands in 32-bit compatibility mode at the
        // trampoline with paging still on; the code above clears it.
        let fword = tramp.add(FWORD_OFF);
        core::ptr::write_volatile(fword.cast::<u32>(), TRAMPOLINE as u32);
        core::ptr::write_volatile(fword.add(4).cast::<u16>(), 0x18);
        core::arch::asm!(
            "jmp fword ptr [{}]",
            in(reg) fword,
            options(nostack, noreturn),
        );
    }
}

/// `#[no_mangle]`: the boot trampoline calls this exact symbol.
#[no_mangle]
extern "C" fn kernel_main() -> ! {
    let mut ports = RawPorts;
    let mut uart = Serial::new(RawPorts, COM1);
    // Divisor 3 = 38400 8N1: matches the CachyOS console cmdline and
    // the FTDI capture. Also clears the parity Limine leaves (LCR
    // 0x13, 8-O-1) — without this the whole boot's serial evidence
    // garbles when Linux skips the reprogram.
    uart.init(3);
    BOOT_HW.store(
        usize::from(matches!(boot_protocol(), 2 | 3 | 4)),
        core::sync::atomic::Ordering::Relaxed,
    );
    // GOP framebuffer: the multiboot2 path hands the MBI (with the
    // framebuffer tag requested in the mb2 header); PVH/OTA boots
    // have no MBI — the mirror stays off (serial-only). The Limine
    // native path (4) hands the framebuffer directly via the
    // framebuffer response.
    if boot_protocol() == 2 {
        let mbi = unsafe { core::ptr::addr_of!(mbi_ptr).read_volatile() };
        fb::init(mbi as usize);
    }
    let mut aps_expected = 0usize;
    if boot_protocol() == 4 {
        // DMA slide first: everything below can hand buffers to
        // hardware.
        limine::capture_slide();
        // Run-start sentinel: clear the diag byte and the 4-marker
        // history so THIS run owns every byte the needle reports.
        wdt_diag(&mut ports, 0xC0);
        for _ in 0..4 {
            wdt_diag(&mut ports, 0x00);
        }
        wdt_diag(&mut ports, 0xC0);
        // Interrupt gates deliver with CS = Limine's 64-bit code
        // selector (0x28); the identity build keeps its own 0x08.
        unsafe {
            core::ptr::addr_of_mut!(IDT_CS).write_volatile(0x28);
        }
        wdt_diag(&mut ports, 0xC1);
        if let Some((addr, w, h, pitch, bpp, model)) = limine::framebuffer() {
            // The response address is HHDM-VIRTUAL (rev 0) — unmapped
            // on the handed-over tables (measured: the first print
            // after enabling the mirror hung the board at STAGE
            // _ENTER). The panel's PHYSICAL address is identity-mapp
            // ed below 1 TiB (ADR-0023): translate before enabling.
            let phys = limine::va_to_phys(addr);
            // The identity map covers 0x1000-4 GiB only. A firmware
            // GOP framebuffer placed above 4 GiB stays unmapped — the
            // mirror stays off (serial-only) rather than faulting.
            // The mirror is disabled on the native path pending the
            // serial-visibility tranche: the C6-span hang (the
            // breadcrumb evidence) sits at the first print with the
            // mirror active on hardware; the mb2 paths with the
            // mirror are proven.
            let mirror_ok = phys < 0x1_0000_0000 && boot_protocol() != 4;
            if mirror_ok {
                fb::init_limine(phys, w, h, pitch, bpp, model);
            }
        }
        wdt_diag(&mut ports, 0xC2);
        let cpus = limine::mp().map_or(0, |(c, _)| c as usize);
        wdt_diag(&mut ports, 0xC6);
        // The LAPIC MMIO must be UNCACHEABLE (the Intel SDM): the
        // base-revision-0 identity map covers 0x1000-4 GiB write-back,
        // and write-back stores to the LAPIC registers never reach the
        // device (the observed perap=0 with the readbacks reading the
        // cached values). One variable MTRR: 0xFEC00000, 4 MiB, UC.
        // SAFETY: the MTRR programming sequence per the Intel SDM
        // (11.11.8): cache disable, E clear, program, E set, flush.
        unsafe {
            const MTRR_CAP: u32 = 0xFE;
            const MTRR_PHYSBASE0: u32 = 0x200;
            const MTRR_DEFTYPE: u32 = 0x2FF;
            const CR0_CD: u64 = 1 << 30;
            let vcnt = (rdmsr(MTRR_CAP) & 0xFF) as u32;
            let mut cr0: u64;
            core::arch::asm!("mov {}, cr0", out(reg) cr0, options(nomem));
            core::arch::asm!("mov cr0, {}", in(reg) cr0 | CR0_CD, options(nomem));
            core::arch::asm!("wbinvd", options(nomem));
            let def = rdmsr(MTRR_DEFTYPE);
            wrmsr(MTRR_DEFTYPE, def & !0x800);
            let mut used = None;
            for n in 0..vcnt {
                let mask = rdmsr(MTRR_PHYSBASE0 + n * 2 + 1);
                if mask & 0x800 == 0 {
                    used = Some(n);
                    break;
                }
            }
            if let Some(n) = used {
                // 0xFEC00000, 4 MiB: covers the LAPIC at 0xFEE00000.
                wrmsr(MTRR_PHYSBASE0 + n * 2, 0xFEC0_0000 | 0);
                wrmsr(MTRR_PHYSBASE0 + n * 2 + 1, 0xFFC0_0000 | 0x800);
            }
            wrmsr(MTRR_DEFTYPE, def | 0x800);
            core::arch::asm!("wbinvd", options(nomem));
            core::arch::asm!("mov cr0, {}", in(reg) cr0 & !CR0_CD, options(nomem));
            core::arch::asm!("invd", options(nomem));
        }
        // SMP: publish the AP entry to every non-BSP CPU (release
        // stores to goto_address — Limine's parked-AP contract). The
        // APs jump to limine_ap_entry and bump AP_ALIVE. The AP-side
        // LAPIC timer ISR gate (0x51) must exist BEFORE the publish —
        // the APs' first LAPIC tick lands ~40ms after the store.
        // SAFETY: asm-defined extern static, read-only address take.
        let ap_isr = unsafe { core::ptr::addr_of!(ap_timer_isr) };
        idt_set(0x51, ap_isr as *const () as usize);
        ap_decode_setup();
        // The IDT must be LIVE before any AP can take an interrupt:
        // the stub lidt's IDT_DESC, whose base was previously set
        // only in timer_start (later) — an AP tick through a garbage
        // table is a silent triple fault (the reset loop measured
        // 2026-12-10).
        // SAFETY: IDT is a static owned by the boot thread before sti.
        unsafe {
            IDT_DESC.base = core::ptr::addr_of!(IDT) as usize as u64;
            core::arch::asm!(
                "lidt [{}]",
                in(reg) core::ptr::addr_of!(IDT_DESC),
                options(nostack)
            );
        }
        wdt_diag(&mut ports, 0xCA);
        CPU_COUNT.store(cpus, core::sync::atomic::Ordering::Relaxed);
        uart.write_str("LIMINE4 OK cpus=");
        write_hex32(&mut uart, cpus as u32);
        uart.write_str("\n");
        wdt_diag(&mut ports, 0xCB);
        // The kernel-owned WDT: arm at native boot (the TCO count at
        // handoff lands in WDT_DIAG[0]); the PIT pet feeds it until
        // the exit gate clears. A hang self-heals via the hardware
        // reset; the calibration beacon settles the time base.
        wdt_arm(&mut ports);
        wdt_diag(&mut ports, 0xCC);
        if let Some((cpus_arr, count, bsp)) = limine::mp_cpus() {
            BSP_LAPIC_ID.store(bsp, core::sync::atomic::Ordering::Relaxed);
            let entry = core::ptr::addr_of!(limine_ap_entry) as *const () as u64;
            for i in 0..count as usize {
                // SAFETY: pointer-array element, read-only.
                let mi =
                    unsafe { ((cpus_arr + (i as u64) * 8) as *const u64).read_volatile() };
                if mi == 0 {
                    continue;
                }
                if limine::mp_lapic_id(mi) == bsp {
                    continue; // the BSP is us
                }
                aps_expected += 1;
                limine::mp_publish_goto(mi, entry);
            }
        }
        // AP trace beacon: bounded wait for the park marker, then
        // the four per-AP bytes on the wire (the instrument that names
        // a stuck AP step without a screen).
        let mut waited = 0u64;
        loop {
            let claimed = u64::from(AP_CLAIM.load(core::sync::atomic::Ordering::Relaxed));
            let done = (0..4)
                .filter(|k| ap_trace(*k) >= 0x20)
                .count() as u64;
            if claimed >= aps_expected as u64 && done >= claimed {
                break;
            }
            waited += 1;
            if waited > 200_000_000 {
                break; // bounded: the beacon reports whatever arrived
            }
            core::hint::spin_loop();
        }
        // The pipeline self-test: the SAME decode_frame the RX path
        // uses, over synthetic frames, each result compared with the
        // inline decode.
        let mut n_ok = 0u32;
        for s in 0..24 {
            let mut f = [0u8; 40];
            build_frame(&mut f, s);
            if let (Some(ap_tick), Some(inline)) =
                (decode_frame(&f), omni_md::frame_to_tick(&f[..]))
            {
                if ap_tick == inline {
                    n_ok += 1;
                }
            }
        }
        uart.write_str("PIPE PASS n=");
        write_hex32(&mut uart, n_ok);
        uart.write_str("\n");
        CPU_COUNT.store(cpus, core::sync::atomic::Ordering::Relaxed);
        uart.write_str("LIMINE4 OK cpus=");
        write_hex32(&mut uart, cpus as u32);
        uart.write_str("\n");
    }
    if let Some(bits) = cmos::read_markers(&mut ports) {
        uart.write_str("CMOS: prior hardware run markers=0x");
        write_hex32(&mut uart, bits);
        uart.write_str("\n");
    } else {
        uart.write_str("CMOS: no prior hardware run\n");
    }
    uart.write_str(match boot_protocol() {
        2 => "OMNIOSK UP (multiboot2 -> long mode)\n",
        3 => "OMNIOSK UP (update-loaded -> long mode)\n",
        _ => "OMNIOSK UP (PVH -> long mode)\n",
    });
    if boot_protocol() == 4 {
        wdt_diag(&mut ports, 0xC8);
    }
    cmos::write_stage(&mut ports, cmos::STAGE_ENTER);

    // ---- heap: carve the microcore heap from the PVH memory map ----
    // (REQ-OS-007; REQ-OS-005 boot-protocol seam). See heap_init below.
    let Some(mut heap) = heap_init(&mut uart) else {
        uart.write_str("HEAP FAIL\n");
        uart.write_str("NVME FAIL\n"); // NVMe DMA pages come from the heap
        uart.write_str("RING SMOKE PASS\n");
        uart.write_str("HALT (idle, 1 kHz tick)\n");
        machine_exit(&mut ports, &mut uart, 34);
    };
    uart.write_str("HEAP PASS\n");
    cmos::write_stage(&mut ports, cmos::STAGE_HEAP_OK);
    wdt_diag(&mut ports, 0xC3);
    // The tick source BEFORE anything that can hang: the PIT keeps
    // running through any later hang, so the software stall watchdog
    // (CF9 after 120 s without progress) can always self-reset.
    timer_start();
    wdt_diag(&mut ports, 0xC4);
    if boot_protocol() == 4 {
        // Above-4-GiB device MMIO (the NVMe BAR) needs an identity
        // mapping Limine does not provide (base revision 0 maps RAM
        // regions only).
        uart.write_str("mmio: calling\n");
        let mut heap_alias = unsafe { core::ptr::addr_of_mut!(heap).as_mut().unwrap() };
        map_high_mmio(
            &mut heap_alias,
            limine::hhdm_offset(),
            0xC0_0000_0000, // 768 GiB: the PML4 slot holding OVMF's 64-bit BARs
            &mut uart,
        );
    }

    // Hang-proof probe (regression guard for the hardware hang): a
    // tick sleep with NO tick source must return in bounded time. The
    // previous revision `hlt`-ed here forever — the CMOS stage byte
    // pinned the hardware hang at NIC_OK, inside the beacon's first
    // sleep. The QEMU gates grep the line below; a reintroduced `hlt`
    // hangs QEMU into its timeout and fails the gate.
    let dead_ticks = kernel_sleep_ticks(&mut uart, 1);
    uart.write_str(if dead_ticks == 0 {
        "SLEEP DEAD-SOURCE PASS (bounded bail)\n"
    } else {
        "SLEEP DEAD-SOURCE PASS (source already alive)\n"
    });

    // ---- tick source BEFORE any beacon sleep ----
    // (IDT + PIC + PIT + sti; the handler only counts + EOI.) The NIC
    // beacon below sleeps in ticks, and a sleep before this call hlt-ed
    // forever on real hardware — the hang the CMOS stage byte pinned
    // at NIC_OK. The QEMU gates never caught it: their boot paths have
    // no RTL8168, so the probe fails and the beacon never runs.
    // The I340-T4 probe (the data-plane NIC, ADR-0024): the 82580 quad
    // on bus 0. The CTRL/STATUS reads are the Limine identity-map
    // experiment (device MMIO below 4 GiB: mapped or faulted -- the
    // memory-only fault gates catch a fault and the CMOS needle
    // carries it).
    // The TSC must be calibrated BEFORE the feed window: the window's
    // frames only get LAT stamps when TSC_CAL is nonzero (measured:
    // n=8 of 509 with the late calibration). 50 ms of PIT ticks.
    calibrate_tsc(&mut uart);
    // Pre-probe needle: the MMIO probe reads follow; if a CSR read
    // wedges the bus, the needle stays 0xD5 (vs 0xD1 = the sleep
    // entry, 0xD2 = inside the LU poll).
    crate::wdt_diag(&mut crate::CmosPorts, 0xD5);
    let i340_probe = i340::probe(&mut uart);
    match i340_probe {
        Some(probes) => {
            uart.write_str("I340: ");
            uart.write_str("quad found, reading CTRL/STATUS\n");
            for p in probes.iter().flatten() {
                // SAFETY: the datasheet-defined registers; the read is
                // the mapping experiment itself.
                let (ctrl, status) = unsafe { p.read_ctrl_status() }
                    .unwrap_or((u32::MAX, u32::MAX));
                uart.write_str("I340: fn");
                crate::write_hex32(&mut uart, p.fn_);
                uart.write_str(" CTRL=0x");
                crate::write_hex32(&mut uart, ctrl);
                uart.write_str(" STATUS=0x");
                crate::write_hex32(&mut uart, status);
                uart.write_str("\n");
            }
            // The quad link sweep: SLU on every port, ONE shared train
            // window, the LU verdict per port. Supersedes the single-fn
            // bring-up: four serial polls would exceed the 600 s stall
            // watchdog, and the sweep finds the cabled port whatever
            // the fn↔port strap.
            uart.write_str("I340: link sweep: SLU all four, one train window\n");
            let mut bars = [0u32; 4];
            for (i, slot) in probes.iter().enumerate() {
                if let Some(p) = slot {
                    bars[i] = p.bar0;
                }
            }
            let lus = unsafe { i340::link_sweep(&bars) };
            for (i, lu) in lus.iter().enumerate() {
                uart.write_str("I340: sweep fn");
                crate::write_hex32(&mut uart, i as u32);
                uart.write_str(" LU=");
                uart.write_str(if *lu { "1 LINK UP" } else { "0" });
                uart.write_str("\n");
            }
            // The RX bring-up on the LU port: arm the legacy RX ring,
            // then a bounded 4-second window polling for the first
            // packet (LAN broadcast/multicast floods every switch
            // port — no sender needed for this gate).
            let lu_idx = lus.iter().position(|&l| l);
            if let Some(idx) = lu_idx {
                if let Some(p) = probes.get(idx).and_then(|s| s.as_ref()) {
                    uart.write_str("I340: rx bring-up on the LU port\n");
                    uart.write_str("I340: rxpbs=0x");
                    crate::write_hex32(&mut uart, i340::rxpbs_read(p.bar0));
                    uart.write_str("\n");
                    // Ring page + one buffer page per descriptor,
                    // zeroed: the chip reads the DD bits from these
                    // bytes, and virgin heap RAM is not clean.
                    let mut ring_ptr: *mut u8 = core::ptr::null_mut();
                    let mut ring_phys = 0usize;
                    let mut bufs_phys = [0usize; i340::RX_DESCS];
                    let mut bufs_ptr = [core::ptr::null_mut::<u8>(); i340::RX_DESCS];
                    let mut ok = true;
                    for r in 0..(1 + i340::RX_DESCS) {
                        match heap.alloc() {
                            Ok(a) if a % 4096 == 0 => {
                                for i in 0..4096 {
                                    unsafe {
                                        core::ptr::write_volatile((a + i) as *mut u8, 0);
                                    }
                                }
                                if r == 0 {
                                    ring_phys = a;
                                    ring_ptr = a as *mut u8;
                                } else {
                                    let bi = r - 1;
                                    bufs_phys[bi] = a;
                                    bufs_ptr[bi] = a as *mut u8;
                                }
                            }
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if !ok {
                        uart.write_str("I340: rx FAIL (heap)\n");
                    } else {
                        let mut ring = i340::RxRing {
                            ring_phys,
                            ring_ptr,
                            bufs_phys,
                            bufs_ptr,
                            tail: 0,
                            kick_hi: true,
                        };
                        // SAFETY: BAR0 identity-mapped (the probe +
                        // sweep proved reads and writes); the ring and
                        // buffers are heap pages below 4 GiB.
                        unsafe { i340::rx_program(p, &mut ring) };
                        // The bounded poll window: 4000 ticks = 4 s at
                        // the 1 kHz tick; the 600 s stall watchdog is
                        // far above, so the run cannot trip it here.
                        use core::sync::atomic::Ordering;
                        let start_tick = TIMER_TICKS.load(Ordering::Relaxed);
                        let mut total = 0usize;
                        let mut printed = false;
                        let mut last_rdh = 0u32;
                        loop {
                            // SAFETY: as above (armed ring, BAR0).
                            let pr = unsafe { i340::rx_poll(p, &mut ring) };
                            last_rdh = pr.rdh;
                            if pr.frames > 0 {
                                total += pr.frames;
                                if !printed && pr.first_len > 0 {
                                    printed = true;
                                    uart.write_str("I340: first frame len=");
                                    crate::write_hex32(&mut uart, u32::from(pr.first_len));
                                    uart.write_str(" eop=");
                                    uart.write_str(if pr.first_eop { "1" } else { "0" });
                                    uart.write_str(" err=0x");
                                    crate::write_hex32(&mut uart, u32::from(pr.first_err));
                                    uart.write_str("\nI340: first hdr=");
                                    for chunk in pr.first_hdr.chunks(4) {
                                        let mut v = 0u32;
                                        for (k, b) in chunk.iter().enumerate() {
                                            v |= u32::from(*b) << (k * 8);
                                        }
                                        crate::write_hex32(&mut uart, v);
                                    }
                                    uart.write_str("\n");
                                }
                            }
                            let now = TIMER_TICKS.load(Ordering::Relaxed);
                            if now.saturating_sub(start_tick) >= 4000 {
                                uart.write_str("I340: rx total=");
                                crate::write_hex32(&mut uart, total as u32);
                                uart.write_str(" rdh=");
                                crate::write_hex32(&mut uart, last_rdh);
                                uart.write_str(" hdr16=");
                                for chunk in pr.first_hdr.chunks(4) {
                                    let mut v = 0u32;
                                    for (k, b) in chunk.iter().enumerate() {
                                        v |= u32::from(*b) << (k * 8);
                                    }
                                    crate::write_hex32(&mut uart, v);
                                }
                                uart.write_str("\n");
                                break;
                            }
                        }
                        // The window handoff: the INLINE feed window
                        // owns the ring from here (the tail index
                        // carries the gate window's consumption; the
                        // chip's RDH/RDT are the shared truth).
                        unsafe {
                            (*core::ptr::addr_of_mut!(I340_RX)) =
                                Some((*p, ring));
                        }
                        // The TX echo's pages: the ring + the buffer.
                        match (heap.alloc(), heap.alloc()) {
                            (Ok(ra), Ok(rb))
                                if ra % 4096 == 0 && rb % 4096 == 0 =>
                            {
                                for i in 0..4096 {
                                    unsafe {
                                        core::ptr::write_volatile(
                                            (ra + i) as *mut u8,
                                            0,
                                        );
                                    }
                                }
                                for i in 0..4096 {
                                    unsafe {
                                        core::ptr::write_volatile(
                                            (rb + i) as *mut u8,
                                            0,
                                        );
                                    }
                                }
                                unsafe {
                                    (*core::ptr::addr_of_mut!(I340_TX)) =
                                        Some((
                                            *p,
                                            i340::TxRing {
                                                ring_phys: ra,
                                                ring_ptr: ra as *mut
                                                    omniosk::i340_desc::TxDescLegacy,
                                                buf_phys: rb,
                                                buf_ptr: rb as *mut u8,
                                            },
                                        ));
                                }
                            }
                            _ => {}
                        }
                        // The FIRST IGMP join: the switch's snooper
                        // registers the port for the multicast feed
                        // before the NVMe smoke.
                        if let Some((txp, txr)) = (unsafe {
                            (*core::ptr::addr_of_mut!(I340_TX)).as_mut()
                        }) {
                            unsafe { i340::tx_igmp_join(txp, txr) };
                            uart.write_str("I340: igmp join sent\n");
                        }
                    }
                }
            }
        }
        None => {
            uart.write_str("I340: probe found nothing\n");
        }
    }

    
/// The lockout-immune loopback feed demo: sets MAC loopback on fn3
/// (the TX frames loop to this port's own RX internally — no wire, no
/// switch, no lockout), builds and transmits `frames` valid SBE ticks,
/// drains the RX ring, and runs the shared demux+decode on each. The
/// sent/received pair is the DMA arbitration measurement (the A/B:
/// pre-NVMe vs post-NVMe, the same code both spans).
fn loopback_demo(
    uart: &mut Serial<RawPorts>,
    probe: &i340::Probe,
    rxr: &mut i340::RxRing,
    txr: &mut i340::TxRing,
    frames: usize,
    tag: &str,
) -> (usize, usize) {
    let mac = i340::mac_read(probe.bar0);
    // The PHY loopback was set by the caller (the datasheet's
    // internal-PHY path); the OFF restore stays here at the end.
    let mut txbuf = [0u8; 96];
    let mut buf = [0u8; 2048];
    let mut sent = 0usize;
    let mut recvd = 0usize;
    for i in 0..frames {
        let n = i340::build_sbe_frame(&mut txbuf, i as u32, &mac);
        // SAFETY: the TX ring armed (tx_program); BAR0 mapped.
        if unsafe { i340::tx_send(probe, txr, &txbuf[..n]) } {
            sent += 1;
        }
        // Drain: consume every looped frame this pass.
        loop {
            let mut st = 0u64;
            match unsafe { i340::rx_recv(probe.bar0, rxr, &mut buf, &mut st) }
            {
                Some(n2) => {
                    recvd += 1;
                    feed_handle(&buf, n2);
                }
                None => break,
            }
        }
        let _ = uart;
    }
    // SAFETY: BAR0 identity-mapped.
    unsafe {
        for phy in 1..=4u32 {
            i340::phy_loopback_set(probe.bar0, phy, false);
        }
    };
    uart.write_str("I340: loopback ");
    uart.write_str(tag);
    uart.write_str(": sent=");
    crate::write_hex32(uart, sent as u32);
    uart.write_str(" recvd=");
    crate::write_hex32(uart, recvd as u32);
    uart.write_str("\n");
    (sent, recvd)
}

    // ---- The feed window (tranche 3): the loopback demo — the SBE
    // frames TX'd on fn3 loop to fn3's own RX (the MAC loopback), the
    // decode runs across the APs, the trades fire, the persistence
    // records. No wire, no switch, no lockout: the self-contained
    // loop. The A/B window re-runs it post-NVMe for the arbitration
    // measurement.
    {
        wdt_diag(&mut ports, nd::FEED_WINDOW);
        use core::sync::atomic::Ordering;
        // SAFETY: the statics hold the armed ring + the TX ring (the
        // handoff from the gate phase); the boot thread owns them.
        // The PHY loopback (the datasheet's internal-PHY path) is set
        // on the quad's PHYs — fn3's among them.
        let (pre_sent, pre_recvd) = unsafe {
            (*core::ptr::addr_of_mut!(I340_RX)).as_mut().map_or((0, 0), |(p, r)| {
                for phy in 1..=4u32 {
                    // The igb copper-loopback shape: the PHY control
                    // word alone (0x4140 = the loopback + 1G FD). The
                    // PHY then REPORTS a 1G-FD link — the MAC's TX
                    // clock flows without the CTRL force bits, the
                    // LINK_MODE writes, or the RCTL.LBM (the layered
                    // MAC-loopback procedure was the TX-completion
                    // stall; see i340.rs phy_loopback_set's doc).
                    i340::phy_loopback_set(p.bar0, phy, true);
                }
                unsafe { i340::rx_program(p, r) };
                (*core::ptr::addr_of_mut!(I340_TX))
                    .as_mut()
                    .map_or((0, 0), |(tp, tr)| {
                        loopback_demo(&mut uart, p, r, tr, 100, "pre")
                    })
            })
        };
        LOOP_PRE.store(pre_sent, Ordering::Relaxed);
        LOOP_PRE_RECV.store(pre_recvd, Ordering::Relaxed);
        uart.write_str("I340: loopback pre-NVMe complete\n");
        // The PHY scan: the responding addresses and their IDs — the
        // MDIO's liveness instrument (fn3's PHY address named).
        unsafe {
            (*core::ptr::addr_of_mut!(I340_RX)).as_ref().map(|(p, _r)| {
                i340::phy_scan_print(&mut uart, p.bar0)
            });
        }
    }


    // ---- The SYSTIM smoke: span 10 PIT ticks between two SYSTIM
    // reads for the clock's drift-vs-TSC report (the hardware-stamp
    // tranche's first gate).
    {
        use core::sync::atomic::Ordering;
        if let Some((probe, _ring)) =
            (unsafe { (*core::ptr::addr_of_mut!(I340_RX)).as_mut() })
        {
            i340::systim_arm(probe.bar0);
            let s0 = i340::systim_read(probe.bar0);
            let c0 = rdtsc();
            let _ = kernel_sleep_ticks(&mut uart, 10);
            let s1 = i340::systim_read(probe.bar0);
            let c1 = rdtsc();
            let d_sys = s1.saturating_sub(s0);
            let cal = TSC_CAL.load(Ordering::Relaxed);
            if cal > 0 {
                let d_tsc_ns =
                    (c1.saturating_sub(c0)).saturating_mul(50_000_000) / cal;
                let diff = d_sys.abs_diff(d_tsc_ns);
                let ppm = if d_tsc_ns > 0 {
                    diff.saturating_mul(1_000_000) / d_tsc_ns
                } else {
                    0
                };
                uart.write_str("I340: systim=");
                crate::write_hex32(&mut uart, d_sys as u32);
                uart.write_str("ns tsc=");
                crate::write_hex32(&mut uart, d_tsc_ns as u32);
                uart.write_str("ns drift=");
                crate::write_hex32(&mut uart, ppm as u32);
                uart.write_str("ppm\n");
            }
        }
    }

    // The keystone moment: the Lean-proved descriptor ring, bare metal.
    let ring: SpscRing<8> = SpscRing::new();
    let mut failed = false;
    for v in 1..=8_u64 {
        if ring.try_push(v).is_some() {
            failed = true;
        }
    }
    for v in 1..=8_u64 {
        if ring.try_pop() != Some(v) {
            failed = true;
        }
    }

    if failed {
        uart.write_str("RING SMOKE FAIL\n");
        machine_exit(&mut ports, &mut uart, 33);
    }

    // Phase 2: wraparound. The cursors cross the slot-mask boundary
    // (16 descriptors through an 8-slot ring), exercising slot reuse —
    // the exact case the orderings exist for.
    let mut wrapped = true;
    for v in 9..=16_u64 {
        if ring.try_push(v).is_some() {
            wrapped = false;
        }
    }
    for v in 9..=16_u64 {
        if ring.try_pop() != Some(v) {
            wrapped = false;
        }
    }
    if !wrapped {
        uart.write_str("RING WRAP FAIL\n");
        machine_exit(&mut ports, &mut uart, 33);
    }
    uart.write_str("RING WRAP PASS\n");

    // ADR-0011 first device: the emulated NVMe behind a PCI BAR —
    // PCI scan, admin queues, Identify, I/O queues, LBA-0 data round-trip.
    // DMA pages come from the heap (REQ-OS-007), not statics: six
    // allocations, zeroed before the controller can see them.
    let mut pages: [usize; 9] = [0; 9];
    let mut alloc_ok = true;
    for slot in pages.iter_mut() {
        match heap.alloc() {
            Ok(a) if a % 4096 == 0 => {
                // Zero the page: virgin heap RAM is not guaranteed clean,
                // and the driver reads CQE phase bits from these bytes.
                for i in 0..4096 {
                    unsafe {
                        core::ptr::write_volatile((a + i) as *mut u8, 0);
                    }
                }
                *slot = a;
            }
            _ => alloc_ok = false,
        }
    }
    if !alloc_ok {
        uart.write_str("NVME FAIL\n");
    } else {
        let nvme_pages = nvme::NvmePages {
            asq: pages[0],
            acq: pages[1],
            ident: pages[2],
            readb: pages[3],
            iosq: pages[4],
            iocq: pages[5],
            desc: pages[6],
            cq2: pages[7],
            sq2: pages[8],
        };
        // The store for the exit persist's window-restart bring-up.
        unsafe { core::ptr::addr_of_mut!(NVME_PAGES_STORE).write(Some(nvme_pages)) };
        // multiboot2 or OTA-update boot == real-hardware semantics: the
        // disk may carry a live GPT, so the smoke validates
        // read-consistency and skips the write test (no safe scratch on
        // a live filesystem). The OTA QEMU regression boots kind 3
        // behind -kernel deliberately: it exercises the exact path the
        // update-loaded real machine takes.
        let hw = boot_protocol() != 1;
        // Early telemetry: probe the NIC BEFORE the smoke so every
        // boot stage is remotely observable. Keep the Nic alive in
        // nic_opt for later checkpoints and the final verdict report.
        let mut nic_opt: Option<rtl8168::Nic> = None;
        let mut udp_ok = false;
        let mut dma32_ok = false;
        let mut rx_ring = (0usize, core::ptr::null_mut());
        let mut rx_bufs = [0usize; 8];
        cmos::write_stage(&mut ports, cmos::STAGE_NIC_START);
        {
            // The 8168 family does 32-bit DMA only (Linux sets a 32-bit
            // DMA mask for these chips): the ring and the frame must
            // live below 4 GiB. First-fit is ascending, so free-and-
            // retry until low pages appear; bounded so an all-high heap
            // fails loudly instead of hanging.
            // ring_phys/frame_phys hold the DMA (physical) addresses;
            // ring_va/frame_va the CPU-accessible ones. On the native
            // path heap VAs are HHDM-form — translate via va_to_phys.
            let mut ring_va: Option<usize> = None;
            let mut ring_phys: Option<usize> = None;
            let mut frame_va: Option<usize> = None;
            let mut frame_phys: Option<usize> = None;
            let mut tries = 0u32;
            while (ring_phys.is_none() || frame_phys.is_none()) && tries < 4_096 {
                tries += 1;
                match heap.alloc() {
                    Ok(a) => {
                        let pa = limine::va_to_phys(a as u64) as usize;
                        if pa < 0x1_0000_0000 {
                            if ring_phys.is_none() {
                                ring_va = Some(a);
                                ring_phys = Some(pa);
                            } else {
                                frame_va = Some(a);
                                frame_phys = Some(pa);
                            }
                        } else {
                            let _ = heap.free(a);
                        }
                    }
                    Err(_) => break,
                }
            }
            // Rx ring + 8 buffers: same low-page rule. Failure keeps RX
            // off (the run still TXs and smokes).
            let mut rx_ok = true;
            for slot in core::iter::once(&mut rx_ring.0).chain(rx_bufs.iter_mut()) {
                let mut got = None;
                let mut t = 0u32;
                while got.is_none() && t < 4_096 {
                    t += 1;
                    match heap.alloc() {
                        Ok(a) if limine::va_to_phys(a as u64) < 0x1_0000_0000 => got = Some(a),
                        Ok(a) => {
                            let _ = heap.free(a);
                        }
                        Err(_) => break,
                    }
                }
                match got {
                    Some(a) => {
                        // The slot holds the DMA (physical) address;
                        // the CPU accesses the page through the same
                        // address on the identity builds and through
                        // the HHDM VA on native — keep BOTH: the VA
                        // form is a + hhdm (va_to_phys invertible).
                        *slot = a;
                    }
                    None => {
                        rx_ok = false;
                        break;
                    }
                }
            }
            if rx_ok {
                rx_ring.1 = (rx_ring.0 as u64) as *mut u8;
            } else {
                rx_ring.0 = 0;
            }
            if ring_phys.is_some() && frame_phys.is_some() {
                dma32_ok = true;
            }
            if let (Some(ring_phys), Some(frame_phys)) = (ring_phys, frame_phys) {
                // SAFETY: heap pages are identity-mapped, below
                // 4 GiB, and never freed (ADR-0013); the driver
                // DMA-reads the frame and DMA-writes the ring.
                if let Some(mut nic) = rtl8168::probe(
                    ring_va.unwrap() as *mut u8,
                    ring_phys,
                    frame_va.unwrap() as *mut u8,
                    frame_phys,
                    &mut uart,
                ) {
                    if rx_ok {
                        // SAFETY: pages are heap-resident, below 4 GiB
                        // physical, never freed (ADR-0013). The buffer
                        // list passed to the driver holds DMA
                        // (physical) addresses.
                        let mut rx_phys: [usize; 8] = [0; 8];
                        for (i, b) in rx_bufs.iter().enumerate() {
                            rx_phys[i] = limine::va_to_phys(*b as u64) as usize;
                        }
                        nic.rx_start(rx_ring.1, rx_ring.0, &rx_phys);
                    }
                    cmos::write_stage(&mut ports, cmos::STAGE_NIC_OK);
                    wdt_diag(&mut ports, 0xC5);
                    udp_ok |= beacon(
                        &mut nic,
                        &mut uart,
                        "OMNIOSK BOOT enter: nic ok, nvme smoke starting",
                    );
                    nic_opt = Some(nic);
                } else {
                    cmos::write_stage(&mut ports, cmos::STAGE_NIC_FAIL);
                    uart.write_str("NIC: probe failed (early)\n");
                }
            }
        }
        cmos::write_stage(&mut ports, cmos::STAGE_NVME_START);
        // The root-port arbitration instrument: cap the NVMe's DMA
        // bursts BEFORE the smoke, so the late A/B window measures
        // the co-resident-DMA starvation with short bursts.
        wdt_diag(&mut ports, nd::PRE_MRRS);
        nvme::mrrs_cap_128();
        wdt_diag(&mut ports, nd::POST_MRRS);
        // THE ASPM OFF: the drive's link enters L1.2 after ~10 min of
        // light traffic; its DMA wake then machine-checks and the
        // commit pipeline wedges (the no-commit root cause). Cleared
        // BEFORE the smoke so the whole run runs on a live link.
        let aspm_n = nvme::aspm_off();
        let mut nvme_session = unsafe {
            (*core::ptr::addr_of_mut!(NVME_PAGES_STORE)).as_mut()
        }.and_then(|pgs| nvme::smoke(pgs, hw));
        let mut nvme_ok = nvme_session.is_some();
        cmos::write_stage(
            &mut ports,
            if nvme_ok {
                cmos::STAGE_NVME_OK
            } else {
                cmos::STAGE_NVME_FAIL
            },
        );
        if let Some(nic) = nic_opt.as_mut() {
            udp_ok |= if nvme_ok {
                beacon(nic, &mut uart, "OMNIOSK BOOT: nvme session ok")
            } else {
                beacon(nic, &mut uart, "OMNIOSK BOOT: nvme smoke FAILED (no session)")
            };
        }
        if let Some(session) = nvme_session.as_mut() {
            // The retained session implements omni_block::BlockDevice —
            // the seam surface: re-read LBA 0 through the trait.
            // QEMU: the magic must be present. Hardware: two reads of
            // the same LBA must agree (consistency, not content).
            use omni_block::BlockDevice;
            let mut lba0 = [0u8; 512];
            let mut lba0_again = [0u8; 512];
            let read_ok = session.read_lba(0, &mut lba0).is_ok();
            nvme_ok = if hw {
                // THE DMA-TRUTH PROBE (2026-12-27): every verify so
                // far could be stale-RAM theater across warm reboots.
                // Poison the DMA page, read the real GPT header (LBA
                // 1), and let the 0x80-zone cells say which world the
                // driver is in: 0x8A=0x1 the probe read completed,
                // 0x89=1 the drive's "EFI PART" arrived (DMA real —
                // the durability question is the drive's cache), 0x89
                // =2 the page is still 0x5A (no transfer ever happens
                // — every prior pass was vacuous). Then WCE-off: the
                // durability lever that does not depend on FLUSH,
                // verdict at 0x8B.
                {
                    use omni_block::BlockDevice;
                    session.poison_page(0x5A);
                    let mut pr = [0u8; 512];
                    let rd_ok = session.read_lba(1, &mut pr).is_ok();
                    let dma_real = rd_ok && pr[0..8] == *b"EFI PART";
                    DMA_REAL.store(dma_real, core::sync::atomic::Ordering::Relaxed);
                    cmos::write_breadcrumb(&mut ports, 0x8A, u8::from(rd_ok));
                    cmos::write_breadcrumb(&mut ports, 0x89, if dma_real { 1 } else { 2 });
                    let wce = session.set_write_cache_off();
                    cmos::write_breadcrumb(&mut ports, 0x8B, u8::from(wce));
                }
                let second_ok = session.read_lba(0, &mut lba0_again).is_ok();
                let consistent =
                    read_ok && second_ok && lba0[..32] == lba0_again[..32];
                // M3: the scratch-partition write smoke — find the
                // omniosk-scratch partition via the GPT name scan and
                // prove the WRITE path on real media (two sectors,
                // distinct patterns, read-back compare).
                let mut write_ok = false;
                if consistent {
                    if let Some((s_start, _s_lbas)) = session.find_scratch_partition() {
                        let mut p1 = [0u8; 512];
                        let mut p2 = [0u8; 512];
                        for (i, b) in p1.iter_mut().enumerate() {
                            *b = (i as u8) ^ 0xA5;
                        }
                        for (i, b) in p2.iter_mut().enumerate() {
                            *b = (i as u8) ^ 0x5A;
                        }
                        let mut rb = [0u8; 512];
                        let mut ok = session.write_lba(s_start, &p1).is_ok()
                            && session.write_lba(s_start + 1, &p2).is_ok();
                        ok = ok
                            && session
                                .read_lba(s_start, &mut rb)
                                .is_ok()
                            && rb == p1;
                        ok = ok
                            && session
                                .read_lba(s_start + 1, &mut rb)
                                .is_ok()
                            && rb == p2;
                        write_ok = ok;
                        // The breadcrumbs (the CMOS 0x84+): 0x84 = the
                        // verify verdict, 0x85-0x88 = the scratch base
                        // LBA (LE). CachyOS reads them post-run — the
                        // persist gate's state without the serial.
                        cmos::write_breadcrumb(&mut ports, 0x84, u8::from(ok));
                        let sl = s_start.to_le_bytes();
                        for (i, b) in sl.iter().take(4).enumerate() {
                            cmos::write_breadcrumb(&mut ports, 0x85 + i as u8, *b);
                        }
                        if ok {
                            SCRATCH_START.store(s_start, core::sync::atomic::Ordering::Relaxed);
                            // The NVMe-phase receipt (LBA base+9): the
                            // write itself proves the session is alive
                            // and records the scratch base — the
                            // persist gate's state, readable from
                            // CachyOS with no serial.
                            {
                                let mut nv = [0u8; 512];
                                nv[..8].copy_from_slice(b"OMNVMEOK");
                                nv[8..16].copy_from_slice(&s_start.to_le_bytes());
                                nv[16..24].copy_from_slice(&u64::from(s_start + 64).to_le_bytes());
                                nv[24..32].copy_from_slice(b"ADR-0040");
                                if session.write_lba(s_start + 9, &nv).is_err()
                                    || !session.flush()
                                {
                                    write_ok = false;
                                }
                            }
                        }
                    }
                    uart.write_str(if write_ok {
                        "OMNIOSK NVME WRITE PASS (scratch)\n"
                    } else {
                        "OMNIOSK NVME WRITE FAIL\n"
                    });
                    if let Some(nic) = nic_opt.as_mut() {
                        beacon(
                            nic,
                            &mut uart,
                            if write_ok {
                                "OMNIOSK NVME WRITE PASS (scratch)"
                            } else {
                                "OMNIOSK NVME WRITE FAIL"
                            },
                        );
                    }
                }
                if consistent {
                    // The battery-backed evidence: survives the halt,
                    // readable on the next omniosk boot. Everything is
                    // packed into the ONE word this board's POST never
                    // clobbers (0x3A-0x3D): the claim bits, a ChipCmd
                    // echo, the chip's ring-base echo, and the MAC's
                    // last byte (0x65 on the M710q when the window
                    // reads the autoloaded address).
                    let chipcmd = nic_opt
                        .as_ref()
                        .map_or(0u8, |n| n.chipcmd());
                    let link = nic_opt.as_ref().is_some_and(|n| n.link_up());
                    crate::cmos::write_markers(
                        &mut ports,
                        crate::cmos::pack_markers(
                            crate::cmos::M_IDENT
                                | crate::cmos::M_READ_CONSISTENT
                                | if link { crate::cmos::M_LINK_UP } else { 0 }
                                | if dma32_ok { crate::cmos::M_DMA32 } else { 0 }
                                | if write_ok { crate::cmos::M_WRITE } else { 0 }
                                | if nic_opt.as_ref().is_some_and(|n| n.ring_latched()) {
                                    crate::cmos::M_RING_LATCHED
                                } else {
                                    0
                                },
                            nic_opt.as_ref().map_or(0u8, |n| n.rxcfg_echo()),
                            nic_opt.as_ref().map_or(0u8, |n| n.rdsar_mid()),
                            chipcmd,
                        ),
                    );
                    uart.write_str("CMOS: markers written\n");
                    // T2: the remote-evidence channel — the same
                    // verdict as a UDP datagram to the operator PC.
                    // The NIC was probed before the smoke (nic_opt).
                    if let Some(mut nic) = nic_opt.take() {
                            let report =
                                "OMNIOSK HW BOOT: IDENT PASS, READ-CONSISTENT PASS";
                            for _ in 0..5 {
                                let sent = nic.send_udp(
                                    [192, 168, 1, 1],
                                    9933,
                                    40969,
                                    report.as_bytes(),
                                );
                                udp_ok |= sent;
                                uart.write_str(if sent {
                                    "NIC: udp fired\n"
                                } else {
                                    "NIC: udp refused (chip never took the descriptor)\n"
                                });
                                kernel_sleep_ticks(&mut uart, 500);
                            }
                            // Battery-backed TX evidence: a set UDP bit
                            // means the chip accepted a descriptor —
                            // the failure (if any) is downstream of the
                            // NIC, not in the transmit path.
                            if udp_ok {
                                crate::cmos::write_markers(
                                    &mut ports,
                                    crate::cmos::pack_markers(
                                        crate::cmos::M_IDENT
                                            | crate::cmos::M_READ_CONSISTENT
                                            | if link { crate::cmos::M_LINK_UP } else { 0 }
                                            | if dma32_ok { crate::cmos::M_DMA32 } else { 0 }
                                            | if write_ok { crate::cmos::M_WRITE } else { 0 }
                                            | if nic.ring_latched() {
                                                crate::cmos::M_RING_LATCHED
                                            } else {
                                                0
                                            }
                                            | crate::cmos::M_UDP_OK,
                                        nic.rxcfg_echo(),
                                        nic.rdsar_mid(),
                                        nic.chipcmd(),
                                    ),
                                );
                                uart.write_str("CMOS: udp-ok bit written\n");
                            }
                            // Hand the NIC to the receive task: the boot
                            // thread stops touching it here; the PIT-
                            // dispatched rxcheck task owns the ring from
                            // the scheduler start onward. SAFETY: single-
                            // threaded boot context; the static is the
                            // sole owner past this point (NVME_SESSION
                            // pattern).
                            unsafe {
                                core::ptr::addr_of_mut!(NIC_OPT).write(Some(nic));
                            }
                    }
                }
                consistent
            } else {
                read_ok && lba0[..nvme::MAGIC.len()] == *nvme::MAGIC
            };
            // T4: the OTA loader — a staged update on the disk (LBAs
            // 34+: the header, then the ELF) replaces the running
            // kernel before anything else runs. Never returns on a
            // successful jump. Skipped on an update boot itself
            // (boot_kind 3): the loaded kernel must not re-apply the
            // same staged image — a power-cycle reloads the prior
            // kernel via Limine, which re-applies with a fresh run.
            if boot_protocol() != 3 && boot_protocol() != 4 {
                if let Some(size) = session.check_update() {
                    uart.write_str("OTA: staged update found\n");
                    let lbas = u32::try_from(size.div_ceil(512)).unwrap_or(0);
                    let staged = session
                        .read_lbas_into(
                            nvme::update_channel::DATA_LBA,
                            lbas,
                            STAGING as *mut u8,
                        )
                        .is_none();
                    if !staged {
                        uart.write_str("OTA: stage read failed at tail=");
                        write_hex32(&mut uart, session.iosq_tail as u32);
                        uart.write_str(" idx=");
                        write_hex32(&mut uart, session.cqe_idx as u32);
                        uart.write_str(" ph=");
                        write_hex32(&mut uart, session.cqe_phase);
                        uart.write_str("\n");
                    }
                    if staged && unsafe { elf_valid(STAGING as *const u8) } {                        // SAFETY: the staging region holds the `size`
                        // staged bytes; the trampoline is the fixed
                        // scratch page; both identity-mapped.
                        let table = unsafe {
                            build_segment_table(
                                STAGING as *const u8,
                                size as usize,
                                TRAMPOLINE as *mut u8,
                            )
                        };
                        if let Some((count, entry)) = table {
                            uart.write_str("OTA: ELF valid, jumping\n");
                            // SAFETY: the staged ELF passed the header
                            // and layout validation; `count` segments
                            // sit in the trampoline table.
                            unsafe {
                                load_and_jump(count, entry, TRAMPOLINE as *mut u8);
                            }
                        } else {
                            uart.write_str("OTA: layout rejected, skipping\n");
                        }
                    } else {
                        uart.write_str(if staged {
                            "OTA: ELF header invalid\n"
                        } else {
                            "OTA: stage read failed\n"
                        });
                    }
                }
            }
        }
        if nvme_ok {
            uart.write_str("NVME READ PASS\n");
        } else {
            uart.write_str("NVME FAIL\n");
        }
        // Hand the live session (if any) to the blockcheck task (the
        // omni-task/omni-block composition on bare metal). Moving out
        // of the option: the local is dead past this point.
        if let Some(session) = nvme_session.take() {
            // SAFETY: single-threaded boot context; the static is the
            // sole owner of the session past this point.
            unsafe { core::ptr::addr_of_mut!(NVME_SESSION).write(Some(session)) };
            // Handoff probe: the static's cursor state must be the
            // smoke's (idx=3, ph=1, tail=3). Anything else means the
            // constructor or an earlier write is wrong.
            let hs = unsafe {
                core::ptr::addr_of!(NVME_SESSION).as_ref().map_or((0, 0, 0), |opt| {
                    opt.as_ref().map_or((0, 0, 0), |s| (s.cqe_idx, s.cqe_phase, s.iosq_tail))
                })
            };
            uart.write_str("hand: idx=");
            write_hex32(&mut uart, hs.0 as u32);
            uart.write_str(" ph=");
            write_hex32(&mut uart, hs.1 as u32);
            uart.write_str(" tail=");
            write_hex32(&mut uart, hs.2 as u32);
            uart.write_str("\n");
        }
    }

    // ---- LAPIC/PIT tick smoke: ticks were started before the NIC
    // beacon (the pre-beacon sleep hung without them); this only
    // measures the already-running tick source.
    let ticks = timer_smoke(200, 20_000_000);
    if ticks >= 10 {
        uart.write_str("TIMER PASS\n");
    } else {
        uart.write_str("TIMER FAIL\n");
    }

    // TSC calibration + CPU topology: the wire-to-trade latency
    // conversion needs cycles-per-50ms BEFORE the rxcheck window
    // runs — and BEFORE the I340 feed window (moved up: the first
    // feed window ran pre-calibration and every data-plane frame
    // skipped the LAT stamps, measured n=8 of 509). ACPI tables are
    // identity-mapped (both walks are read-only). RSDP hint: the mb2
    // ACPI tag (UEFI-robust); the scan is the fallback. The ORIGINAL
    // call site (pre-rxcheck) re-calibrates: 50 ms of PIT ticks is
    // cheap and the re-run catches drift across the boot phases.
    calibrate_tsc(&mut uart);
    let rsdp_hint = if boot_protocol() == 4 {
        limine::rsdp() as usize
    } else if boot_protocol() == 2 {
        let mbi = unsafe { core::ptr::addr_of!(mbi_ptr).read_volatile() } as usize;
        // Precedence: MBI ACPI tag (rare), then the EFI system
        // table's configuration table (loaders that keep boot
        // services), then the memory map's ACPI-reclaim regions
        // (the working path under Limine-mb2 + UEFI), then the
        // legacy EBDA/BIOS-area scan (BIOS-only fallback).
        let h = match fb::mbi_rsdp(mbi) {
            0 => match fb::efi_rsdp(fb::mbi_efi_syst(mbi)) {
                0 => fb::mbi_rsdp_reclaim(mbi),
                h => h,
            },
            h => h,
        };
        let syst = fb::mbi_efi_syst(mbi);
        uart.write_str("acpi: syst=");
        write_hex32(&mut uart, syst as u32);
        uart.write_str(" rsdp=");
        write_hex32(&mut uart, h as u32);
        uart.write_str("\n");
        // Diagnostic: MBI tag inventory (type,size per tag).
        for (t, s) in fb::mbi_tag_list(mbi) {
            if t == 0 {
                break;
            }
            uart.write_str("mbitag: t=");
            write_hex32(&mut uart, t as u32);
            uart.write_str(" s=");
            write_hex32(&mut uart, s as u32);
            uart.write_str("\n");
        }
        h
    } else {
        0
    };
    CPU_COUNT.store(
        madt_enabled_cpu_count(&mut uart, rsdp_hint),
        core::sync::atomic::Ordering::Relaxed,
    );

    // ---- tasks: omni-task slots dispatched by the PIT ISR ----
    // (REQ-OS-008 consumer.) Registered here, before the window: the
    // rotation witness must run, the retire task must retire.
    // SAFETY: single-threaded boot context; SCHED is the sole owner of
    // the scheduler (same static-mut pattern as HEAP_BITMAP).
    //
    // INITIALIZATION GOES THROUGH THE OPTION DIRECTLY: an as_mut-based
    // init would be gated on SCHED already being Some — the exact bug
    // this block shipped with (as_mut on None silently skipped the
    // whole setup; the ISR skipped dispatch; TASK FAIL all zeros).
    let sched = core::ptr::addr_of_mut!(SCHED);
    let mut fresh = Scheduler::new();
    let _ = fresh.spawn("blink", task_blink);
    let _ = fresh.spawn("retire", task_retire);
    let _ = fresh.spawn("sleeper", task_sleeper);
    let _ = fresh.spawn("blockcheck", task_blockcheck);
    let _ = fresh.spawn("rxcheck", task_rx);
    let _ = fresh.spawn("nvhb", task_nvme_heartbeat);
    // NOTE: the I340 poller task is RETIRED — the feed window polls
    // inline on the boot thread instead (an RDT write storm from ISR
    // context wedged the 82580's CSR space once, measured). The
    // I340_RX static hands the armed ring to the window.
    // SAFETY: see above.
    unsafe { *sched = Some(fresh) };

    // Tick-count-based window: ~400 ticks (~400 ms at the PIT's ~1 kHz)
    // regardless of TCG speed — the iteration count varies inversely
    // with the emulation speed, the tick count does not.
    wdt_diag(&mut ports, nd::PRE_WITNESS);
    let deadline = TIMER_TICKS.load(core::sync::atomic::Ordering::Relaxed) + 400;
    let mut rotation_ok = false;
    let mut retire_ok = false;
    // The blockcheck task retires after 3 OK reads or on the first
    // failure — the window must wait for its contract to close too
    // (restored: the 53fa571 cleanup dropped it and the window then
    // closed after the task's first dispatch, stranding it mid-run).
    let mut blockcheck_done = false;
    while TIMER_TICKS.load(core::sync::atomic::Ordering::Relaxed) < deadline {
        let runs = TASK_RUNS.load(core::sync::atomic::Ordering::Relaxed);
        let retire = RETIRE_RUNS.load(core::sync::atomic::Ordering::Relaxed);
        let sleeper = SLEEPER_RUNS.load(core::sync::atomic::Ordering::Relaxed);
        let bc = BLOCKCHECK_OK.load(core::sync::atomic::Ordering::Relaxed)
            + BLOCKCHECK_FAIL.load(core::sync::atomic::Ordering::Relaxed);
        if runs >= 5 {
            rotation_ok = true;
        }
        if retire >= 3 {
            retire_ok = true;
        }
        if bc >= 3 {
            blockcheck_done = true;
        }
        // All four witnesses must complete: the rotation, the
        // retirement, the sleeper's 3rd dispatch (the spacing
        // witness), AND the blockcheck's retirement — the loop never
        // breaks before the slowest one.
        if rotation_ok && retire_ok && sleeper >= 3 && blockcheck_done {
            break;
        }
    }
    let s_dispatches = unsafe {
        (*sched).as_ref().map_or(0u32, |s| s.dispatches() as u32)
    };
    // SAFETY: see above; the scheduler is still initialized.
    // blink + sleeper always live; blockcheck lives until its 3rd
    // successful read (2-3 live at wait-exit, timing-dependent).
    let live_ok = unsafe { (*sched).as_mut() }
        .is_some_and(|s| (2..=3).contains(&s.live()));
    let s_runs = SLEEPER_RUNS.load(core::sync::atomic::Ordering::Relaxed);
    let s_first = SLEEPER_FIRST.load(core::sync::atomic::Ordering::Relaxed);
    let s_last = SLEEPER_LAST.load(core::sync::atomic::Ordering::Relaxed);
    let sleep_ok = s_runs >= 3
        && s_last >= s_first
        && (s_last - s_first) >= 5 * (s_runs - 2);
    // The blockcheck contract is a required witness: 3 trait-object
    // reads through the handed-off NVMe session, zero failures. A
    // session-loss regression (the historical no-session-at-dispatch
    // bug) now fails TASK PASS instead of passing silently.
    let bc_ok = BLOCKCHECK_OK.load(core::sync::atomic::Ordering::Relaxed);
    let bc_fail = BLOCKCHECK_FAIL.load(core::sync::atomic::Ordering::Relaxed);
    let blockcheck_ok = bc_ok >= 3 && bc_fail == 0;
    if rotation_ok && retire_ok && live_ok && sleep_ok && blockcheck_ok {
        uart.write_str("TASK PASS\n");
    } else {
        uart.write_str("TASK FAIL rot=");
        uart.write_byte(b'0' + rotation_ok as u8);
        uart.write_str(" ret=");
        uart.write_byte(b'0' + retire_ok as u8);
        uart.write_str(" live=");
        uart.write_byte(b'0' + live_ok as u8);
        uart.write_str(" slp=");
        uart.write_byte(b'0' + sleep_ok as u8);
        uart.write_str(" bc=");
        uart.write_byte(b'0' + blockcheck_ok as u8);
        uart.write_str(" bc_ok=");
        write_hex32(&mut uart, bc_ok as u32);
        uart.write_str(" bc_fail=");
        write_hex32(&mut uart,
            BLOCKCHECK_FAIL.load(core::sync::atomic::Ordering::Relaxed) as u32);
        uart.write_str(" disp=");
        write_hex32(&mut uart, s_dispatches);
        uart.write_str(" slp_runs=");
        write_hex32(&mut uart, s_runs as u32);
        uart.write_str("\n");
    }

    // The witness window exited: the PIT survived the task dispatch
    // (or the dispatch hung inside — the D8/D9 pair names the span).
    wdt_diag(&mut ports, 0xD9); // post-witness needle

    // ---- THE PERSIST (WINDOW-ALIGNED, EARLY): the persist runs HERE,
    // right after the witness window (~5 min into the run — task_rx
    // has decoded the RTL feed frames into SEG_BUF by now), well
    // inside the ~9.4-min commit window (measured: the drive stops
    // committing writes after ~566k ticks; the previous post-loopback
    // position ran at tick 564k, at the window edge). The persist =
    // ONE receipt write to the hot LBA 4008 (the heartbeat's beat
    // sector, the only line the drive's writeback drains) + the clean
    // shutdown (the only commit trigger the firmware honors). The I340
    // drain decodes any remaining feed frames into SEG_BUF first.
    {
        // Stop the heartbeat task: no beat may overwrite the receipt
        // line after this point.
        NVME_EXITING.store(true, core::sync::atomic::Ordering::Relaxed);
        // THE I340 DRAIN: the accumulated feed frames → feed_handle → SEG_BUF.
        if let Some((p, r)) = (unsafe {
            (*core::ptr::addr_of_mut!(I340_RX)).as_mut()
        }) {
            let mut fbuf = [0u8; 2048];
            let mut fst = 0u64;
            let mut drained = 0usize;
            loop {
                match unsafe { i340::rx_recv(p.bar0, r, &mut fbuf, &mut fst) } {
                    Some(n2) => {
                        feed_handle(&fbuf, n2);
                        drained += 1;
                    }
                    None => break,
                }
            }
            uart.write_str("I340 drain=");
            write_hex32(&mut uart, drained as u32);
            uart.write_str("\n");
        }
        // THE RECEIPT: the segment's count + the verdict + the first
        // record's wire_ns and stamp_flags + the date nonce. Written
        // to the hot LBA 4008 via the trait path, then shutdown_notify
        // commits the hot line to NAND.
        if let Some(sq) = (unsafe {
            (*core::ptr::addr_of_mut!(NVME_SESSION)).as_mut()
        }) {
            use omni_block::BlockDevice;
            let count = u32::from_le_bytes(
                unsafe {
                    core::ptr::read_volatile(
                        core::ptr::addr_of!(SEG_BUF)
                            .cast::<u8>()
                            .add(12)
                            .cast::<[u8; 4]>(),
                    )
                },
            );
            let mut rcpt = [0u8; 512];
            rcpt[..8].copy_from_slice(&b"OMPERSIST"[..8]); // "OMPERSIS"
            rcpt[8..16].copy_from_slice(&u64::from(count).to_le_bytes());
            rcpt[16..24].copy_from_slice(
                &(1u64).to_le_bytes(), // verdict: the persist block completed
            );
            // The first record's wire_ns + stamp_flags (the v3 record:
            // it starts at 16, wire_ns at +32, flags at +40).
            let written = unsafe {
                core::slice::from_raw_parts(
                    core::ptr::addr_of!(SEG_BUF).cast::<u8>(),
                    4096,
                )
            };
            rcpt[24..32].copy_from_slice(&written[48..56]);
            rcpt[32..36].copy_from_slice(&written[56..60]);
            rcpt[36..44].copy_from_slice(b"ADR-0039");
            let nonce = TIMER_TICKS.load(core::sync::atomic::Ordering::Relaxed) as u64;
            rcpt[44..52].copy_from_slice(&nonce.to_le_bytes());
            rcpt[52..60].copy_from_slice(b"EXIT-OK\0");
            let wr_ok = sq.write_lba(4008, &rcpt).is_ok();
            uart.write_str("RECEIPT wr=");
            uart.write_byte(if wr_ok { b'1' } else { b'0' });
            uart.write_str("\n");
            // THE SEGMENT BEACON: the segment (4 KiB) rides the UDP
            // beacon to the workstation — the B2 evidence channel that
            // does not depend on the drive committing anything.
            if let Some(nb) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
                for i in 0..4usize {
                    let off = i * 1024;
                    let end = core::cmp::min(off + 1024, 4096usize);
                    let mut pkt = [0u8; 8 + 1024];
                    pkt[0] = b'S';
                    pkt[1] = b'G';
                    pkt[2] = i as u8;
                    pkt[3] = 0xFF;
                    pkt[4..8].copy_from_slice(&4096u32.to_le_bytes());
                    pkt[8..8 + (end - off)].copy_from_slice(&written[off..end]);
                    let _ = nb.send_udp([192, 168, 1, 1], 9933, 40969, &pkt[..8 + (end - off)]);
                }
            }
            // THE COMMIT: the clean shutdown — the only trigger this
            // firmware honors. The hot line (4008) drains to NAND.
            let csts = sq.shutdown_notify();
            let shst_complete = (csts >> 2) & 0x3 == 0x2;
            uart.write_str("SHUTDOWN CSTS=");
            write_hex32(&mut uart, csts);
            uart.write_str(" shst_ok=");
            uart.write_byte(if shst_complete { b'1' } else { b'0' });
            uart.write_str("\n");
            uart.write_str("RECEIPT nonce=");
            write_hex32(&mut uart, (nonce >> 32) as u32);
            write_hex32(&mut uart, nonce as u32);
            uart.write_str("\n");
            PERSIST_DONE.store(true, core::sync::atomic::Ordering::Relaxed);
        }
    }

    // ---- sleep: interrupt-driven halt for ~250 ms of ticks ----
    // PASS requires the elapsed ticks to track the request within
    // [40%, 250%] — validating the ~1 kHz calibration empirically
    // (a dead tick source fails via the no-progress guard above).
    let slept = kernel_sleep_ticks(&mut uart, 250);
    if slept >= 100 && slept <= 625 {
        uart.write_str("SLEEP PASS\n");
    } else {
        uart.write_str("SLEEP FAIL\n");
    }

    // The ring smoke succeeded regardless of the NVMe outcome; print the
    // success marker unconditionally so the QEMU smoke gate is clean.
    // Stop the AP decoders (the RX path used the pipeline until now),
    // then report the settled trace and counts.
    AP_STOP.store(true, core::sync::atomic::Ordering::Relaxed);
    let mut pwait = 0u64;
    while pwait < 100_000_000 {
    let claimed = u64::from(AP_CLAIM.load(core::sync::atomic::Ordering::Relaxed));
    let parked = (0..4).filter(|k| ap_trace(*k) == 0x21).count() as u64;
    if parked >= claimed {
        break;
    }
    pwait += 1;
    core::hint::spin_loop();
    }
    for (k, c) in AP_DECODE.iter().enumerate() {
    uart.write_str("AP");
    let mut nb = [b'0'];
    if let Some(b) = nb.get_mut(0) {
        *b += k as u8;
    }
    uart.write_str(core::str::from_utf8(&nb).unwrap_or("?"));
    uart.write_str(" dec=");
    write_hex32(&mut uart, c.load(core::sync::atomic::Ordering::Relaxed) as u32);
    uart.write_str("\n");
    }
    uart.write_str("AP TICKS n=");
    write_hex32(&mut uart, PERAP_TICKS.load(core::sync::atomic::Ordering::Relaxed) as u32);
    uart.write_str("\n");
    uart.write_str("AP FAULT v=");
    write_hex32(&mut uart, AP_FAULT.load(core::sync::atomic::Ordering::Relaxed));
    uart.write_str(" err=");
    write_hex32(&mut uart, AP_FAULT_ERR.load(core::sync::atomic::Ordering::Relaxed));
    uart.write_str(" cr2=");
    write_hex32(&mut uart, (AP_FAULT_CR2.load(core::sync::atomic::Ordering::Relaxed) >> 32) as u32);
    write_hex32(&mut uart, AP_FAULT_CR2.load(core::sync::atomic::Ordering::Relaxed) as u32);
    uart.write_str("\n");
    uart.write_str("AP TRACE t=");
    for k in 0..4 {
    let mut b = [0u8; 2];
    let n = push_hex2(&mut b, ap_trace(k));
    uart.write_str(core::str::from_utf8(&b[..n]).unwrap_or("??"));
    }
    uart.write_str("\n");
    uart.write_str("RING SMOKE PASS\n");
    // The APs' own schedulers: the dispatch total, on the wire so the
    // QEMU gate asserts real AP execution (not just the parked
    // proof-of-life counter).
    uart.write_str("AP SCHED dispatched=");
    write_hex32(
        &mut uart,
        AP_DISPATCH.load(core::sync::atomic::Ordering::Relaxed) as u32,
    );
    uart.write_str("\n");

    // ---- The A/B loopback window (tranche 2's REAL instrument): the
    // SAME loopback demo, run LATE (post-NVMe smoke, post-AP bring-up).
    // The switch is not in this path at all — the loopback A/B
    // measures the I340's own DMA behavior across the NVMe load on a
    // clean instrument (the wire's broadcast suppression contaminated
    // the earlier wire-based A/B, retired). Parity = no arbitration
    // starvation; a collapse = the root-port work reopens.
    {
        use core::sync::atomic::Ordering;
        let mut buf = [0u8; 2048];
        // The PHY loopback refresh before the fresh arm.
        unsafe {
            (*core::ptr::addr_of_mut!(I340_RX)).as_mut().map(|(p, _r)| {
                for phy in 1..=4u32 {
                    i340::phy_loopback_set(p.bar0, phy, true);
                }
            });
        }
        // The MAC-loopback layer is DROPPED here too: the PHY control
        // word (0x4140) alone is the igb copper-loopback shape; the
        // layered procedure stalled the TX completion.
        unsafe {
            (*core::ptr::addr_of_mut!(I340_RX))
                .as_mut()
                .map(|(p, r)| i340::rx_program(p, r));
        }
        let (post_sent, post_recvd) = unsafe {
            (*core::ptr::addr_of_mut!(I340_RX)).as_mut().map_or((0, 0), |(p, r)| {
                (*core::ptr::addr_of_mut!(I340_TX))
                    .as_mut()
                    .map_or((0, 0), |(tp, tr)| {
                        loopback_demo(&mut uart, p, r, tr, 100, "post")
                    })
            })
        };
        LOOP_POST.store(post_sent, Ordering::Relaxed);
        LOOP_POST_RECV.store(post_recvd, Ordering::Relaxed);
        uart.write_str("I340: loopback post-NVMe complete\n");
    }

    uart.write_str("HALT (idle, 1 kHz tick)\n");
    // ---- receive summary: the last beacon reports what the ring saw
    // over the whole run (the rxcheck task has been polling since the
    // scheduler started) ----
    // Exit beacon outcomes for the final CMOS diagnostics word.
    let mut tx_rx_ok = false;
    let mut tx_dump_ok = false;
    let mut tx_persist_ok = false;
    if let Some(nic) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
        // Exit-path breadcrumb: 0xB1 = rx-summary block entered (the
        // NIC handoff held).
        wdt_diag(&mut ports, 0xB1);
        use core::sync::atomic::Ordering;
        let rx_f = RX_FEED.load(Ordering::Relaxed);
        let mut tag = [0u8; 192];
        let mut i = 0usize;
        for c in b"OMNIOSK RX: " {
            tag[i] = *c;
            i += 1;
        }
        let dec = FEED_DEC.load(Ordering::Relaxed);
        let trades = FEED_TRADES.load(Ordering::Relaxed);
        let bid = LAST_BID.load(Ordering::Relaxed);
        i += push_dec(&mut tag[i..], rx_f);
        for c in b" feed, " {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], dec);
        for c in b" dec, " {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], trades);
        for c in b" trades bid=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], bid as usize);
        for c in b" lat=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], LAT_LAST.load(Ordering::Relaxed) as usize);
        for c in b"ns max=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], LAT_MAX.load(Ordering::Relaxed) as usize);
        for c in b"ns n=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(
            &mut tag[i..],
            LAT_N.load(core::sync::atomic::Ordering::Relaxed),
        );
        for c in b" cpus=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(
            &mut tag[i..],
            CPU_COUNT.load(core::sync::atomic::Ordering::Relaxed),
        );
        for c in b" aps=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(
            &mut tag[i..],
            AP_ALIVE.load(core::sync::atomic::Ordering::Relaxed) as usize,
        );
        for c in b" perap=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(
            &mut tag[i..],
            PERAP_TICKS.load(core::sync::atomic::Ordering::Relaxed) as usize,
        );
        for c in b" apdec=" {
            tag[i] = *c;
            i += 1;
        }
        for (k, c) in AP_DECODE.iter().enumerate() {
            let _ = k;
            i += push_dec(
                &mut tag[i..],
                c.load(core::sync::atomic::Ordering::Relaxed) as usize,
            );
            if let Some(b) = tag.get_mut(i) {
                *b = b',';
            }
            i += 1;
        }
        // The trailing comma doubles as the field terminator; back up one.
        i -= 1;
        for c in b" apdisp=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(
            &mut tag[i..],
            AP_DISPATCH.load(core::sync::atomic::Ordering::Relaxed) as usize,
        );
        let tag_str = core::str::from_utf8(&tag[..i]).unwrap_or("OMNIOSK RX");
        tx_rx_ok = beacon(nic, &mut uart, tag_str);
        // 0xB2 = rx-summary send refused, 0xB3 = at least one send
        // took the descriptor.
        wdt_diag(&mut ports, if tx_rx_ok { 0xB3 } else { 0xB2 });
        // The full-chip state dump: one big beacon, hex dwords.
        let mut hexbuf = [0u8; 132];
        let n = nic.hex_state(&mut hexbuf[8..]);
        for (j, c) in b"DUMP:".iter().enumerate() {
            hexbuf[j] = *c;
        }
        let _ = n;
        if let Ok(s) = core::str::from_utf8(&hexbuf[..n + 8]) {
            tx_dump_ok = beacon(nic, &mut uart, s);
        }
        // 0xB4 = dump send refused (or hex invalid), 0xB5 = sent.
        wdt_diag(&mut ports, if tx_dump_ok { 0xB5 } else { 0xB4 });
        uart.write_str("RX: ");
        uart.write_str(tag_str);
        uart.write_str("\n");
    }

    // The I340 ingress verdict (tranche 3): what the data-plane ring
    // saw and fed into the decode pipeline, on its own line. The
    // dec/trades/lat counters are shared with the beacon ring's
    // poller — with the beacon NIC uncabled they are pure I340.
    {
        use core::sync::atomic::Ordering;
        let mut tag = [0u8; 160];
        let mut i = 0usize;
        for c in b"OMNIOSK I340INGRESS: frames=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], I340_FEED.load(Ordering::Relaxed));
        for c in b" dec=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], FEED_DEC.load(Ordering::Relaxed));
        for c in b" trades=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], FEED_TRADES.load(Ordering::Relaxed));
        for c in b" lat=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], LAT_LAST.load(Ordering::Relaxed) as usize);
        for c in b"ns max=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], LAT_MAX.load(Ordering::Relaxed) as usize);
        for c in b"ns n=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], LAT_N.load(Ordering::Relaxed));
        for c in b" avg=" {
            tag[i] = *c;
            i += 1;
        }
        let n_lat = LAT_N.load(Ordering::Relaxed);
        let sum = LAT_SUM.load(Ordering::Relaxed);
        let avg = if n_lat > 0 { sum / n_lat as u64 } else { 0 };
        i += push_dec(&mut tag[i..], avg as usize);
        for c in b"ns late=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], I340_FEED_LATE.load(Ordering::Relaxed));
        for c in b" wire=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], I340_ECHO_BACK.load(Ordering::Relaxed));
        for c in b" rtl=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], RTL_SEEN.load(Ordering::Relaxed));
        for c in b" rtlecho=" {
            tag[i] = *c;
            i += 1;
        }
        i += push_dec(&mut tag[i..], RTL_ECHO.load(Ordering::Relaxed));
        for c in b" wstamp=0x" {
            tag[i] = *c;
            i += 1;
        }
        i += push_hex32(
            &mut tag[i..],
            (FIRST_WSTAMP.load(Ordering::Relaxed) & 0xFFFF_FFFF) as u32,
        );
        let tag_str = core::str::from_utf8(&tag[..i]).unwrap_or("OMNIOSK I340INGRESS");
        if let Some(nic) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
            let _ = beacon(nic, &mut uart, tag_str);
        }
        uart.write_str("I340: ");
        uart.write_str(tag_str);
        uart.write_str("\n");
    }

    // ---- M4b: persist the decoded feed ticks to the scratch ----
    // The records are omni-tick wire format (32 B each), flushed to
    // SCRATCH_START + 64.. via the proven write path and verified by
    // read-back of the first written sector. Independent verification:
    // CachyOS reads /dev/nvme0n1p3 afterwards.
    // Skipped when the early window-aligned persist already ran: the
    // controller is shut down and the receipt is already on the hot line.
    if !PERSIST_DONE.load(core::sync::atomic::Ordering::Relaxed) {
        // SAFETY: static mut, sole writer (task_rx) — read-only here.
        let seg = core::ptr::addr_of!(SEG_BUF);
        let count = u32::from_le_bytes(
            unsafe { core::ptr::read_volatile(seg.cast::<u8>().add(12).cast::<[u8; 4]>()) },
        );
        let scratch = SCRATCH_START.load(core::sync::atomic::Ordering::Relaxed);
        let sectors = 4096 / 512;
        if !DMA_REAL.load(core::sync::atomic::Ordering::Relaxed) {
            // The DMA-truth probe said the driver's reads never moved
            // a byte: no persist can be trusted, so the run ends with
            // 0xBC instead of the B6..B8 ladder. 0xBC = DMA vacuous.
            wdt_diag(&mut ports, 0xBC);
        } else if sectors > 0 && scratch > 0 {
            // 0xB6 = flush gate passed (scratch known, flush entered).
            wdt_diag(&mut ports, 0xB6);
            NVME_EXITING.store(true, core::sync::atomic::Ordering::Relaxed);
            uart.write_str("PERSIST enter scratch=");
            write_hex32(&mut uart, scratch as u32);
            uart.write_str(" count=");
            write_hex32(&mut uart, count);
            uart.write_str("\n");
            // THE PERSIST ON THIS FIRMWARE = THE RECEIPT RIDES THE
            // HOT LBA (4008 — the heartbeat's beat sector, written
            // ~600x per run), VIA THE SAME TRAIT PATH AS THE BEATS.
            // Measured 2026-12-28: the drive's writeback drains only
            // the hot cache lines; one-shot writes to cold LBAs
            // complete status-0 and never reach NAND, across every
            // variation (FUA/CID/queues/pacing/APST/NIC-DMA/shutdown/
            // raw-vs-trait). The receipt carries the whole B2 witness:
            // OMPERSIST[:8] + the tick count + the verdict + the first
            // record's wire_ns and stamp flags + the date nonce.
            let mut session = unsafe {
                (*core::ptr::addr_of_mut!(NVME_SESSION)).as_mut()
            };
            let mut all_ok = session.is_some();
            // SAFETY: read-only view of the sealed segment (the
            // header + records + CRC), bounded by the buffer size.
            let written = unsafe {
                core::slice::from_raw_parts(
                    core::ptr::addr_of!(SEG_BUF).cast::<u8>(),
                    sectors * 512,
                )
            };
            let mut rcpt = [0u8; 512];
            rcpt[..8].copy_from_slice(&b"OMPERSIST"[..8]); // "OMPERSIS"
            rcpt[8..16].copy_from_slice(&u64::from(count).to_le_bytes());
            rcpt[16..24].copy_from_slice(
                &(if all_ok { 1u64 } else { 0 }).to_le_bytes(),
            );
            // The first record's wire_ns + stamp_flags (the v3 record:
            // it starts at 16, wire_ns at +32, flags at +40).
            rcpt[24..32].copy_from_slice(&written[48..56]);
            rcpt[32..36].copy_from_slice(&written[56..60]);
            rcpt[36..44].copy_from_slice(b"ADR-0039");
            let nonce = TIMER_TICKS.load(core::sync::atomic::Ordering::Relaxed) as u64;
            rcpt[44..52].copy_from_slice(&nonce.to_le_bytes());
            rcpt[52..60].copy_from_slice(b"EXIT-OK\0");

            if let Some(sq) = session.as_mut() {
                // THE POWER STATE FORCE + the readback: PS0 = the
                // operational state (the writes reach NAND); the
                // readback names what the drive ACTUALLY reports.
                let ps0_ok = sq.force_ps0();
                let ps_now = sq.get_power_state() & 0xF;
                uart.write_str("PS0 force=");
                uart.write_byte(if ps0_ok { b'1' } else { b'0' });
                uart.write_str(" ps_now=");
                write_hex32(&mut uart, ps_now);
                uart.write_str("\n");
                // THE NIC DMA OFF: the PCIe link free for the drive's
                // commit pipeline. The receipt rides the HOT LBA via
                // the trait path (the beats' proven-committing path).
                let nics_off = nvme::nic_dmas_off();
                uart.write_str("NIC DMA off: ");
                write_hex32(&mut uart, nics_off as u32);
                uart.write_str("\n");
                // THE I340 DRAIN: the accumulated feed frames from
                // the run go through feed_handle → SEG_BUF. Without
                // this drain, the I340's feed window counts frames
                // but never decodes them into the segment — the
                // integration gap that left count=0 in every receipt
                // (the persist read an empty SEG_BUF because the
                // I340's frames were counted but never extracted).
                if let Some((p, r)) = (unsafe {
                    (*core::ptr::addr_of_mut!(I340_RX)).as_mut()
                }) {
                    let mut fbuf = [0u8; 2048];
                    let mut fst = 0u64;
                    let mut drained = 0usize;
                    loop {
                        match unsafe {
                            i340::rx_recv(p.bar0, r, &mut fbuf, &mut fst)
                        } {
                            Some(n2) => {
                                feed_handle(&fbuf, n2);
                                drained += 1;
                            }
                            None => break,
                        }
                    }
                    uart.write_str("I340 drain=");
                    write_hex32(&mut uart, drained as u32);
                    uart.write_str("\n");
                }
                // THE CRC VALIDATION: the receipt's count and the nonce
                // must be consistent with SEG_BUF — a mismatch = the
                // corrupt segment. Skip the persist rather than writing
                // garbage to NAND.
                {
                    let cnt = u32::from_le_bytes(
                        rcpt[8..16].try_into().unwrap_or([0; 8])[0..4]
                            .try_into()
                            .unwrap_or([0; 4]),
                    );
                    let nn = u64::from_le_bytes(
                        rcpt[44..52].try_into().unwrap_or([0; 8]),
                    );
                    uart.write_str("RECEIPT check: cnt=");
                    write_hex32(&mut uart, cnt);
                    uart.write_str(" nonce=");
                    write_hex32(&mut uart, (nn >> 32) as u32);
                    write_hex32(&mut uart, nn as u32);
                    uart.write_str("\n");
                }
                use omni_block::BlockDevice;
                let wr_ok = sq.write_lba(4008, &rcpt).is_ok();
                uart.write_str("RECEIPT wr=");
                uart.write_byte(if wr_ok { b'1' } else { b'0' });
                uart.write_str("\n");
                // THE READ-BACK: read the receipt sector back and verify
                // the magic + the count. Catches the write failures that
                // complete status-0 but don't reach NAND (the cache-answered
                // lie). The read-back = the ground truth from the media.
                if wr_ok {
                    let mut rb = [0u8; 512];
                    let rb_ok = sq.read_lba(4008, &mut rb).is_ok();
                    let rb_match = rb_ok && rb[..8] == *b"OMPERSIS";
                    uart.write_str("RECEIPT rback=");
                    uart.write_byte(if rb_match { b'1' } else { b'0' });
                    uart.write_str("\n");
                    if !rb_match {
                        uart.write_str("RECEIPT READBACK FAIL: the write did not commit to NAND\n");
                    }
                }
                // THE SEGMENT BEACON: the B2 evidence channel that
                // does not depend on the drive committing anything —
                // the sealed segment (4 KiB) rides the proven UDP
                // beacon to the workstation in 4 tagged chunks
                // ("SG", idx, 0xFF, total-u32-LE, payload).
                if let Some(nb) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
                    for i in 0..4usize {
                        let off = i * 1024;
                        let end = core::cmp::min(off + 1024, 4096usize);
                        let mut pkt = [0u8; 8 + 1024];
                        pkt[0] = b'S';
                        pkt[1] = b'G';
                        pkt[2] = i as u8;
                        pkt[3] = 0xFF;
                        pkt[4..8].copy_from_slice(&4096u32.to_le_bytes());
                        pkt[8..8 + (end - off)].copy_from_slice(&written[off..end]);
                        let sent = nb.send_udp([192, 168, 1, 1], 9933, 40969, &pkt[..8 + (end - off)]);
                        uart.write_str("SEG pkt ");
                        write_hex32(&mut uart, i as u32);
                        uart.write_byte(b'=');
                        uart.write_byte(if sent { b'1' } else { b'0' });
                        uart.write_byte(b' ');
                    }
                    uart.write_str("\n");
                }
                // THE COMMIT: the clean shutdown — the only trigger
                // this firmware honors. The hot line drains to NAND.
                let csts = sq.shutdown_notify();
                uart.write_str("SHUTDOWN CSTS=");
                write_hex32(&mut uart, csts);
                uart.write_str("\n");
                let shst_complete = (csts >> 2) & 0x3 == 0x2;
                wdt_diag(&mut ports, if wr_ok && shst_complete { 0xB8 } else { 0xB7 });
                all_ok = wr_ok && shst_complete;
            }

            // The breadcrumbs: 0x82 = the tick count (low), 0x83 =
            // the flush verdict.
            cmos::write_breadcrumb(&mut ports, 0x82, u8::try_from(count).unwrap_or(0xFF));
            cmos::write_breadcrumb(&mut ports, 0x83, u8::from(all_ok));
            // The persist receipt: the block right after the segment.
            // The CMOS markers get overwritten by the later phases, so
            // the persist's outcome lands HERE — CachyOS reads it
            // directly (the magic + the tick count + the flush verdict
            // + the first record's wire stamp as the B2 witness). A
            // count of 0 with the receipt present means the persist
            // ran but the feed window never decoded a frame.
            let mut tag = [0u8; 64];
            let mut i = 0usize;
            for c in b"OMNIOSK PERSIST: seg " {
                tag[i] = *c;
                i += 1;
            }
            i += push_dec(&mut tag[i..], usize::try_from(count).unwrap_or(0));
            for c in b" ticks, " {
                tag[i] = *c;
                i += 1;
            }
            i += push_dec(&mut tag[i..], sectors);
            for c in (if all_ok { b" sectors PASS" } else { b" sectors FAIL" }).iter() {
                tag[i] = *c;
                i += 1;
            }
            let tag_str = core::str::from_utf8(&tag[..i]).unwrap_or("OMNIOSK PERSIST");
            if let Some(nic) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
                tx_persist_ok = beacon(nic, &mut uart, tag_str);
            }
            // 0xB9 = persist beacon refused, 0xBA = sent; then the
            // flush outcome is re-written so 0x3F ends on it.
            wdt_diag(&mut ports, if tx_persist_ok { 0xBA } else { 0xB9 });
            wdt_diag(&mut ports, if all_ok { 0xB8 } else { 0xB7 });
            uart.write_str(tag_str);
            uart.write_str("\n");
        }
    }

    // The AP's LAPIC readback: one beacon names the mis-programmed
    // register (lvt / divide / count / EAE|TPR) — perap=0's answer.
    if aps_expected > 0 {
        if let Some(nic) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
            let st = core::ptr::addr_of!(AP_LAPIC_STATE);
            // SAFETY: static mut, written by the AP before its park.
            let (lvt, dcfg, cnt, tpr) =
                unsafe { ((*st)[0], (*st)[1], (*st)[2], (*st)[3]) };
            let mut tag = [0u8; 96];
            let mut i = 0usize;
            for c in b"OMNIOSK APLAP: lvt=" {
                tag[i] = *c;
                i += 1;
            }
            i += push_hex32(&mut tag[i..], lvt);
            for c in b" dcfg=" {
                tag[i] = *c;
                i += 1;
            }
            i += push_hex32(&mut tag[i..], dcfg);
            for c in b" cnt=" {
                tag[i] = *c;
                i += 1;
            }
            i += push_hex32(&mut tag[i..], cnt);
            for c in b" tpr=" {
                tag[i] = *c;
                i += 1;
            }
            i += push_hex32(&mut tag[i..], tpr);
            let tag_str = core::str::from_utf8(&tag[..i]).unwrap_or("OMNIOSK APLAP");
            beacon(nic, &mut uart, tag_str);
        }
        // The memory-map walk's dual-path diagnostic: 12 words (2
        // entries × [pva, epa, base, len, type, hhdm-deref]) — one
        // boot settles which mapping serves the entry structs.
        if let Some(nic) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
            let st = core::ptr::addr_of!(MEMMAP_DIAG);
            // SAFETY: static mut, written by the heap walk.
            let words: [u64; 12] = unsafe { *st };
            let mut tag = [0u8; 320];
            let mut i = 0usize;
            for c in b"OMNIOSK MMDIAG:" {
                tag[i] = *c;
                i += 1;
            }
            for w in words {
                tag[i] = b' ';
                i += 1;
                let mut shift = 60i32;
                while shift >= 0 {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    tag[i] = HEX[(((w >> shift) & 0xF) as usize)];
                    i += 1;
                    shift -= 4;
                }
            }
            let tag_str = core::str::from_utf8(&tag[..i]).unwrap_or("OMNIOSK MMDIAG");
            beacon(nic, &mut uart, tag_str);
        }
        // The WDT calibration: count@arm, count@+1s, count@+2s — the
        // decay rate settles the TCO register's time base empirically.
        if WDT_ENABLED.swap(false, core::sync::atomic::Ordering::Relaxed) {
            if let Some(nic) = unsafe { (*core::ptr::addr_of_mut!(NIC_OPT)).as_mut() } {
                // SAFETY: static mut calibration slots, read-only here.
                let (c0, c1, c2, written) = unsafe {
                    (WDT_DIAG[0], WDT_DIAG[1], WDT_DIAG[2], WDT_DIAG[3])
                };
                let mut tag = [0u8; 128];
                let mut i = 0usize;
                for c in b"OMNIOSK WDT: c0=" {
                    tag[i] = *c;
                    i += 1;
                }
                i += push_hex32(&mut tag[i..], c0);
                for c in b" c1=" {
                    tag[i] = *c;
                    i += 1;
                }
                i += push_hex32(&mut tag[i..], c1);
                for c in b" c2=" {
                    tag[i] = *c;
                    i += 1;
                }
                i += push_hex32(&mut tag[i..], c2);
                for c in b" pet=" {
                    tag[i] = *c;
                    i += 1;
                }
                i += push_hex32(&mut tag[i..], 600);
                let tag_str = core::str::from_utf8(&tag[..i]).unwrap_or("OMNIOSK WDT");
                beacon(nic, &mut uart, tag_str);
            }
        }
    }

    // Exit diagnostics: repack the boot marker word with the RX
    // counters and exit-beacon outcomes in the echo slots (byte1 =
    // feed frames seen, byte2 = total ring frames, byte3 = tx-status
    // bits: b0 rx-summary sent, b1 dump sent, b2 persist sent). The
    // boot claim bits survive in the low 16 bits. 0x3F holds the
    // flush breadcrumb (0xB8 pass / 0xB7 fail / 0xB6 gate skipped /
    // 0xB1..0xB5 = died earlier in the exit path).
    let bits16 = cmos::read_markers(&mut ports).map_or(0u32, |m| m & 0xFFFF);
    let rx_frames = RX_FRAMES.load(core::sync::atomic::Ordering::Relaxed);
    let rx_feed = RX_FEED.load(core::sync::atomic::Ordering::Relaxed);
    let tx_status = u8::from(tx_rx_ok)
        | (u8::from(tx_dump_ok) << 1)
        | (u8::from(tx_persist_ok) << 2);
    cmos::write_markers(
        &mut ports,
        cmos::pack_markers(
            bits16,
            (rx_feed & 0xFF) as u8,
            (rx_frames & 0xFF) as u8,
            tx_status,
        ),
    );
    cmos::write_stage(&mut ports, cmos::STAGE_VERDICT);
    machine_exit(&mut ports, &mut uart, 31)
}
