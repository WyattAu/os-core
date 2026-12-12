//! FIX wire parsing: field iteration with length and checksum
//! validation (the drop-copy / venue-simulator consumer side,
//! ADR-0025).
//!
//! `no_std`, allocation-free, no `unsafe`: fields are yielded as
//! `(tag, value)` byte slices borrowed from the message.

/// Why a message failed to parse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WireError {
    /// The begin-string `8=` is missing or not FIX 4.2.
    BeginString,
    /// A field without `=` or without its terminating SOH.
    Malformed,
    /// The `9=` body length disagrees with the message.
    Length,
    /// The `10=` checksum disagrees with the recomputed sum.
    Checksum,
}

/// One parsed FIX message: an iterator of `(tag, value)` fields.
// (Not `Copy`: `Iterator::next` advances it, and a silently-copied
// iterator is a footgun.)
pub struct Fields<'a> {
    rest: &'a [u8],
}

impl<'a> Fields<'a> {
    /// Validates and splits one FIX message.
    ///
    /// # Errors
    /// [`WireError`] when the framing, the body length, or the
    /// checksum does not check out.
    pub fn parse(msg: &'a [u8]) -> Result<Self, WireError> {
        if !msg.starts_with(b"8=FIX.4.2\x01") {
            return Err(WireError::BeginString);
        }
        // 9=<len><1>: the body length is the byte count between the
        // separator after 9= and the 10= tag.
        let after9 = msg.get(10..).ok_or(WireError::Length)?;
        let sep = after9
            .iter()
            .position(|b| *b == 0x01)
            .ok_or(WireError::Length)?;
        let len_txt = after9.get(..sep).ok_or(WireError::Length)?;
        let len_txt = len_txt.strip_prefix(b"9=").ok_or(WireError::Length)?;
        let mut claimed: usize = 0;
        for b in len_txt {
            let d = b.checked_sub(b'0').ok_or(WireError::Length)?;
            if d > 9 {
                return Err(WireError::Length);
            }
            claimed = claimed * 10 + usize::from(d);
        }
        let body_start = 10 + sep + 1;
        let body_end = body_start.checked_add(claimed).ok_or(WireError::Length)?;
        // 10=NNN<1> must follow exactly.
        let trailer = msg.get(body_end..).ok_or(WireError::Length)?;
        if trailer.len() != 7 || !trailer.starts_with(b"10=") || trailer.get(6) != Some(&0x01) {
            return Err(WireError::Length);
        }
        let mut sum: u32 = 0;
        let body = msg.get(..body_end).ok_or(WireError::Length)?;
        for b in body {
            sum = sum.wrapping_add(u32::from(*b));
        }
        let mut ck: u32 = 0;
        for b in trailer.get(3..6).ok_or(WireError::Checksum)? {
            let d = b.checked_sub(b'0').ok_or(WireError::Checksum)?;
            if d > 9 {
                return Err(WireError::Checksum);
            }
            ck = ck * 10 + u32::from(d);
        }
        if ck != sum % 256 {
            return Err(WireError::Checksum);
        }
        Ok(Fields {
            rest: msg.get(body_start..body_end).ok_or(WireError::Length)?,
        })
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let sep = self.rest.iter().position(|b| *b == 0x01)?;
        let field = self.rest.get(..sep)?;
        self.rest = self.rest.get(sep + 1..)?;
        let eq = field.iter().position(|b| *b == b'=')?;
        Some((field.get(..eq)?, field.get(eq + 1..)?))
    }
}
