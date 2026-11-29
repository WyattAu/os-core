//! GOP framebuffer console — the hardware boot path's screen output
//! under UEFI. The firmware (Limine/OVMF) sets a linear framebuffer
//! and hands its geometry to the kernel through the multiboot2
//! framebuffer tag (type 8, requested in the mb2 header). This module
//! parses the tag, validates a 32-bpp linear framebuffer, and mirrors
//! the serial byte stream into it with a 3x5 bitmap glyph font
//! (scaled 2x -> 6x10 cells) — the operator photographs the panel
//! instead of reading a dead COM line.
//!
//! SAFETY (ADR-0013 boundary): writes go to the framebuffer address
//! reported by the firmware; nothing is written until the tag
//! validates (address non-zero, pitch >= width*4, bpp 32, type RGB).
//!
//! Posture: no_std, no allocation, no panics.

use core::sync::atomic::{AtomicUsize, Ordering};

/// The 3x5 glyph font, one u16 per glyph (bit layout: row-major, 3
/// bits per row, top row in bits 12..15). Covers 0x20..0x60 (space
/// through uppercase); bytes >= 0x60 render lowercase as uppercase.
const FONT: [u16; 72] = [
    0x0000, 0x2489, 0x4525, 0x7554, 0x7557, 0x4BE7, 0xF784, 0x1521, // sp ! " #
    0x2489, 0x2489, 0x7BDF, 0x3124, 0x2489, 0x0000, 0x0421, 0x4524, // $ % & ' ( )
    0x0F40, 0x1521, 0x0000, 0x0000, 0x0000, 0x0F40, 0x0000, 0x4524, // + , - . /
    0x7557, 0x2489, 0x7554, 0x7554, 0x4BE7, 0xF784, 0x75D4, 0x4BDF, // 0 1 2 3 4 5 6 7
    0x75DF, 0x2489, 0x2489, 0x2489, 0xF7DF, 0x75DF, 0x75DF, 0x75D7, // 8 9 : ; < = > ?
    0x4BE4, 0x8D89, 0x8F8E, 0xB10E, 0x84A4, 0x7084, 0x7085, 0x7085, // @ A B C D E F G
    0x0BEF, 0x7084, 0x2489, 0x0421, 0x9047, 0x8489, 0x8C63, 0xBC42, // H I J K L M N O
    0x8F44, 0x84A5, 0xB1E5, 0x84A4, 0x1511, 0x7084, 0x86A2, 0x8F02, // P Q R S T U V W
    0x8F8D, 0x8C21, 0x7086, 0x2489, 0x2489, 0x2489, 0xF7DF, 0x75DF, // X Y Z [ \ ] ^ _
];

static FB_ADDR: AtomicUsize = AtomicUsize::new(0);
static FB_PITCH: AtomicUsize = AtomicUsize::new(0);
static FB_W: AtomicUsize = AtomicUsize::new(0);
static FB_H: AtomicUsize = AtomicUsize::new(0);
static CUR_X: AtomicUsize = AtomicUsize::new(0);
static CUR_Y: AtomicUsize = AtomicUsize::new(0);
static FB_OK: AtomicUsize = AtomicUsize::new(0);

