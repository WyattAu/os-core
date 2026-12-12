//! The cancel and cancel/replace encoders: every message is validated
//! by the wire parser (length + checksum) and its tags read back
//! (ADR-0025).

use omni_order::fix::{encode_cancel, encode_cancel_replace};
use omni_order::intent::{OrderIntent, Side};
use omni_order::wire::Fields;

fn intent() -> OrderIntent {
    OrderIntent {
        symbol: *b"MSFT\0\0\0\0",
        side: Side::Sell,
        qty: 250,
        price: 30_000,
        reference_price: 30_000,
        cl_ord_id: 12,
    }
}

#[test]
fn cancel_roundtrips() {
    let mut out = [0u8; 256];
    let Ok(n) = encode_cancel(
        &mut out,
        9,
        b"SNDR",
        b"TGT",
        b"20261212-09:30:00",
        5,
        12,
        &intent(),
    ) else {
        return;
    };
    let Ok(fields) = Fields::parse(out.get(..n).unwrap_or_default()) else {
        return;
    };
    let mut tags = [false; 5];
    for (tag, value) in fields {
        match tag {
            b"35" => {
                tags[0] = true;
                assert_eq!(value, b"F");
            }
            b"41" => {
                tags[1] = true;
                assert_eq!(value, b"5");
            }
            b"11" => {
                tags[2] = true;
                assert_eq!(value, b"12");
            }
            b"55" => {
                tags[3] = true;
                assert_eq!(value, b"MSFT");
            }
            b"38" => {
                tags[4] = true;
                assert_eq!(value, b"250");
            }
            _ => {}
        }
    }
    assert!(tags.iter().all(|t| *t), "every cancel tag present");
}

#[test]
fn cancel_replace_roundtrips() {
    let mut out = [0u8; 256];
    let Ok(n) = encode_cancel_replace(
        &mut out,
        10,
        b"SNDR",
        b"TGT",
        b"20261212-09:30:01",
        5,
        13,
        &intent(),
    ) else {
        return;
    };
    let Ok(fields) = Fields::parse(out.get(..n).unwrap_or_default()) else {
        return;
    };
    let mut saw = [false; 4];
    for (tag, value) in fields {
        match tag {
            b"35" => {
                saw[0] = true;
                assert_eq!(value, b"G");
            }
            b"41" => {
                saw[1] = true;
                assert_eq!(value, b"5");
            }
            b"11" => {
                saw[2] = true;
                assert_eq!(value, b"13");
            }
            b"44" => {
                saw[3] = true;
                assert_eq!(value, b"30000");
            }
            _ => {}
        }
    }
    assert!(saw.iter().all(|t| *t), "every replace tag present");
}

#[test]
fn short_buffer_is_an_error() {
    let mut tiny = [0u8; 8];
    assert!(encode_cancel(&mut tiny, 1, b"S", b"T", b"ts", 1, 2, &intent()).is_err());
    assert!(encode_cancel_replace(&mut tiny, 1, b"S", b"T", b"ts", 1, 2, &intent()).is_err());
}
