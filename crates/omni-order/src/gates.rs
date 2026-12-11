//! The pre-trade risk gates (ADR-0025).
//!
//! Every intent passes the whole matrix BEFORE anything touches the
//! wire. The check order is fixed and tested: price collar, quantity
//! cap, notional cap, order rate, self-trade prevention, `cl_ord_id`
//! dedupe, kill switch.

use crate::intent::{OrderIntent, Side};

/// Why an intent was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reject {
    /// Price outside the collar around the reference.
    Collar,
    /// Quantity zero or above the cap.
    Qty,
    /// `qty * price` above the notional cap.
    Notional,
    /// Too many orders inside the rate window.
    Throttle,
    /// Would trade against our own resting order.
    SelfTrade,
    /// `cl_ord_id` already submitted (idempotent resubmit).
    Duplicate,
    /// The kill switch is engaged.
    KillSwitch,
}

/// The limits the gates enforce.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Max `|price - reference|` in basis points.
    pub collar_bps: u32,
    /// Max quantity per order.
    pub max_qty: u64,
    /// Max `qty * price` per order.
    pub max_notional: u64,
    /// Max accepted orders per window.
    pub rate_max: u32,
    /// The rate window, in ns.
    pub window_ns: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            collar_bps: 50,
            max_qty: 10_000,
            max_notional: 1_000_000_000,
            rate_max: 100,
            window_ns: 1_000_000_000,
        }
    }
}

/// Capacity of the dedupe ring.
pub const DEDUPE_CAP: usize = 64;
/// Capacity of the resting-order table.
pub const RESTING_CAP: usize = 32;

/// A resting order from our own book (self-trade prevention).
#[derive(Clone, Copy)]
struct Resting {
    symbol: [u8; 8],
    side: Side,
    price: u64,
}

/// Mutable gate state: dedupe ring, rate window, resting table, kill.
pub struct GateState {
    dedupe: [u64; DEDUPE_CAP],
    dedupe_len: usize,
    dedupe_head: usize,
    window_start_ns: u64,
    window_count: u32,
    resting: [Option<Resting>; RESTING_CAP],
    resting_len: usize,
    kill: bool,
}

impl Default for GateState {
    fn default() -> Self {
        Self::new()
    }
}

impl GateState {
    /// An empty gate state: no orders seen, no resting orders, kill off.
    #[must_use]
    pub const fn new() -> Self {
        GateState {
            dedupe: [0; DEDUPE_CAP],
            dedupe_len: 0,
            dedupe_head: 0,
            window_start_ns: 0,
            window_count: 0,
            resting: [None; RESTING_CAP],
            resting_len: 0,
            kill: false,
        }
    }

    /// Engages the kill switch: every subsequent intent is refused.
    pub fn engage_kill(&mut self) {
        self.kill = true;
    }

    /// Disengages the kill switch.
    pub fn disengage_kill(&mut self) {
        self.kill = false;
    }

    /// Whether the kill switch is engaged.
    #[must_use]
    pub fn kill_engaged(&self) -> bool {
        self.kill
    }

    /// Registers one of our own resting orders (self-trade input).
    /// Returns `false` when the table is full.
    pub fn note_resting(&mut self, symbol: [u8; 8], side: Side, price: u64) -> bool {
        let Some(slot) = self.resting.get_mut(self.resting_len) else {
            return false;
        };
        *slot = Some(Resting {
            symbol,
            side,
            price,
        });
        self.resting_len += 1;
        true
    }

    /// Drops every resting order (e.g., after a cancel-all).
    pub fn clear_resting(&mut self) {
        self.resting = [None; RESTING_CAP];
        self.resting_len = 0;
    }

    fn seen(&self, id: u64) -> bool {
        self.dedupe
            .get(..self.dedupe_len)
            .is_some_and(|s| s.contains(&id))
    }

    /// Runs the full matrix in the ADR order. On `Ok` the intent is
    /// consumed (rate window and dedupe advance); on `Err` it is not.
    ///
    /// # Errors
    /// The first gate in the fixed order that refuses the intent.
    pub fn check(
        &mut self,
        intent: &OrderIntent,
        now_ns: u64,
        limits: &Limits,
    ) -> Result<(), Reject> {
        // 1. price collar
        let diff = intent.price.abs_diff(intent.reference_price);
        if u128::from(diff) * 10_000
            > u128::from(intent.reference_price) * u128::from(limits.collar_bps)
        {
            return Err(Reject::Collar);
        }
        // 2. quantity cap
        if intent.qty == 0 || intent.qty > limits.max_qty {
            return Err(Reject::Qty);
        }
        // 3. notional cap
        if u128::from(intent.qty) * u128::from(intent.price) > u128::from(limits.max_notional) {
            return Err(Reject::Notional);
        }
        // 4. order rate
        if now_ns.saturating_sub(self.window_start_ns) >= limits.window_ns {
            self.window_start_ns = now_ns;
            self.window_count = 0;
        }
        if self.window_count >= limits.rate_max {
            return Err(Reject::Throttle);
        }
        // 5. self-trade prevention
        let resting = self.resting.get(..self.resting_len).unwrap_or(&[]);
        for r in resting.iter().flatten() {
            if r.symbol != intent.symbol || r.side == intent.side {
                continue;
            }
            let crosses = match intent.side {
                Side::Buy => intent.price >= r.price,
                Side::Sell => intent.price <= r.price,
            };
            if crosses {
                return Err(Reject::SelfTrade);
            }
        }
        // 6. cl_ord_id dedupe
        if self.seen(intent.cl_ord_id) {
            return Err(Reject::Duplicate);
        }
        // 7. kill switch (last, per ADR-0025)
        if self.kill {
            return Err(Reject::KillSwitch);
        }
        // Accepted: advance the state.
        self.window_count += 1;
        if let Some(slot) = self.dedupe.get_mut(self.dedupe_head) {
            *slot = intent.cl_ord_id;
        }
        self.dedupe_head = (self.dedupe_head + 1) % DEDUPE_CAP;
        if self.dedupe_len < DEDUPE_CAP {
            self.dedupe_len += 1;
        }
        Ok(())
    }
}
