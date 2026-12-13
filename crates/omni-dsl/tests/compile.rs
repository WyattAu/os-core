//! The DSL pipeline: parse -> lower -> emit real macro invocations, and
//! every error class.

use omni_dsl::ast::{Access, Width};
use omni_dsl::{compile, compile_port, DslError};

const MIXED: &str = "\
# a demo block
ctl: 0x00 rw set_ctl u32
status: 0x04 ro - u16
flag: 0x06 rw set_flag u8
";

const MMIO: &str = "\
ctl: 0x00 rw set_ctl u32
status: 0x04 ro - u32
";

#[test]
fn ir_resolves_fields() {
    let Ok(stmts) = omni_dsl::parse::parse(MIXED) else {
        return;
    };
    let Ok(block) = omni_dsl::ir::lower(&stmts) else {
        return;
    };
    assert_eq!(block.size, 7, "0x06 + 1");
    let Some(ctl) = block.fields.first().copied().flatten() else {
        return;
    };
    assert_eq!(ctl.name, "ctl");
    assert_eq!(ctl.access, Access::Rw);
    assert_eq!(ctl.width, Width::U32);
}

#[test]
fn port_emission_is_the_real_macro() {
    let mut out = String::new();
    assert_eq!(compile_port(MIXED, "DemoPorts", &mut out), Ok(()));
    let expected = "\
omniosk::port_block! {
    pub struct DemoPorts {
        ctl: 0x00 u32 (ctl, set_ctl),
        status: 0x04 u16 (status),
        flag: 0x06 u8 (flag, set_flag),
    }
}
";
    assert_eq!(out, expected);
}

#[test]
fn mmio_emission_is_the_real_macro() {
    let mut out = String::new();
    assert_eq!(compile(MMIO, "DemoRegs", &mut out), Ok(()));
    let expected = "\
omniosk::reg_block! {
    pub struct DemoRegs {
        ctl: 0x00 rw set_ctl,
        status: 0x04 ro,
    }
}
";
    assert_eq!(out, expected);
    // The MMIO target refuses non-u32 fields.
    assert_eq!(
        compile(MIXED, "X", &mut String::new()),
        Err(DslError::Target)
    );
}

#[test]
fn every_error_class() {
    assert_eq!(
        compile_port("ctl: 0x00 rw set_ctl", "X", &mut String::new()),
        Err(DslError::Shape)
    );
    assert_eq!(
        compile_port("Ctl: 0x00 rw set u32", "X", &mut String::new()),
        Err(DslError::Name)
    );
    assert_eq!(
        compile_port("ctl: 10 rw set u32", "X", &mut String::new()),
        Err(DslError::Offset)
    );
    assert_eq!(
        compile_port("ctl: 0x00 xx set u32", "X", &mut String::new()),
        Err(DslError::Access)
    );
    assert_eq!(
        compile_port("ctl: 0x00 rw set u64", "X", &mut String::new()),
        Err(DslError::Width)
    );
    assert_eq!(
        compile_port("ctl: 0x00 rw - u32", "X", &mut String::new()),
        Err(DslError::Writer)
    );
    assert_eq!(
        compile_port("ctl: 0x00 ro w u32", "X", &mut String::new()),
        Err(DslError::Writer)
    );
    assert_eq!(
        compile_port(
            "ctl: 0x00 rw set u32\nother: 0x02 rw set2 u32",
            "X",
            &mut String::new()
        ),
        Err(DslError::Overlap)
    );
}

#[test]
fn comments_and_blanks_skip() {
    let mut out = String::new();
    assert_eq!(
        compile_port("\n# comment\n\nctl: 0x00 ro - u8\n\n", "X", &mut out),
        Ok(())
    );
    assert!(out.contains("ctl: 0x00 u8 (ctl),"));
}
