//! The FIX session state (ADR-0025: data-plane, not kernel core).
//!
//! Pure logic, no I/O: outgoing sequence, expected incoming
//! sequence, gap classification, and heartbeat due-ness. The caller
//! owns the clock and the wire.

/// What an inbound sequence number means for the session.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Inbound {
    /// The expected message: the sequence advanced.
    InSequence,
    /// A message ahead of the expected one: resend-request time.
    Gap {
        /// The sequence we expected.
        expected: u32,
        /// The sequence that arrived.
        got: u32,
    },
    /// A message behind the expected one: a poss-dup replay, ignored.
    PossDup,
}

/// One FIX session's sequence state.
#[derive(Clone, Copy, Debug)]
pub struct Session {
    next_out: u32,
    expected_in: u32,
    last_sent_ns: u64,
    last_recv_ns: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// A fresh session: both sequences start at 1.
    #[must_use]
    pub const fn new() -> Self {
        Session {
            next_out: 1,
            expected_in: 1,
            last_sent_ns: 0,
            last_recv_ns: 0,
        }
    }

    /// Takes the next outgoing sequence number (increments).
    pub fn next_out(&mut self) -> u32 {
        let s = self.next_out;
        self.next_out = self.next_out.saturating_add(1);
        s
    }

    /// The outgoing sequence the next message will carry.
    #[must_use]
    pub fn peek_out(&self) -> u32 {
        self.next_out
    }

    /// The incoming sequence the session expects next.
    #[must_use]
    pub fn expected_in(&self) -> u32 {
        self.expected_in
    }

    /// Classifies an inbound message by its sequence number.
    ///
    /// A poss-dup is recognised both by the flag and by a sequence
    /// below the expected one (a replay after a resend request).
    pub fn on_inbound(&mut self, seq: u32, poss_dup: bool, now_ns: u64) -> Inbound {
        self.last_recv_ns = now_ns;
        if poss_dup || seq < self.expected_in {
            return Inbound::PossDup;
        }
        if seq > self.expected_in {
            return Inbound::Gap {
                expected: self.expected_in,
                got: seq,
            };
        }
        self.expected_in = self.expected_in.saturating_add(1);
        Inbound::InSequence
    }

    /// Marks an outgoing send at `now_ns` (heartbeats reset the clock).
    pub fn note_sent(&mut self, now_ns: u64) {
        self.last_sent_ns = now_ns;
    }

    /// Marks an inbound reception at `now_ns`.
    pub fn note_recv(&mut self, now_ns: u64) {
        self.last_recv_ns = now_ns;
    }

    /// Whether `interval_ns` has elapsed since the last send.
    #[must_use]
    pub fn heartbeat_due(&self, now_ns: u64, interval_ns: u64) -> bool {
        now_ns.saturating_sub(self.last_sent_ns) >= interval_ns
    }

    /// Whether the peer has gone quiet for `interval_ns` (test-request
    /// time, then disconnect if it stays quiet).
    #[must_use]
    pub fn peer_quiet(&self, now_ns: u64, interval_ns: u64) -> bool {
        now_ns.saturating_sub(self.last_recv_ns) >= interval_ns
    }
}
