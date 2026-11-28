# ADR-0021: GPU compute is in scope; GOP framebuffer is the display rung

## Status

Accepted (2026-11-28, operator directed — reverses the corpus's
"graphics = refuse" stance)

## Context

The corpus's standing position refused GPU work: display drivers
were categorized as unbounded firmware archaeology (multi-million-
LoC vendor stacks, signed blobs, per-generation register maps) and
therefore out of scope for a zero-bypass kernel. The operator
overruled this: **the platform's analysis workloads run on GPU** —
a compute OS that cannot reach the GPU caps itself at single-node
work and reduces the platform to a fast boring box.

The refusal conflated two problems that must be separated:

1. **Display output** — getting pixels on a panel. This requires no
   GPU driver at all: UEFI firmware sets a linear framebuffer (GOP)
   and hands the geometry to the kernel via the multiboot2
   framebuffer tag. A pixel writer is ~200 LoC, no blobs, no bypass
   surface.
2. **GPU compute** — running analysis kernels on the device. This
   requires a real driver stack (command submission, doorbells,
   queue/BAR management, user-mode submission paths). It is a
   bounded, tractable surface when scoped to one vendor family and
   built the same way as the rtl8168/NVMe drivers: from-scratch,
   no firmware blob, every access inside the governed core.

## Decision

- **GPU compute is a first-class platform capability** and a Phase 3
  pillar, not a refuse. The zero-bypass contract applies fully: the
  compute stack is a from-scratch driver inside the kernel core,
  with proof obligations matching the other device drivers (wire
  theorems first, then silicon).
- **Display runs on the GOP framebuffer** — implemented this
  tranche (fb.rs + mb2 framebuffer tag): the serial console mirrors
  to the UEFI panel. The kernel claims no GPU for graphics and never
  will; the panel is a firmware-provided surface, reset by firmware
  on every boot.
- **Compute target order** (Phase 3 sequencing, subject to a
  follow-up ADR when the tranche opens):
  1. Intel iGPU (the M710q's HD 630) — the board is in hand, the
     documentation is public (Intel open-source driver docs,
     command-stream specs), and the bring-up doubles as the SMP-era
     MMIO/doorbell exercise.
  2. AMD RDNA (public ISA + documentation, no signed firmware
     loader required for compute-only queues on many ASICs).
  3. NVIDIA is out of scope until GSP-free compute paths are
     demonstrated viable — signed firmware blobs break the
     zero-bypass contract.
- The existing corpus crates stay GPU-agnostic until the compute
  driver lands; the seam is a new `omni-gpu` device family beside
  omni-block/omni-net, not a change to the data plane.

## Consequences

- The "graphics = refuse" entries in the corpus and skills
  documents are superseded by this ADR.
- Phase 3 gains a hardware program (HD 630 compute bring-up) running
  alongside SMP and the A53 port; MMIO/doorbell patterns proven
  there feed back into the other drivers.
- The GOP framebuffer gives every hardware cycle screen evidence
  (panel photographs replace the dead COM line) at zero bypass cost.
- Scope guard: shader compilation, scheduling policy, and
  vendor-specific user-mode stacks are explicit non-goals; the
  kernel exposes queues and memory, the analysis stack drives them.
