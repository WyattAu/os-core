//! Generates the DSL-backed register accessors at build time: the
//! description in `regs/rtl8168.dsl` is compiled by `omni-dsl` into
//! `$OUT_DIR/rtl8168_regs.rs`, included by the driver.

use std::env;
use std::fs;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=regs/rtl8168.dsl");
    let src = fs::read_to_string("regs/rtl8168.dsl").expect("regs/rtl8168.dsl");
    let mut out = String::new();
    omni_dsl::compile_port(&src, "Rtl8168Regs", &mut out).expect("the register description compiles");
    let dir = env::var("OUT_DIR").expect("OUT_DIR");
    fs::write(Path::new(&dir).join("rtl8168_regs.rs"), out).expect("write the generated accessors");
}