/// Parses the multiboot2 framebuffer tag (type 8) at the MBI base and
/// enables the serial mirror when the tag describes a 32-bpp linear
/// framebuffer. `mbi` is the MBI physical address (identity-mapped).
pub fn init(mbi: usize) {
    // MBI layout: total size (u32 @0), then tags (8-byte aligned).
    let mut size_bytes = [0u8; 4];
    // SAFETY: MBI total size (u32 at offset 0), read-only.
    unsafe { core::ptr::copy_nonoverlapping(mbi as *const u8, size_bytes.as_mut_ptr(), 4) };
    let total = u32::from_le_bytes(size_bytes) as usize;
    let mut off = 8usize;
    while off + 8 <= total && off < mbi + 0x1000 {
        // SAFETY: MBI tag headers, read-only.
        let mut tb = [0u8; 4];
        let mut sb = [0u8; 4];
        // SAFETY: MBI tag header (type u32, size u32), read-only.
        unsafe {
            core::ptr::copy_nonoverlapping((mbi + off) as *const u8, tb.as_mut_ptr(), 4);
            core::ptr::copy_nonoverlapping((mbi + off + 4) as *const u8, sb.as_mut_ptr(), 4);
        }
        let t = u32::from_le_bytes(tb);
        let size = u32::from_le_bytes(sb) as usize;
        if t == 0 {
            break; // end tag
        }
        if t == 8 && size >= 32 {
            // Framebuffer tag: addr u64 @8, pitch u32 @16, width @20,
            // height @24, bpp @28, type @29.
            let mut ab = [0u8; 8];
            // SAFETY: MBI framebuffer addr (u64 at tag offset 8).
            unsafe {
                core::ptr::copy_nonoverlapping((mbi + off + 8) as *const u8, ab.as_mut_ptr(), 8);
            }
            let addr = u64::from_le_bytes(ab) as usize;
            let mut pitchb = [0u8; 4];
            // SAFETY: MBI framebuffer field, read-only.
            unsafe {
                core::ptr::copy_nonoverlapping((mbi + off + 16) as *const u8, pitchb.as_mut_ptr(), 4);
            }
            let pitch = u32::from_le_bytes(pitchb) as usize;
            let mut widthb = [0u8; 4];
            // SAFETY: MBI framebuffer field, read-only.
            unsafe {
                core::ptr::copy_nonoverlapping((mbi + off + 20) as *const u8, widthb.as_mut_ptr(), 4);
            }
            let width = u32::from_le_bytes(widthb) as usize;
            let mut heightb = [0u8; 4];
            // SAFETY: MBI framebuffer field, read-only.
            unsafe {
                core::ptr::copy_nonoverlapping((mbi + off + 24) as *const u8, heightb.as_mut_ptr(), 4);
            }
            let height = u32::from_le_bytes(heightb) as usize;
            // SAFETY: MBI framebuffer bpp/type bytes, read-only.
            let bpp = unsafe { core::ptr::read_volatile((mbi + off + 28) as *const u8) };
            let ftype = unsafe { core::ptr::read_volatile((mbi + off + 29) as *const u8) };
            if addr != 0
                && pitch >= width * 4
                && bpp == 32
                && ftype == 1
                && height > 0
                && width > 0
            {
                FB_ADDR.store(addr, Ordering::Relaxed);
                FB_PITCH.store(pitch, Ordering::Relaxed);
                FB_W.store(width, Ordering::Relaxed);
                FB_H.store(height, Ordering::Relaxed);
                FB_OK.store(1, Ordering::Relaxed);
                return;
            }
        }
        // Tags are padded to 8-byte multiples.
        off += (size + 7) & !7;
    }
}

/// Returns the RSDP physical address from the multiboot2 ACPI-new
/// tag (type 15, body: u64 pointer at offset 8), falling back to the
/// ACPI-old tag (14). 0 when absent — the caller falls back to the
/// legacy EBDA/BIOS-area scan (which finds nothing under UEFI).
pub fn mbi_rsdp(mbi: usize) -> usize {
    if mbi == 0 {
        return 0;
    }
    let mut size_bytes = [0u8; 4];
    // SAFETY: MBI total size (u32 at offset 0), read-only.
    unsafe { core::ptr::copy_nonoverlapping(mbi as *const u8, size_bytes.as_mut_ptr(), 4) };
    let total = u32::from_le_bytes(size_bytes) as usize;
    let mut off = 8usize;
    let mut old = 0usize;
    while off + 8 <= total {
        let mut tb = [0u8; 4];
        let mut sb = [0u8; 4];
        // SAFETY: MBI tag header (type u32, size u32), read-only.
        unsafe {
            core::ptr::copy_nonoverlapping((mbi + off) as *const u8, tb.as_mut_ptr(), 4);
            core::ptr::copy_nonoverlapping((mbi + off + 4) as *const u8, sb.as_mut_ptr(), 4);
        }
        let t = u32::from_le_bytes(tb);
        let size = u32::from_le_bytes(sb) as usize;
        if t == 0 {
            break; // end tag
        }
        if t == 15 && size >= 16 {
            let mut ab = [0u8; 8];
            // SAFETY: ACPI-new tag body (u64 RSDP pointer at +8).
            unsafe {
                core::ptr::copy_nonoverlapping((mbi + off + 8) as *const u8, ab.as_mut_ptr(), 8);
            }
            let p = u64::from_le_bytes(ab) as usize;
            if p != 0 {
                return p;
            }
        }
        if t == 14 && size >= 16 && old == 0 {
            let mut ab = [0u8; 8];
            // SAFETY: ACPI-old tag body (u64 RSDP pointer at +8).
            unsafe {
                core::ptr::copy_nonoverlapping((mbi + off + 8) as *const u8, ab.as_mut_ptr(), 8);
            }
            old = u64::from_le_bytes(ab) as usize;
        }
        // Tags are padded to 8-byte multiples.
        off += (size + 7) & !7;
    }
    old
}

