//! The per-AP kernel stacks: one 16 KiB slice per AP in the kernel's
//! own mapped `.bss` (reachable by a 64-bit `movabs` from the AP stub;
//! the boot block's `.bss.stack` sits above 4 GiB in the native link,
//! unreachable by 32-bit encodings -- measured, K6/perap ledger).

/// 16 KiB per AP, 4 slots.
pub const AP_STACK_SIZE: usize = 16 << 10;

#[repr(C, align(16))]
struct Stack([u8; AP_STACK_SIZE]);

static mut AP_STACKS: [Stack; 4] = [const { Stack([0; AP_STACK_SIZE]) }; 4];

/// The top of AP `idx`'s stack slice (16-byte aligned).
#[must_use]
pub fn ap_stack_top(idx: usize) -> usize {
    // SAFETY: a static read; the layout is a plain byte array.
    let base = unsafe { core::ptr::addr_of!(AP_STACKS) } as usize;
    base + (idx + 1) * AP_STACK_SIZE
}
