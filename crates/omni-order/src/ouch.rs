//! OUCH-shaped binary encoder (the latency-path leaf).
//!
//! This is an OUCH-*shaped* layout, documented and stable, not a
//! specific venue's wire format: `[type 'O'][token u64 BE][side u8]
//! [shares u32 BE][stock u64 BE][price u32 BE][tif u8]` = 27 bytes.

use crate::intent::OrderIntent;

/// The encoded OUCH order size.
pub const OUCH_LEN: usize = 27;

/// Why encoding failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OuchError {
    /// The output buffer is too small.
    Buffer,
}

/// Encodes one order into `out`; returns [`OUCH_LEN`].
///
/// `qty` and `price` are saturated to `u32` (the field width).
///
/// # Errors
/// [`OuchError::Buffer`] when `out` is shorter than [`OUCH_LEN`].
pub fn encode_order(out: &mut [u8], token: u64, intent: &OrderIntent) -> Result<usize, OuchError> {
    let mut w = Sink { out, pos: 0 };
    w.bytes(b"O")?;
    w.bytes(&token.to_be_bytes())?;
    w.bytes(&[intent.side.ouch()])?;
    w.bytes(&u32::try_from(intent.qty).unwrap_or(u32::MAX).to_be_bytes())?;
    w.bytes(&intent.symbol)?;
    w.bytes(
        &u32::try_from(intent.price)
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    )?;
    w.bytes(b"0")?; // TimeInForce: day
    debug_assert_eq!(w.pos, OUCH_LEN);
    Ok(w.pos)
}

struct Sink<'a> {
    out: &'a mut [u8],
    pos: usize,
}

impl Sink<'_> {
    fn bytes(&mut self, b: &[u8]) -> Result<(), OuchError> {
        let end = self.pos + b.len();
        let dst = self.out.get_mut(self.pos..end).ok_or(OuchError::Buffer)?;
        dst.copy_from_slice(b);
        self.pos = end;
        Ok(())
    }
}