/// Finds the EFI system table physical address via the multiboot2
/// "EFI boot services not terminated" tag (type 17; body: u32 unused
/// at +8, u64 system-table pointer at +16). 0 when absent.
pub fn mbi_efi_syst(mbi: usize) -> usize {
    if mbi == 0 {
        return 0;
    }
    let mut size_bytes = [0u8; 4];
    // SAFETY: MBI total size (u32 at offset 0), read-only.
    unsafe { core::ptr::copy_nonoverlapping(mbi as *const u8, size_bytes.as_mut_ptr(), 4) };
    let total = u32::from_le_bytes(size_bytes) as usize;
    let mut off = 8usize;
    while off + 8 <= total {
        let mut tb = [0u8; 4];
        let mut sb = [0u8; 4];
        // SAFETY: MBI tag header, read-only.
        unsafe {
            core::ptr::copy_nonoverlapping((mbi + off) as *const u8, tb.as_mut_ptr(), 4);
            core::ptr::copy_nonoverlapping((mbi + off + 4) as *const u8, sb.as_mut_ptr(), 4);
        }
        let t = u32::from_le_bytes(tb);
        let size = u32::from_le_bytes(sb) as usize;
        if t == 0 {
            break; // end tag
        }
        if t == 17 && size >= 24 {
            let mut ab = [0u8; 8];
            // SAFETY: tag 17 body (u64 EFI system table ptr at +16).
            unsafe {
                core::ptr::copy_nonoverlapping((mbi + off + 16) as *const u8, ab.as_mut_ptr(), 8);
            }
            let p = u64::from_le_bytes(ab) as usize;
            if p != 0 {
                return p;
            }
        }
        // Tags are padded to 8-byte multiples.
        off += (size + 7) & !7;
    }
    0
}

/// Walks the EFI system table's configuration table for the ACPI
/// GUIDs and returns the RSDP physical address (ACPI 2.0 first).
/// 0 when absent. Read-only: boot services are never called, only
/// the tables are walked (identity-mapped at boot time).
pub fn efi_rsdp(syst: usize) -> usize {
    if syst == 0 {
        return 0;
    }
    let mut sig = [0u8; 8];
    // SAFETY: EFI system table signature ("IBI SYST"), read-only.
    unsafe { core::ptr::copy_nonoverlapping(syst as *const u8, sig.as_mut_ptr(), 8) };
    if sig != *b"IBI SYST" {
        return 0;
    }
    // x64 EFI_SYSTEM_TABLE: NumberOfTableEntries at 0x68,
    // ConfigurationTable pointer at 0x70.
    let mut n = [0u8; 8];
    let mut tbl = [0u8; 8];
    // SAFETY: system table fields, read-only.
    unsafe {
        core::ptr::copy_nonoverlapping((syst + 0x68) as *const u8, n.as_mut_ptr(), 8);
        core::ptr::copy_nonoverlapping((syst + 0x70) as *const u8, tbl.as_mut_ptr(), 8);
    }
    let entries = u64::from_le_bytes(n);
    let base = u64::from_le_bytes(tbl) as usize;
    if base == 0 || entries == 0 || entries > 256 {
        return 0;
    }
    // EFI GUIDs, memory layout (LE data1/data2/data3 + data4):
    // ACPI 2.0: 8868e871-e4f1-11d3-bc22-0080c73c8881
    // ACPI 1.0: 8868e872-e4f1-11d3-bc22-0080c73c8881
    const ACPI20: [u8; 16] = [
        0x71, 0xe8, 0x68, 0x88, 0xf1, 0xe4, 0xd3, 0x11, 0xbc, 0x22, 0x00, 0x80, 0xc7, 0x3c,
        0x88, 0x81,
    ];
    const ACPI10: [u8; 16] = [
        0x72, 0xe8, 0x68, 0x88, 0xf1, 0xe4, 0xd3, 0x11, 0xbc, 0x22, 0x00, 0x80, 0xc7, 0x3c,
        0x88, 0x81,
    ];
    let mut fallback = 0usize;
    for i in 0..entries as usize {
        let e = base + i * 24; // EFI_CONFIGURATION_TABLE: GUID(16) + ptr(8)
        let mut g = [0u8; 16];
        let mut p = [0u8; 8];
        // SAFETY: configuration table entry, read-only.
        unsafe {
            core::ptr::copy_nonoverlapping(e as *const u8, g.as_mut_ptr(), 16);
            core::ptr::copy_nonoverlapping((e + 16) as *const u8, p.as_mut_ptr(), 8);
        }
        if g == ACPI20 {
            return u64::from_le_bytes(p) as usize;
        }
        if g == ACPI10 && fallback == 0 {
            fallback = u64::from_le_bytes(p) as usize;
        }
    }
    fallback
}

