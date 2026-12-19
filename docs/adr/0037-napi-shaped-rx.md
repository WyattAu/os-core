# ADR-0037: NAPI-shaped RX on the M710q (the ISR/MMIO-write hazard)

## Status

Accepted (2026-12-19)

## Context

The feed-ingress tranche (2026-12-19) measured a platform hazard: RDT
(descriptor tail) writes issued from PIT-interrupt context wedged the
82580's CSR space — the write storm froze the chip's receive path and,
in one run, stalled the PIT itself (the `sleep: no tick progress` spam;
the ISR never returned). The same ring, polled inline on the boot
thread with one kick per pass, drained 501 frames in 5 seconds.

Linux reached the same shape years ago and named it NAPI: interrupts
signal, polling drains, descriptor recycling happens in task context —
never in the handler.

## Decision

1. **RX drains inline** (the boot thread or a task context), never in
   an ISR. The interrupt's future role (MSI-X tranche) is limited to
   `sti`-gated signalling that a poller should run — the handler does
   NOT touch the NIC's CSR space.
2. **The poll loop**: consume every DD descriptor (`rx_recv`), then ONE
   RDT write per pass (`rx_kick`). The chip refreshes its descriptor
   fetch on the write, so a drained pass must still kick — but the
   kick alternates `RX_DESCS` / `RX_DESCS-1` because a same-value RDT
   write is a no-op on this silicon (measured: one descriptor filled
   per window).
3. **The wrap convention**: tail 0 writes as `RX_DESCS`. A literal 0 in
   RDT means "nothing armed" and freezes the fetch.
4. **Write-back latency**: RXDCTL WTHRESH=0 (immediate descriptor
   write-back) for the demo ring — the batched write-back (WTHRESH=4,
   igb's value in cache-line units) held DD hostage past a
   7-descriptor burst.

## Consequences

- The ISR hazard is structurally avoided: no CSR writes exist on the
  interrupt path.
- The estate's next NIC driver inherits this ADR: the NAPI shape is
  the house pattern for data-plane RX on this fleet.
- The quiesced-ring failure modes (the same-value no-op, the RDT=0
  disarm, the write-back batching) are all measured in the roadmap's
  progress log and machine-checked for the host-side contracts in
  `proofs/Proofs.lean` (the `i340_*` theorems).
