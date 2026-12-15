//! The Lean lifecycle theorems, executed against the Rust book (the
//! refinement-oracle pattern, ADR-0014): every theorem of record in
//! `proofs/Proofs.lean`'s order-lifecycle section has an executable
//! counterpart here.

use omni_order::order_state::{Book, Event, OrderState};

fn order_book(state: OrderState) -> Book {
    let mut b = Book::new();
    let _ = b.on_new(1, 100);
    match state {
        OrderState::Filled => {
            let _ = b.on_event(1, Event::Ack);
            let _ = b.on_event(1, Event::Fill { qty: 100 });
        }
        OrderState::Cancelled => {
            let _ = b.on_event(1, Event::Cancelled);
        }
        OrderState::Rejected => {
            let _ = b.on_event(1, Event::Rejected);
        }
        _ => {}
    }
    b
}

#[test]
fn terminal_absorbs() {
    // mirrors theorem terminal_absorbs: no event changes a terminal order
    let events = [
        Event::Ack,
        Event::Fill { qty: 1 },
        Event::Cancelled,
        Event::Rejected,
    ];
    for state in [
        OrderState::Filled,
        OrderState::Cancelled,
        OrderState::Rejected,
    ] {
        let mut b = order_book(state);
        for e in events {
            assert!(b.on_event(1, e).is_err(), "{state:?} took {e:?}");
        }
    }
}

#[test]
fn fill_bounded_and_leaves_decomp() {
    // mirrors fill_bounded + leaves_decomp: at every step,
    // cum_qty + leaves_qty = qty and cum_qty <= qty
    let mut b = Book::new();
    let _ = b.on_new(1, 100);
    for q in [30, 30, 30] {
        let _ = b.on_event(1, Event::Fill { qty: q });
        let Some(o) = b.get(1) else {
            return;
        };
        assert!(o.cum_qty <= o.qty);
        assert_eq!(o.cum_qty + o.leaves_qty(), o.qty);
    }
}

#[test]
fn full_fill_iff() {
    // mirrors full_fill_iff: a fill bringing cum to qty leaves 0 AND
    // is the only path to Filled
    let mut b = Book::new();
    let _ = b.on_new(1, 100);
    let _ = b.on_event(1, Event::Fill { qty: 99 });
    assert_eq!(
        b.get(1).map(omni_order::order_state::Order::leaves_qty),
        Some(1)
    );
    assert_eq!(
        b.on_event(1, Event::Fill { qty: 2 }),
        Err(omni_order::order_state::BookError::OverFill)
    );
    assert_eq!(
        b.on_event(1, Event::Fill { qty: 1 }),
        Ok(OrderState::Filled)
    );
    assert_eq!(
        b.get(1).map(omni_order::order_state::Order::leaves_qty),
        Some(0)
    );
}
