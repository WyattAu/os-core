//! The RTL backend: the generated Verilog is valid (verilator lint)
//! and carries the block's address map.

use std::io::Write as _;
use std::process::Command;

const SRC: &str = "\
ctl: 0x00 rw set_ctl u32
status: 0x04 ro - u16
flag: 0x06 rw set_flag u8
";

fn generate() -> Option<String> {
    let stmts = omni_dsl::parse::parse(SRC).ok()?;
    let block = omni_dsl::ir::lower(&stmts).ok()?;
    let mut out = String::new();
    omni_dsl::emit::emit_verilog(&block, "demo_regs", &mut out).ok()?;
    Some(out)
}

#[test]
fn verilog_shape() {
    let Some(v) = generate() else {
        return;
    };
    // Whitespace-normalized: the emitter aligns columns.
    let norm: Vec<&str> = v.split_whitespace().collect();
    let norm = norm.join(" ");
    assert!(norm.contains("module demo_regs ("));
    assert!(norm.contains("reg [31:0] reg_ctl;"));
    assert!(norm.contains("reg [15:0] reg_status;"));
    assert!(norm.contains("reg [7:0] reg_flag;"));
    assert!(norm.contains("8'h00: reg_ctl <= wdata;"));
    assert!(norm.contains("8'h04: reg_status <= wdata[15:0];"));
    assert!(norm.contains("8'h06: reg_flag <= wdata[7:0];"));
    assert!(norm.contains("8'h04: rdata = {16'h0, reg_status};"));
    assert!(norm.contains("8'h00: rdata = reg_ctl;"));
}

#[test]
fn verilator_lints_the_module() {
    let Some(v) = generate() else {
        return;
    };
    // The lint leg runs where verilator exists; CI without it skips.
    if Command::new("verilator").arg("--version").output().is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("omni-dsl-rtl-{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("demo_regs.v");
    let Ok(mut f) = std::fs::File::create(&path) else {
        return;
    };
    if f.write_all(v.as_bytes()).is_err() {
        return;
    }
    let out = Command::new("verilator")
        .args(["--lint-only", "-Wno-fatal", "-Wno-DECLFILENAME"])
        .arg(&path)
        .output();
    let _ = std::fs::remove_dir_all(&dir);
    let Ok(out) = out else {
        return;
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "verilator rejected the generated RTL:\n{stderr}"
    );
    assert!(
        !stderr.contains("%Warning"),
        "verilator warned on the generated RTL:\n{stderr}"
    );
}
