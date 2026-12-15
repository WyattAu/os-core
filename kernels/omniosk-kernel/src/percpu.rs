//! Per-CPU areas (the SMP tranche): one `PerCpu` block per CPU,
//! addressed by the AP's claimed slot, holding that CPU's identity and
//! its own scheduler instance.
//!
//! Design (REQ-OS-008 SMP tranche):
//! - fixed array indexed by the AP's claimed slot (0 = BSP, 1..3 =
//!   APs) — no GS-base swapping yet (that is the x86 per-CPU rung,
//!   after the TSS work); the slot index is passed explicitly.
//! - each CPU owns its scheduler; the LAPIC ISR ticks the owning
//!   CPU's scheduler only (single-owner, no locking).
//! - statistics are per-CPU and aggregated on read.

use crate::ap_task;
use crate::Scheduler;
use core::sync::atomic::{AtomicU64, Ordering};

/// How many CPUs have per-CPU areas (BSP + 3 APs on the i5-7400).
pub const CPU_COUNT: usize = 4;

/// One CPU's private block.
pub struct PerCpu {
    /// The LAPIC id (set from the MP response for the BSP; the APs
    /// capture theirs at entry).
    pub lapic_id: AtomicU64,
    /// This CPU's cooperative scheduler (owned; ticked by this CPU's
    /// LAPIC ISR or the BSP's PIT dispatch — never another CPU).
    pub sched: Option<Scheduler<2>>,
    /// Dispatches performed by this CPU.
    pub dispatches: AtomicU64,
    /// Timer ticks this CPU has taken.
    pub ticks: AtomicU64,
}

impl PerCpu {
    /// An empty block.
    #[must_use]
    pub const fn new() -> Self {
        PerCpu {
            lapic_id: AtomicU64::new(0),
            sched: None,
            dispatches: AtomicU64::new(0),
            ticks: AtomicU64::new(0),
        }
    }

    /// Installs this CPU's scheduler with the standard AP task.
    pub fn install_scheduler(&mut self) {
        self.sched = Some(Scheduler::new());
        if let Some(s) = self.sched.as_mut() {
            let _ = s.spawn("ap", ap_task);
        }
    }

    /// Ticks the owned scheduler; returns the dispatched task's name.
    pub fn tick(&mut self) -> Option<&'static str> {
        if let Some(s) = self.sched.as_mut() {
            let r = s.tick();
            self.dispatches.fetch_add(1, Ordering::Relaxed);
            return r;
        }
        None
    }

    /// Counts one timer tick.
    pub fn note_tick(&mut self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
    }
}

/// The per-CPU areas, indexed by the claimed slot.
static mut AREAS: [PerCpu; CPU_COUNT] = [const { PerCpu::new() }; CPU_COUNT];

/// The slot index each LAPIC id maps to (LAPIC id -> slot), filled by
/// the BSP from the MP response; the APs claim slots by arrival order,
/// and this table is the cross-check.
static mut LAPIC_TO_SLOT: [u32; CPU_COUNT] = [0; CPU_COUNT];

/// Mutable access to one CPU's area. `slot` must be a claimed slot.
///
/// # Panics
/// Never: out-of-range slots read/write a bounds-checked `None`
/// (returns a scratch area pattern via `None`).
pub fn area(slot: usize) -> Option<&'static mut PerCpu> {
    // SAFETY: per-CPU areas are single-owner: a CPU touches its own
    // slot; cross-CPU touches (the BSP's report) are reads or the
    // one-time install, all before the APs go live.
    let areas = core::ptr::addr_of_mut!(AREAS);
    unsafe { (*areas).get_mut(slot) }
}

/// Records the LAPIC-id -> slot mapping (the BSP, from the MP
/// response; an AP for itself).
pub fn set_lapic_slot(lapic_id: u32, slot: usize) {
    // SAFETY: single-writer (the BSP pre-publish, or the owning AP
    // post-publish); bounds-checked.
    if let Some(s) = unsafe { LAPIC_TO_SLOT.get_mut(slot) } {
        *s = lapic_id;
    }
}

/// The slot owning a LAPIC id, if mapped.
#[must_use]
pub fn slot_of_lapic(lapic_id: u32) -> Option<usize> {
    // SAFETY: read-only scan of the mapping table.
    unsafe { LAPIC_TO_SLOT.iter().position(|l| *l == lapic_id) }
}

/// Aggregated dispatches across all CPUs.
#[must_use]
pub fn total_dispatches() -> u64 {
    // SAFETY: read-only aggregation.
    unsafe {
        (*core::ptr::addr_of_mut!(AREAS))
            .iter()
            .map(|a| a.dispatches.load(Ordering::Relaxed))
            .sum()
    }
}

/// Aggregated timer ticks across all CPUs.
#[must_use]
pub fn total_ticks() -> u64 {
    // SAFETY: read-only aggregation.
    unsafe {
        (*core::ptr::addr_of_mut!(AREAS))
            .iter()
            .map(|a| a.ticks.load(Ordering::Relaxed))
            .sum()
    }
}

/// The per-CPU tick entry: called by the LAPIC ISR (an AP) or the PIT
/// dispatch (the BSP). `slot` is the claimed index.
pub fn tick_cpu(slot: usize) -> Option<&'static str> {
    let area = area(slot)?;
    area.note_tick();
    area.tick()
}
