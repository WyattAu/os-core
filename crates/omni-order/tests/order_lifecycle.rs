//! The order lifecycle: ack, partial fills, terminal states, and
//! hostile events (ADR-0025).

use omni_order::order_state::{Book, BookError, Event, OrderState};

#[test]
fn full_lifecycle_to_filled() {
    let mut b = Book::new();
    assert_eq!(b.on_new(1, 100), Ok(()));
    assert_eq!(b.get(1).map(|o| o.state), Some(OrderState::PendingNew));
    assert_eq!(b.on_event(1, Event::Ack), Ok(OrderState::Live));
    assert_eq!(
        b.on_event(1, Event::Fill { qty: 40 }),
        Ok(OrderState::PartiallyFilled)
    );
    assert_eq!(
        b.get(1).map(omni_order::order_state::Order::leaves_qty),
        Some(60)
    );
    assert_eq!(
        b.on_event(1, Event::Fill { qty: 60 }),
        Ok(OrderState::Filled)
    );
    // Terminal: no further event applies.
    assert_eq!(b.on_event(1, Event::Cancelled), Err(BookError::Terminal));
}

#[test]
fn cancel_and_reject_are_terminal() {
    let mut b = Book::new();
    assert_eq!(b.on_new(1, 10), Ok(()));
    assert_eq!(b.on_new(2, 10), Ok(()));
    assert_eq!(b.on_event(1, Event::Ack), Ok(OrderState::Live));
    assert_eq!(b.on_event(1, Event::Cancelled), Ok(OrderState::Cancelled));
    assert_eq!(b.on_event(2, Event::Rejected), Ok(OrderState::Rejected));
    assert_eq!(b.on_event(2, Event::Ack), Err(BookError::Terminal));
}

#[test]
fn hostile_events_refused() {
    let mut b = Book::new();
    assert_eq!(b.on_event(9, Event::Ack), Err(BookError::Unknown));
    assert_eq!(b.on_new(1, 10), Ok(()));
    // An ack before any pending state is fine once; a second is not.
    assert_eq!(b.on_event(1, Event::Ack), Ok(OrderState::Live));
    assert_eq!(b.on_event(1, Event::Ack), Err(BookError::Terminal));
    // Over-fill: more than the leaves quantity.
    assert_eq!(
        b.on_event(1, Event::Fill { qty: 11 }),
        Err(BookError::OverFill)
    );
    assert_eq!(b.get(1).map(|o| o.cum_qty), Some(0));
}

#[test]
fn book_is_bounded() {
    let mut b = Book::new();
    for id in 0..omni_order::order_state::BOOK_CAP as u64 {
        assert_eq!(b.on_new(id, 1), Ok(()));
    }
    assert_eq!(
        b.on_new(999, 1),
        Err(BookError::Full),
        "a full book refuses, never overwrites"
    );
}
