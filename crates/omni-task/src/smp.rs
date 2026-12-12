//! Per-CPU scheduling with deterministic work stealing (the SMP
//! tranche's software half, REQ-OS-008).
//!
//! `C` per-CPU [`Scheduler`]s over `N` slots each. A CPU first runs its
//! own round-robin; when nothing there is awake it steals ONE awake
//! task from the next CPU in a fixed rotation (deterministic: the same
//! spawn/tick sequence dispatches identically on every run). Stealing
//! is bounded by `C` donor probes and never loops.
//!
//! Semantics note (measured by the property tests): a ready task is
//! dispatchable again as soon as it returns to its queue, so when it is
//! the only ready work every idle CPU steals and re-dispatches it in
//! the same round. A slot is never duplicated (it moves between CPUs),
//! but tasks must be safe to run again immediately -- the same contract
//! as the single-CPU round-robin, where a lone task also runs every
//! tick. Stateful tasks should `Sleep` instead of `Continue`.

use crate::{Scheduler, TaskCtx, TaskError, TaskFlow};

/// Per-CPU schedulers with work stealing.
pub struct SmpScheduler<const N: usize, const C: usize> {
    cpus: [Scheduler<N>; C],
}

impl<const N: usize, const C: usize> Default for SmpScheduler<N, C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize, const C: usize> SmpScheduler<N, C> {
    /// Creates `C` empty per-CPU schedulers.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cpus: [const { Scheduler::new() }; C],
        }
    }

    /// Registers a task on `cpu`'s queue.
    ///
    /// # Errors
    /// [`TaskError::Full`] when that CPU's table is full (or `cpu` is
    /// out of range).
    pub fn spawn(
        &mut self,
        cpu: usize,
        name: &'static str,
        run: fn(&mut TaskCtx) -> TaskFlow,
    ) -> Result<(), TaskError> {
        self.cpus
            .get_mut(cpu)
            .ok_or(TaskError::Full)?
            .spawn(name, run)
    }

    /// Live tasks across all CPUs.
    #[must_use]
    pub fn live(&self) -> usize {
        self.cpus.iter().map(Scheduler::live).sum()
    }

    /// One tick on `cpu`: its own next awake task, else one stolen from
    /// the next CPU in the fixed rotation. Returns the dispatched
    /// task's name.
    pub fn tick(&mut self, cpu: usize) -> Option<&'static str> {
        if let Some(name) = self.cpus.get_mut(cpu)?.tick() {
            return Some(name);
        }
        for step in 1..C {
            let donor = (cpu + step) % C;
            let stolen = self.cpus.get_mut(donor).and_then(Scheduler::take_awake);
            let Some(task) = stolen else {
                continue;
            };
            let adopted = self
                .cpus
                .get_mut(cpu)
                .is_some_and(|thief| thief.adopt(task));
            if !adopted {
                // Give it back: the donor freed its slot for it.
                let _ = self.cpus.get_mut(donor).is_some_and(|d| d.adopt(task));
                continue;
            }
            return self.cpus.get_mut(cpu)?.tick();
        }
        None
    }
}
