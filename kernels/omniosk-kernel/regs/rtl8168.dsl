# The RTL8168 register file carried through the DSL (K6 rung).
# Offsets into the 256-byte register file, per the driver's constants.
# All registers are hardware read-write except the status ones; the
# access kind states what the DRIVER needs of each.
idr0: 0x00 ro - u8
tnpds_low: 0x20 rw set_tnpds_low u32
tnpds_high: 0x24 rw set_tnpds_high u32
cr: 0x37 rw set_cr u8
tppoll: 0x38 rw set_tppoll u8
imr: 0x3c rw set_imr u16
txconfig: 0x40 rw set_txconfig u32
rxcfg: 0x44 rw set_rxcfg u32
mpc: 0x4c ro - u32
phystatus: 0x6c ro - u8
gphy_ocp: 0xb8 rw set_gphy_ocp u32
rms: 0xda rw set_rms u16
rdsar_low: 0xe4 rw set_rdsar_low u32
rdsar_high: 0xe8 rw set_rdsar_high u32
