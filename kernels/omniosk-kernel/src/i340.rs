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

// ---- raw bus access (the ADR-0013 boundary, driver-local) ----

fn out32(port: u16, v: u32) {
    // SAFETY: I/O port write, kernel-only module (ADR-0013).
    unsafe {
        core::arch::asm!("out dx, eax", in("dx") port, in("eax") v);
    }
}

fn in32(port: u16) -> u32 {
    // SAFETY: I/O port read, kernel-only module (ADR-0013).
    let v: u32;
    unsafe {
        core::arch::asm!("in eax, dx", out("eax") v, in("dx") port);
    }
    v
}

/// The CONFIG_ADDRESS/CONFIG_DATA pair (bus 0 is all we need: the
/// M710q's NIC sits at 01:00.x).
const CF8: u16 = 0xCF8;
const CFC: u16 = 0xCFC;

fn cfg32(bus: u32, dev: u32, fn_: u32, off: u32) -> u32 {
    let addr = 0x8000_0000 | (bus << 16) | (dev << 11) | (fn_ << 8) | (off & 0xFC);
    out32(CF8, addr);
    in32(CFC)
}

/// One probed port: the PCI address and its BAR0 (the MMIO register
/// file's physical base).
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    /// The PCI bus the function sits on.
    pub bus: u32,
    /// The PCI segment path (dev, fn).
    pub dev: u32,
    pub fn_: u32,
    /// BAR0's physical base (the 512 KiB register file).
    pub bar0: u32,
}

impl Probe {
    /// CTRL/STATUS readable through the identity map? The probe does
    /// NOT map anything: the first CTRL read IS the Limine base-rev-0
    /// mapping experiment (RAM-only vs full sub-4GiB).
    ///
    /// # Safety
    /// Reads the device's MMIO CTRL register through the identity map.
    /// A fault here is caught by the memory-only AP fault gates and
    /// the CMOS needle (the instrument ladder).
    pub unsafe fn read_ctrl_status(&self) -> Option<(u32, u32)> {
        let base = self.bar0 & 0xFFFF_FFF0; // strip the BAR's space bits
        let ctrl = (base + 0x0000) as *const u32;
        let status = (base + 0x0008) as *const u32;
        Some((
            ctrl.read_volatile(),
            status.read_volatile(),
        ))
    }
}

/// The probed ports: (bus, dev, fn, BAR0 physical base).
pub type Found = [Option<Probe>; 4];

/// Scans the PCI tree (depth-bounded bridge walk) for the 82580
/// quad-port functions. The I340-T4 hangs behind a PCIe root port on
/// bus 1 on the M710q -- a flat bus-0 scan never sees it.
#[must_use]
pub fn probe(uart: &mut crate::Serial<crate::RawPorts>) -> Option<[Option<Probe>; 4]> {
    let mut found = [const { None }; 4];
    let mut n = 0usize;
    walk(0, 0, uart, &mut found, &mut n);
    if n == 0 {
        uart.write_str("I340: probe found nothing\n");
        return None;
    }
    Some(found)
}

