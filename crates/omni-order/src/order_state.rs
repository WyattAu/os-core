//! The client-side order lifecycle (ADR-0025).
//!
//! One fixed-capacity book tracking every order from `PendingNew`
//! through its terminal state. Executions are matched by
//! `cl_ord_id`; hostile input (unknown id, over-fill, duplicate
//! terminal event) is refused, never panicking.

/// The lifecycle state of one order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OrderState {
    /// Sent, no venue answer yet.
    PendingNew,
    /// The venue accepted it.
    Live,
    /// Partially filled, still live.
    PartiallyFilled,
    /// Fully filled (terminal).
    Filled,
    /// Cancelled (terminal).
    Cancelled,
    /// Refused by the venue (terminal).
    Rejected,
}

impl OrderState {
    /// Whether the order is done.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            OrderState::Filled | OrderState::Cancelled | OrderState::Rejected
        )
    }
}

/// One order in the book.
#[derive(Clone, Copy)]
pub struct Order {
    /// The client order id.
    pub cl_ord_id: u64,
    /// The current state.
    pub state: OrderState,
    /// The original quantity.
    pub qty: u64,
    /// How much has executed.
    pub cum_qty: u64,
}

impl Order {
    /// The remaining quantity.
    #[must_use]
    pub const fn leaves_qty(&self) -> u64 {
        self.qty.saturating_sub(self.cum_qty)
    }
}

/// Capacity of the order book.
pub const BOOK_CAP: usize = 64;

/// Why an event was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BookError {
    /// No order with that `cl_ord_id`.
    Unknown,
    /// The order is already in a terminal state.
    Terminal,
    /// The execution quantity exceeds the leaves quantity.
    OverFill,
    /// The book is full.
    Full,
}

/// One execution event from the venue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// The venue accepted the order.
    Ack,
    /// A fill of `qty` (partial or full).
    Fill {
        /// The executed quantity.
        qty: u64,
    },
    /// The venue cancelled the remainder.
    Cancelled,
    /// The venue rejected the order.
    Rejected,
}

/// The fixed-capacity order book.
pub struct Book {
    orders: [Option<Order>; BOOK_CAP],
    len: usize,
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

impl Book {
    /// An empty book.
    #[must_use]
    pub const fn new() -> Self {
        Book {
            orders: [None; BOOK_CAP],
            len: 0,
        }
    }

    /// Registers a newly sent order as `PendingNew`.
    ///
    /// # Errors
    /// [`BookError::Full`] when the book cannot hold another order.
    pub fn on_new(&mut self, cl_ord_id: u64, qty: u64) -> Result<(), BookError> {
        let Some(slot) = self.orders.get_mut(self.len) else {
            return Err(BookError::Full);
        };
        *slot = Some(Order {
            cl_ord_id,
            state: OrderState::PendingNew,
            qty,
            cum_qty: 0,
        });
        self.len += 1;
        Ok(())
    }

    /// Looks one order up.
    #[must_use]
    pub fn get(&self, cl_ord_id: u64) -> Option<&Order> {
        self.orders
            .iter()
            .flatten()
            .find(|o| o.cl_ord_id == cl_ord_id)
    }

    /// Applies one venue event to the order with `cl_ord_id`; returns
    /// the state after the event.
    ///
    /// # Errors
    /// [`BookError::Unknown`] for an unregistered id, or
    /// [`BookError::Terminal`] / [`BookError::OverFill`] for an event
    /// that does not fit the lifecycle.
    pub fn on_event(&mut self, cl_ord_id: u64, event: Event) -> Result<OrderState, BookError> {
        let order = self
            .orders
            .iter_mut()
            .flatten()
            .find(|o| o.cl_ord_id == cl_ord_id)
            .ok_or(BookError::Unknown)?;
        if order.state.is_terminal() {
            return Err(BookError::Terminal);
        }
        match event {
            Event::Ack => {
                if order.state != OrderState::PendingNew {
                    return Err(BookError::Terminal);
                }
                order.state = OrderState::Live;
            }
            Event::Fill { qty } => {
                if qty > order.leaves_qty() {
                    return Err(BookError::OverFill);
                }
                order.cum_qty += qty;
                order.state = if order.leaves_qty() == 0 {
                    OrderState::Filled
                } else {
                    OrderState::PartiallyFilled
                };
            }
            Event::Cancelled => order.state = OrderState::Cancelled,
            Event::Rejected => order.state = OrderState::Rejected,
        }
        Ok(order.state)
    }
}
