//! The zero-bypass register DSL front end (K6 rung, ADR-0009).
//!
//! One source language, three representations:
//!
//! 1. [`parse`] - text lines (`name: offset access [writer] width`) to
//!    an [`ast::Stmt`] list.
//! 2. [`ir`] - the AST lowered to a typed [`ir::RegBlock`] (every
//!    offset, access kind, and width resolved).
//! 3. [`emit`] - the IR rendered as Rust source: the accessor methods
//!    [`omniosk::reg_block!`] would generate.
//!
//! The pipeline is dependency-free and `no_std`-compatible: parsing is
//! over `&str`, the IR is data, and emission writes into a caller
//! [`core::fmt::Write`].
//!
//! ```text
//! # a register block, one field per line
//! ctl: 0x00 rw set_ctl u32
//! status: 0x04 ro - u32
//! ```

#![no_std]

pub mod ast;
pub mod emit;
pub mod ir;
pub mod parse;

/// Why a description failed to compile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DslError {
    /// A line without the `name: offset access writer width` shape.
    Shape,
    /// A field name that is not a lowercase identifier.
    Name,
    /// An offset that does not parse as hex.
    Offset,
    /// An access kind other than `ro` / `rw`.
    Access,
    /// A width other than `u8` / `u16` / `u32`.
    Width,
    /// An `rw` field without a writer name (or `ro` with one).
    Writer,
    /// Two fields at the same offset.
    Overlap,
    /// A field the chosen target cannot carry (MMIO is u32-only).
    Target,
}

/// The full pipeline: description text to an emitted `reg_block!`
/// (MMIO, u32 fields).
///
/// # Errors
/// The first [`DslError`] found by parsing, lowering, or emitting.
pub fn compile(src: &str, name: &str, out: &mut impl core::fmt::Write) -> Result<(), DslError> {
    let stmts = parse::parse(src)?;
    let block = ir::lower(&stmts)?;
    emit::emit_mmio(&block, name, out)
}

/// The full pipeline: description text to an emitted `port_block!`.
///
/// # Errors
/// The first [`DslError`] found by parsing, lowering, or emitting.
pub fn compile_port(
    src: &str,
    name: &str,
    out: &mut impl core::fmt::Write,
) -> Result<(), DslError> {
    let stmts = parse::parse(src)?;
    let block = ir::lower(&stmts)?;
    emit::emit_port(&block, name, out)
}
