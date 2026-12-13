//! Code generation: the IR rendered as REAL `omniosk` macro
//! invocations - `reg_block!` for MMIO (u32-only today) and
//! `port_block!` for port space (all widths, explicit accessor names).
//!
//! The emitted text is verified by golden tests; compiling it inside the
//! kernel is the next rung.

use crate::ast::{Access, Width};
use crate::ir::RegBlock;
use crate::DslError;
use core::fmt::Write;

/// Emits `omniosk::reg_block! { pub struct <name> { ... } }`.
///
/// # Errors
/// [`DslError::Target`] when a field is not `u32` (the MMIO macro's
/// current width), or a writer failure mapped to [`DslError::Shape`].
pub fn emit_mmio(block: &RegBlock<'_>, name: &str, out: &mut impl Write) -> Result<(), DslError> {
    for f in block.fields.iter().flatten() {
        if f.width != Width::U32 {
            return Err(DslError::Target);
        }
    }
    writeln!(out, "omniosk::reg_block! {{").map_err(|_| DslError::Shape)?;
    writeln!(out, "    pub struct {name} {{").map_err(|_| DslError::Shape)?;
    for f in block.fields.iter().flatten() {
        match f.access {
            Access::Rw => writeln!(
                out,
                "        {}: 0x{:02x} rw {},",
                f.name, f.offset, f.writer
            ),
            Access::Ro => writeln!(out, "        {}: 0x{:02x} ro,", f.name, f.offset),
        }
        .map_err(|_| DslError::Shape)?;
    }
    writeln!(out, "    }}").map_err(|_| DslError::Shape)?;
    writeln!(out, "}}").map_err(|_| DslError::Shape)?;
    Ok(())
}

/// Emits `omniosk::port_block! { pub struct <name> { ... } }` with each
/// field's width and explicit accessor names.
///
/// # Errors
/// A writer failure mapped to [`DslError::Shape`].
pub fn emit_port(block: &RegBlock<'_>, name: &str, out: &mut impl Write) -> Result<(), DslError> {
    writeln!(out, "omniosk::port_block! {{").map_err(|_| DslError::Shape)?;
    writeln!(out, "    pub struct {name} {{").map_err(|_| DslError::Shape)?;
    for f in block.fields.iter().flatten() {
        let w = match f.width {
            Width::U8 => "u8",
            Width::U16 => "u16",
            Width::U32 => "u32",
        };
        match f.access {
            Access::Rw => writeln!(
                out,
                "        {}: 0x{:02x} {w} ({}, {}),",
                f.name, f.offset, f.name, f.writer
            ),
            Access::Ro => writeln!(
                out,
                "        {}: 0x{:02x} {w} ({}),",
                f.name, f.offset, f.name
            ),
        }
        .map_err(|_| DslError::Shape)?;
    }
    writeln!(out, "    }}").map_err(|_| DslError::Shape)?;
    writeln!(out, "}}").map_err(|_| DslError::Shape)?;
    Ok(())
}
