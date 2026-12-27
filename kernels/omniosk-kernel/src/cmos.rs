//! CMOS NVRAM markers — the boot result's battery-backed memory.
//!
//! The hardware target has no serial port, no BMC, and (for boot #1)
//! no network driver: the only persistent evidence channel is the
//! CMOS NVRAM (ports 0x70/0x71). The NVMe smoke writes its marker
//! bitmask here at the end of a hardware run; the next boot reads it
//! back and prints it (VGA + serial). The bytes 0x38-0x3D sit in the
//! CMOS free area — modern UEFI keeps its state in NVRAM variables,
//! not CMOS, and nothing else in the program touches this range.
//!
//! Layout: magic u16 = 0x4F4D ("OM") at 0x38..0x3A, then the marker
//! bitmask u32 at 0x3A..0x3E, then a single-byte progress stage at
//! 0x3E — all inside the free area 0x38..0x3F. The stage byte is
//! written at every milestone, so a run that hangs still reports how
//! far it got (the hardware target has no serial console).

use core::sync::atomic::{AtomicBool, Ordering};

use crate::PortIo;

/// The NMI-disable bit rides the 0x70 address port.
const CMOS_ADDR_NMI: u8 = 0x80;
const CMOS_ADDR_PORT: u16 = 0x70;
const CMOS_DATA_PORT: u16 = 0x71;
/// The free area this program claims.
const MARKER_MAGIC_OFF: u8 = 0x38;
const MARKER_BITS_OFF: u8 = 0x3A;
/// Single-byte progress stage, written at every milestone.
const MARKER_STAGE_OFF: u8 = 0x3E;
/// Exit-path breadcrumb byte (one past the markers word).
const MARKER_DIAG_OFF: u8 = 0x3F;
const MARKER_MAGIC: u16 = 0x4F4D; // "OM"

/// Guards against concurrent CMOS access (the PIT ISR could fire mid
/// sequence — it doesn't touch CMOS, but the guard is free).
static CMOS_LOCK: AtomicBool = AtomicBool::new(false);

fn cmos_read_byte(off: u8, ports: &mut impl PortIo) -> u8 {
    ports.out(CMOS_ADDR_PORT, CMOS_ADDR_NMI | off);
    ports.inp(CMOS_DATA_PORT)
}

fn cmos_write_byte(off: u8, v: u8, ports: &mut impl PortIo) {
    ports.out(CMOS_ADDR_PORT, CMOS_ADDR_NMI | off);
    ports.out(CMOS_DATA_PORT, v);
}

/// Marker bits (bit i = the i-th hardware claim proven).
pub const M_IDENT: u32 = 1 << 0;
pub const M_READ_CONSISTENT: u32 = 1 << 1;
/// The chip's TNPDS echo carries our ring's high byte — the ring base
/// we programmed is the one it walks.
pub const M_RING_LATCHED: u32 = 1 << 2;
/// At least one UDP beacon was ACCEPTED BY THE CHIP (the descriptor's
/// OWN bit cleared). Not proof of wire delivery — a switch drop or a
/// wrong frame still counts — but it separates "the NIC never
/// transmitted" from "the datagram went out and was lost".
pub const M_UDP_OK: u32 = 1 << 3;
/// The NIC reported link-up at verdict time (PHYstatus bit 1). A run
/// with UDP missing and this bit set points at the transmit path; with
/// it clear, the PHY never negotiated during the omniosk boot.
pub const M_LINK_UP: u32 = 1 << 4;
/// Both NIC DMA buffers (ring + frame) were secured below 4 GiB. The
/// 8168 family does 32-bit DMA only — with this bit clear, a UDP miss
/// is an allocation problem, not a transmit problem.
pub const M_DMA32: u32 = 1 << 5;
/// The scratch-partition write/read-back smoke passed on real media.
pub const M_WRITE: u32 = 1 << 7;

/// Packs the run evidence into the ONE marker word that provably
/// survives POST on this board (0x3A-0x3D): the claim bits, an RxConfig
/// echo (byte 1: accept bits, want 0x0e), the missed-packet counter
/// low byte, and ChipCmd (RE|TE = 0x0c). The wider CMOS tail (0x40+) is written by POST on
/// this AMI board and cannot hold evidence.
/// The config-space write landed with Bus Master set (cmd echo bit 2).
pub const M_BUS_MASTER: u32 = 1 << 6;

