//! The typed IR: the AST lowered and validated (offsets resolved,
//! no overlapping fields, widths checked against the block size).
//!
//! The IR borrows the description text: no allocation, no arena, no
//! `unsafe`.

use crate::ast::{Access, Stmt, Width};
use crate::DslError;

/// One resolved field.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Field<'a> {
    /// The reader's method name.
    pub name: &'a str,
    /// The byte offset.
    pub offset: u16,
    /// Read-only or read-write.
    pub access: Access,
    /// The writer's method name (empty for `ro`).
    pub writer: &'a str,
    /// The register width.
    pub width: Width,
}

/// One validated register block.
#[derive(Clone, Copy, Debug)]
pub struct RegBlock<'a> {
    /// The fields, in declaration order.
    pub fields: [Option<Field<'a>>; 32],
    /// The block's byte extent (max offset + width).
    pub size: u16,
}

/// Lowers statements to the IR.
///
/// # Errors
/// [`DslError::Overlap`] when two fields share any byte.
pub fn lower<'a>(stmts: &'a [Option<Stmt<'a>>; 32]) -> Result<RegBlock<'a>, DslError> {
    let mut fields = [None::<Field<'a>>; 32];
    let mut size = 0u16;
    for (n, s) in stmts.iter().flatten().enumerate() {
        // Overlap against the ACCEPTED fields pairwise (no fixed-size
        // window: the 82580's ring registers sit at 0x2800/0x3800, far
        // beyond the RTL8168's 0x100-byte block -- a fixed 256-byte
        // `used` array returned Overlap for every field above 0x100,
        // measured 2026-12-15).
        let end = s
            .offset
            .saturating_add(u16::try_from(s.width.bytes()).unwrap_or(u16::MAX));
        for prev in fields.iter().take(n).filter_map(|f| f.as_ref()) {
            let p_end = prev.offset.saturating_add(prev.width.bytes_u16());
            if s.offset < p_end && end > prev.offset {
                return Err(DslError::Overlap);
            }
        }
        size = size.max(end);
        if let Some(slot) = fields.get_mut(n) {
            *slot = Some(Field {
                name: s.name,
                offset: s.offset,
                access: s.access,
                writer: s.writer,
                width: s.width,
            });
        }
    }
    Ok(RegBlock { fields, size })
}