fn walk(bus: u32, depth: usize, uart: &mut crate::Serial<crate::RawPorts>,
        found: &mut [Option<Probe>; 4], n: &mut usize) {
    if depth > 5 || *n >= 4 {
        return;
    }
    for dev in 0u32..32 {
        if crate::nvme::cfg32(bus, dev, 0x00) == 0xFFFF_FFFF {
            continue; // absent device
        }
        let multi = crate::nvme::cfg32(bus, dev, 0x0C) & 0x0080_0000 != 0;
        let funcs = if multi { 8 } else { 1 };
        for f in 0..funcs {
            if crate::nvme::cfg32_fn(bus, dev, f, 0x00) == 0xFFFF_FFFF {
                continue;
            }
            let id = crate::nvme::cfg32_fn(bus, dev, f, 0x00);
            let vendor = (id & 0xFFFF) as u16;
            let device = ((id >> 16) & 0xFFFF) as u16;
            if vendor == INTEL_VENDOR && I340_DEVICES.contains(&device) {
                if *n >= 4 {
                    continue; // the quad fills the slots; extras are noise
                }
                let bar0 =
                    crate::nvme::cfg32_fn(bus, dev, f, 0x10) & 0xFFFF_FFF0;
                uart.write_str("I340: found bus=");
                crate::write_hex32(uart, bus);
                uart.write_str(" dev=");
                crate::write_hex32(uart, dev);
                uart.write_str(" fn=");
                crate::write_hex32(uart, f);
                uart.write_str(" bar0=0x");
                crate::write_hex32(uart, bar0);
                uart.write_str("\n");
                if let Some(slot) = found.get_mut(*n) {
                    *slot = Some(Probe { bus, dev, fn_: f, bar0 });
                }
                *n += 1;
                continue;
            }
            // PCI-to-PCI bridge: recurse into the secondary bus.
            let header =
                (crate::nvme::cfg32_fn(bus, dev, f, 0x0C) >> 16) & 0x7F;
            if header == 1 {
                let sec = ((crate::nvme::cfg32_fn(bus, dev, f, 0x18) >> 8)
                    & 0xFF) as u32;
                if sec > bus {
                    walk(sec, depth + 1, uart, found, n);
                }
            }
        }
    }
}
/// The 82580 link bring-up: SLU, then the bounded STATUS.LU wait.
/// Returns the final CTRL/STATUS pair (the LU bit is STATUS bit 1).
/// Retained as the single-port primitive; the run path uses
/// [`link_sweep`].
///
/// # Safety
/// The caller must have mapped BAR0 through the identity map (the
/// mapping experiment in `read_ctrl_status` proves the read side
/// before any write is attempted).
#[allow(dead_code)] // the single-port primitive; the run path uses link_sweep
pub unsafe fn link_bringup(bar0: u32) -> Result<(u32, u32), &'static str> {
    let base = (bar0 & 0xFFFF_FFF0) as usize;
    let ctrl = (base + 0x0000) as *mut u32;
    let status = (base + 0x0008) as *const u32;
    const CTRL_RST: u32 = 1 << 26;
    const CTRL_SLU: u32 = 1 << 6;
    const STATUS_LU: u32 = 1 << 1;
    // NO chip-wide CTRL.RST in the run path: the 82580's CTRL.RST
    // resets the ENTIRE device (all four ports + the DMA engines), and
    // the board DIED mid-escalation with the NVMe sharing the same
    // root port (measured: the serial stopped at the bring-up line).
    // The firmware already initialized the MAC; SLU alone sets the
    // link state. The chip-wide RST belongs in the OS driver's probe
    // (once, with the device quiesced) — never in the unikernel's
    // run path.
    let cur = ctrl.read_volatile();
    ctrl.write_volatile(cur | CTRL_SLU);
    // Stage needle: SLU landed, the LU poll is next. If the chip's
    // CSR space wedges (a hung completion on the first poll read),
    // the needle stays 0xD2 — the board's post-mortem names the
    // stage without a serial console.
    crate::wdt_diag(&mut crate::CmosPorts, 0xD2);
    // The bounded link-train wait: ~3 s of spins. Without a cable or
    // a link partner, the LU stays 0 and the wait times out cleanly —
    // the run continues.
    let mut waits = 0u32;
    while status.read_volatile() & STATUS_LU == 0 {
        waits += 1;
        if waits > 300_000_000 {
            crate::wdt_diag(&mut crate::CmosPorts, 0xD3);
            return Err("link train timeout (no cable/link partner?)");
        }
        core::hint::spin_loop();
    }
    crate::wdt_diag(&mut crate::CmosPorts, 0xD3);
    Ok((ctrl.read_volatile(), status.read_volatile()))
}

/// The quad link sweep: SLU on every port, ONE shared train window,
/// then the LU verdict per port. Four serial per-port polls (each the
/// 3-minute bounded timeout) would exceed the 600 s stall watchdog;
/// the sweep also locates the cabled port whatever the fn↔port strap.
///
/// # Safety
/// Same contract as [`link_bringup`]: BAR0 mapped through the
/// identity map, the registers are the datasheet CSR space.
pub unsafe fn link_sweep(bar0s: &[u32]) -> [bool; 4] {
    const CTRL_SLU: u32 = 1 << 6;
    const STATUS_LU: u32 = 1 << 1;
    let mut lus = [false; 4];
    // SLU every port (per-port CTRL; the chip-wide RST stays banned).
    for &bar in bar0s.iter().take(4) {
        if bar == 0 {
            continue; // unfilled probe slot
        }
        let ctrl = ((bar & 0xFFFF_FFF0) + 0x0000) as *mut u32;
        let cur = ctrl.read_volatile();
        ctrl.write_volatile(cur | CTRL_SLU);
    }
    crate::wdt_diag(&mut crate::CmosPorts, 0xD2);
    // One shared train window (~2 min wall at MMIO-read latency; the
    // window exits early on the first link-up). Each iteration reads
    // four STATUS registers, so the bound is in iterations, not reads.
    let mut waits = 0u32;
    while waits <= 60_000_000 {
        let mut any = false;
        for (i, &bar) in bar0s.iter().take(4).enumerate() {
            if bar == 0 {
                continue;
            }
            let status = ((bar & 0xFFFF_FFF0) + 0x0008) as *const u32;
            if status.read_volatile() & STATUS_LU != 0 {
                lus[i] = true;
                any = true;
            }
        }
        if any {
            break;
        }
        waits += 1;
        core::hint::spin_loop();
    }
    // Final verdict pass: a port that trained late still reports.
    for (i, &bar) in bar0s.iter().take(4).enumerate() {
        if bar == 0 {
            continue;
        }
        let status = ((bar & 0xFFFF_FFF0) + 0x0008) as *const u32;
        lus[i] = status.read_volatile() & STATUS_LU != 0;
    }
    crate::wdt_diag(&mut crate::CmosPorts, 0xD3);
    lus
}
