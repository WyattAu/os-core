# The RTL8168 register subset carried through the DSL (K6 rung).
# Offsets into the 256-byte register file, per the driver's constants.
cr: 0x37 rw set_cr u8
imr: 0x3c rw set_imr u16
phystatus: 0x6c ro - u8
