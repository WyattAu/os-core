# ADR-0023: Limine-native seam (boot_kind 4) — design constraints and plan

## Status

Accepted (2026-11-28) — the SMP tranche's first milestone. Feasibility
probe completed; implementation deferred to a dedicated session by
design (the probe bounds are in this ADR so the next session starts
from measurements, not guesses).

## Context

The Limine-mb2 shim hands the kernel an empty MBI (ADR-ledger finding:
no memory map, no ACPI/EFI tags, no framebuffer tag). The data the
next programs need — real memory map, RSDP (cpus), framebuffer (GOP
panel evidence), SMP CPU enumeration + AP startup — exists only in the
Limine **native** boot protocol (`protocol: limine`).

Measured constraints from the protocol spec (trunk) and a build probe:

1. **Limine always slides lower-half executables**: slide ≥
   `0xffffffff80000000 - min_vaddr`. Our kernel is identity-linked
   (VMA == PADDR) with baked absolute addresses — a slide breaks every
   absolute reference. Base revision 0's 4-GiB identity map does NOT
   help: the kernel image itself lives at slided VAs.
2. **mb2 and PIE are incompatible**: the mb2 header carries 32-bit
   absolute entry tags (`.long _start`); PIE links reject
   R_X86_64_32. One ELF cannot serve both.
3. **PIC codegen is not enough**: probe result — `relocation-model=pic`
   + `--no-pie` builds clean but emits **zero relocations** (all
   references statically resolved to linked VAs). A slid image still
   resolves to un-mapped linked addresses.
4. Base revision 0 grants the 0x1000–4 GiB identity map rwx, and
   response structures land in bootloader-reclaimable memory. Device
   MMIO/port-I/O, heap-at-physical, and DMA-from-heap keep working
   unchanged; only **kernel-image-resident** addresses (statics,
   stack) change meaning.
5. The native entry is long mode at the ELF entry point (or the
   Entry Point feature's address), CS 0x28/DS-SS 0x30, paging on,
   Limine's tables; GDT loaded; IDT undefined. Our boot-kind dispatch
   and the boot_stack switch fit this directly.

## Decision

Build the native kernel as a **separate artifact** (`omniosk-native`),
linked at a higher-half base (`0xffffffff80000000` + kernel offset),
keeping the existing multi-protocol ELF (mb2/PVH/OTA) untouched:

- **Link**: `kern.ld` gains a VMA-base parameter; the native build
  links `--no-pie` at the higher-half base (slide = 0 — the spec's
  "non-relocatable executables must already request higher-half"
  clause). All baked addresses are mapped by Limine.
- **Address split**: kernel-image VAs are higher-half; physical
  addresses (devices, heap, DMA) stay as-is via base revision 0's
  identity map. The slide constant comes from the Executable Address
  response (`phys_base - virt_base`) captured at boot; a `va2pa()`
  helper translates at the few DMA boundaries where an image-resident
  buffer crosses into hardware (OTA staging, the persist sector path).
  Heap-allocated DMA buffers need no translation.
- **Requests** (`.limine_requests`, start/end markers, base revision
  tag): entry point (long-mode stub), framebuffer, memory map, RSDP,
  MP. The stub sets `boot_kind = 4`, zeroes `.bss`, switches to
  `boot_stack`, and calls `kernel_main`; no 32-bit trampoline runs.
- **Wiring**: heap from the Limine memory map; `cpus` from the MP
  response (`cpu_count`, `bsp_lapic_id` — MADT becomes the fallback);
  GOP mirror from the framebuffer response (RGB, 32 bpp); RSDP from
  the RSDP response.
- **Gate**: `scripts/qemu-limine-native.sh` (native `limine.conf`
  entry, asserts a new `LIMINE4 OK` serial line + write pass), wired
  into Makefile + CI like the other three gates.
- **Hardware**: the box's `limine.conf` OMNIOSK entry switches to
  `protocol: limine`; the keyboard-free loop (bootctl one-shot) is
  unchanged. First cycle expects: `cpus=4` (i5-7400), full beacon
  set, GOP active on the panel.

## Consequences

- Two kernel artifacts exist; the build matrix grows by one link
  configuration. The data plane, drivers, and gates are shared — the
  split is at the boot seam only.
- `limine_smp` (MP feature) provides per-CPU `goto_address` + LAPIC
  IDs: the SMP program's AP-startup path lands inside this seam
  rather than behind a hand-rolled INIT-SIPI trampoline.
- The static image stays non-relocatable by design; if the corpus
  later wants one artifact for all protocols, that is a static-PIE
  program (self-relocation) scoped separately.
- The probe that bounded this ADR: `relocation-model=pic` build
  clean, zero relocs — recorded so the next session does not repeat
  it.
