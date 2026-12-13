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

/// Emits the block as a Verilog register-file module: one storage flop
/// per field (width-matched), a write port (`we`, `addr`, `wdata`) and a
/// read port (`addr` -> `rdata`). The address space is the block's
/// validated 256-byte window.
///
/// # Errors
/// A writer failure mapped to [`DslError::Shape`].
pub fn emit_verilog(
    block: &RegBlock<'_>,
    name: &str,
    out: &mut impl Write,
) -> Result<(), DslError> {
    let w = |r: core::fmt::Result| r.map_err(|_| DslError::Shape);
    w(writeln!(out, "// generated from the register description"))?;
    w(writeln!(out, "module {name} ("))?;
    w(writeln!(out, "  input  wire        clk,"))?;
    w(writeln!(out, "  input  wire        rst,"))?;
    w(writeln!(out, "  input  wire        we,"))?;
    w(writeln!(out, "  input  wire [7:0]   addr,"))?;
    w(writeln!(out, "  input  wire [31:0]  wdata,"))?;
    w(writeln!(out, "  output reg  [31:0]  rdata"))?;
    w(writeln!(out, ");"))?;
    for f in block.fields.iter().flatten() {
        let range = match f.width {
            Width::U8 => "[7:0]",
            Width::U16 => "[15:0]",
            Width::U32 => "[31:0]",
        };
        w(writeln!(out, "  reg {range:<8} reg_{};", f.name))?;
    }
    w(writeln!(out, "  always @(posedge clk) begin"))?;
    w(writeln!(out, "    if (rst) begin"))?;
    for f in block.fields.iter().flatten() {
        w(writeln!(out, "      reg_{} <= 0;", f.name))?;
    }
    w(writeln!(out, "    end else if (we) begin"))?;
    w(writeln!(out, "      case (addr)"))?;
    for f in block.fields.iter().flatten() {
        let sel = match f.width {
            Width::U8 => "wdata[7:0]",
            Width::U16 => "wdata[15:0]",
            Width::U32 => "wdata",
        };
        w(writeln!(
            out,
            "        8'h{:02x}: reg_{} <= {sel};",
            f.offset, f.name
        ))?;
    }
    w(writeln!(out, "        default: ;"))?;
    w(writeln!(out, "      endcase"))?;
    w(writeln!(out, "    end"))?;
    w(writeln!(out, "  end"))?;
    w(writeln!(out, "  always @(*) begin"))?;
    w(writeln!(out, "    rdata = 32'h0;"))?;
    w(writeln!(out, "    case (addr)"))?;
    for f in block.fields.iter().flatten() {
        let pad = match f.width {
            Width::U8 => "{24'h0, reg_",
            Width::U16 => "{16'h0, reg_",
            Width::U32 => "{0'h0, reg_",
        };
        if f.width == Width::U32 {
            w(writeln!(
                out,
                "      8'h{:02x}: rdata = reg_{};",
                f.offset, f.name
            ))?;
        } else {
            w(writeln!(
                out,
                "      8'h{:02x}: rdata = {pad}{name}}};",
                f.offset,
                name = f.name
            ))?;
        }
    }
    w(writeln!(out, "      default: rdata = 32'h0;"))?;
    w(writeln!(out, "    endcase"))?;
    w(writeln!(out, "  end"))?;
    w(writeln!(out, "endmodule"))?;
    Ok(())
}
