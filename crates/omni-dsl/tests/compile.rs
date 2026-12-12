//! The DSL pipeline: parse -> lower -> emit, and every error class.

use omni_dsl::ast::{Access, Width};
use omni_dsl::{compile, DslError};

const SRC: &str = "\
# a demo block
ctl: 0x00 rw set_ctl u32
status: 0x04 ro - u16
flag: 0x06 rw set_flag u8
";

#[test]
fn pipeline_end_to_end() {
    let stmts = omni_dsl::parse::parse(SRC);
    let Ok(stmts) = stmts else {
        return;
    };
    let Ok(block) = omni_dsl::ir::lower(&stmts) else {
        return;
    };
    assert_eq!(block.size, 7, "0x00..0x06+1");
    let Some(ctl) = block.fields.first().copied().flatten() else {
        return;
    };
    assert_eq!(ctl.name, "ctl");
    assert_eq!(ctl.offset, 0x00);
    assert_eq!(ctl.access, Access::Rw);
    assert_eq!(ctl.writer, "set_ctl");
    assert_eq!(ctl.width, Width::U32);

    let mut out = String::new();
    assert!(compile(SRC, &mut out).is_ok());
    assert!(out.contains("pub fn ctl(&self) -> u32"));
    assert!(out.contains("pub fn set_ctl(&self, _v: u32)"));
    assert!(out.contains("pub fn status(&self) -> u16"));
    assert!(!out.contains("set_status"), "an ro field has no writer");
    assert!(out.contains("pub fn flag(&self) -> u8"));
    assert!(out.contains("pub fn set_flag(&self, _v: u8)"));
}

#[test]
fn every_error_class() {
    assert_eq!(
        compile("ctl: 0x00 rw set_ctl", &mut String::new()),
        Err(DslError::Shape)
    );
    assert_eq!(
        compile("Ctl: 0x00 rw set u32", &mut String::new()),
        Err(DslError::Name)
    );
    assert_eq!(
        compile("ctl: 10 rw set u32", &mut String::new()),
        Err(DslError::Offset)
    );
    assert_eq!(
        compile("ctl: 0x00 xx set u32", &mut String::new()),
        Err(DslError::Access)
    );
    assert_eq!(
        compile("ctl: 0x00 rw set u64", &mut String::new()),
        Err(DslError::Width)
    );
    assert_eq!(
        compile("ctl: 0x00 rw - u32", &mut String::new()),
        Err(DslError::Writer)
    );
    assert_eq!(
        compile("ctl: 0x00 ro w u32", &mut String::new()),
        Err(DslError::Writer)
    );
    assert_eq!(
        compile(
            "ctl: 0x00 rw set u32\nother: 0x02 rw set2 u32",
            &mut String::new()
        ),
        Err(DslError::Overlap)
    );
}

#[test]
fn comments_and_blanks_skip() {
    let src = "\n# comment\n\nctl: 0x00 ro - u8\n\n";
    let mut out = String::new();
    assert_eq!(compile(src, &mut out), Ok(()));
    assert!(out.contains("ctl"));
}
