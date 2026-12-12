//! The parser: one field per line, `#` comments and blank lines
//! skipped, `name: offset access writer width`.

use crate::ast::{Access, Stmt, Width};
use crate::DslError;

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    s.len() <= 64 && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn parse_offset(s: &str) -> Result<u16, DslError> {
    let hex = s.strip_prefix("0x").ok_or(DslError::Offset)?;
    u16::from_str_radix(hex, 16).map_err(|_| DslError::Offset)
}

/// Parses a register description into statements.
///
/// # Errors
/// The first malformed line's [`DslError`].
pub fn parse(src: &str) -> Result<[Option<Stmt<'_>>; 32], DslError> {
    let mut out = [None; 32];
    let mut n = 0usize;
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let (Some(name), Some(off), Some(acc), Some(wr), Some(wd), None) = (
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
        ) else {
            return Err(DslError::Shape);
        };
        let name = name.strip_suffix(':').ok_or(DslError::Shape)?;
        if !is_ident(name) {
            return Err(DslError::Name);
        }
        let offset = parse_offset(off)?;
        let access = match acc {
            "ro" => Access::Ro,
            "rw" => Access::Rw,
            _ => return Err(DslError::Access),
        };
        let width = match wd {
            "u8" => Width::U8,
            "u16" => Width::U16,
            "u32" => Width::U32,
            _ => return Err(DslError::Width),
        };
        let writer = match (access, wr) {
            (Access::Ro, "-") => "",
            (Access::Rw, "-") => return Err(DslError::Writer),
            (Access::Rw, w) if is_ident(w) => w,
            (Access::Rw, _) => return Err(DslError::Name),
            (Access::Ro, _) => return Err(DslError::Writer),
        };
        let Some(slot) = out.get_mut(n) else {
            return Err(DslError::Shape);
        };
        *slot = Some(Stmt {
            name,
            offset,
            access,
            writer,
            width,
        });
        n += 1;
    }
    Ok(out)
}
