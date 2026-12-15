//! The boot stage constants (the K3/P3 model's subjects).
//!
//! The kernel's `cmos.rs` writes these bytes to the CMOS stage
//! register (0x3E) at each milestone; the Lean model
//! (`proofs/Proofs.lean`, the `BootStage`/`nextStage` slice) proves
//! the ordering property the needle relies on; this module is the
//! single source of truth shared by both.

/// Boot handed off to `kernel_main`.
pub const STAGE_ENTER: u8 = 0x01;
/// The heap carved successfully.
pub const STAGE_HEAP_OK: u8 = 0x02;
/// The NIC bring-up started.
pub const STAGE_NIC_START: u8 = 0x03;
/// The NIC bring-up succeeded.
pub const STAGE_NIC_OK: u8 = 0x04;
/// The NIC bring-up failed (the beacon channel is down).
pub const STAGE_NIC_FAIL: u8 = 0x05;
/// The `NVMe` bring-up started.
pub const STAGE_NVME_START: u8 = 0x06;
/// The `NVMe` bring-up succeeded.
pub const STAGE_NVME_OK: u8 = 0x07;
/// The `NVMe` bring-up failed.
pub const STAGE_NVME_FAIL: u8 = 0x08;
/// The verdict beacon was written.
pub const STAGE_VERDICT: u8 = 0x09;
/// The exit path started (the autonomous reset).
pub const STAGE_EXIT: u8 = 0x0A;
/// A Rust panic handler ran.
pub const STAGE_PANIC: u8 = 0xFF;
