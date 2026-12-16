//! The 82580 descriptor formats: the bit-exact packing tests against
//! the datasheet's field tables (host-testable, no hardware).

use omniosk::i340_desc::{rx_errors, rx_status, tx_command, tx_status, RxDescLegacy, TxDescLegacy};

const RX_BUF_ADDR: u64 = 0x1234_5678_9ABC_DEF0;

fn sample_rx() -> RxDescLegacy {
    RxDescLegacy {
        address: RX_BUF_ADDR,
        length: 1522,
        checksum: 0xBEEF,
        status: rx_status::EOP | rx_status::DD,
        errors: 0,
        vlan_tag: 0x0064,
    }
}

#[test]
fn rx_desc_is_16_bytes() {
    assert_eq!(
        core::mem::size_of::<RxDescLegacy>(),
        16,
        "the descriptor is exactly two 64-bit words"
    );
}

#[test]
fn rx_desc_word0_is_buffer_address() {
    let d = sample_rx();
    // Word 0 (bytes 0..8) = the buffer address, little-endian: the
    // address field IS the first 8 bytes of the packed struct.
    let addr = u64::from_le_bytes(d.address.to_le_bytes());
    assert_eq!(addr, RX_BUF_ADDR);
}

#[test]
fn rx_desc_word1_field_layout() {
    let d = sample_rx();
    // Word 1 (bytes 8..16): the packed struct's fields ARE the wire
    // bytes — copy each field by value first (packed refs are
    // unaligned).
    let (length, checksum, status, errors, vlan_tag) =
        (d.length, d.checksum, d.status, d.errors, d.vlan_tag);
    assert_eq!(length, 1522, "length at bytes 0..2 of word 1");
    assert_eq!(checksum, 0xBEEF, "checksum at bytes 2..4");
    assert_eq!(status, rx_status::EOP | rx_status::DD);
    assert_eq!(errors, 0);
    assert_eq!(vlan_tag, 0x0064, "vlan at bytes 6..8");
}

#[test]
fn rx_status_bit_positions() {
    // The datasheet's RDESC.STATUS table: the exact bit positions.
    assert_eq!(rx_status::PIF, 0x80);
    assert_eq!(rx_status::IPCS, 0x40);
    assert_eq!(rx_status::TCPCS, 0x20);
    assert_eq!(rx_status::UDPCS, 0x10);
    assert_eq!(rx_status::VP, 0x08);
    assert_eq!(rx_status::IXSM, 0x04);
    assert_eq!(rx_status::EOP, 0x02);
    assert_eq!(rx_status::DD, 0x01);
}

#[test]
fn rx_error_bit_positions() {
    assert_eq!(rx_errors::RXE, 0x80);
    assert_eq!(rx_errors::IPE, 0x40);
    assert_eq!(rx_errors::TCPE, 0x20);
    assert_eq!(rx_errors::SEQ, 0x04);
    assert_eq!(rx_errors::SE, 0x02);
    assert_eq!(rx_errors::CE, 0x01);
}

#[test]
fn tx_desc_is_16_bytes() {
    assert_eq!(core::mem::size_of::<TxDescLegacy>(), 16);
}

#[test]
fn tx_desc_field_layout() {
    let d = TxDescLegacy {
        address: RX_BUF_ADDR,
        length: 1500,
        cso: 0,
        command: tx_command::EOP | tx_command::IFCS | tx_command::RS,
        status: 0,
        rsv: [0; 3],
    };
    // Copy each field by value (packed refs are unaligned).
    let (address, length, cso, command, status) = (d.address, d.length, d.cso, d.command, d.status);
    assert_eq!(address, RX_BUF_ADDR);
    assert_eq!(length, 1500);
    assert_eq!(cso, 0);
    assert_eq!(command, tx_command::EOP | tx_command::IFCS | tx_command::RS);
    assert_eq!(status, 0);
}

#[test]
fn tx_command_bit_positions() {
    // The datasheet's TXDCMD table: the exact bit positions.
    assert_eq!(tx_command::EOP, 0x01);
    assert_eq!(tx_command::IFCS, 0x02);
    assert_eq!(tx_command::IC, 0x04);
    assert_eq!(tx_command::RS, 0x08);
    assert_eq!(tx_command::RPS, 0x10);
    assert_eq!(tx_command::DEXT, 0x20);
    assert_eq!(tx_command::VLE, 0x40);
    assert_eq!(tx_command::IDE, 0x80);
}

#[test]
fn tx_status_bit_positions() {
    assert_eq!(tx_status::DD, 0x01);
    assert_eq!(tx_status::EC, 0x02);
    assert_eq!(tx_status::LC, 0x04);
}
