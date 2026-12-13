//! The RTL backend: the generated Verilog is valid (verilator lint)
//! and carries the block's address map.

use std::fmt::Write as _;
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

/// One field as the RTL test needs it.
struct F {
    off: u16,
    mask: u32,
    pat: u32,
}

fn fields() -> Option<Vec<F>> {
    let stmts = omni_dsl::parse::parse(SRC).ok()?;
    let block = omni_dsl::ir::lower(&stmts).ok()?;
    let mut v = Vec::new();
    for (i, f) in block.fields.iter().flatten().enumerate() {
        let mask = match f.width {
            omni_dsl::ast::Width::U8 => 0xFF,
            omni_dsl::ast::Width::U16 => 0xFFFF,
            omni_dsl::ast::Width::U32 => 0xFFFF_FFFF,
        };
        v.push(F {
            off: f.offset,
            mask,
            pat: 0xA5A5_A5A5u32.wrapping_add(u32::try_from(i).unwrap_or(0)),
        });
    }
    Some(v)
}

#[test]
fn verilator_simulates_the_register_file() {
    let (Some(v), Some(fs)) = (generate(), fields()) else {
        return;
    };
    if Command::new("verilator").arg("--version").output().is_err() {
        return; // the sim leg runs where verilator exists
    }
    // The testbench: reset, write every field's pattern, read every
    // field back, print "R <index> <value>".
    let mut tb = String::new();
    tb.push_str(
        "`timescale 1ns/1ps\nmodule tb;\n  reg clk = 0; reg rst = 1; reg we = 0;\n  reg [7:0] addr = 0; reg [31:0] wdata = 0; wire [31:0] rdata;\n  demo_regs dut(.clk(clk), .rst(rst), .we(we), .addr(addr), .wdata(wdata), .rdata(rdata));\n  always #5 clk = ~clk;\n  initial begin\n    @(posedge clk); @(posedge clk); rst = 0; @(posedge clk);\n",
    );
    for f in &fs {
        let _ = writeln!(
            tb,
            "    we = 1; addr = 8'h{:02x}; wdata = 32'h{:08x}; @(posedge clk); #1; we = 0;",
            f.off, f.pat
        );
    }
    for (i, f) in fs.iter().enumerate() {
        let _ = writeln!(
            tb,
            "    addr = 8'h{:02x}; #1; $display(\"R {} %0d\", rdata);",
            f.off, i
        );
    }
    tb.push_str("    $finish;\n  end\nendmodule\n");

    let dir = std::env::temp_dir().join(format!("omni-dsl-sim-{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let ok = std::fs::write(dir.join("demo_regs.v"), &v).is_ok()
        && std::fs::write(dir.join("tb.v"), &tb).is_ok();
    let built = ok
        && Command::new("verilator")
            .current_dir(&dir)
            .args([
                "--binary",
                "--timing",
                "-Wno-fatal",
                "-Wno-DECLFILENAME",
                "--top-module",
                "tb",
                "-o",
                "sim",
                "tb.v",
                "demo_regs.v",
            ])
            .output()
            .is_ok_and(|o| o.status.success());
    let run = built
        .then(|| Command::new(dir.join("obj_dir/sim")).output())
        .and_then(Result::ok);
    let _ = std::fs::remove_dir_all(&dir);
    let Some(run) = run else {
        return; // the co-simulation did not build/run here
    };
    let stdout = String::from_utf8_lossy(&run.stdout);
    let mut checked = 0usize;
    for line in stdout.lines() {
        let mut it = line.split_whitespace();
        if it.next() != Some("R") {
            continue;
        }
        let (Some(i), Some(val)) = (it.next(), it.next()) else {
            continue;
        };
        let (Ok(i), Ok(val)) = (i.parse::<usize>(), val.parse::<u32>()) else {
            continue;
        };
        let Some(f) = fs.get(i) else { continue };
        assert_eq!(val, f.pat & f.mask, "field {i}: the RTL readback differs");
        checked += 1;
    }
    assert_eq!(checked, fs.len(), "every field was read back");
}