#[must_use]
pub fn pack_markers(bits: u32, cmd_echo: u8, ring_mid: u8, mac_last: u8) -> u32 {
    let bm_ok = cmd_echo & 0x04 != 0;
    bits | if bm_ok { M_BUS_MASTER } else { 0 }
        | (u32::from(cmd_echo) << 8)
        | (u32::from(ring_mid) << 16)
        | (u32::from(mac_last) << 24)
}

/// Progress stages, written to `MARKER_STAGE_OFF` at each milestone.
/// Monotonic: the last byte written is the furthest stage reached, so
/// a run that hangs (no reset, no beacons) still says where it died.
// The stage constants are defined in `omniosk::boot_stage` (the
// single source of truth shared with the refinement oracle's tests
// and the Lean model's structural correspondence).
pub use omniosk::boot_stage::{
    STAGE_ENTER, STAGE_EXIT, STAGE_HEAP_OK, STAGE_NIC_FAIL, STAGE_NIC_OK,
    STAGE_NIC_START, STAGE_NVME_FAIL, STAGE_NVME_OK, STAGE_NVME_START,
    STAGE_PANIC, STAGE_VERDICT,
};

/// Writes the magic plus a progress stage. Cheap (three port writes)
/// and safe at every milestone; the magic makes a partial run
/// identifiable and the stage says where it stopped.
pub fn write_stage(ports: &mut impl PortIo, stage: u8) {
    if CMOS_LOCK
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let m = MARKER_MAGIC.to_le_bytes();
    cmos_write_byte(MARKER_MAGIC_OFF, m[0], ports);
    cmos_write_byte(MARKER_MAGIC_OFF + 1, m[1], ports);
    cmos_write_byte(MARKER_STAGE_OFF, stage, ports);
    CMOS_LOCK.store(false, Ordering::Relaxed);
}

/// Exit-path breadcrumb: one byte at 0x3F, sequential writes
/// overwrite — the last value is the furthest exit step reached
/// (same monotonic contract as the stage byte). Survives the halt
/// like the markers; readable from the running OS.

/// The loopback demo's verdict: the sent count into 0x3D, the
/// received count into 0x3E, and 0x3F = the high-nibble pair
/// ((sent >> 8) << 4) | ((recvd >> 8) & 0xF) — the 12-bit counts in
/// 3 CMOS bytes, readable from CachyOS via /dev/port without a
/// serial console. Clobbers the marker word's 0x3D (the RTL beacon's
/// claim bits — stale by the time the loopback demo runs).
pub fn write_loopback_verdict(
    sent: usize,
    recvd: usize,
    ports: &mut impl PortIo,
) {
    cmos_write_byte(0x3D, (sent & 0xFF) as u8, ports);
    cmos_write_byte(0x3E, (recvd & 0xFF) as u8, ports);
    cmos_write_byte(
        0x3F,
        ((((sent >> 8) & 0x0F) << 4) | ((recvd >> 8) & 0x0F)) as u8,
        ports,
    );
}


/// Writes one byte into the 0x80..0x8F extended-CMOS zone (the phase
/// breadcrumbs — the per-phase state that survives the reboot to the
/// CachyOS reader; the markers/stage bytes at 0x38-0x3F stay
/// dedicated). The old 0x40-0x4F zone was firmware-contested: the
/// same cells read back impossible values (vok=0x1F, pok=0x7D, a
/// phantom base 0xd038) identically across runs — boot firmware
/// claims them. Out-of-range offsets are dropped.
pub fn write_breadcrumb(ports: &mut impl PortIo, off: u8, v: u8) {
    if !(0x80..=0x8F).contains(&off) {
        return;
    }
    CMOS_LOCK.store(true, Ordering::Relaxed);
    cmos_write_byte(off, v, ports);
    CMOS_LOCK.store(false, Ordering::Relaxed);
}

