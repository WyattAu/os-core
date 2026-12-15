//! The I340-T4 (Intel 82580) driver tranche — the plan and the first
//! increment.
//!
//! ADR-0024 amendment (2026-12-14): the card in inventory is the
//! IBM/Lenovo I340-T4 — quad-port, Intel 82580, PCIe 2.0 x4,
//! low-profile. Acceptance passed on CachyOS: 8086:150e x4 on the bus
//! (LnkSta 5GT/s x4), four /dev/ptp* devices, hardware-transmit/
//! receive/raw-clock stamping, IEEE 1588 "Precise" qualifier.
//!
//! The tranche, in order:
//! 1. THIS FILE: the register description (regs/i340.dsl) compiled by
//!    `omni-dsl` in build.rs — the accessor layer, datasheet-verified
//!    per offset before first use.
//! 2. The PCI probe: find the four 8086:150e functions, map BAR0,
//!    enumerate the MSI-X table.
//! 3. Link bring-up: the PHY reset sequence, auto-negotiation, the
//!    LnkSta cross-check against CachyOS's ethtool read.
//! 4. Descriptor rings: the 82580's packet-split format, poll-mode Rx
//!    first (the MSI-X path after the poll path is proven).
//! 5. The tick store's hardware-stamp column (SYSTIM vs TSC drift).
//!
//! The RTL8168 remains the beacon NIC; the 82580 is the data-plane
//! NIC. No tranche here touches the beacon path.

/// The Intel vendor id, for the probe.
pub const INTEL_VENDOR: u16 = 0x8086;
/// The 82580 quad-port copper device ids (the I340-T4 is one of these;
/// verify the exact id on the bus at probe time).
pub const I340_DEVICES: [u16; 2] = [0x150e, 0x151d];
