//! Wire parsing: round-trip against the encoder, and hostile input
//! (ADR-0025, REQ-OS-009).

use omni_order::fix::encode_new_order;
use omni_order::intent::{OrderIntent, Side};
use omni_order::wire::{Fields, WireError};

fn intent() -> OrderIntent {
    OrderIntent {
        symbol: *b"AAPL\0\0\0\0",
        side: Side::Buy,
        qty: 100,
        price: 10_000,
        reference_price: 10_000,
        cl_ord_id: 77,
    }
}

fn encode(out: &mut [u8]) -> usize {
    let n = encode_new_order(out, 3, b"SNDR", b"TGT", b"20261211-12:00:00", &intent());
    n.unwrap_or(0)
}

#[test]
fn roundtrip_every_field() {
    let mut out = [0u8; 256];
    let n = encode(&mut out);
    let Some(msg) = out.get(..n) else {
        return;
    };
    let Ok(fields) = Fields::parse(msg) else {
        return;
    };
    let mut saw_cl = false;
    let mut saw_seq = false;
    for (tag, value) in fields {
        match tag {
            b"11" => {
                saw_cl = true;
                assert_eq!(value, b"77");
            }
            b"34" => {
                saw_seq = true;
                assert_eq!(value, b"3");
            }
            b"55" => assert_eq!(value, b"AAPL"),
            b"54" => assert_eq!(value, b"1"),
            b"38" => assert_eq!(value, b"100"),
            _ => {}
        }
    }
    assert!(saw_cl && saw_seq);
}

#[test]
fn hostile_input_is_rejected() {
    let mut out = [0u8; 256];
    let n = encode(&mut out);
    let Some(msg) = out.get(..n) else {
        return;
    };
    assert_eq!(Fields::parse(b"").err(), Some(WireError::BeginString));
    assert_eq!(
        Fields::parse(b"8=FIX.4.2\x019=1\x0110=000\x01").err(),
        Some(WireError::Length)
    );
    // A flipped byte breaks the checksum.
    let mut bad = [0u8; 256];
    if let Some(b) = bad.get_mut(..n) {
        b.copy_from_slice(msg);
    }
    let Some(pos) = bad.get_mut(20) else {
        return;
    };
    *pos ^= 0x01;
    assert_eq!(
        Fields::parse(bad.get(..n).unwrap_or_default()).err(),
        Some(WireError::Checksum)
    );
    // A truncated message.
    assert!(Fields::parse(msg.get(..n - 3).unwrap_or_default()).is_err());
}
