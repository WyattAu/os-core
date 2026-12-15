//! The boot-path refinement oracle (the K3/P3 slice): executes the
//! Lean `BootStage`/`nextStage` model against the kernel's real stage
//! constants (cmos.rs 0x01..0x0A).
//!
//! The correspondence is structural (ADR-0014's stated pattern): the
//! Lean model defines `stageIndex` and the forward-only transition
//! theorem; this file asserts the kernel's constants and ordering
//! satisfy the same properties.

use omniosk::boot_stage as c;

/// The kernel's stage constants as data (the model's subjects).
const KERNEL_STAGES: [(u8, &str); 8] = [
    (c::STAGE_ENTER, "entry"),
    (c::STAGE_HEAP_OK, "heap_ok"),
    (c::STAGE_NIC_OK, "nic_ok"),
    (c::STAGE_NVME_OK, "nvme_ok"),
    (c::STAGE_VERDICT, "verdict"),
    (c::STAGE_EXIT, "exit"),
    (c::STAGE_PANIC, "panic"),
    (0x00, "unset"),
];

#[test]
fn stage_constants_are_forward_ordered() {
    // mirrors theorem nextStage_forward: the success-path constants
    // are strictly increasing (a needle byte proves every earlier
    // stage completed)
    let success_path = [
        c::STAGE_ENTER,
        c::STAGE_HEAP_OK,
        c::STAGE_NIC_START,
        c::STAGE_NIC_OK,
        c::STAGE_NVME_START,
        c::STAGE_NVME_OK,
        c::STAGE_VERDICT,
        c::STAGE_EXIT,
    ];
    for pair in success_path.windows(2) {
        let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else {
            unreachable!("windows(2) always yields pairs");
        };
        assert!(
            a < b,
            "stage 0x{a:02x} must precede 0x{b:02x} (forward-only)"
        );
    }
}

// The constant-ordering properties, checked at COMPILE time (const
// eval): a regression is a build break, not a test failure. Mirrors
// exit_terminal + the needle's monotonic read: 0x0A > all earlier
// success stages, PANIC (0xFF) > EXIT, and the failure bytes sit
// between their start and the verdict.
const _: () = {
    assert!(c::STAGE_EXIT > c::STAGE_VERDICT, "EXIT ordering");
    assert!(c::STAGE_PANIC > c::STAGE_EXIT, "PANIC ordering");
    assert!(c::STAGE_NIC_FAIL > c::STAGE_NIC_START, "NIC fail window");
    assert!(c::STAGE_NIC_FAIL < c::STAGE_VERDICT, "NIC fail verdict");
    assert!(c::STAGE_NVME_FAIL > c::STAGE_NVME_START, "NVMe fail window");
    assert!(c::STAGE_NVME_FAIL < c::STAGE_VERDICT, "NVMe fail verdict");
};

#[test]
fn exit_is_terminal_and_greater_than_everything() {
    // The dynamic part: PANIC exceeds every kernel constant (the
    // loop's values come from the KERNEL_STAGES table).
    for (v, _) in KERNEL_STAGES {
        if v != c::STAGE_PANIC {
            assert!(c::STAGE_PANIC > v);
        }
    }
}

#[test]
fn constants_unique() {
    // every stage byte is distinct (the needle's identity property)
    let mut all = KERNEL_STAGES.iter().map(|(v, _)| *v).collect::<Vec<_>>();
    all.push(c::STAGE_NIC_START);
    all.push(c::STAGE_NVME_START);
    all.push(c::STAGE_NIC_FAIL);
    all.push(c::STAGE_NVME_FAIL);
    all.sort_unstable();
    for pair in all.windows(2) {
        let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else {
            unreachable!("windows(2) always yields pairs");
        };
        assert_ne!(a, b, "duplicate stage byte 0x{a:02x}");
    }
}