pub fn write_diag(ports: &mut impl PortIo, v: u8) {
    if CMOS_LOCK
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    cmos_write_byte(MARKER_DIAG_OFF, v, ports);
    // Rolling 4-marker history at 0x3A..0x3D (newest at 0x3A): one
    // power-cycle then reports the last five markers (with 0x3F),
    // not just one. The NIC self-test bits previously lived here;
    // the mb2 loop prints those over serial anyway.
    let h = [
        cmos_read_byte(MARKER_BITS_OFF, ports),
        cmos_read_byte(MARKER_BITS_OFF + 1, ports),
        cmos_read_byte(MARKER_BITS_OFF + 2, ports),
        cmos_read_byte(MARKER_BITS_OFF + 3, ports),
    ];
    cmos_write_byte(MARKER_BITS_OFF, v, ports);
    cmos_write_byte(MARKER_BITS_OFF + 1, h[0], ports);
    cmos_write_byte(MARKER_BITS_OFF + 2, h[1], ports);
    cmos_write_byte(MARKER_BITS_OFF + 3, h[2], ports);
    CMOS_LOCK.store(false, Ordering::Relaxed);
}

/// Writes the marker bitmask into CMOS NVRAM. Best effort: a failed
/// lock or a dead CMOS is silently ignored (the VGA screen carries
/// the same evidence live).
pub fn write_markers(ports: &mut impl PortIo, bits: u32) {
    if CMOS_LOCK
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let m = MARKER_MAGIC.to_le_bytes();
    cmos_write_byte(MARKER_MAGIC_OFF, m[0], ports);
    cmos_write_byte(MARKER_MAGIC_OFF + 1, m[1], ports);
    let b = bits.to_le_bytes();
    for (i, byte) in b.iter().enumerate() {
        cmos_write_byte(MARKER_BITS_OFF + i as u8, *byte, ports);
    }
    CMOS_LOCK.store(false, Ordering::Relaxed);
}

/// Reads the marker bitmask; `None` when the magic is absent (no
/// prior hardware run on this machine) — i.e. the guest ran on a
/// different machine or the CMOS was cleared.
#[must_use]
pub fn read_markers(ports: &mut impl PortIo) -> Option<u32> {
    if CMOS_LOCK
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return None;
    }
    let m0 = cmos_read_byte(MARKER_MAGIC_OFF, ports);
    let m1 = cmos_read_byte(MARKER_MAGIC_OFF + 1, ports);
    let magic = u16::from_le_bytes([m0, m1]);
    if magic != MARKER_MAGIC {
        CMOS_LOCK.store(false, Ordering::Relaxed);
        return None;
    }
    let mut bits = [0u8; 4];
    for (i, byte) in bits.iter_mut().enumerate() {
        *byte = cmos_read_byte(MARKER_BITS_OFF + i as u8, ports);
    }
    CMOS_LOCK.store(false, Ordering::Relaxed);
    Some(u32::from_le_bytes(bits))
}

/// Clears the marker magic (a fresh hardware run starts clean).
#[allow(dead_code)] // fresh-run prep API; not called from the boot path
pub fn clear_markers(ports: &mut impl PortIo) {
    let zero = 0u16.to_le_bytes();
    if CMOS_LOCK
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    cmos_write_byte(MARKER_MAGIC_OFF, zero[0], ports);
    cmos_write_byte(MARKER_MAGIC_OFF + 1, zero[1], ports);
    cmos_write_byte(MARKER_STAGE_OFF, 0, ports);
    CMOS_LOCK.store(false, Ordering::Relaxed);
}


/// The boot black-box: the ring trace in the extended CMOS 0x90-0xFB,
/// the write cursor at 0x8E-0x8F. Survives resets; readable from the
/// running OS via /dev/port at 0x90. The AP-side faults write it too.
static TRACE_CUR: core::sync::atomic::AtomicU16 =
    core::sync::atomic::AtomicU16::new(0x90);

const TRACE_BASE: u8 = 0x90;
const TRACE_END: u8 = 0xFB;

/// Appends one byte to the boot trace ring. Overwrites from 0xFB.
pub fn trace_byte(v: u8, ports: &mut impl PortIo) {
    let off16 = TRACE_CUR.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    let off = if off16 >= TRACE_END as u16 { TRACE_BASE } else { off16 as u8 };
    // SAFETY: the CMOS NVRAM write, the standard index/data ports.
    unsafe {
        cmos_write_byte(off, v, ports);
    }
    // SAFETY: the cursor write, the CMOS NVRAM.
    unsafe {
        cmos_write_byte(0x8E, off.wrapping_add(1) & 0xFF, ports);
    }
}
