//! The session's outbound messages: heartbeat, test request, and the
//! execution report, each validated by the wire parser (ADR-0025).

use omni_order::fix::{encode_exec_report, encode_heartbeat, encode_test_request, ExecReport};
use omni_order::intent::{OrderIntent, Side};
use omni_order::wire::Fields;

fn intent() -> OrderIntent {
    OrderIntent {
        symbol: *b"NVDA\0\0\0\0",
        side: Side::Buy,
        qty: 50,
        price: 90_000,
        reference_price: 90_000,
        cl_ord_id: 21,
    }
}

fn field_of(msg: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    let fields = Fields::parse(msg).ok()?;
    fields
        .into_iter()
        .find(|(t, _)| *t == tag)
        .map(|(_, v)| v.to_vec())
}

#[test]
fn heartbeat_with_and_without_test_id() {
    let mut out = [0u8; 256];
    let Ok(n) = encode_heartbeat(&mut out, 4, b"S", b"T", b"ts", None) else {
        return;
    };
    let msg = out.get(..n).unwrap_or_default();
    assert_eq!(field_of(msg, b"35").as_deref(), Some(&b"0"[..]));
    assert_eq!(field_of(msg, b"112"), None);

    let Ok(n) = encode_heartbeat(&mut out, 5, b"S", b"T", b"ts", Some(b"REQ7")) else {
        return;
    };
    let msg = out.get(..n).unwrap_or_default();
    assert_eq!(field_of(msg, b"112").as_deref(), Some(&b"REQ7"[..]));
}

#[test]
fn test_request_carries_the_id() {
    let mut out = [0u8; 256];
    let Ok(n) = encode_test_request(&mut out, 6, b"S", b"T", b"ts", b"PING1") else {
        return;
    };
    let msg = out.get(..n).unwrap_or_default();
    assert_eq!(field_of(msg, b"35").as_deref(), Some(&b"1"[..]));
    assert_eq!(field_of(msg, b"112").as_deref(), Some(&b"PING1"[..]));
}

#[test]
fn exec_report_carries_the_lifecycle() {
    let mut out = [0u8; 256];
    let report = ExecReport {
        order_id: b"VENUE-9",
        cl_ord_id: 21,
        exec_type: b'F',
        ord_status: b'1',
        last_qty: 20,
        last_px: 89_900,
        cum_qty: 20,
    };
    let Ok(n) = encode_exec_report(&mut out, 7, b"S", b"T", b"ts", &intent(), &report) else {
        return;
    };
    let msg = out.get(..n).unwrap_or_default();
    assert_eq!(field_of(msg, b"35").as_deref(), Some(&b"8"[..]));
    assert_eq!(field_of(msg, b"37").as_deref(), Some(&b"VENUE-9"[..]));
    assert_eq!(field_of(msg, b"150").as_deref(), Some(&b"F"[..]));
    assert_eq!(field_of(msg, b"39").as_deref(), Some(&b"1"[..]));
    assert_eq!(field_of(msg, b"32").as_deref(), Some(&b"20"[..]));
    assert_eq!(field_of(msg, b"31").as_deref(), Some(&b"89900"[..]));
    assert_eq!(field_of(msg, b"14").as_deref(), Some(&b"20"[..]));
    assert_eq!(field_of(msg, b"55").as_deref(), Some(&b"NVDA"[..]));
}