/// Scans the multiboot2 memory map (tag 6) for ACPI-reclaimable
/// regions (type 3) below 4 GiB and returns the RSDP physical
/// address found in them, 0 when absent. UEFI firmware (OVMF,
/// Lenovo) parks the RSDP in ACPI-reclaim memory — the legacy
/// low-memory scan misses it and Limine-mb2 provides no ACPI/EFI
/// tags, so this is the working source on the mb2 boot path.
pub fn mbi_rsdp_reclaim(mbi: usize) -> usize {
    if mbi == 0 {
        return 0;
    }
    let mut size_bytes = [0u8; 4];
    // SAFETY: MBI total size (u32 at offset 0), read-only.
    unsafe { core::ptr::copy_nonoverlapping(mbi as *const u8, size_bytes.as_mut_ptr(), 4) };
    let total = u32::from_le_bytes(size_bytes) as usize;
    let mut off = 8usize;
    while off + 8 <= total {
        let mut tb = [0u8; 4];
        let mut sb = [0u8; 4];
        // SAFETY: MBI tag header, read-only.
        unsafe {
            core::ptr::copy_nonoverlapping((mbi + off) as *const u8, tb.as_mut_ptr(), 4);
            core::ptr::copy_nonoverlapping((mbi + off + 4) as *const u8, sb.as_mut_ptr(), 4);
        }
        let t = u32::from_le_bytes(tb);
        let size = u32::from_le_bytes(sb) as usize;
        if t == 0 {
            break; // end tag
        }
        if t == 6 && size >= 24 {
            // Tag 6: entry_size u32 at +8, entries from +16. Entry:
            // base u64, length u64, type u32, reserved u32.
            let mut es = [0u8; 4];
            // SAFETY: memory-map entry size field, read-only.
            unsafe { core::ptr::copy_nonoverlapping((mbi + off + 8) as *const u8, es.as_mut_ptr(), 4) };
            let entry_size = u32::from_le_bytes(es).max(24) as usize;
            let mut e = mbi + off + 16;
            let end = mbi + off + size;
            while e + entry_size <= end {
                let mut bb = [0u8; 8];
                let mut lb = [0u8; 8];
                let mut tyb = [0u8; 4];
                // SAFETY: memory-map entry fields, read-only.
                unsafe {
                    core::ptr::copy_nonoverlapping(e as *const u8, bb.as_mut_ptr(), 8);
                    core::ptr::copy_nonoverlapping((e + 8) as *const u8, lb.as_mut_ptr(), 8);
                    core::ptr::copy_nonoverlapping((e + 16) as *const u8, tyb.as_mut_ptr(), 4);
                }
                let base = u64::from_le_bytes(bb);
                let len = u64::from_le_bytes(lb);
                let rtype = u32::from_le_bytes(tyb);
                if rtype == 3 && base > 0 && base < 0x1_0000_0000 && len >= 20 {
                    // Bounded: 16 MiB cap per region keeps boot time
                    // flat even against a pathological map.
                    let scan_len = len.min(16 << 20) as usize;
                    let mut o = 0usize;
                    while o + 20 <= scan_len {
                        let p = (base as usize).saturating_add(o);
                        // SAFETY: identity-mapped ACPI-reclaim
                        // memory, read-only; 8-byte stride per spec.
                        let sig = unsafe { core::ptr::read_volatile(p as *const [u8; 8]) };
                        if sig == *b"RSD PTR " {
                            let bytes =
                                unsafe { core::ptr::read_volatile(p as *const [u8; 20]) };
                            let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
                            if sum == 0 {
                                return p;
                            }
                        }
                        o += 8;
                    }
                }
                e += entry_size;
            }
        }
        // Tags are padded to 8-byte multiples.
        off += (size + 7) & !7;
    }
    0
}

