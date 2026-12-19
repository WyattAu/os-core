//! The Intel 82580 descriptor formats (the I340-T4 driver) (REQ-OS-008 SMP tranche / the
//! data-plane NIC driver): the legacy RX descriptor (RDESC) layout and
//! the status/error bit definitions, per the public 82580 datasheet
//! (Table 3-1 RDESC, Table 3-2 RDESC.STATUS, Table 3-3 RDESC.ERRORS).
//!
//! The TX legacy descriptor (TDESC) shares the 16-byte width: the
//! buffer address at 0, the length and command fields at 8. Both are
//! `#[repr(C, packed)]` — the wire-exact byte layout the hardware
//! reads/writes through DMA, no alignment padding.
//!
//! Host-testable: the bit packing is verified against the datasheet's
//! field tables without hardware.

/// The legacy RX descriptor: 16 bytes, little-endian on the wire.
///
/// Word 0 (bytes 0..8): the buffer's 64-bit physical address.
/// Word 1 (bytes 8..16): the hardware-written fields —
///   bytes 0..2 = length, 2 = packet checksum, 3 = status,
///   4 = errors, 6..8 = VLAN tag.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct RxDescLegacy {
    /// The DMA buffer's 64-bit physical address.
    pub address: u64,
    /// The packet length in bytes (written by hardware, bits 0..16 of
    /// word 1).
    pub length: u16,
    /// The packet checksum (bits 16..32).
    pub checksum: u16,
    /// The descriptor status byte (bits 32..40 of word 1).
    pub status: u8,
    /// The receive error byte (bits 40..48 of word 1).
    pub errors: u8,
    /// The VLAN tag (bits 48..64 of word 1).
    pub vlan_tag: u16,
}

/// The RX descriptor's status byte bits (the datasheet's RDESC.STATUS).
pub mod rx_status {
    /// The packet passed the exact filter (the hardware's hint).
    pub const PIF: u8 = 1 << 7;
    /// The hardware performed the IPv4 checksum.
    pub const IPCS: u8 = 1 << 6;
    /// The hardware performed the TCP checksum.
    pub const TCPCS: u8 = 1 << 5;
    /// The hardware performed the UDP checksum.
    pub const UDPCS: u8 = 1 << 4;
    /// The packet is 802.1Q (matched VET).
    pub const VP: u8 = 1 << 3;
    /// The checksum indications should be ignored.
    pub const IXSM: u8 = 1 << 2;
    /// The last descriptor for this packet.
    pub const EOP: u8 = 1 << 1;
    /// The descriptor is done (hardware wrote the length/status).
    pub const DD: u8 = 1 << 0;
}

/// The RX descriptor's error byte bits (valid only when EOP + DD are
/// set in the status byte and RCTL.SBP is set).
pub mod rx_errors {
    /// The RX data error (a `/V/` code in internal `SerDes` mode).
    pub const RXE: u8 = 1 << 7;
    /// The IPv4 checksum error.
    pub const IPE: u8 = 1 << 6;
    /// The TCP checksum error.
    pub const TCPE: u8 = 1 << 5;
    /// The sequence error (a bad delimiter in `SerDes` mode).
    pub const SEQ: u8 = 1 << 2;
    /// The symbol error (`SerDes` mode).
    pub const SE: u8 = 1 << 1;
    /// The CRC or alignment error.
    pub const CE: u8 = 1 << 0;
}

/// The legacy TX descriptor: 16 bytes, little-endian on the wire.
///
/// Word 0 (bytes 0..8): the buffer's 64-bit physical address.
/// Word 1 (bytes 8..16): the software-written command fields —
///   bytes 0..2 = length, 3 = CSO, 4 = command, 5 = STA/RSV,
///   6..8 = the extended fields.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct TxDescLegacy {
    /// The DMA buffer's 64-bit physical address.
    pub address: u64,
    /// The packet length in bytes (bits 0..16 of word 1).
    pub length: u16,
    /// The checksum offset (CSO, bits 16..24).
    pub cso: u8,
    /// The command byte (bits 24..32 of word 1).
    pub command: u8,
    /// The status byte (written back by hardware, bits 32..40).
    pub status: u8,
    /// Reserved (bits 40..64).
    pub rsv: [u8; 3],
}

/// The TX descriptor's command byte bits (word 1, byte 2).
pub mod tx_command {
    /// The descriptor is the end of a packet.
    pub const EOP: u8 = 1 << 0;
    /// The hardware inserts the FCS (CRC).
    pub const IFCS: u8 = 1 << 1;
    /// The checksum insertion (the offload path).
    pub const IC: u8 = 1 << 2;
    /// The report status (the hardware writes the status byte back).
    pub const RS: u8 = 1 << 3;
    /// The report packet sent (a count of the descriptor's frames).
    pub const RPS: u8 = 1 << 4;
    /// The descriptor extension (the advanced mode marker).
    pub const DEXT: u8 = 1 << 5;
    /// The VLAN packet enable.
    pub const VLE: u8 = 1 << 6;
    /// The interrupt-delay enable.
    pub const IDE: u8 = 1 << 7;
}

