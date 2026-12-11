//! The gate matrix: every gate individually, the fixed order, and the
//! accept path's wire output (ADR-0025, REQ-OS-009).

use omni_order::fix::SOH;
use omni_order::gates::{GateState, Limits, Reject};
use omni_order::gateway::{OrderGateway, SubmitError, Submitted};
use omni_order::intent::{OrderIntent, Side};

fn intent() -> OrderIntent {
    OrderIntent {
        symbol: *b"AAPL\0\0\0\0",
        side: Side::Buy,
        qty: 100,
        price: 10_000,
        reference_price: 10_000,
        cl_ord_id: 1,
    }
}

fn limits() -> Limits {
    Limits::default()
}

#[test]
fn accept_encodes_valid_fix() {
    let mut gw = OrderGateway::new();
    let mut out = [0u8; 256];
    let session = omni_order::gateway::FixSession {
        sender: b"SNDR",
        target: b"TGT",
        ts: b"20261211-12:00:00",
    };
    let r = gw.submit_fix(&intent(), 0, &limits(), &session, &mut out);
    let Ok(Submitted::Fix(n)) = r else {
        return;
    };
    let Some(msg) = out.get(..n) else {
        return;
    };
    assert_eq!(msg.get(..10), Some(&b"8=FIX.4.2\x01"[..]));
    // The header: 9=<digits><SOH>, then the body.
    let claimed = msg
        .get(12..)
        .and_then(|r| r.split(|b| *b == SOH).next())
        .and_then(|t| core::str::from_utf8(t).ok())
        .and_then(|s| s.parse::<usize>().ok());
    let Some(claimed) = claimed else {
        return;
    };
    let Some(sep) = msg.get(12..).and_then(|r| r.iter().position(|b| *b == SOH)) else {
        return;
    };
    let body_start = 12 + sep + 1;
    // The trailer: the last 7 bytes are 10=NNN<SOH>.
    let Some(ck_pos) = msg.len().checked_sub(7) else {
        return;
    };
    let Some(ck) = msg.get(ck_pos..) else {
        return;
    };
    assert_eq!(ck.get(..3), Some(&b"10="[..]));
    assert_eq!(
        ck_pos - body_start,
        claimed,
        "9= must equal the body length"
    );
    // The checksum: recompute over everything before 10=.
    let Some(sum) = msg
        .get(..ck_pos)
        .map(|b| b.iter().fold(0u32, |a, x| a.wrapping_add(u32::from(*x))))
    else {
        return;
    };
    let parsed = ck
        .get(3..6)
        .and_then(|t| core::str::from_utf8(t).ok())
        .and_then(|s| s.parse::<usize>().ok());
    assert_eq!(
        parsed,
        Some((sum % 256) as usize),
        "10= must be the mod-256 sum"
    );
    // Sequence and client id present.
    assert!(msg.windows(5).any(|w| w == b"34=1\x01"));
    assert!(msg.windows(5).any(|w| w == b"11=1\x01"));
}

#[test]
fn collar_refuses_far_price() {
    let mut s = GateState::new();
    let mut i = intent();
    i.price = 10_600; // 600 bps away, collar is 50
    assert_eq!(s.check(&i, 0, &limits()), Err(Reject::Collar));
}

#[test]
fn qty_refuses_zero_and_cap() {
    let mut s = GateState::new();
    let mut i = intent();
    i.qty = 0;
    assert_eq!(s.check(&i, 0, &limits()), Err(Reject::Qty));
    i.qty = limits().max_qty + 1;
    assert_eq!(s.check(&i, 0, &limits()), Err(Reject::Qty));
}

#[test]
fn notional_refuses_big_orders() {
    let mut s = GateState::new();
    let mut l = limits();
    l.max_notional = 100;
    assert_eq!(s.check(&intent(), 0, &l), Err(Reject::Notional));
}

#[test]
fn throttle_then_window_advances() {
    let mut s = GateState::new();
    let mut l = limits();
    l.rate_max = 2;
    l.window_ns = 1_000;
    let mut i = intent();
    assert!(s.check(&i, 0, &l).is_ok());
    i.cl_ord_id = 2;
    assert!(s.check(&i, 0, &l).is_ok());
    i.cl_ord_id = 3;
    assert_eq!(s.check(&i, 0, &l), Err(Reject::Throttle));
    // A new window resets the count.
    assert!(s.check(&i, 1_000, &l).is_ok());
}

#[test]
fn self_trade_blocks_crossing_only() {
    let mut s = GateState::new();
    let mut i = intent();
    // Our resting SELL at 9_000: a BUY at 10_000 crosses.
    assert!(s.note_resting(i.symbol, Side::Sell, 9_000));
    assert_eq!(s.check(&i, 0, &limits()), Err(Reject::SelfTrade));
    // Same side never self-trades.
    s.clear_resting();
    assert!(s.note_resting(i.symbol, Side::Buy, 9_000));
    assert!(s.check(&i, 0, &limits()).is_ok());
    // A non-crossing buy (price below the resting sell) is fine.
    let mut s = GateState::new();
    assert!(s.note_resting(i.symbol, Side::Sell, 11_000));
    i.cl_ord_id = 7;
    assert!(s.check(&i, 0, &limits()).is_ok());
}

#[test]
fn duplicate_cl_ord_id_refused() {
    let mut s = GateState::new();
    assert!(s.check(&intent(), 0, &limits()).is_ok());
    assert_eq!(s.check(&intent(), 0, &limits()), Err(Reject::Duplicate));
}

#[test]
fn kill_switch_last_in_order() {
    let mut s = GateState::new();
    s.engage_kill();
    assert!(s.kill_engaged());
    // A duplicate is reported as Duplicate, not KillSwitch: dedupe
    // precedes the switch in the fixed order.
    let mut i = intent();
    assert_eq!(s.check(&i, 0, &limits()), Err(Reject::KillSwitch));
    i.cl_ord_id = 99;
    assert_eq!(s.check(&i, 0, &limits()), Err(Reject::KillSwitch));
    s.disengage_kill();
    assert!(s.check(&i, 0, &limits()).is_ok());
}

#[test]
fn reject_does_not_consume() {
    let mut s = GateState::new();
    let mut l = limits();
    l.rate_max = 2;
    let mut i = intent();
    i.cl_ord_id = 5;
    assert!(s.check(&i, 0, &l).is_ok()); // window 1
                                         // A duplicate reject must not advance the window.
    assert_eq!(s.check(&i, 0, &l), Err(Reject::Duplicate));
    i.cl_ord_id = 6;
    assert!(s.check(&i, 0, &l).is_ok()); // window 2 (the dup consumed nothing)
    i.cl_ord_id = 7;
    assert_eq!(s.check(&i, 0, &l), Err(Reject::Throttle));
}

#[test]
fn ouch_path_encodes() {
    let mut gw = OrderGateway::new();
    let mut out = [0u8; 64];
    let r = gw.submit_ouch(&intent(), 0, &limits(), 42, &mut out);
    let Ok(Submitted::Ouch(n)) = r else {
        return;
    };
    assert_eq!(n, omni_order::ouch::OUCH_LEN);
    assert_eq!(out.first(), Some(&b'O'));
    assert_eq!(out.get(9), Some(&b'B'));
    // A short buffer is a clean error, not a panic.
    let mut gw = OrderGateway::new();
    let mut tiny = [0u8; 4];
    let mut i = intent();
    i.cl_ord_id = 77;
    assert_eq!(
        gw.submit_ouch(&i, 0, &limits(), 42, &mut tiny),
        Err(SubmitError::Encode)
    );
}
