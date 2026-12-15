//! The DSL's surface syntax as data: one statement per register field.

/// The access kind of a register field.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    /// Read only.
    Ro,
    /// Read-write (the field names its writer).
    Rw,
}

/// The register width.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Width {
    /// One byte.
    U8,
    /// Two bytes.
    U16,
    /// Four bytes.
    U32,
}

impl Width {
    /// The byte count.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Width::U8 => 1,
            Width::U16 => 2,
            Width::U32 => 4,
        }
    }

    /// The byte count as `u16` (a register width never exceeds it).
    #[must_use]
    pub const fn bytes_u16(self) -> u16 {
        match self {
            Width::U8 => 1,
            Width::U16 => 2,
            Width::U32 => 4,
        }
    }
}

/// One field line: `name: offset access writer width` (`-` for the
/// absent writer).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stmt<'a> {
    /// The field name (the reader's method name).
    pub name: &'a str,
    /// The byte offset in the register block.
    pub offset: u16,
    /// Read-only or read-write.
    pub access: Access,
    /// The writer's method name (empty for `ro`).
    pub writer: &'a str,
    /// The register width.
    pub width: Width,
}
