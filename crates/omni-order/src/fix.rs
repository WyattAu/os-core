//! FIX 4.2 `NewOrderSingle` (35=D) encoder.
//!
//! The message layout is the classic FIX 4.2 order: `8` begin-string,
//! `9` body length, then the body (`35`, `49`, `56`, `34`, `52`, `11`,
//! `21`, `55`, `54`, `38`, `40`, `44`, `59`), then `10` checksum. The
//! checksum is the modulo-256 sum of every byte before `10=`.

use crate::intent::OrderIntent;
use crate::write_u64;

/// The FIX field separator.
pub const SOH: u8 = 0x01;

/// Why encoding failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EncodeError {
    /// The output buffer is too small.
    Buffer,
}

/// Encodes a `NewOrderSingle` into `out`; returns the message length.
///
/// `ts` is the sending-time field (tag 52) already formatted
/// (`YYYYMMDD-HH:MM:SS`), and `seq` the session sequence number.
///
/// # Errors
/// [`EncodeError::Buffer`] when `out` cannot hold the message.
pub fn encode_new_order(
    out: &mut [u8],
    seq: u32,
    sender: &[u8],
    target: &[u8],
    ts: &[u8],
    intent: &OrderIntent,
) -> Result<usize, EncodeError> {
    encode_body(out, |w| {
        w.field(b"35", b"D")?;
        w.field(b"49", sender)?;
        w.field(b"56", target)?;
        w.num(b"34", u64::from(seq))?;
        w.field(b"52", ts)?;
        w.num(b"11", intent.cl_ord_id)?;
        w.field(b"21", b"1")?; // OrderCapacity
        w.field(b"55", intent.symbol_bytes())?;
        w.field(b"54", &[intent.side.fix()])?;
        w.num(b"38", intent.qty)?;
        w.field(b"40", b"2")?; // OrdType: limit
        w.num(b"44", intent.price)?;
        w.field(b"59", b"0")?; // TimeInForce: day
        Ok(())
    })
}

/// Encodes an `OrderCancelRequest` (35=F): the original id, the new
/// client id, symbol, side, and the quantity to cancel.
///
/// # Errors
/// [`EncodeError::Buffer`] when `out` cannot hold the message.
#[allow(clippy::too_many_arguments)] // a wire encoder's fields are the wire
pub fn encode_cancel(
    out: &mut [u8],
    seq: u32,
    sender: &[u8],
    target: &[u8],
    ts: &[u8],
    orig_cl_ord_id: u64,
    cl_ord_id: u64,
    intent: &OrderIntent,
) -> Result<usize, EncodeError> {
    encode_body(out, |w| {
        w.field(b"35", b"F")?;
        w.field(b"49", sender)?;
        w.field(b"56", target)?;
        w.num(b"34", u64::from(seq))?;
        w.field(b"52", ts)?;
        w.num(b"41", orig_cl_ord_id)?;
        w.num(b"11", cl_ord_id)?;
        w.field(b"55", intent.symbol_bytes())?;
        w.field(b"54", &[intent.side.fix()])?;
        w.num(b"38", intent.qty)?;
        Ok(())
    })
}

/// Encodes an `OrderCancelReplaceRequest` (35=G): the original id,
/// the new id, and the replacement terms.
///
/// # Errors
/// [`EncodeError::Buffer`] when `out` cannot hold the message.
#[allow(clippy::too_many_arguments)] // a wire encoder's fields are the wire
pub fn encode_cancel_replace(
    out: &mut [u8],
    seq: u32,
    sender: &[u8],
    target: &[u8],
    ts: &[u8],
    orig_cl_ord_id: u64,
    cl_ord_id: u64,
    intent: &OrderIntent,
) -> Result<usize, EncodeError> {
    encode_body(out, |w| {
        w.field(b"35", b"G")?;
        w.field(b"49", sender)?;
        w.field(b"56", target)?;
        w.num(b"34", u64::from(seq))?;
        w.field(b"52", ts)?;
        w.num(b"41", orig_cl_ord_id)?;
        w.num(b"11", cl_ord_id)?;
        w.field(b"55", intent.symbol_bytes())?;
        w.field(b"54", &[intent.side.fix()])?;
        w.num(b"38", intent.qty)?;
        w.field(b"40", b"2")?;
        w.num(b"44", intent.price)?;
        Ok(())
    })
}

/// Encodes a `Heartbeat` (35=0), carrying `test_req_id` when the peer
/// asked for one (tag 112).
///
/// # Errors
/// [`EncodeError::Buffer`] when `out` cannot hold the message.
pub fn encode_heartbeat(
    out: &mut [u8],
    seq: u32,
    sender: &[u8],
    target: &[u8],
    ts: &[u8],
    test_req_id: Option<&[u8]>,
) -> Result<usize, EncodeError> {
    encode_body(out, |w| {
        w.field(b"35", b"0")?;
        w.field(b"49", sender)?;
        w.field(b"56", target)?;
        w.num(b"34", u64::from(seq))?;
        w.field(b"52", ts)?;
        if let Some(id) = test_req_id {
            w.field(b"112", id)?;
        }
        Ok(())
    })
}

/// Encodes a `TestRequest` (35=1): asks the peer for a heartbeat.
///
/// # Errors
/// [`EncodeError::Buffer`] when `out` cannot hold the message.
pub fn encode_test_request(
    out: &mut [u8],
    seq: u32,
    sender: &[u8],
    target: &[u8],
    ts: &[u8],
    test_req_id: &[u8],
) -> Result<usize, EncodeError> {
    encode_body(out, |w| {
        w.field(b"35", b"1")?;
        w.field(b"49", sender)?;
        w.field(b"56", target)?;
        w.num(b"34", u64::from(seq))?;
        w.field(b"52", ts)?;
        w.field(b"112", test_req_id)?;
        Ok(())
    })
}

