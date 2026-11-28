# ADR-0022: A53 port cut from the roadmap until platform completeness

## Status

Accepted (2026-11-28, operator directed — amends the A53 clause of
ADR-0020)

## Context

ADR-0020 sequenced the A53 aarch64 port as a Phase 3 opening
tranche alongside SMP. The operator reviewed the platform's actual
completeness — single-board, single-core kernel, no enforced
isolation, no GPU compute, driver count in the single digits — and
cut the second-architecture port: "we are nowhere near the
completeness that we can test on a mobile device."

A port multiplies every future surface (firmware handshake, GIC,
device trees, per-SoC drivers) while the single x86 board still has
years of headroom: SMP, GPU compute, isolation, the full driver
family, and the latency/refinement programs are all one-architecture
work.

## Decision

- **The A53/aarch64 port is cut from the roadmap** — not deferred.
  It returns only when the platform meets the completeness bar the
  operator set: a multi-core, GPU-compute-capable, isolation-
  enforcing x86 kernel with the driver family broad enough that a
  second architecture tests the abstractions rather than the team.
- SMP proceeds as the Phase 3 opening tranche on the M710q alone
  (ADR-0020's x86 clause stands unchanged).
- The architecture-specific seams (boot protocol dispatch, port-I/O
  vs MMIO accessors, CMOS evidence channel, firmware-table requests)
  remain the only places that remember "other architectures exist."

## Consequences

- Phase 3 becomes a single-architecture program: SMP -> GPU compute
  (ADR-0021) -> isolation -> driver family breadth.
- The corpus's aarch64 references (pillar texts, phasing notes)
  stay as long-range vision; no engineering work, docs, or gates
  track A53 until the completeness bar is met and this ADR is
  superseded.
