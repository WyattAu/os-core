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
    let mut fields = [None; 32];
    let mut size = 0u16;
    let mut used = [false; 256];
    for (n, s) in stmts.iter().flatten().enumerate() {
        let end = usize::from(s.offset) + s.width.bytes();
        if end > used.len() {
            return Err(DslError::Overlap);
        }
        for u in used
            .get_mut(usize::from(s.offset)..end)
            .ok_or(DslError::Overlap)?
        {
            if *u {
                return Err(DslError::Overlap);
            }
            *u = true;
        }
        size = size.max(u16::try_from(end).unwrap_or(u16::MAX));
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
