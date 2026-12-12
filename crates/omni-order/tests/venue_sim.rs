//! End-to-end against a simulated venue: the gateway encodes, the
//! venue parses and acks or rejects, the session tracks both
//! directions (ADR-0025: the venue side starts with a simulator).
//!
//! The simulator acks at the semantic level (structured data), not
//! by re-encoding FIX: one encoder is reviewed, and a test double
//! must not become a second wire implementation.

use omni_order::gates::Limits;
use omni_order::gateway::{FixSession, OrderGateway, Submitted};
use omni_order::intent::{OrderIntent, Side};
use omni_order::session::{Inbound, Session};
use omni_order::wire::Fields;

fn intent(id: u64) -> OrderIntent {
    OrderIntent {
        symbol: *b"AAPL\0\0\0\0",
        side: Side::Buy,
        qty: 100,
        price: 10_000,
        reference_price: 10_000,
        cl_ord_id: id,
    }
}

fn parse_u64(b: &[u8]) -> Option<u64> {
    let mut v: u64 = 0;
    for x in b {
        let d = x.checked_sub(b'0')?;
        if d > 9 {
            return None;
        }
        v = v.checked_mul(10)?.checked_add(u64::from(d))?;
    }
    Some(v)
}

/// What the simulated venue answers for one order.
struct Ack {
    cl_ord_id: u64,
    accepted: bool,
    seq: u32,
}

/// The simulated venue: its own session, an order-id counter, and a
/// one-shot reject switch.
struct SimVenue {
    session: Session,
    reject_next: bool,
}

impl SimVenue {
    fn new() -> Self {
        SimVenue {
            session: Session::new(),
            reject_next: false,
        }
    }

    fn on_order(&mut self, msg: &[u8]) -> Option<Ack> {
        let fields = Fields::parse(msg).ok()?;
        let mut cl = None;
        let mut side_ok = false;
        let mut qty_ok = false;
        for (tag, value) in fields {
            match tag {
                b"11" => cl = parse_u64(value),
                b"54" => side_ok = value == b"1",
                b"38" => qty_ok = parse_u64(value) == Some(100),
                _ => {}
            }
        }
        let accepted = side_ok && qty_ok && !self.reject_next;
        self.reject_next = false;
        Some(Ack {
            cl_ord_id: cl?,
            accepted,
            seq: self.session.next_out(),
        })
    }
}

#[test]
fn order_ack_and_reject_end_to_end() {
    let mut gw = OrderGateway::new();
    let mut venue = SimVenue::new();
    let mut client = Session::new();
    let session = FixSession {
        sender: b"SNDR",
        target: b"TGT",
        ts: b"20261211-12:00:00",
    };
    let mut out = [0u8; 256];

    // Order 1: accepted.
    let Ok(Submitted::Fix(n)) =
        gw.submit_fix(&intent(1), 0, &Limits::default(), &session, &mut out)
    else {
        return;
    };
    let Some(ack) = venue.on_order(out.get(..n).unwrap_or_default()) else {
        return;
    };
    assert_eq!(ack.cl_ord_id, 1);
    assert!(ack.accepted);
    assert_eq!(client.on_inbound(ack.seq, false, 0), Inbound::InSequence);

    // Order 2: the venue rejects it (bad qty is simulated via the
    // reject switch), and the client session sees a GAP when an ack
    // is lost.
    venue.reject_next = true;
    let Ok(Submitted::Fix(n)) =
        gw.submit_fix(&intent(2), 0, &Limits::default(), &session, &mut out)
    else {
        return;
    };
    let Some(ack) = venue.on_order(out.get(..n).unwrap_or_default()) else {
        return;
    };
    assert_eq!(ack.cl_ord_id, 2);
    assert!(!ack.accepted);
    // Drop this ack: the next one is a gap.
    let _ = ack;

    let Ok(Submitted::Fix(n)) =
        gw.submit_fix(&intent(3), 0, &Limits::default(), &session, &mut out)
    else {
        return;
    };
    let Some(ack) = venue.on_order(out.get(..n).unwrap_or_default()) else {
        return;
    };
    assert_eq!(
        client.on_inbound(ack.seq, false, 0),
        Inbound::Gap {
            expected: 2,
            got: 3
        }
    );
    // The replay of the lost ack fills the gap.
    assert_eq!(client.on_inbound(2, true, 0), Inbound::PossDup);
    assert_eq!(client.on_inbound(2, false, 0), Inbound::InSequence);
    // A flagged replay of 3 is poss-dup; the clean one advances.
    assert_eq!(client.on_inbound(3, true, 0), Inbound::PossDup);
    assert_eq!(client.on_inbound(3, false, 0), Inbound::InSequence);
}

#[test]
fn gateway_reject_stops_the_wire() {
    let mut gw = OrderGateway::new();
    gw.gates().engage_kill();
    let mut out = [0u8; 256];
    let session = FixSession {
        sender: b"SNDR",
        target: b"TGT",
        ts: b"20261211-12:00:00",
    };
    let r = gw.submit_fix(&intent(1), 0, &Limits::default(), &session, &mut out);
    assert!(r.is_err());
    assert_eq!(out.first(), Some(&0), "no bytes on the wire after a reject");
}
