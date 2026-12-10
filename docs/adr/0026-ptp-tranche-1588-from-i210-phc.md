# ADR-0026: PTP tranche — IEEE 1588 from the i210's hardware clock

## Status

Accepted (2026-12-10) — depends on ADR-0024 (no PTP before the i210's
SYSTIM exists in the kernel).

## Context

Cross-system latency attribution needs one clock per measurement
point. TSC is per-CPU-core and unsynchronized across boxes; the feed
publisher and the kernel's tick path currently correlate by software
timestamps only. The M710q's I219-V cannot timestamp in hardware
(ADR-0024 context), so PTP was deferred rather than faked.

## Decision

1. **Profile**: IEEE 1588-2019 default PTP (E2E, delay
   request-response), transport L2 (Ethernet) preferred, UDP/IPv4 as
   the fallback — chosen by what the LAN's grandmaster speaks
   (measured first: linuxptp on CachyOS acts as the reference GM).
2. **Clock discipline**: the kernel reads the i210 SYSTIM as the PHC;
   a PI servo adjusts the PHC (not the TSC) to track the GM. The TSC
   keeps its existing role (tick-to-trade deltas); the PHC carries
   absolute time. The mapping TSC↔PHC is sampled per run and logged
   (drift report), never assumed constant.
3. **Timestamp points**: Rx stamps from the descriptor, Tx stamps via
   the i210's stamp-retrieval registers (ADR-0024 driver scope).
   Software fallback stamps are recorded alongside during bring-up so
   the hardware path is validated against a reference before it is
   trusted.
4. **Acceptance**: sync within ±1 µs of the LAN grandmaster,
   measured over a ≥ 1 h soak on the mb2 loop's CachyOS side
   (linuxptp) before the unikernel side claims it.

## Consequences

- Order: ADR-0024 hardware → driver → PHC read → this tranche.
  Starting PTP without the card is forbidden (no software-PTP
  pretense on the I219).
- The CachyOS side runs linuxptp as GM first (zero new hardware),
  so the unikernel's servo work always has a reference to measure
  against.
- The tick store's hardware-stamp column (ADR-0024) and this
  tranche's drift report share one schema change — landed together.
