# ADR-0036: Compilation Server Capability

## Status

Proposed (2026-12-17)

## Context

The estate's Rust compilation currently concentrates on hosting01
(32 threads, R730). The M710q (the sovereign OS development board)
contributes nothing to the estate's compilation capacity, and the
microkernel's compute model (per-AP schedulers, the decode pipeline's
ring infrastructure, the per-CPU areas) is a natural fit for a
compilation service — the kernel-native version is the Phase 3+
tranche that extends the board from a single-purpose appliance to a
multi-tenant compute node.

The board's compute contribution is modest in isolation (4 cores,
i5-7400, ~12% of hosting01's capacity), but the capability
demonstrates the microkernel's expansion into general-purpose
compute services — the HFT data plane's infrastructure (the
per-AP rings, the decode pipeline, the per-CPU schedulers) is the
same infrastructure a compilation service needs.

## Decision

Two-phase deployment:

### Phase A — hosted on CachyOS (near-term)

`distccd` on the board's CachyOS, configured as a compilation node
in the estate's fleet:

- `distccd --daemon --port 3632 --jobs 4 --allow <the estate's CIDR>`
- The estate's `offload-build.sh` extended: the `--distcc` flag
  routes compile jobs to hosting01 AND the board (a two-node fleet)
- The toolchain version: the board's CachyOS toolchain (rust 1.100)
  must match the estate's pinned toolchain exactly — a mismatched
  rustc produces incompatible artifacts. The toolchain sync check
  gates the fleet enrollment.

### Phase B — kernel-native (Phase 3+)

A compilation service in the microkernel:

- The kernel's task slots + per-AP rings + per-CPU schedulers run
  rustc cross-compilation jobs (the board compiles for the estate's
  targets)
- The network protocol: the same distccd protocol (the compatibility
  with the existing fleet) or a sovereign protocol (the estate's
  own, matching the kernel's wire format conventions)
- The artifact store: NVMe (the SN720 already on the board)
- This tranche requires: a TCP/IP stack in the kernel, the
  process/compilation model, and the artifact integrity (the
  proof-carrying artifacts per ADR-0026's boot manifest pattern)

## Constraints

- **The toolchain version pin**: the compilation server's rustc MUST
  match the estate's pinned toolchain exactly (rust 1.100). The
  mismatched rustc produces incompatible artifacts. The toolchain
  sync check gates the fleet enrollment.
- **The board's 65 W budget**: the compilation load + the CPU +
  the NIC — the 65 W budget is tight. The distccd --jobs 4 (one
  per core) is the ceiling; --jobs 8 (hyperthreading) risks
  thermal throttling.
- **The security**: the distccd protocol has no authentication —
  the estate's LAN isolation (the VLAN, the firewall) is the
  security boundary. The kernel-native version designs its own
  authentication (the capability tokens per omni-cap).

## Consequences

- The estate's compilation fleet gains a second node (the board's
  4 cores), demonstrating the multi-tenant compilation
- The board's SMP foundation (per-AP schedulers, the decode
  pipeline's rings, the per-CPU areas) is exercised by a real
  workload — the stress test the decode pipeline alone couldn't
  provide
- The kernel-native compilation service is the Phase 3+ tranche
  that extends the board from an appliance to a compute node —
  the sovereign OS's expansion into general-purpose services