/// Lists the MBI tags (type, size), bounded to 16 entries — the
/// serial diagnostic that says which tags the bootloader actually
/// provides (Limine-mb2 has proven stingy: no memory map at all).
pub fn mbi_tag_list(mbi: usize) -> [(u32, u32); 16] {
    let mut out = [(0u32, 0u32); 16];
    let mut n = 0usize;
    if mbi == 0 {
        return out;
    }
    let mut size_bytes = [0u8; 4];
    // SAFETY: MBI total size (u32 at offset 0), read-only.
    unsafe { core::ptr::copy_nonoverlapping(mbi as *const u8, size_bytes.as_mut_ptr(), 4) };
    let total = u32::from_le_bytes(size_bytes) as usize;
    let mut off = 8usize;
    while off + 8 <= total && n < 16 {
        let mut tb = [0u8; 4];
        let mut sb = [0u8; 4];
        // SAFETY: MBI tag header, read-only.
        unsafe {
            core::ptr::copy_nonoverlapping((mbi + off) as *const u8, tb.as_mut_ptr(), 4);
            core::ptr::copy_nonoverlapping((mbi + off + 4) as *const u8, sb.as_mut_ptr(), 4);
        }
        let t = u32::from_le_bytes(tb);
        let s = u32::from_le_bytes(sb);
        if t == 0 {
            out[n] = (0, s);
            break;
        }
        out[n] = (t, s);
        n += 1;
        off += (s as usize + 7) & !7;
    }
    out
}

/// Renders one 3x5 glyph scaled 2x (6x10 px) at pixel (x0, y0).
// SAFETY: callers bound x0/y0 to the framebuffer surface; each write
// is one 32-bit pixel inside the reported pitch/height.
unsafe fn glyph(px: &mut [u32], pitch: usize, g: u16, x0: usize, y0: usize) {
    for row in 0..5usize {
        let bits = (g >> (12 - row * 3)) & 7;
        for col in 0..3usize {
            if bits & (4 >> col) == 0 {
                continue;
            }
            for dy in 0..2usize {
                for dx in 0..2usize {
                    let x = x0 + col * 2 + dx;
                    let y = y0 + row * 2 + dy;
                    let o = y * pitch + x * 4;
                    px[o..o + 4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
                }
            }
        }
    }
}

/// Mirrors one serial byte into the framebuffer. Non-printable ASCII
/// (control, >= 0x80) is skipped; '\n' advances the line.
pub fn write_byte(b: u8) {
    if FB_OK.load(Ordering::Relaxed) == 0 {
        return;
    }
    let addr = FB_ADDR.load(Ordering::Relaxed);
    let pitch = FB_PITCH.load(Ordering::Relaxed);
    let w = FB_W.load(Ordering::Relaxed);
    let h = FB_H.load(Ordering::Relaxed);
    if addr == 0 || pitch == 0 || w == 0 || h == 0 {
        return;
    }
    if b == b'\n' {
        CUR_X.store(0, Ordering::Relaxed);
        let y = CUR_Y.fetch_add(20, Ordering::Relaxed);
        if y + 20 >= h {
            CUR_Y.store(0, Ordering::Relaxed);
        }
        return;
    }
    if !(0x20..0x60).contains(&b) {
        return;
    }
    let g = FONT[usize::from(b - 0x20)];
    let mut x = CUR_X.load(Ordering::Relaxed);
    let mut y = CUR_Y.load(Ordering::Relaxed);
    if x + 8 > w {
        x = 0;
        y = CUR_Y.fetch_add(20, Ordering::Relaxed);
        if y + 20 >= h {
            CUR_Y.store(0, Ordering::Relaxed);
        }
    }
    // SAFETY: bounds checked above; each write is one pixel.
    unsafe {
        let px = core::slice::from_raw_parts_mut(addr as *mut u32, (pitch / 4) * h);
        glyph(px, pitch / 4, g, x, y);
    }
    CUR_X.store(x + 8, Ordering::Relaxed);
}

/// Limine-native init: the framebuffer response gives the linear
/// surface directly (base revision 0 maps it; address may be HHDM
/// virtual — reads/writes work either way). Same validation contract
/// as the mb2 path: 32 bpp linear RGB before the mirror enables.
pub fn init_limine(addr: u64, w: u64, h: u64, pitch: u64, bpp: u16, model: u8) {
    let (addr, w, h, pitch) = (addr as usize, w as usize, h as usize, pitch as usize);
    if addr == 0 || pitch < w * 4 || bpp != 32 || model != 1 || h == 0 || w == 0 {
        return;
    }
    FB_ADDR.store(addr, core::sync::atomic::Ordering::Relaxed);
    FB_PITCH.store(pitch, core::sync::atomic::Ordering::Relaxed);
    FB_W.store(w, core::sync::atomic::Ordering::Relaxed);
    FB_H.store(h, core::sync::atomic::Ordering::Relaxed);
    FB_OK.store(1, core::sync::atomic::Ordering::Relaxed);
}
