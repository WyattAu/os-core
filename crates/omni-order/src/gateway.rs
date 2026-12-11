//! The gateway seam: gate first, encode second (ADR-0025).
//!
//! Venue encoding is a leaf: the same [`GateState`] serves both FIX
//! and OUCH, and switching encodings never touches the gate logic.

use crate::fix::{encode_new_order, EncodeError};
use crate::gates::{GateState, Limits, Reject};
use crate::intent::OrderIntent;
use crate::ouch::encode_order;

/// The outcome of one accepted submission.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Submitted {
    /// Encoded as FIX; the length written into the buffer.
    Fix(usize),
    /// Encoded as OUCH; the length written into the buffer.
    Ouch(usize),
}

/// Why a submission produced no wire bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SubmitError {
    /// A risk gate refused the intent.
    Reject(Reject),
    /// The encoder could not fit the message.
    Encode,
}

impl From<Reject> for SubmitError {
    fn from(r: Reject) -> Self {
        SubmitError::Reject(r)
    }
}

impl From<EncodeError> for SubmitError {
    fn from(_: EncodeError) -> Self {
        SubmitError::Encode
    }
}

/// The FIX session identity for one submission.
pub struct FixSession<'a> {
    /// `SenderCompID` (tag 49).
    pub sender: &'a [u8],
    /// `TargetCompID` (tag 56).
    pub target: &'a [u8],
    /// `SendingTime` (tag 52), pre-formatted.
    pub ts: &'a [u8],
}

/// One gateway per session: the gate state plus the FIX sequence.
pub struct OrderGateway {
    gates: GateState,
    seq: u32,
}

impl Default for OrderGateway {
    fn default() -> Self {
        Self::new()
    }
}

impl OrderGateway {
    /// A fresh gateway: empty gates, sequence 1 on the first order.
    #[must_use]
    pub const fn new() -> Self {
        OrderGateway {
            gates: GateState::new(),
            seq: 0,
        }
    }

    /// The gate state, for kill-switch and resting-order management.
    pub fn gates(&mut self) -> &mut GateState {
        &mut self.gates
    }

    /// Gates, then encodes as FIX 4.2 `NewOrderSingle`.
    ///
    /// # Errors
    /// The refusing gate, or [`SubmitError::Encode`] on a short buffer.
    pub fn submit_fix(
        &mut self,
        intent: &OrderIntent,
        now_ns: u64,
        limits: &Limits,
        session: &FixSession<'_>,
        out: &mut [u8],
    ) -> Result<Submitted, SubmitError> {
        self.gates.check(intent, now_ns, limits)?;
        self.seq += 1;
        let n = encode_new_order(
            out,
            self.seq,
            session.sender,
            session.target,
            session.ts,
            intent,
        )?;
        Ok(Submitted::Fix(n))
    }

    /// Gates, then encodes as an OUCH-shaped binary order.
    ///
    /// # Errors
    /// The refusing gate, or [`SubmitError::Encode`] on a short buffer.
    pub fn submit_ouch(
        &mut self,
        intent: &OrderIntent,
        now_ns: u64,
        limits: &Limits,
        token: u64,
        out: &mut [u8],
    ) -> Result<Submitted, SubmitError> {
        self.gates.check(intent, now_ns, limits)?;
        let n = encode_order(out, token, intent).map_err(|_| SubmitError::Encode)?;
        Ok(Submitted::Ouch(n))
    }
}
