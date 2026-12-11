//! The order intent: one order described before the gates and the
//! encoding (ADR-0025).

/// The side of an order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// Buy.
    Buy,
    /// Sell.
    Sell,
}

impl Side {
    /// The FIX tag-54 value.
    #[must_use]
    pub const fn fix(self) -> u8 {
        match self {
            Side::Buy => b'1',
            Side::Sell => b'2',
        }
    }

    /// The OUCH side byte.
    #[must_use]
    pub const fn ouch(self) -> u8 {
        match self {
            Side::Buy => b'B',
            Side::Sell => b'S',
        }
    }
}

/// One order, before the risk gates and the encoding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OrderIntent {
    /// Venue symbol, ASCII, zero-padded.
    pub symbol: [u8; 8],
    /// Buy or sell.
    pub side: Side,
    /// Quantity in shares/contracts (must be non-zero).
    pub qty: u64,
    /// Limit price in fixed-point ticks.
    pub price: u64,
    /// The reference price the collar compares against (tick store).
    pub reference_price: u64,
    /// Client order id: the idempotency key.
    pub cl_ord_id: u64,
}

impl OrderIntent {
    /// The symbol as a trimmed byte slice.
    #[must_use]
    pub fn symbol_bytes(&self) -> &[u8] {
        let n = self
            .symbol
            .iter()
            .rposition(|b| *b != 0)
            .map_or(0, |i| i + 1);
        self.symbol.get(..n).unwrap_or(&[])
    }
}
