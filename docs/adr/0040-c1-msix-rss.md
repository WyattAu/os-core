# ADR-0040: C1 — MSI-X interrupts and receive-side scaling on the I340

## Status

Proposed (2026-12-26) — the bring-up session pending; this note fixes
the design before the first board cycle.

## Context

The data plane consumes the I340's single RX ring by inline polling
(ADR-0037): the PIT-dispatched poller drains the ring on the BSP and
the decode pipeline fans out to the APs through software rings. That
shape proved the feed path but leaves three production gaps: the
interrupts (the wire arrival wakes nobody), the scaling (one queue,
one consumer), and the steering (no per-AP affinity). C1 closes them
in order: MSI-X first (the interrupt model), RSS second (the
multi-queue), the per-AP queues third (the affinity).

The 82580's proven-value source stays igb's live register dump (the
tranche-2 discipline): the offsets below are validated against it
before each write.

## Design

### 1. MSI-X capability parse

The config-space walk (the existing `cfg32_fn` path): the capability
pointer chase (cap id 0x11 = MSI-X), reading the table BIR/offset
(`msgctl` bits 15:3 = the table offset in the BAR, bits 15:14... the
BIR = bits 2:0) and the table size (bits 10:7, minus one). The 82580
exposes 10 vectors on this board (igb: 4 RX + 1 TX + the other
causes); the table lives in BAR 0.

### 2. MSI-X table programming

Per vector (8 bytes addr + 8 bytes msg + 4 bytes control at the table
base + 16*i):

- **Message Address** = `0xFEE0_0000 | (ap_id << 12)` — the LAPIC of
  the target AP; the delivery mode field (bits 7:4 of the address
  low dword) = 0 (fixed).
- **Message Data** = the vector number (bits 7:0), the level for
  edge (bit 15 = 0). The vectors live in the 0x40-0x7f range — above
  the exceptions, below the LAPIC spurious (0xff).
- **Vector Control** = 0 (unmasked); the masked bit (0) and the
  reserved bits stay clear.

The IDT gains the stubs: each vector's ISR = EOI (the LAPIC's
0xF0 <- 0) + the ring-drain task handoff + the CMS marker increment
(the evidence channel — the serial is unreliable during the runs).
The ISR bodies stay bounded: drain up to the budget, re-arm nothing
(the ring's tail write already re-arms), return.

### 3. RSS

- `MRQC (0x5818)`: enable bit 0 + the hash fields — igb's proven
  value `0x00000006` (RSS IPv4 + IPv6 TCP) is the baseline; the
  UDP hash rides later if the feed demux needs it.
- `RETA (0x5C00..0x5C7C)`: the indirection table, 32 entries of 4
  bits (8 queues max on this silicon); the uniform spread across the
  enabled queues.
- `RSSRK (0x5C80..0x5C9C)`: the 40-byte key — igb's constant is
  fine (the hash's quality is not the gate; the SPREAD is).

### 4. The per-AP queues

The RX queue N's register block lives at the queue stride; each queue
gets its own ring (the same 128-descriptor shape, ADR-0037's RDT/RXDCTL
lessons apply verbatim: GRAN=1, P=1/H=1/W=0, the tail-kick
alternation). The consumption stays INLINE per the ADR-0037 shape —
each AP polls ITS queue in the PIT-dispatched window; MSI-X fires as
the WAKE signal (the AP's scheduler receives the event), not as the
drain mechanism, until the interrupt-driven shape is proven stable.

### 5. Evidence routing (the serial-independent gate)

The ISR counter and the per-queue drain counts ride the CMOS marker
word (the fresh-per-run channel — measured live tonight) and the
persisted ticks (the v3 `wire_ns`, ADR-0039). A C1 cycle closes when:
the ISR markers increment during the feed window, the queues receive
complementary RETA shares, and the ticks' wire stamps stay non-zero
across at least two queues.

## Consequences

- The interrupt path needs the IDT expansion (the 0x40-0x7f stubs)
  and the LAPIC EOI in every ISR — the AP wedge history (S1's LAPIC
  parking) says the first bring-up runs with ONE vector on the BSP
  before any AP routing.
- The inline-poll fallback stays the default until the MSI-X markers
  prove the vector fires; the boot config picks the mode.
- The suppression-immune multicast feeder (the mcast mode) is the
  C1 test traffic; the broadcast flood trips the switch's throttle.