/// One execution report's variable content.
#[derive(Clone, Copy)]
pub struct ExecReport<'a> {
    /// The venue's order id (tag 37).
    pub order_id: &'a [u8],
    /// The client order id (tag 11).
    pub cl_ord_id: u64,
    /// `ExecType` (tag 150): 0=new, 4=cancelled, 8=rejected, F=trade.
    pub exec_type: u8,
    /// `OrdStatus` (tag 39): 0=new, 1=partial, 2=filled, 4=cancelled, 8=rejected.
    pub ord_status: u8,
    /// Last executed quantity (tag 32).
    pub last_qty: u64,
    /// Last executed price (tag 31).
    pub last_px: u64,
    /// Cumulative quantity (tag 14).
    pub cum_qty: u64,
}

/// Encodes an `ExecutionReport` (35=8).
///
/// # Errors
/// [`EncodeError::Buffer`] when `out` cannot hold the message.
#[allow(clippy::too_many_arguments)] // a wire encoder's fields are the wire
pub fn encode_exec_report(
    out: &mut [u8],
    seq: u32,
    sender: &[u8],
    target: &[u8],
    ts: &[u8],
    intent: &OrderIntent,
    report: &ExecReport<'_>,
) -> Result<usize, EncodeError> {
    encode_body(out, |w| {
        w.field(b"35", b"8")?;
        w.field(b"49", sender)?;
        w.field(b"56", target)?;
        w.num(b"34", u64::from(seq))?;
        w.field(b"52", ts)?;
        w.field(b"37", report.order_id)?;
        w.num(b"11", report.cl_ord_id)?;
        w.field(b"150", &[report.exec_type])?;
        w.field(b"39", &[report.ord_status])?;
        w.field(b"55", intent.symbol_bytes())?;
        w.field(b"54", &[intent.side.fix()])?;
        w.num(b"32", report.last_qty)?;
        w.num(b"31", report.last_px)?;
        w.num(b"14", report.cum_qty)?;
        Ok(())
    })
}

/// The shared message writer: body first at a reserved prefix, then
/// the 9= length and 10= checksum around it.
fn encode_body(
    out: &mut [u8],
    f: impl FnOnce(&mut Writer<'_>) -> Result<(), EncodeError>,
) -> Result<usize, EncodeError> {
    // 8=FIX.4.2<1> 9=<up to 6 digits><1>
    const PREFIX_MAX: usize = 10 + 2 + 6 + 1;
    if out.len() < PREFIX_MAX {
        return Err(EncodeError::Buffer);
    }
    let body_start = PREFIX_MAX;
    let body_end = {
        let mut w = Writer {
            out,
            pos: body_start,
        };
        f(&mut w)?;
        w.pos
    };
    let body_len = body_end - body_start;
    // Shift the body left so the 9= digits sit flush against the
    // separator, then write the header over the gap.
    let new_prefix = PREFIX_MAX - 6 + digits_len(body_len);
    out.copy_within(body_start..body_end, new_prefix);
    {
        let mut w = Writer { out, pos: 0 };
        w.raw(b"8=FIX.4.2")?;
        w.byte(SOH)?;
        w.num(b"9", body_len as u64)?;
    }
    let end = new_prefix + body_len;
    // The checksum covers everything before 10=.
    let sum = out
        .get(..end)
        .ok_or(EncodeError::Buffer)?
        .iter()
        .fold(0u32, |a, b| a.wrapping_add(u32::from(*b)));
    let checksum = u8::try_from(sum % 256).unwrap_or(0);
    let ck = [
        b'0' + (checksum / 100) % 10,
        b'0' + (checksum / 10) % 10,
        b'0' + checksum % 10,
    ];
    let mut w = Writer { out, pos: end };
    w.field(b"10", &ck)?;
    Ok(w.pos)
}

/// The ASCII digit count of `v` (at least one).
fn digits_len(v: usize) -> usize {
    let mut n = 1;
    let mut x = v;
    while x >= 10 {
        x /= 10;
        n += 1;
    }
    n
}

struct Writer<'a> {
    out: &'a mut [u8],
    pos: usize,
}

impl Writer<'_> {
    fn byte(&mut self, b: u8) -> Result<(), EncodeError> {
        *self.out.get_mut(self.pos).ok_or(EncodeError::Buffer)? = b;
        self.pos += 1;
        Ok(())
    }

    fn raw(&mut self, b: &[u8]) -> Result<(), EncodeError> {
        let end = self.pos + b.len();
        let dst = self.out.get_mut(self.pos..end).ok_or(EncodeError::Buffer)?;
        dst.copy_from_slice(b);
        self.pos = end;
        Ok(())
    }

    fn field(&mut self, tag: &[u8], value: &[u8]) -> Result<(), EncodeError> {
        self.raw(tag)?;
        self.byte(b'=')?;
        self.raw(value)?;
        self.byte(SOH)
    }

    fn num(&mut self, tag: &[u8], v: u64) -> Result<(), EncodeError> {
        let mut tmp = [0u8; 20];
        let n = write_u64(&mut tmp, v).ok_or(EncodeError::Buffer)?;
        let digits = tmp.get(..n).ok_or(EncodeError::Buffer)?;
        self.field(tag, digits)
    }
}
