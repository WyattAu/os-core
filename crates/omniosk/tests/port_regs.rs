//! The port-space DSL: widths land at the declared offsets and
//! round-trip through a mock port device.

use omniosk::port_block;
use omniosk::serial::PortIo;

struct Mock {
    mem: [u8; 64],
}

impl PortIo for Mock {
    fn out(&mut self, port: u16, v: u8) {
        if let Some(s) = self.mem.get_mut(usize::from(port)) {
            *s = v;
        }
    }
    fn inp(&mut self, port: u16) -> u8 {
        self.mem.get(usize::from(port)).copied().unwrap_or(0)
    }
}

port_block! {
    /// A demo block.
    pub struct Demo {
        /// Byte register.
        ctl: 0x00 u8 (ctl, set_ctl),
        /// Word register.
        imr: 0x04 u16 (imr, set_imr),
        /// Doubleword register.
        ring: 0x08 u32 (ring, set_ring),
        /// Read-only byte.
        status: 0x02 u8 (status),
    }
}

#[test]
fn widths_land_at_offsets_and_roundtrip() {
    let mut regs = Demo::new(Mock { mem: [0; 64] }, 0x10);

    regs.set_ctl(0xAB);
    assert_eq!(regs.ctl(), 0xAB);

    regs.set_imr(0x1234);
    assert_eq!(regs.imr(), 0x1234);

    regs.set_ring(0xDEAD_BEEF);
    assert_eq!(regs.ring(), 0xDEAD_BEEF);

    // The read-only accessor reads its own slot (0x12), untouched by
    // the 0x14 word write.
    assert_eq!(regs.status(), 0);
}

#[test]
fn little_endian_layout() {
    let mut mock = Mock { mem: [0; 64] };
    // ring sits at base 0x10 + offset 0x08 = 0x18.
    mock.out(0x18, 0x78);
    mock.out(0x19, 0x56);
    mock.out(0x1A, 0x34);
    mock.out(0x1B, 0x12);
    let mut regs = Demo::new(mock, 0x10);
    assert_eq!(regs.ring(), 0x1234_5678, "u32 is little-endian on the wire");
}
