//! The zero-bypass register DSL (K6 first rung, ADR-0009's language line).
//!
//! [`reg_block!`] generates a typed accessor struct over an MMIO base from
//! a declarative field list. Every access is a volatile read/write at
//! `base + offset`; the field kind decides what is generated:
//!
//! - `ro` - a reader only.
//! - `rw` - a reader plus a named writer.
//!
//! The unsafe pointer work lives inside the macro: a caller writes field
//! names and offsets, never a cast. The MMIO base contract (the region is
//! mapped and device-owned) stays with the caller.
//!
//! ```
//! use omniosk::reg_block;
//! reg_block! {
//!     /// A demo block.
//!     pub struct Demo {
//!         ctl: 0x00 rw set_ctl,
//!         status: 0x04 ro,
//!     }
//! }
//! let mut backing = [0u32; 2];
//! let regs = Demo::new(backing.as_mut_ptr() as usize);
//! regs.set_ctl(7);
//! assert_eq!(regs.ctl(), 7);
//! assert_eq!(regs.status(), 0);
//! ```
//!
//! Field names ARE the method names (no case conversion in a declarative
//! macro): write them lowercase to read like methods.
//!
//! Next rung (measured, 2026-12): the kernel's RTL8168 driver runs
//! entirely on I/O-PORT accesses (the MMIO BAR is detected but never
//! read), with mixed register widths (u8 ChipCmd, u16 IMR, u32 ring
//! bases). Adopting the DSL there needs a `port_block!` variant over
//! [`crate::serial::PortIo`], explicit accessor names (a declarative
//! macro cannot synthesize `set_$field`), and width tokens.

/// Declares an MMIO register block.
///
/// Syntax: `struct Name { FIELD: offset kind [writer], ... }` where
/// `kind` is `ro` or `rw` (an `rw` field names its writer). Field docs
/// and attributes are forwarded; the struct's docs and visibility apply.
#[macro_export]
macro_rules! reg_block {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $(
                $(#[$fmeta:meta])*
                $field:ident : $off:literal $kind:ident $($set:ident)?
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $name {
            base: usize,
        }

        impl $name {
            /// Wraps an MMIO base address.
            #[must_use]
            pub const fn new(base: usize) -> Self {
                Self { base }
            }

            /// The MMIO base address.
            #[must_use]
            pub const fn base(&self) -> usize {
                self.base
            }

            $(
                $(#[$fmeta])*
                $crate::reg_field!($kind, $field, $off $(, $set)?);
            )*
        }
    };
}

/// One register field: the reader (both kinds) and the writer (`rw`).
#[macro_export]
macro_rules! reg_field {
    (ro, $field:ident, $off:literal) => {
        /// Volatile read of this register.
        #[must_use]
        pub fn $field(&self) -> u32 {
            // SAFETY: the caller's MMIO base contract (mapped,
            // device-owned region); the offset is a literal.
            unsafe { core::ptr::read_volatile((self.base + $off) as *const u32) }
        }
    };
    // The reader is repeated here rather than delegating to the `ro` arm:
    // a nested macro invocation in item position does not expand
    // (measured).
    (rw, $field:ident, $off:literal, $set:ident) => {
        /// Volatile read of this register.
        #[must_use]
        pub fn $field(&self) -> u32 {
            // SAFETY: the caller's MMIO base contract (mapped,
            // device-owned region); the offset is a literal.
            unsafe { core::ptr::read_volatile((self.base + $off) as *const u32) }
        }
        /// Volatile write of this register.
        pub fn $set(&self, v: u32) {
            // SAFETY: the caller's MMIO base contract; the offset is a
            // literal.
            unsafe { core::ptr::write_volatile((self.base + $off) as *mut u32, v) };
        }
    };
}
