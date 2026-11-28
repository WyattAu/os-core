# ADR-0020: x86 carries Phase 2 to exit; A53 port deferred to Phase 3

## Status

Accepted (2026-11-28, operator approved)

## Context

The Phase 2 tranche ("tick-to-trade demo on one board; microcore
boots QEMU -> hardware") needed a hardware target. Two candidates
existed:

- **x86**: Lenovo ThinkCentre M710q (i5-7400, NVMe SN750, RTL8168G
  Ethernet) — already owned, already running CachyOS as the host OS,
  UEFI + Limine boot chain proven, passwordless-sudo remote access
  for the unattended OTA loop.
- **aarch64**: an A53 board (the original per-corpus port target) —
  brings its own firmware (TF-A/U-Boot/EDK2), GIC, and per-SoC
  device-tree surface, none of which the corpus has touched yet.

Carrying both in Phase 2 doubled the bring-up surface (two firmware
paths, two interrupt controllers, two NIC/NVMe families) for no
additional exit-criterion value: the criterion requires ONE board
running the loop end to end.

## Decision

- **x86 (M710q) carries Phase 2 to exit.** All Phase 2 exit evidence
  is gathered on it: unattended boot loop (20+ cycles), NVMe
  identify/read-consistency/write smoke, RTL8168G TX/RX with UDP
  beacons, SBE feed decode -> spread strategy -> omni-tick
  persistence with CRC verification, CMOS battery-backed claim
  ladder, and the verified 8042 reset path back to CachyOS.
- **The A53 aarch64 port moves to Phase 3** as its opening tranche,
  sequenced after SMP. The port inherits everything the x86 path
  proved: the boot-protocol seam (PVH/mb2/OTA trampoline), the
  evidence channels (CMOS word, UDP beacons, disk segment), and the
  driver contracts (omni-block/omni-net wire theorems) — only the
  firmware handshake, GIC, and device trees are new.

## Consequences

- Phase 2 exit is judged on x86 evidence alone; no A53 work blocks
  the exit review.
- Phase 3 opens with two hardware programs in parallel: SMP on the
  proven M710q (MADT scaffolding already in the kernel) and the A53
  port reusing the proven seams.
- The kernel's architecture-specific seams (boot protocol dispatch,
  port-I/O vs MMIO accessors, CMOS evidence channel) must stay
  narrow so the A53 port swaps them without touching the data plane.