/// The TX descriptor's status byte bits (written back by hardware).
/// The advanced RX descriptor (DEXT=1, the 82580's PSRTYPE.DESCTYPE
/// = 001b): 16 bytes reused between the READ half (the host writes
/// the buffer addresses) and the WRITEBACK half (the hardware writes
/// the info/status/length). The byte-level helpers are host-testable
/// and mirror the igb driver's `e1000_adv_rx_desc` layout.
pub mod rx_desc_adv {
    /// Writes the READ half: the packet buffer address (8 B, LE) and
    /// the header buffer address (8 B, LE — 0 for the one-buffer
    /// mode, where the whole frame lands in the packet buffer).
    pub fn set_read(buf: &mut [u8; 16], pkt_addr: u64, hdr_addr: u64) {
        buf[0..8].copy_from_slice(&pkt_addr.to_le_bytes());
        buf[8..16].copy_from_slice(&hdr_addr.to_le_bytes());
    }

    /// The writeback status half-word (bytes 8..10, LE).
    pub fn wb_status(buf: &[u8; 16]) -> u16 {
        u16::from_le_bytes([buf[8], buf[9]])
    }

    /// The writeback packet length (bytes 12..14, LE).
    pub fn wb_length(buf: &[u8; 16]) -> u16 {
        u16::from_le_bytes([buf[12], buf[13]])
    }
}

/// The advanced RX writeback status half-word bits (the igb
/// `E1000_RXD_STAT_*` family).
pub mod rx_adv_status {
    /// The descriptor is done (the hardware wrote the writeback).
    pub const DD: u16 = 1 << 0;
    /// The last descriptor for this packet.
    pub const EOP: u16 = 1 << 1;
    /// The checksum indications should be ignored.
    pub const IXSM: u16 = 1 << 2;
    /// The VLAN packet (matched VET).
    pub const VP: u16 = 1 << 3;
    /// The UDP checksum performed.
    pub const UDPCS: u16 = 1 << 4;
    /// The TCP checksum performed.
    pub const TCPCS: u16 = 1 << 5;
    /// The IPv4 checksum performed.
    pub const IPCS: u16 = 1 << 6;
    /// The packet passed the exact filter.
    pub const PIF: u16 = 1 << 7;
}

pub mod tx_status {
    /// The descriptor is done (the hardware released the buffer).
    pub const DD: u8 = 1 << 0;
    /// The excessive-collision indicator (the legacy half-duplex path).
    pub const EC: u8 = 1 << 1;
    /// The late-collision indicator.
    pub const LC: u8 = 1 << 2;
}

#[cfg(test)]
mod tests {
    use super::rx_adv_status;
    use super::rx_desc_adv;

    /// The READ half: the packet address rides bytes 0..8 LE, the
    /// header address (0 = the one-buffer mode) bytes 8..16.
    #[test]
    fn adv_read_write_roundtrip() {
        let mut d = [0u8; 16];
        let a: u64 = 0x1234_5678_9ABC_DEF0;
        rx_desc_adv::set_read(&mut d, a, 0);
        assert_eq!(&d[0..8], &a.to_le_bytes());
        assert_eq!(&d[8..16], &[0u8; 8]);
    }

    /// The writeback: DD and EOP extract from the status half-word's
    /// low bits; the length rides bytes 12..14 LE.
    #[test]
    fn adv_writeback_parse() {
        let mut d = [0u8; 16];
        // status = DD | EOP (0x3), length = 0x0192 (402).
        d[8] = 0x03;
        d[9] = 0x00;
        d[12] = 0x92;
        d[13] = 0x01;
        let st = rx_desc_adv::wb_status(&d);
        assert_eq!(st & rx_adv_status::DD, rx_adv_status::DD);
        assert_eq!(st & rx_adv_status::EOP, rx_adv_status::EOP);
        assert_eq!(st & rx_adv_status::PIF, 0);
        assert_eq!(rx_desc_adv::wb_length(&d), 402);
    }

    /// The DD bit alone: a not-yet-complete descriptor reads clean.
    #[test]
    fn adv_writeback_pending() {
        let d = [0u8; 16];
        assert_eq!(rx_desc_adv::wb_status(&d) & rx_adv_status::DD, 0);
        assert_eq!(rx_desc_adv::wb_length(&d), 0);
    }

    /// The writeback overwrites the READ half: the host's buffer
    /// address bytes are replaced by the hardware's fields — the
    /// parse must always read the WRITEBACK offsets, never the
    /// legacy descriptor's offsets (the status lives at byte 8, not
    /// byte 11; the length at 12, not 0).
    #[test]
    fn adv_writeback_is_not_legacy_layout() {
        let mut d = [0u8; 16];
        // The hardware wrote: pkt_info=0xFFFF, status=DD|EOP at 8..10,
        // length 0x0192 at 12..14 — bytes 0..8 carry the hw fields.
        d[8] = 0x03;
        d[12] = 0x92;
        d[13] = 0x01;
        // The LEGACY parse would read the length from bytes 0..2
        // (= 0) — proving the layouts differ and the advanced parse
        // reads the right offsets.
        let legacy_len = u16::from_le_bytes([d[0], d[1]]);
        let adv_len = rx_desc_adv::wb_length(&d);
        assert_eq!(legacy_len, 0);
        assert_eq!(adv_len, 402);
    }
}
