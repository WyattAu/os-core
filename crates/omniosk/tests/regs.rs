//! The register DSL: generated accessors land at the declared offsets,
//! reads and writes round-trip through real memory, and the block carries
//! its base.

use omniosk::reg_block;

reg_block! {
    /// A demo block over four words.
    pub struct DemoRegs {
        /// Control.
        ctl: 0x00 rw set_ctl,
        /// Status.
        status: 0x04 ro,
        /// The second control.
        ctl2: 0x08 rw set_ctl2,
    }
}

#[test]
fn offsets_and_roundtrips() {
    let mut backing = [0u32; 4];
    let base = backing.as_mut_ptr() as usize;
    let regs = DemoRegs::new(base);
    assert_eq!(regs.base(), base);

    regs.set_ctl(0x1234_5678);
    assert_eq!(regs.ctl(), 0x1234_5678);
    assert_eq!(backing.first(), Some(&0x1234_5678), "ctl lands at 0x00");

    regs.set_ctl2(0xABCD);
    assert_eq!(regs.ctl2(), 0xABCD);
    assert_eq!(backing.get(2), Some(&0xABCD), "ctl2 lands at 0x08");
    assert_eq!(backing.get(1), Some(&0), "the RO slot is untouched");

    // STATUS is a plain read at 0x04.
    assert_eq!(regs.status(), 0);
}
