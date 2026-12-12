//! The FIX session state: sequence advance, gaps, poss-dup, heartbeat
//! timing (ADR-0025).

use omni_order::session::{Inbound, Session};

#[test]
fn sequences_advance_independently() {
    let mut s = Session::new();
    assert_eq!(s.next_out(), 1);
    assert_eq!(s.next_out(), 2);
    assert_eq!(s.peek_out(), 3);
    assert_eq!(s.expected_in(), 1);
    assert_eq!(s.on_inbound(1, false, 0), Inbound::InSequence);
    assert_eq!(s.expected_in(), 2);
}

#[test]
fn gap_names_both_ends() {
    let mut s = Session::new();
    assert_eq!(s.on_inbound(1, false, 0), Inbound::InSequence);
    assert_eq!(
        s.on_inbound(5, false, 0),
        Inbound::Gap {
            expected: 2,
            got: 5
        }
    );
    // The gap does not advance the expectation: the resend replay fills it.
    assert_eq!(s.expected_in(), 2);
    assert_eq!(s.on_inbound(2, true, 0), Inbound::PossDup);
    assert_eq!(s.on_inbound(2, false, 0), Inbound::InSequence);
}

#[test]
fn stale_or_flagged_is_poss_dup() {
    let mut s = Session::new();
    assert_eq!(s.on_inbound(1, false, 0), Inbound::InSequence);
    assert_eq!(s.on_inbound(1, false, 0), Inbound::PossDup);
    assert_eq!(s.on_inbound(9, true, 0), Inbound::PossDup);
    assert_eq!(s.expected_in(), 2);
}

#[test]
fn heartbeat_and_peer_quiet() {
    let mut s = Session::new();
    assert!(!s.heartbeat_due(100, 1_000));
    s.note_sent(100);
    assert!(s.heartbeat_due(1_100, 1_000));
    assert!(!s.peer_quiet(999, 1_000));
    s.note_recv(500);
    assert!(!s.peer_quiet(1_400, 1_000));
    assert!(s.peer_quiet(1_500, 1_000));
}
