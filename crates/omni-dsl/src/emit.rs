//! Code generation: the IR rendered as Rust accessor methods over
//! `omniosk`'s register primitives (the `reg_block!` / `port_block!`
//! shape).

use crate::ast::{Access, Width};
use crate::ir::RegBlock;
use core::fmt::Write;

fn rust_ty(w: Width) -> &'static str {
    match w {
        Width::U8 => "u8",
        Width::U16 => "u16",
        Width::U32 => "u32",
    }
}

/// Emits the accessor methods for one block.
///
/// # Errors
/// The writer's error (a formatting sink failure).
pub fn emit(block: &RegBlock<'_>, out: &mut impl Write) -> core::fmt::Result {
    writeln!(
        out,
        "// generated: {} bytes, {} fields",
        block.size,
        block.fields.iter().flatten().count()
    )?;
    for f in block.fields.iter().flatten() {
        let ty = rust_ty(f.width);
        writeln!(
            out,
            "/// {ty} at 0x{:02x}.\npub fn {}(&self) -> {ty} {{ /* volatile read */ }}",
            f.offset, f.name
        )?;
        if f.access == Access::Rw {
            writeln!(
                out,
                "/// {ty} write at 0x{:02x}.\npub fn {}(&self, _v: {ty}) {{ /* volatile write */ }}",
                f.offset, f.writer
            )?;
        }
    }
    Ok(())
}
