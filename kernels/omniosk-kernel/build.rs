//! Generates the DSL-backed register accessors at build time: the
//! descriptions in `regs/*.dsl` are compiled by `omni-dsl` into
//! `$OUT_DIR/*.rs`, included by the drivers.
//!
//! Also emits the KERNEL LINK ARGS from `OMNIOSK_LINK_SCRIPT`
//! (kern-native.ld for the native gate, kern.ld for the mb2/identity
//! gates). This replaces the env-RUSTFLAGS handoff: env RUSTFLAGS
//! applies to EVERY crate in the invocation including this build
//! script — a host binary that cannot link with the kernel's linker
//! script (measured: `cc: unrecognized --nmagic`). The emitted
//! `cargo:rustc-link-arg`s apply only to the kernel artifact.

use std::env;
use std::fs;
use std::path::Path;

fn main() {
    // The kernel link script (the per-gate choice).
    let script = env::var("OMNIOSK_LINK_SCRIPT").unwrap_or_else(|_| "kern-native.ld".into());
    println!("cargo:rerun-if-env-changed=OMNIOSK_LINK_SCRIPT");
    println!("cargo:rustc-link-arg=-T");
    println!("cargo:rustc-link-arg={script}");
    println!("cargo:rustc-link-arg=--nmagic");
    println!("cargo:rustc-link-arg=--no-relax");
    println!("cargo:rustc-link-arg=--no-pie");
    println!("cargo:rustc-link-arg=-static");
    println!("cargo:rerun-if-changed={script}");

    // The register descriptions.
    println!("cargo:rerun-if-changed=regs/rtl8168.dsl");
    let src = fs::read_to_string("regs/rtl8168.dsl").expect("regs/rtl8168.dsl");
    let mut out = String::new();
    omni_dsl::compile_port(&src, "Rtl8168Regs", &mut out).expect("the register description compiles");
    let dir = env::var("OUT_DIR").expect("OUT_DIR");
    fs::write(Path::new(&dir).join("rtl8168_regs.rs"), out).expect("write the generated accessors");

    // The I340-T4 (82580): the MMIO register block via reg_block!.
    println!("cargo:rerun-if-changed=regs/i340.dsl");
    let src = fs::read_to_string("regs/i340.dsl").expect("regs/i340.dsl");
    let mut out = String::new();
    omni_dsl::compile(&src, "I340Regs", &mut out).expect("the i340 register description compiles");
    fs::write(Path::new(&dir).join("i340_regs.rs"), out).expect("write the i340 accessors");
}
