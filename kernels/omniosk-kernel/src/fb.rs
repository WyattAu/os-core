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

/// Mirrors a whole serial byte stream.
pub fn write_str(s: &str) {
    for b in s.bytes() {
        write_byte(b);
    }
}
