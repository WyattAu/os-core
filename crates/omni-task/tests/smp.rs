//! SMP scheduler properties: work conservation, determinism, and
//! steal-fairness (REQ-OS-008).

use omni_task::smp::SmpScheduler;
use omni_task::{TaskCtx, TaskFlow};
use proptest::prelude::*;

fn cont(_: &mut TaskCtx) -> TaskFlow {
    TaskFlow::Continue
}

proptest! {
    /// Work conservation: with no live task nothing dispatches; with
    /// any live task every CPU dispatches (idle ones steal). A lone
    /// task is re-dispatched -- the documented contract.
    #[test]
    fn work_conserving(n in 0usize..13) {
        let mut s: SmpScheduler<4, 4> = SmpScheduler::new();
        for i in 0..n {
            let r = s.spawn(i % 4, "t", cont);
            prop_assert!(r.is_ok());
        }
        let live = s.live();
        let mut dispatched = 0;
        for c in 0..4 {
            if s.tick(c).is_some() {
                dispatched += 1;
            }
        }
        let expected = if live == 0 { 0 } else { 4 };
        prop_assert_eq!(dispatched, expected);
    }

    /// The dispatch sequence is a pure function of the script: two
    /// identical instances produce identical traces.
    #[test]
    #[allow(clippy::unreadable_literal)]
fn deterministic(seed in 0u64..1000) {
        fn trace(seed: u64) -> [Option<&'static str>; 16] {
            let mut s: SmpScheduler<4, 4> = SmpScheduler::new();
            let mut x = seed;
            let mut out = [None; 16];
            for slot in &mut out {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                if x % 3 == 0 {
                    let _ = s.spawn((x % 4) as usize, "t", cont);
                }
                *slot = s.tick((x % 4) as usize);
            }
            out
        }
        prop_assert_eq!(trace(seed), trace(seed));
    }

    /// Idle CPUs steal from a loaded one: every task runs within
    /// rounds, no starvation.
    #[test]
    fn steal_fairness(rounds in 1usize..8) {
        let mut s: SmpScheduler<4, 4> = SmpScheduler::new();
        for _ in 0..4 {
            let r = s.spawn(0, "busy", cont);
            prop_assert!(r.is_ok());
        }
        let mut total = 0usize;
        for _ in 0..rounds {
            for c in 0..4 {
                if s.tick(c).is_some() {
                    total += 1;
                }
            }
        }
        prop_assert_eq!(total, 4 * rounds);
    }
}
