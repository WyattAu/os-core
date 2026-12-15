# ADR-0024: Production NIC tranche — i210 first, HW timestamps required

## Status

Accepted (2026-12-10) — HFT-lens adjustment: the consumer NIC carried
Phase 1's beacons but cannot carry Phase 2's latency or PTP work.

## Context

The M710q's onboard LAN is an Intel I219-V (PCH-integrated MAC+PHY).
It is a consumer part: the V-series lacks IEEE 1588 hardware
timestamping (the LM-series has it), its DMA engine sits behind the
PCH, and its receive path has no per-packet timestamp clock. The
Phase 1 smoke (beacons, NVMe, tick-to-trade at 119–213 ns) used it
fine — those measurements did not need line-rate stamped ingress.

The HFT end-state needs: (1) per-packet hardware Rx/Tx timestamps
off a single monotonic clock, (2) a documented, public datasheet the
unikernel driver can be written from (no Linux-driver reuse), (3)
headroom above 1 GbE when the feed demo grows.

## Decision

1. **First target: Intel i210** (igb family). Reasons: public
   datasheet, PCIe 2.0 x1 (fits the Tiny's low-profile slot pending
   the electrical-width check on arrival), single-port RJ45 low-profile
   cards are commodity-priced, IEEE 1588 hardware timestamps on Rx and
   Tx (SYSTIM 64-bit counter, Tx stamp retrieval registers), and MSI-X
   or plain polling both viable.
2. **Later options, in order**: Intel X710 (10 GbE, i40e-family
   datasheet; needs the slot's electrical width confirmed first),
   Solarflare SFC9xxx (kernel-bypass heritage, premium price) — only
   if the measured latency of i210 + this kernel misses the budget.
3. **Unikernel driver scope (bounded, datasheet-only)**: BAR map +
   config, EEPROM/init, PHY link bring-up, Rx/Tx descriptor rings,
   MAC filter, poll-mode Rx first (MSI-X later), SYSTIM read API, Tx
   stamp retrieval. Everything behind the existing NIC seam so the
   I219 keeps carrying the beacons during bring-up.
4. **Slot verification on arrival (measured, not assumed)**: `lspci`
   link status for width/generation; a half-height bracket card only.

## Consequences

- Hardware acquisition: one low-profile i210 card (~£30–60). The I219
  stays the boot/beacon NIC; i210 is the data-plane NIC — no rollback
  risk to the proven loop.
- The driver tranche is gated on the card's arrival, not on the SMP
  tranche; they proceed in parallel.
- PTP (ADR-0026) depends on this card's SYSTIM — no PTP work starts
  before it lands.
- The tick store gains a hardware-stamp column only after the stamp
  source is measured against TSC (drift report per run).

## Amendment (2026-12-14): the tranche proceeds on the I340-T4 (82580) already in inventory

The operator located an **IBM/Lenovo I340-T4** (FRU 94Y5167, PN 49Y4241,
PCB marking LFE9219C-R) at home — the quad-port **Intel 82580** card.
It meets every requirement above and adds two:

- **Four ports** (the multi-venue order-egress tranche, S67, is covered
  by this one card)
- Native **PCIe x4** (real bandwidth for all four ports)

Deltas vs the i210 plan: the 82580 is the older generation (PCIe
2.0, ~6 W vs the i210's 3–4 W — both fine on the 65 W budget) with
its own public datasheet and register layout (the igb driver family
covers 82575/82576/82580/i210/i350 alike — the concepts transfer,
the constant tables are per-chip).

**The i210-T1 purchase is cancelled.** First silicon target: the
I340-T4. The i210 returns to the plan only if a dedicated
single-port card is later wanted. The acceptance test on install:
`lspci -nn` showing the Intel 82580 quad-port device id (8086:151d /
150e family) plus `ethtool -T` hardware timestamping.
