# The Intel 82580 register subset for the I340-T4 (the data-plane NIC,
# ADR-0024 amendment 2026-12-14: the card in inventory).
#
# SOURCES: the public Intel 82580 GbE Ethernet Controller datasheet +
# the igb driver as the behavioral cross-check. The offsets below are
# the classic igb-family layout (GEN_CTRL 0x0000, STATUS 0x0008,
# RCTL 0x0100, TCTL 0x0400, the Rx/Tx ring base pairs, the MSI-X
# table region) — VERIFY each offset against the datasheet's register
# summary before first use; this file is the driver's contract, not a
# datasheet transcript.
#
# Access kinds: ro = status read-only; rw = driver-written config.
# Widths: u32 throughout (the 82580 registers are 32-bit).

# Device Control: link reset, speed select, transmit/receive enable
ctrl: 0x0000 rw set_ctrl u32
# Device Status: link up, speed, duplex (read-only)
status: 0x0008 ro - u32
# Receive Control: accept filters, RX DMA burst
rctl: 0x0100 rw set_rctl u32
# Transmit Control: TX DMA burst, collision distance
tctl: 0x0400 rw set_tctl u32
# Rx ring 0 base address, low/high (the queue's descriptor ring)
rdba0_low: 0x2800 rw set_rdba0_low u32
rdba0_high: 0x2804 rw set_rdba0_high u32
# Rx ring 0 length (descriptor count)
rdlen0: 0x2808 rw set_rdlen0 u32
# Rx ring 0 head/tail (the hardware/completed pointers)
rdh0: 0x2810 rw set_rdh0 u32
rdt0: 0x2818 rw set_rdt0 u32
# Tx ring 0 base address, low/high
tdba0_low: 0x3800 rw set_tdba0_low u32
tdba0_high: 0x3804 rw set_tdba0_high u32
# Tx ring 0 length
tdlen0: 0x3808 rw set_tdlen0 u32
# Tx ring 0 head/tail
tdh0: 0x3810 ro - u32
tdt0: 0x3818 rw set_tdt0 u32
# Rx/Tx descriptor 0 control (the ring's descriptor write-back mirror
# lives in memory, not registers — the DSL carries the doorbells)
# Interrupt Cause Read (the MSI-X/legacy pending summary; read to clear)
icr: 0x00C0 ro - u32
# Interrupt Cause Set/Enable (the MSI-X routing and mask bits)
ics: 0x00C8 rw set_ics u32
ims: 0x00D0 rw set_ims u32
imc: 0x00D8 rw set_imc u32
