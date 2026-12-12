//! Order-entry gateway seam (REQ-OS-009, ADR-0025).
//!
//! One seam, two encodings: an [`intent::OrderIntent`] passes the
//! [`gates`] risk matrix and is then encoded as FIX 4.2 ([`fix`]) or
//! OUCH ([`ouch`]). The gates always run BEFORE the wire write; venue
//! encoding is a leaf, never a branch in the gate logic.
//!
//! The check order is fixed by ADR-0025 and covered per-gate by the
//! integration tests: price collar, quantity cap, notional cap, order
//! rate, self-trade prevention, `cl_ord_id` dedupe, kill switch.
//!
//! `no_std`, no allocation, no `unsafe`: the encoders write into a
//! caller-provided buffer, and the gate state is fixed-capacity.

#![no_std]

pub mod fix;
pub mod gates;
pub mod gateway;
pub mod intent;
pub mod order_state;
pub mod ouch;
pub mod session;
pub mod wire;

/// Writes `v` as ASCII decimal digits; returns the digit count, or
/// `None` when `out` cannot hold it.
fn write_u64(out: &mut [u8], v: u64) -> Option<usize> {
    let mut tmp = [0u8; 20];
    let mut n = 0usize;
    let mut x = v;
    loop {
        *tmp.get_mut(n)? = b'0' + u8::try_from(x % 10).ok()?;
        n += 1;
        x /= 10;
        if x == 0 {
            break;
        }
    }
    if out.len() < n {
        return None;
    }
    for i in 0..n {
        *out.get_mut(i)? = *tmp.get(n - 1 - i)?;
    }
    Some(n)
}
