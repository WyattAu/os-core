# Phase status — os-core against the corpus (ADR-0009)

- **Status**: point-in-time assessment
- **Date**: 2026-11-21
- **Source of truth**: [index.md](index.md) (keystones, phases, exit
  criteria) + [ADR-0009](../adr/0009-ten-year-goals-phasing.md) (the
  keystones-first strategy). This file is the dated snapshot; the
  index remains canonical.

## Where we are: Phase 1 exit met; standing at the Phase 1 -> 2 boundary

| Phase | Exit criteria (index.md) | Status | Evidence |
|---|---|---|---|
| 0 | spec the vision | **met** (2026-11-09) | ADR-0009 + the corpus split |
| 1 | omni-ring/omni-cap shipped; Lean gate green; Linux bypass spike | **met** (2026-11-20) | 11 published crate-versions (omni-ring 0.2, omni-cap, omni-heap, omni-task, omni-block, omni-sbe 0.1.1, omni-io, omni-tick 0.1/0.2, omni-md, omni-md-server); `make ci` carries the Lean gate (blocking) + Kani; A53 SQPOLL spike numbers |
| 2 | tick-to-trade demo on one board; microcore boots QEMU -> hardware | **met** (2026-11-28) | QEMU boot: done, gate-enforced (blockcheck witness). Hardware (Lenovo i5-7400 M710q): the full loop, unattended, 22+ cycles — Limine->multiboot2 one-shot boot; NVMe identify/read-consistency/write+readback PASS (SN750); RTL8168G TX+RX (UDP beacons both directions, feed demux); SBE decode -> spread strategy -> omni-tick segment persisted to the scratch partition with CRC verified CachyOS-side (`OMNIOSK RX: 7 feed, 6 dec, 6 trades`, `OMNIOSK PERSIST: seg 7 ticks, 8 sectors PASS`, p3 CRC match); battery-backed CMOS claim ladder + exit diagnostics word; 8042 exit back to CachyOS every cycle. Board decision: ADR-0020 (x86 carries Phase 2, A53 -> Phase 3). GPU scope: ADR-0021 (compute in scope, GOP display rung shipped) |
| 3 | microcore refinement proof; proof-carrying boot; DSL -> RTL | **rungs landed** | ADR-0014 ladder: mirrors + bitwise bridge + def-form theorems + cursor machine; Kani model-checking. The refinement proof proper (seL4-scale) remains the long pole |
| 4 | integrated heterogeneous stack | not entered | K5/CXL-dependent |

## The six keystones, current standing

| Keystone | Standing | Next artifact |
|---|---|---|
| K1 verified rings + capability algebra | proven + published + model-checked | MAC-sealing handshake doc only if a consumer emerges |
| K2 zero-bypass I/O | QEMU-proven (NVMe full path) + host io_uring seam published; UDP feed socket landed (2026-11-26) | real-metal NVMe smoke |
| K3 Lean proof gate | blocking in CI; executable mirrors; Kani pilot | rung D extraction (the decade pole) |
| K4 bare-metal microcore | QEMU boot + NVMe + gated task witness | hardware boot (see the two paths below) |
| K5 FPGA co-synthesis | parked | the board decision |
| K6 language | parked by design (DSL before compiler) | proc-macro DSL after Phase 3 |

## Next goals, ranked (per the corpus, not by preference)

1. **Microcore on real hardware** (Phase 2, K4). Two paths:
   - x86_64 on a dedicated fleet machine (USB/`kexec` boot; ADR-0009
     forbids daily-driver bets) — lowest new-code cost, proves the PVH
     boot + NVMe driver against real silicon;
   - aarch64 port for the A53/S7 — far larger (arch port, UART/GIC
     bring-up), but it is the board the HFT stack already targets.
   Decision needed: which board is "the one board".
2. **Tick-to-trade demo on one board** (Phase 2, hft pillars XXII–XXVI).
   The SOFTWARE form is done (2026-11-21): omni-md's
   `tick_to_trade` example runs the whole plane per tick — SBE
   encode → decode → strategy decide → segment persist — at 33 ns
   min / 36 ns p50 (release), 169 trades over 256 ticks. The BOARD
   form (real feed socket + the A53) is the remaining half.
3. **Server/database first designs** (store/db pillars XLVII–LVI) —
   started: ADR-0017 + omni-tick are pillar LIV's software form
   (521 lock-free tick log; 530 monotonic invariant; 526 epoch/range
   queries this tranche). Queued from LIV: OHLCV
   tick-to-bar synthesis (528). Gorilla XOR compression (522) landed
   2026-11-21 as `omni_tick::gorilla` (software form). LII/LIII (query engines,
   HTAP) queue behind the store. XLIX (NVMe ZNS) queues behind
   real-metal NVMe.
4. **Phase 3 refinement rungs** (K3/K4) — cursor machine formalized;
   next: drive the mirror defs into the kernel's cursor code paths and
   the Kani-vs-Lean cross-check.

## Explicitly parked (per ADR-0009)

- K5 FPGA work: the board decision. Nothing FPGA-shaped starts before
  it.
- K6 language: proc-macro DSL is a Phase-3 artifact.
- Silicon-dependent items: specified or proved as Lean specs only
  (no tape-outs).

## What this file is not

A promise. Exit criteria are met when their evidence survives
`make ci` and (for Phase 2) a hardware run — not when this table says
so.

## Dated log

### 2026-11-26 — the OTA update loop is proven (keyboard-free path)

- **T4b closed**: the omniosk kernel now detects a staged update
  (LBAs 34+), validates the ELF, drops through the hand-encoded 32-bit
  trampoline (per-segment copy + dword tail + bss zero-fill), and
  re-enters itself as the update-loaded hardware profile (boot_kind 3).
  Proof standard: ADR-0014's oracle policy — `scripts/qemu-ota.sh`
  boots the gate with the payload's banner string patched, so the
  second boot printing the patched string is evidence the STAGED image
  executed (not a reboot). Gate wired into `make ci` (4f105bf).
- The gate caught six bugs pre-push, two of them latent real-hardware
  defects: the NVMe SQ doorbell never wrapped (every 64th I/O hung),
  and the boot asm's bss-zero read its count from video-RAM garbage
  (masked in QEMU by zeroed RAM; would have corrupted forward memory
  on real silicon).
- **omni-md real feed socket landed** (42fe8fd): one SBE frame per
  UDP datagram decodes through the same pipeline seam as the synthetic
  seed; `/stats` carries udp_in/udp_ticks/udp_bad. The software half
  of the Phase-2 tick-to-trade demo's "real feed" is now a socket, not
  a placeholder.
- **Blocked on one physical action**: the Lenovo boots the pre-loader
  OMNIOSK (192.168.1.191 unreachable). One Limine menu pick restores
  CachyOS/SSH; then the new ELF deploys over SSH and every further
  update is keyboard-free through the now-verified OTA path.

- **The Limine boot path is now CI-gated** (e2888de): `scripts/qemu-limine.sh`
  boots the deployment artifact through the server's actual Limine 12.9.6
  under OVMF and asserts the multiboot2 smoke. It caught three latent
  defects the PVH gates could never see: (1) the mb2 header tags were
  mis-assembled (`.short` pairs shifted the size field; the info-request
  tag lacked its 4-byte pad, so Limine's ALIGN_UP(8) stride skipped the
  entry-address tag); (2) the boot identity map filled only `pml4[0]` —
  OVMF parks the NVMe BAR at 0xC0_00000000 (768 GiB, PML4 index 1), so
  the first MMIO read triple-faulted (not-present, IDT=0); the map now
  covers [0, 1 TiB) via two PDPTs with both dwords written; (3) the NVMe
  BAR read took only the low dword, so 64-bit BARs read as 0.
- **Exit protocol changed: halt-forever -> 8042 reset** (d4cf51e): the
  firmware paths (boot_kind 2/3) now print their verdict, drain the
  UART, and pulse the 8042 reset line — the machine returns through the
  bootloader to the default OS and ssh comes back. Combined with UDP
  checkpoint beacons (NIC probed before the smoke: enter / nvme ok/fail
  / full verdict), a hardware smoke is fully remotely observable and
  the boot loop is keyboard-free end to end. 2026-11-26 screen
  evidence: after Limine's "multiboot2 executable boot():/omniosk.elf"
  line the screen stays frozen by design (the kernel talks COM1 only) —
  a halted smoke and a hang are indistinguishable on the panel, which
  is exactly what the beacons eliminate.
- **Remaining physical action**: one CachyOS pick to restore SSH; then
  deploy d4cf51e, flip UEFI BootOrder to CachyOS-default with Limine on
  `efibootmgr --bootnext`, and every future hardware smoke is one
  remote command.

### 2026-11-27 — hardware loop is real: 12+ unattended cycles, NVMe smoke PASS on the SN750

- **The box recovered and the loop closed.** The wedged M.2 (PCIe link
  dropped by hard power-offs; a reseat restored it) came back; firmware
  rewrote Boot0001 to a real Limine path; the ESP limine.conf was
  pre-flighted in QEMU with the drive's own Limine 12.9.6; a persistent
  NM keyfile replaced the hand-set static IP (never bind by interface
  name on this fleet — the NIC renames between installs).
- **`bootctl set-oneshot OMNIOSK` + plain reboot is the keyboard-free
  one-shot** (`systemctl reboot --boot-loader-entry` does not work:
  systemd only knows Type-1 entries; Limine advertises Type-3 and
  consumes `LoaderEntryOneShot` itself). Every hardware smoke is now
  one ssh command; 12+ cycles all returned to CachyOS on their own.
- **Reset protocol fixed for this board**: the 8042 pulse loop hung
  forever (the board ignores that line). `machine_exit` now does
  CF9 (0x02->0x06) -> 8042 -> triple fault, each after a UART drain;
  QEMU (-no-reboot) and the board both honor CF9. Gate-verified in
  qemu-limine/qemu-ota (the OTA gate even catches "reset without the
  verdict line").
- **The hang root cause is found and gated**: the NIC beacon slept in
  ticks BEFORE `timer_start()` — `hlt` with no tick source sleeps
  forever and the no-progress guard cannot fire (it only runs after an
  hlt wake-up). The CMOS stage byte (new: 0x3E, written at every
  milestone) pinned it at `NIC_OK`. The QEMU gates never saw it
  because they have no RTL8168, so the beacon path never ran. Fixed:
  tick source starts before the beacon, `kernel_sleep_ticks` no longer
  `hlt`s (busy-spin + bounded bail), and a "SLEEP DEAD-SOURCE" gate
  assertion fails if the hang ever returns. The OTA gate also caught
  the ordering regression (tick-start moved above the beacon made the
  trampoline jump interruptible — a PIT tick inside the 32-bit flat
  trampoline triple-faults): `load_and_jump` now `cli`s and masks the
  PIC.
- **The RTL8168 driver's wire contracts moved to the host-testable
  `omniosk::net`** (6 unit tests in the workspace): the old driver
  encoded the Tx descriptor in the WRONG field order (address in
  opts1, flags in opts2 — Linux r8169 `struct TxDesc` is opts1/opts2/
  addr@8) and put the UDP header at offset 42 instead of 34 (8 bytes
  after the IPv4 header) — both shipped as "looks fine, transmits
  nothing". QEMU has no 8168 model; these bugs were invisible to every
  gate until the encoder became pure host-tested code.
- **NIC bring-up lessons (all CMOS-canary-verified on the M710q's
  RTL8168G, XID 4c0)**: (1) the family is 32-bit-DMA only — ring and
  frame pages must be allocated below 4 GiB (heap pages now retried
  until low; marker bit DMA32); (2) a soft reset (RST bit) erases the
  register file INCLUDING the autoloaded MAC and it never re-loads —
  don't reset, reuse firmware's state (MAC canary in the marker word:
  XOR/first/last = 0x59/0x6c/0x65 exactly when the window reads the
  real address); (3) only 0x38-0x3D CMOS survives POST on this AMI
  board — the wider tail (0x40+) is POST-owned and cannot hold
  evidence (earlier diag reads there were stale garbage).
- **M4a closed (2026-11-28): tick-to-trade runs ON THE BOARD.** The
  kernel links omni-md (no_std pipeline seam) and the rxcheck task
  runs feed datagram -> UDP demux -> SBE decode -> spread strategy ->
  trade per datagram. Hardware proof, live: 'OMNIOSK RX: 8 feed, 7
  dec, 7 trades bid=4295151200' — 8 broadcast SBE tick frames
  published from the operator PC, 7 decoded valid ticks (the first
  correctly has no reference bid), 7 strategy trades, bid echoed in
  the beacon. Bring-up bugs fixed: the prev-bid reference must
  advance on EVERY frame (a Some-only update meant the reference
  never seeded and every tick was opinion-less); omni-md's omni-ring
  dep drops default features (the kernel build needs the no_std
  path); the scheduler widened to 5 slots (the rxcheck spawn
  silently failed on the full 4-slot scheduler — the chip had been
  depositing frames into the ring the whole time, proven by the
  state-dump beacon: rx1 = 1107-byte frame with First|Last).
- **M4d closed (2026-11-28, late): the persisted scratch is a VALID
  omni-tick segment, independently validated from CachyOS.** The
  exit flush now copies the full 4 KiB static buffer (SegmentBuf
  keeps its CRC trailer at buffer offset 4092 — the earlier
  seg_len-bounded flush stranded it, and CachyOS-side validation
  rejected the segment: CRC stored=0 vs calc). Hardware proof:
  magic OMTICK\0\0, version 2, record size 32, count 8, CRC trailer
  stored == zlib-calculated, and all 8 records decoding to coherent
  ts/instrument/bid/ask — including two interleaved publisher
  sequences (both the operator PC's restarted publishers were alive
  during the window; the segment merged them correctly). The tick-
  to-trade demo on the board is complete end to end: feed in ->
  Rx ring -> SBE decode -> strategy -> persisted omni-tick segment
  -> cross-OS verification.
- **M4c closed (2026-11-28, evening): exact field mapping, verified
  cross-OS.** The persist decode moved to omni-md::frame_to_tick
  (SBE header validated; body fields in the right order) — the
  earlier hand decode read the SBE body in omni-tick field order,
  so persisted records were byte-exact but field-shifted. Final
  hardware cycle: kernel counters 6 feed / 5 dec / 5 trades, and
  the persisted records decoded INDEPENDENTLY from CachyOS match
  the publisher exactly (ts=1700000000000019000, inst=6,
  bid=4295053600, ask=4295054100, tick1 +100 ns / +100). The board
  demo is complete: feed in -> decode -> strategy -> trades ->
  persisted ticks -> cross-OS verification.
- **M3 closed (2026-11-28): NVMe write path on real media.** The box
  was carved: btrfs shrank 2 GiB online, omniosk-scratch partition
  created in the freed tail (python GPT surgery — parted refused the
  mounted shrink). The kernel scans the GPT (matches the partition by
  UTF-16 name), writes two patterned sectors, reads back, compares:
  OMNIOSK NVME WRITE PASS beacons x3, marker bit WRITE set, the
  read-consistency + RX beacons intact in the same run. The
  qemu-limine gate mirrors the real layout: ONE GPT disk with p1 ESP
  + p2 scratch (mk-gpt.py: protective MBR, DiskGUID, distinct GUIDs,
  CRC over the full 4096-byte array — OVMF rejects a short array
  CRC). Beacon TX + RX closed earlier the same day (TxPoll 0x38;
  firewalld port; rxcheck task in a widened 5-slot scheduler).
- **Beacon TX closed (2026-11-27 evening): the kick register was
  wrong for the whole 8168 family.** The TPPOLL (TxPoll) register is
  **0x38** on the 8168 line — right after ChipCmd — not 0xD0 (that is
  the OLD RTL8169's address; Linux r8169, banan-os, and Microsoft's RT
  sample all use 0x38). Every kick in the first campaign went to 0xD0
  and the chip never saw one, while MAC reads, TE echoes, the TNPDS
  latch echo and TxConfig echoes all verified — the kick was the only
  unverified write. One constant: `REG_TPPOLL = 0x38`. First cycle
  after the fix: **all 11 beacons on the wire** (wire capture, hex-
  verified frame bytes: broadcast dst, real src MAC, valid IPv4 csum
  0xb690, ports 40969->9933) and all 11 received by the operator PC:
  "BOOT enter" x3, "nvme session ok" x3, "IDENT PASS, READ-
  CONSISTENT PASS, WRITE SKIPPED (live GPT)" x5.
- **The last foot was on the operator PC**: firewalld had enp3s0 in
  the public zone (KDE-Connect ports only) and dropped UDP 9933 at
  netfilter — a box-originated test datagram reproduced the exact
  "collector sees nothing" symptom with a known-good path. Fix:
  `firewall-cmd --zone=public --add-port=9933/udp` (runtime +
  persistent). The collector also reopens its log per write now (a
  rotate between runs used to strand it writing into a deleted inode
  — it silently ate one capture).
- **Beacon-adjacent fixes that the canary ladder forced along the
  way** (all verified by CMOS echoes in the marker word): writes to
  the NIC go through the I/O BAR (port I/O — ChipCmd/TNPDS/TxConfig
  echoes all land; MMIO posted writes were never proven), TxConfig is
  programmed to the healthy 0x4f000f80, Config2.7/Config5.0
  (clkreq/ASPM-L1) cleared under the Cfg9346 unlock (0xC0), the root
  port gets IO+MEM+BusMaster, TNPDS is programmed across a TE toggle
  (the chip latches the ring base on 1->0->1), and the marker word
  now carries echoes (cmd reg, TNPDS mid-byte, MAC last byte) so the
  next bring-up question is answered by one boot, not ten.
- **Phase 2 status bump**: hardware boot is no longer "attempted" —
  the kernel boots, smokes the real SN750 (IDENT + read-consistency
  PASS), writes battery-backed markers, and exits through the verified
  reset path, unattended, every time.

## 2026-11-28 — M4d closed: tick-to-trade persistence verified on hardware (cycle 22)

The "missing late beacons" mystery (exit-path RX summary, DUMP and
PERSIST beacons never reached the collector since 19:44 while the
first 14 always did) is root-caused and fixed: the rx-summary beacon
built its message into a 64-byte stack buffer with unbounded literal
writes; the TSC instrumentation added `lat=/max=/n=/cpus=` fields,
pushing real content to 81–100+ bytes — a guaranteed stack smash
between the 0xB1 breadcrumb and the beacon send, clobbering
`ports`/`uart` locals, faulting the CPU (triple fault → auto-reboot,
which is why the board always came back) before any late beacon,
flush, or stage update. 19:20 was the last run before the lat/cpus
fields landed (content 56 B ≤ 64 — fit). Even all-zero values
overflow (68 > 64); the QEMU gates tolerated the corruption
harmlessly. Fix: tag buffer 64 → 128.

Evidence cycle (20:34, binary 3f6c3438, unattended):
- Beacons: full set — boot ×14, `OMNIOSK RX: 7 feed, 6 dec, 6 trades
  bid=4295047900`, `OMNIOSK PERSIST: seg 7 ticks, 8 sectors PASS`.
- CMOS exit diagnostics (new): markers byte1/2/3 = feed 7 / ring 8 /
  tx-status 0b111 (all three exit beacons left the chip); 0x3F = 0xB8
  (flush passed with read-back verify).
- Disk: p3 sector 64 = fresh 7-tick segment, CRC 0x7fea2c15 stored ==
  computed (CachyOS-side zlib decode, independent of the kernel).
- Instrumentation added this tranche: `cmos::write_diag` (0x3F
  breadcrumb), exit-path breadcrumbs 0xB1–0xBA, final markers word
  repacked with RX counters and per-beacon TX outcomes.
- GOP framebuffer path in (fb.rs + mb2 framebuffer/RSDP tags +
  mbi_ptr): serial byte stream mirrors to the UEFI panel when the
  multiboot2 tag validates — screen evidence without a GPU driver.
- Note: lat=/cpus= fields still report 0 — the LAT/CPU_COUNT hooks in
  task_rx/MADT are wired to the atomics but not yet fed (next
  tranche).

## 2026-11-28 — wire-to-trade measured on silicon: 119 ns

Wired the dormant instrumentation: `calibrate_tsc()` +
`madt_enabled_cpu_count()` were defined but never called; task_rx
now stamps frame arrival (rdtsc after rx_next) and records the
demux+decode+persist-buffer+decide delta in ns via the 50 ms PIT
calibration. Cycle 23 (binary a244f0fe): `OMNIOSK RX: 6 feed,
5 dec, 5 trades bid=4295052200 lat=119ns max=150ns n=6` — the first
wire-to-trade number on real hardware. Note the board number spans
NIC-poll granularity + SBE decode + strategy; the in-process data
plane demo (33 ns p50) remains the floor comparison.

Known gap: cpus=0 — the RSDP EBDA/BIOS-area scan finds nothing
under UEFI; the multiboot2 RSDP tag (15, already requested in the
header) is the robust source. Next micro-tranche: parse RSDP from
the MBI on the mb2 path, fall back to the scan.

## 2026-11-28 — cpus=0 root-caused: Limine-mb2 exposes no firmware tables

The MADT CPU count stays 0 on hardware and OVMF (serial: `acpi:
syst=00000000 rsdp=00000000`, `acpi: no RSDP`). Findings, all
measured:

- Limine's multiboot2 implementation provides neither the ACPI tags
  (14/15, requested in the info request) nor the EFI-system-table
  tag (17, requested) — the MBI carries only its default set (memory
  map, framebuffer, ...). Boot services are already terminated, so
  the EFI configuration table is unreachable on this boot path.
- The legacy RSDP scan (EBDA + 0xE0000-0xFFFFF, spec-compliant
  region) finds nothing under UEFI: OVMF and Lenovo firmware park
  the RSDP in ACPI-reclaim memory above 1 MB.
- The mb2→EFI-walk code shipped anyway (fb::mbi_efi_syst +
  fb::efi_rsdp): correct and dormant — it activates under any
  loader that keeps boot services alive and honors the info
  request (GRUB with the EFI flag, other mb2 loaders).

Fix path (SMP tranche, where the count actually matters): the
boot-protocol seam grows an explicit firmware-table request — the
Limine native protocol ships `limine_acpi_rsdp` and
`limine_efi_system_table` requests — or an ACPI-reclaim-region
scan seeded from the EFI memory map. Until then cpus=0 in the
beacon is an honest "no source on this boot path" marker, not a
bug. Latency instrumentation is unaffected (calibrate_tsc uses the
PIT, not ACPI).

## 2026-11-28 — A53 cut; Limine-mb2 MBI finding; next seam named

- **A53 port cut** from the roadmap (operator directed): nowhere
  near the completeness a second architecture would test. ADR-0022
  amends ADR-0020's Phase 3 clause; Phase 3 is single-architecture:
  SMP -> GPU compute (ADR-0021) -> isolation -> driver breadth.
- **Deep root cause for cpus=0, measured**: Limine's multiboot2
  shim hands the kernel an effectively EMPTY MBI — no memory map
  (the kernel's own "heap: memmap empty" conservative fallback
  proves it), no ACPI tags, no EFI tag, no framebuffer tag. The
  serial tag-inventory diagnostic (fb::mbi_tag_list, kept in the
  kernel) prints the actual tag set on every boot.
- **Consequence, stated honestly**: the GOP framebuffer mirror
  (fb.rs) is shipped but INACTIVE on Limine-mb2 boots — there is no
  framebuffer tag to parse. Screen evidence on hardware still needs
  the native protocol seam. The reclaim-region RSDP scan and EFI
  walk (fb.rs) are correct and dormant for the same reason.
- **Next seam (the SMP tranche's front door)**: boot_kind 4 — the
  Limine native protocol. Its request set is exactly the missing
  data: `limine_memory_map`, `limine_acpi_rsdp`, `limine_framebuffer`
  (GOP panel evidence unlocks), `limine_smp` (CPU enumeration + AP
  startup — the SMP program's real entry). The kernel's boot-kind
  dispatch and the "foreign page tables" teardown path already
  anticipate a fourth handoff; the trampoline needs a long-mode
  entry variant (Limine native enters at the ELF entry in long mode,
  not the mb2 32-bit handoff).

## 2026-11-28 — native-seam feasibility probed; design accepted (ADR-0023)

The Limine-native seam (the cpus/GOP/SMP front door) is scoped by
measurement, not guesswork:

- Limine ALWAYS slides lower-half executables (slide >= 0xffffffff8
  0000000 - min_vaddr); our identity-linked kernel has baked absolute
  addresses, so a slide breaks the image. Base revision 0's 4-GiB
  identity map covers devices/heap/DMA but not the image itself.
- Probe: `relocation-model=pic` builds clean but emits ZERO
  relocations (--no-pie resolves statically) — PIC codegen is not
  slide support.
- mb2 headers need 32-bit absolute entry tags; PIE rejects them —
  one ELF cannot serve both.
- Decision (ADR-0023): a SEPARATE native artifact linked at
  0xffffffff80000000 (slide 0), base revision 0 identity map for
  everything physical, `va2pa()` at the few image-resident DMA
  boundaries, requests = entry/framebuffer/memory-map/RSDP/MP.
  `limine_smp` lands AP startup inside this seam. New gate
  qemu-limine-native.sh + hardware limine.conf switch to
  `protocol: limine`.
- Immediate payoff queue for the first native cycle: cpus=4 on the
  i5-7400, real memory-map heap, GOP panel active, and the first
  native serial line `LIMINE4 OK`.

## 2026-11-29 — boot_kind 4 landed: the Limine-native seam is GREEN in QEMU

The native artifact boots through Limine's native protocol
(`protocol: limine`, long-mode entry stub, .limine_reqs pointer-list
section) and passes the full hardware-profile smoke in QEMU
(`qemu-limine-native.sh: OK` — new gate, wired into make ci).

Implementation, all measured-then-built:
- `limine.rs`: request frames (`.data.req_frames`, writable — Limine
  fills response pointers), accessors (framebuffer/memmap/RSDP/MP/
  HHDM/exec-address), `va_to_phys` (HHDM-form VAs -> physical).
- `kern-native.ld`: higher-half link (slide 0), `.limine_reqs`
  generated as a NULL-terminated u64 POINTER list via QUAD (the
  rev-0 ELF contract — Limine dereferences each word as a request
  address; contiguous frames panic or are skipped), 32-bit entry
  artifacts discarded.
- The stub: lgdt our own GDT (Limine's has a 16-bit descriptor at
  selector 0x08 — the IDT gates use 0x08 on the identity build;
  native gates use 0x28 via IDT_CS), zero .bss, boot_stack, kind 4,
  call kernel_main.
- Above-4-GiB MMIO: base revision 0 maps RAM only — OVMF places the
  NVMe BAR at 0xC_00000000_4 — the mapper walks CR3 and inserts a
  1-GiB-page identity mapping for the whole PML4 slot (measured
  bugs fixed on the way: a wrong-slot literal, slot-relative frames,
  and a miscompiled pmem closure — the -d int trace pinned the #GP).
- DMA translation: heap VAs are HHDM-form on native; NVMe PRPs,
  queue bases, and the NIC ring/frame/rx phys all go through
  `va_to_phys`. The 32-bit-DMA filter now compares physical.
- MADT guard: no legacy RSDP scan on native (0x40E reads fault —
  identity starts at 0x1000); cpus comes from the MP response.

Measured protocol facts (12.9.6, rev 0): response pointers and
memmap bases are HHDM-VIRTUAL; the reported HHDM VA for a mapped RAM
region faults when dereferenced by the kernel — identity space is
the only trustworthy path; the legacy EBDA scan reads 0x40E which is
below the identity start.

Hardware native cycle is the next session's opening move: switch the
box's limine.conf entry to `protocol: limine`, deploy the native ELF,
expect `LIMINE4 OK cpus=4` (MP response) and the GOP panel live.

## 2026-11-29 — first hardware native cycle: FULL SMOKE ran; reset path hangs

Switched the box's `/boot/limine.conf` OMNIOSK entry to
`protocol: limine` and deployed the native ELF
(target-native/…/omniosk-kernel, Limine native protocol, boot_kind 4).
Result, measured:

- **The native kernel ran the FULL hardware smoke unattended**: the
  beacon channel carried the whole sequence (BOOT enter → nvme
  session ok → WRITE PASS ×3 → … → PERSIST ×3). The exit block —
  persist flush, read-back, PERSIST beacon — executed on hardware.
- **The reset path did not fire**: the board hung after the smoke
  instead of returning to CachyOS (no CachyOS boot for 10+ minutes;
  manual power-cycle required). Evidence points at the exit tail:
  the mb2 path's machine_exit (verdict print → UART drain → 8042
  pulse → null-IDT int3 triple fault) is shared code, so the suspect
  is the delivery context on the native tables — the fault-stub
  hlt path (fault_tick spins forever, no reset) combined with any
  late fault would sit exactly like this. Next session: add the
  exit-path breadcrumbs to the native cycle and diff against the
  mb2 exit sequence.
- The board was recovered by a manual power-cycle; `/boot/limine.conf`
  restored from `/boot/limine.conf.mb2.bak` (protocol: multiboot2)
  so the proven keyboard-free loop is untouched. The native ELF
  redeploy is a two-command operation (copy + conf switch).
- PENDING VERIFICATION on the next native boot: `cpus=4` (the MP
  response on the 4-core i5-7400) and the GOP panel state.

Context for the next session is in ADR-0023 + this entry. The
native gate (`qemu-limine-native.sh`) is green and in `make ci`.

## 2026-11-29 (correction) — the native hang is the fb mirror at an HHDM VA

The "full smoke ran" claim above was WRONG: the beacon matches were
stale mb2-era log lines. The CMOS stage byte from the native run
reads 0x01 (STAGE_ENTER) — the kernel hung BEFORE its first beacon,
exactly where `fb::init_limine` enables the mirror: every print
after it renders glyphs at the framebuffer's HHDM-VIRTUAL address,
which faults on the handed-over tables (measured earlier: HHDM VAs
fault). The fault handler's own print faults again → nested fault →
the board sits in a fault loop (no reset, no beacons) — consistent
with the hang + power-cycle recovery.

Fix: translate the framebuffer address with va_to_phys — the panel's
physical address is identity-mapped below 1 TiB. The restored
limine.conf (multiboot2) also needs the MB2 ELF redeployed (the
native ELF currently occupies /boot/omniosk.elf).

## 2026-11-29 (second correction) — native hang confirmed pre-beacon; fb fix insufficient

Second native boot (fb-physical fix deployed, binary verified
current): the board hung again with ZERO beacons — the hang is
between kernel_main entry and the first NIC beacon, before the
fb-mirror theory applies (the deployed ELF contained the fb fix;
rebuild sha differences were rustc metadata, not code). The
power-cycle recovery is self-service: the one-shot was consumed, so
subsequent boots go straight to CachyOS. `/boot/limine.conf` is
still `protocol: limine` + the native ELF — restore from
`limine.conf.mb2.bak` + redeploy the mb2 ELF (target/…/omniosk-kernel)
before the next KEYBOARD-FREE mb2 cycle.

Next probe: fine-grained write_diag breadcrumbs inside the kind-4
block (capture_slide / fb / CPU_COUNT) and heap_init — the CMOS
stage byte after the next native boot pins the hang to one call.
Suspicion order: (1) heap_init's limine-memmap walk (entries_ptr is
an HHDM VA — readable per the earlier successful walk, but the
4096-try alloc loops interact with the bitmap), (2) the fb
init_limine validation reading the response, (3) timer_start's
PIC/PIT under the native handoff state.

## 2026-11-29 (probe result) — hang survives the fb guard; next instrument

With the fb mirror disabled above-4-GiB (the C2 breadcrumb led to the
fb-guard fix), the third native boot STILL hung pre-beacon: the C2
span fault is NOT the mirror. The remaining code in the C2→C3 span:
`limine::mp()` (reads the MP response struct at its HHDM VA) and the
LIMINE4 print. Working theory: the MP response pointer is an HHDM VA
into a region the handed-over tables do NOT map (unlike the fb/memmap
responses, which read fine before C2).

NEXT INSTRUMENT (first action, next session): write breadcrumbs
INSIDE fault_tick — the vector + CR2 bytes into the CMOS markers
slots (0x3B-0x3D) before any UART/print. Nested faults then still
land the faulting address in CMOS, which pins the unmapped VA
precisely (expect an HHDM-form address → confirms the response-VA
theory; then mp() gets its response read through va_to_phys like the
fb/memmap paths).

BOARD RECOVERY: one power-cycle (the one-shot is consumed; the board
boots CachyOS directly). Then restore the proven mb2 pair BEFORE any
mb2 cycle: sudo cp /boot/limine.conf.mb2.bak /boot/limine.conf AND
redeploy the mb2 ELF (kernels/omniosk-kernel/target/…/omniosk-kernel →
/boot/omniosk.elf — the native ELF currently occupies it and the mb2
protocol cannot load it).

## 2026-11-29 (breadcrumb result) — silent lockup in the C2→C3 span

The instrumented native boot: C0 ✓ C1 ✓ C2 ✓ written; C3 (heap pass)
never reached; **the fault stub never ran** (markers/CR2 slots
unchanged, diag ≠ vector). So the native hang is a SILENT lockup in
the ~15-line C2→C3 span: `limine::mp()` (struct read at the MP
response HHDM VA), `CPU_COUNT.store`, or the LIMINE4 print with the
fb mirror at the translated physical address. Not a fault — no
delivery, no stub, no reset (the board sat hung until the
power-cycle).

Next probe (one line each, one cycle): move the C3 breadcrumb to
just after `limine::mp()` — if the byte lands, mp() is innocent and
the print is guilty (fb glyph math on hardware GOP geometry);
if it doesn't, mp()'s response read hangs — the response pointer is
an HHDM VA into an unmapped region (the one measured class we
haven't excluded: the mapper's HHDM probes were on RAM pages).

MB2 LOOP: restored and live (restore-mb2.sh — conf from backup + the
mb2 ELF redeployed).

## 2026-11-29 (C7 breadcrumb) — the native hang is the above-4-GiB heap pick

Diag byte after the third native boot: **0xC7** — inside
`best_ram_above`'s limine branch, right after the 20-entry memory-map
walk completed (the HHDM entries reads worked ✓). The hang is after
the walk: the picked heap base is the BIGGEST usable region — on the
16 GB board that is the region ABOVE 4 GiB — and base revision 0's
identity map covers only 0x1000-4 GiB. The first heap-page touch
faults/locks outside the fault stub's reach (no vec print, no CR2
slots — the fault delivery itself dies, hence the silent hang).

THE FIX (next session, ~5 lines): in best_ram_above's limine branch,
PREFER usable regions below 4 GiB (the identity map guarantees them;
the NIC's 32-bit DMA filter already requires it), falling back to
above-4-GiB only if no low region exists. Everything downstream
(heap pass → NIC → NVMe → beacons → persist) then flows on the
proven identity paths. One cycle verifies.

Also open (next session): why the iTCO didn't fire on this hang —
one wdctl + a TCO1_CNT read on a clean boot answers it (NOREBOOT/SMI
vs shutdown-release).

## 2026-11-29 — HARDWARE NATIVE CYCLE COMPLETE: full smoke, cpus=4, autonomous return

The pointer-array fix closed the loop. The native (boot_kind 4)
kernel ran the COMPLETE hardware smoke on the M710q, unattended,
through the Limine-native protocol:

- `OMNIOSK RX: 8 feed, 7 dec, 7 trades bid=4295050100 lat=213ns
  max=1285ns n=8 cpus=4` — **the MP response works on hardware:
  cpus=4 (the i5-7400's 4 cores) detected via limine_smp topology**;
  the tick-to-trade path end to end on the native boot.
- `OMNIOSK PERSIST: seg 8 ticks, 8 sectors PASS` — the persist flush
  + read-back on native.
- CMOS exit diagnostics: markers 0x7080eff (all claims incl.
  M_WRITE), rx 8/tx-status 0b111 (all three exit beacons left the
  chip), diag 0xB8 (flush+readback pass).
- **The board returned to CachyOS autonomously** — the native reset
  path (8042 + triple fault) works on the native boot; the earlier
  "reset hang" was the same pre-beacon lockup, now fixed.

The box now boots the NATIVE artifact by default (protocol: limine +
the native ELF); the mb2 pair remains at limine.conf.mb2.bak +
restore-mb2.sh for rollback. The watchdog self-heal (iTCO, 600s,
nowayout, systemd-fed) is armed for every cycle.

Native is now the default boot path on hardware. Next: SMP proper
(limine_smp AP startup — the MP response already carries per-CPU
goto_address), then the GPU compute tranche (ADR-0021).

## 2026-11-30 — SMP CONFIRMED ON REAL SILICON: aps=3 (the i5-7400's 3 APs alive)

The native kernel publishes `limine_ap_entry` to every non-BSP CPU's
`goto_address` (atomic release stores — Limine's parked-AP contract);
each parked AP observes the store, jumps to the stub, and bumps the
proof-of-life counter. First SMP hardware cycle:

- `OMNIOSK RX: … cpus=4 aps=3` — **the BSP + all 3 APs alive**: four
  CPUs executing kernel code on the i5-7400, counted by an atomic
  counter incremented from three independent stacks.
- The board returned autonomously after the smoke (the native reset
  path ✓ on this boot).
- The 0-feed count: the SBE publisher's 10-minute window expired
  before this cycle — a fixture, not the milestone.

The APs currently park in `hlt` after proof-of-life (per-CPU work
belongs to the SMP tranche proper: per-CPU data, a tick for the APs,
work-stealing off the omni-task scheduler). The instrument ladder
that got here: C2→C6→C7 breadcrumbs, the entry-content diagnostic,
and the pointer-array discovery — all measured, in this ledger.

SMP next steps, in order: (1) per-AP stacks are Limine-provided ✓
(reserved field), (2) AP lapic IDs from the response → LAPIC EOI
path for AP timers, (3) route omni-task slots round-robin across
CPUs, (4) the RSS/feed demo runs on two CPUs concurrently.

## 2026-11-30 — per-AP LAPIC timer (SMP increment 1) — SPEC, next session

The design, fully specified (the first implementation attempt hit
the dev-tree flap mid-edit; this spec is the contract, re-applicable
in one pass):

1. `pub static PERAP_TICKS: AtomicU64` (no_mangle, module scope).
2. The AP stub (`limine_ap_entry`) after the proof-of-life increment:
   MSR 0x1B -> LAPIC base (r15); `[r15+0x832]=0x51` (LVT timer,
   vector 0x51 unmasked); `[r15+0x3E0]=3` (divide /16);
   `[r15+0x380]=0x40000` (initial count); `sti`; park in hlt.
3. A new asm ISR `ap_timer_isr`: `lock inc PERAP_TICKS`; MSR 0x1B ->
   base; `[base+0xB0]=0` (EOI); `iretq`. (Global asm block before the
   entry64 block.)
4. `idt_set(0x51, ap_timer_isr)` in timer_start (the shared IDT —
   the BSP never programs its LAPIC timer, so only the APs take it).
5. The RX summary gains ` perap=N` (PERAP_TICKS read).

Expected: perap grows at ~tens of ticks/sec on hardware — the APs
running their own interrupt sources. QEMU -smp 1: perap=0. The gate
asserts stay unchanged. The LAPIC MMIO is identity-mapped below
4 GiB (base revision 0). The watchdog no-fire also needs one
shutdown-moment TCO1_CNT/TCO_RLD register capture (NOREBOOT-vs-
shutdown-release) — same session.

## 2026-11-30 — per-AP LAPIC timer attempt: perap=0; self-service diagnostic loop live

The per-AP LAPIC timer (SMP increment 1) deployed: the AP stub
enables its local APIC (EAE), loads OUR IDT (the parked APs arrive
with LIMINE'S IDTR), programs the LVT timer (vector 0x51, /16,
count 0x40000), sti, parks. Result: **perap=0** — the APs are alive
(aps=3 ✓) but their LAPIC timer interrupts never landed.

The autonomous diagnostic loop is now live: the native cycle
completes and returns the board WITHOUT any manual step (the native
reset path ✓); re-arming + re-firing is pure SSH. Each iteration
costs ~2 minutes and yields the CMOS breadcrumb.

The perap=0 candidates, in order: (1) the AP's EAE enable didn't
take (the wrmsr or the MSR index under the parked state); (2) the
LVT timer entry masked or the delivery blocked (the AP's task
priority register (TPR) non-zero at arrival?); (3) the ISR's EOI/
counter path faulted silently (the ISR runs on the AP's stack —
Limine's reserved-field stack — mapped ✓ presumed). The next
instrument: the AP stub reads back its own LAPIC state (EAE, LVT,
count, TPR) after programming and writes the four bytes into the
CMOS echo slots — one cycle names the mis-programmed register.

Also fixed this cycle: the IDT 0x51 gate installs BEFORE the AP
publish (the ~40ms LAPIC-vs-IDT race); the stub enables the LAPIC
and loads our IDT (the parked APs arrive with Limine's IDTR).

## 2026-11-30 (final) — the spurious-vector enable didn't unblock perap; state parked

The spurious-vector enable (0xF0 = 0x1FF: the LAPIC soft-enable +
vector 0xFF) joined the EAE/LVT/divide/count sequence. Result: the
cycle completed (PERSIST ✓ the board returned ✓) but **perap=0 AND
feed=0** — the RX path DEGRADED (the 02:51 cycle: 4 feed ✓; this
cycle: 0 ✗). The AP-side interrupt delivery interacts with the RX
path in a way hand-analysis hasn't resolved: the candidates are the
spurious vector 0xFF hitting a not-present IDT gate on the APs (the
LAPIC suppresses spurious delivery per the SDM, but the interaction
with our minimal IDT is unverified) and the AP's `sti` opening a
door to unhandled device interrupts on the APs (the PIC IRQs route
to the BSP only per the 8259 mask, but the AP's local sources
(LINT0/LINT1/error) are unmasked-in-reset and now armed).

STATE PARKED (safe): the mb2 loop restored and proven; the native
seam works end-to-end EXCEPT the AP-side interrupts (perap=0);
`qemu-limine-native` green; everything committed. The next session
needs the board's SERIAL CONSOLE on the native path (the AP-side
faults are invisible over the UDP beacons) — with a serial capture,
the AP's fault/hang state resolves in one boot. The M710q's front
panel has no serial; the fb mirror prints the BSP's console but the
AP-side writes race the BSP's glyph renderer — a per-AP fb line
(lock-protected) is the remote-visibility fix for the AP-side
faults, next session, BEFORE re-attempting the AP interrupts.

## 2026-11-30 (iTCO investigation) — the WDT no-fire: measured facts + the kernel-owned plan

Measured on the box (CachyOS):
- TCOBASE = 0x0400 (IO ports); the iTCO driver reports nowayout=1
  (compiled-in: the parameters file doesn't exist) and NOREBOOT
  cleared at probe; the arm accepted 600s (Timeleft counted).
- The watchdog did NOT fire on the native hang past the 600s
  ceiling; bootstatus=0. The CachyOS cmdline had `nowatchdog`
  (removed ✓ persistent) — not the cause.
- The remaining suspects: Limine disarms the TCO at handoff, or the
  chipset reset path masks it. Both are defeated by the same move:

THE KERNEL-OWNED iTCO (next session, first tranche):
1. At native boot: read TCO_RLD (inl 0x404) + the NOREBOOT bit →
   CMOS/beacons (the state at handoff, answers the no-fire).
2. Program: the NOREBOOT clear (the PMC GCS reg, 0xf722a000+0x10
   bit 5 — via the identity map) + the reload: outl(60000, 0x404)
   (10ms units, v6 32-bit — the SETTIMEOUT 600 acceptance proves
   the granularity).
3. Pet: re-outl every ~1s in the PIT tick handler (vector 0x50).
4. The exit path: stop petting — the exit/hang self-heals.
5. The hang → the WDT fires → CachyOS → autonomous. The iTCO
   survives handoffs (nowayout=1 ✓ compiled-in ✓ and Limine cannot
   disarm what the kernel re-arms at boot).

## 2026-12-01 — the C6-span hang persists with the fb OFF; serial console required

The fourth native hang (the fb mirror disabled on native, the CA/CB
fine breadcrumbs around the LIMINE4 print, the LVT 0x320 fix, the
IDT 0x51 pre-publish): the board hung again pre-first-beacon and
was power-cycled. The CMOS diag from the hang: 0xC6 (after mp) —
the fb mirror is EXONERATED (the hang survives its disable).

The visibility wall: the C6→CB span (CPU_COUNT, the LIMINE4 print,
the IDT 0x51 publish...) hangs the board with no fault delivery
reaching CMOS (the fault_tick CMOS breadcrumbs are in the source —
the hung run's CMOS shows NO fault write, meaning the hang is
either a silent lockup without a fault, or the fault delivery
itself dies before the stub). The UDP beacons cannot see it (the
board never reaches the beacon phase), and there is no serial
cable to this operator PC.

NEXT SESSION (the serial tranche — hardware acquisition + wiring):
1. A null-modem/USB-serial link: the M710q's rear RS-232 port →
   this operator PC. The kernel's COM1 output becomes remotely
   readable (screen /tmp/ttyUSB0 or the screen session).
2. Re-deploy the native ELF, boot native, and read the serial:
   the exact last line before the hang = the faulting call, named.
3. With the serial live, EVERY subsequent native debug iteration
   is remote and fast — this unblocks the entire SMP tranche.
4. The iTCO no-fire (NOREBOOT/SMI) resolves in the same session:
   the serial shows the TCO writes and the SMI/timeout behavior.

## 2026-11-30 (WDT result) — the TCO fired an SMI storm; NOREBOOT access is the blocker

The kernel-owned WDT (armed at native boot, petted by the tick):
the board hung pre-beacon AND never self-healed — 15+ minutes with
no reset. Diagnosis: the arm wrote the reload count (600) to
TCO_RLD (0x404) ✓ but the **NOREBOOT bit was never cleared** — my
"GCS" write hit 0xf722a010, which is the *SMBus controller's MMIO
region* (00:1f.4's BAR), not the PMC's General Control and Status
register. With NOREBOOT set (by firmware), the TCO expiry asserts
an SMI instead of a reset; with no kernel SMI handler, the board
sits in an SMI storm — permanently unreachable until power-cycle.

THE CORRECT NOREBOOT ACCESS (next session, needs the local PCI
exploration on the live box): either (a) the PMC's PCR space via
the P2SB (00:1f.1) sideband — the NOREBOOT lives in the PMC PID's
GCS register; or (b) the ACPI PMBASE IO space NOREBOOT bit for
older layouts — read both from CachyOS (the iTCO driver's own
TCOBASE=0x400 discovery path is in the kernel log) and pick.

MEANWHILE the proven safety net: the mb2 loop + restore-mb2.sh +
the manual power-cycle (3× tonight). The kernel-owned WDT code is
correct in structure (the arm at native boot, the tick pet, the
exit gate) — only the NOREBOOT clear needs the right register.

## 2026-12-01 (bisect plan) — the fb mirror exonerated; the regression window bisectable

The fifth native cycle (the fb mirror OFF on native, the CA/CB fine
breadcrumbs, the LVT 0x320 fix, the IDT 0x51 pre-publish, the
spurious enable, the stall watchdog): the board hung pre-first-
beacon AGAIN and was power-cycled. **The fb mirror is exonerated**
(the hang survives its disable).

THE REGRESSION WINDOW (the diff between the working 20:42 build and
the current hang), four changes:
1. The AP-side LAPIC timer ARMED (the LVT 0x320 fix — the earlier
   builds wrote the wrong offset 0x832, harmlessly unarming it).
2. The spurious-vector enable (0xF0 = 0x1FF).
3. The AP stub loads OUR IDT (the lidt) + enables the LAPIC (EAE).
4. The stall watchdog (the ISR's progress-stale check + the 8042).

THE BISECT (next session, mechanical): the working build is
reconstructable exactly (the pointer-array era, ~9ab7a27 + the LAPIC
spec's main.rs deltas — all in git). Rebuild the 20:42-era native,
verify it boots + beacons on hardware, then re-apply the four
deltas ONE AT A TIME — the boot that hangs names its change. The
prime suspect: (1) — the APs' LAPIC timer now actually firing
vector 0x51 (the earlier builds' writes hit a reserved register),
delivered through the gate whose selector (0x08) may not be a
64-bit code segment in Limine's GDT — one bisect step answers it
and the fix is a selector change or the vector remap.

## 2026-12-10 — the BSP-parking bug named by the silent serial; the HFT tranches became ADRs

The serial chain (FTDI FT232R + F/F null modem) captured the native
attempt: 4 noise bytes, total silence. That silence, crossed with the
QEMU-native log (LIMINE4 + heap prints ARE serial writes), named the
bug: `ENTRY(limine_entry64)` in `kern-native.ld` pointed the ELF
entry at the **AP parking stub** — the BSP entered the stub, parked
in `hlt`, and never ran `kernel_main`. Fixed: `ENTRY(kernel_main)`
(the BSP enters main directly; the parked APs still enter
`limine_ap_entry` via the MP contract's `goto_address`). QEMU native
gate **green** after the fix; artifact `43fbda9c6d62ed17`.

Instruments now unattended: `udp_collect.py` runs persistently;
`native-recover-and-fire.sh` (committed) does the whole cycle after a
power-cycle — CMOS breadcrumbs on landing, a **chain proof** (a
marker sent from Linux out of every ttyS port — distinguishes a
broken cable from kernel silence in one step), native deploy +
`protocol: limine` + feed restart + WDT arm + fire, then a 12-minute
serial/beacon/return monitor.

The HFT-lens tranches are now ADRs: 0024 (production NIC — i210
first, HW timestamps required; I219-V has no PTP stamps), 0025
(order entry — FIX/OUCH behind one gateway seam, risk gates before
the wire), 0026 (PTP — 1588 from the i210 PHC; forbidden before 0024
hardware lands).

Next: the fired native cycle's serial/beacon evidence closes the
pre-beacon hang; the AP gate-selector suspect above folds into the
same serial session (one bisect step answers it).

## 2026-12-10 II — THE PRE-BEACON HANG IS NAMED: wdt_arm froze on the undecoded PMC

The fixed-ELF native run (ENTRY(kernel_main)) reached `LIMINE4 OK
cpus=00000004` LIVE ON THE SERIAL WIRE (the chain's first real boot
log), then went silent. The CMOS needle read the answer on landing:
last diag **0xCB** — the hang is inside `wdt_arm()`, between 0xCB and
0xCC. The hanging instruction: the volatile read at **0xFE000010**
(the PMC GCS). Measured on CachyOS: PMC (00:1f.2) command register =
**0x0000** — memory decode OFF — so PWRM (cfg @0x48 = 0xFE000000) is
configured but NOT responding; touching it froze the bus. QEMU always
decoded it; real firmware doesn't until MSE is set.

Two more bugs fell out of the same measurement:

1. **The WDT never armed on ANY previous run**: SMI_EN was hardcoded
   0x3D0 — the CGA register range. The real ACPI PMBASE (PMC cfg
   @0x40) = **0x1800** → SMI_EN = 0x1830. TCOBASE measured at the
   SMBus (00:1f.4 @0x50) = **0x400** — the TCO port constants were
   right by luck; they are now decoded from config like everything
   else.
2. **The AP stub's wild write**: `[r15+0xF0] = 0x1FF` executed BEFORE
   r15 was loaded with the LAPIC base — a write through Limine's
   leftover r15 (benign in QEMU where r15 starts 0; a #PF/MMIO wedge
   on silicon). The MSR read now runs first. (The 0x51 gate selector
   0x28 is CORRECT — Limine's own GDT has CS 0x28 / DS 0x30 per the
   protocol spec; the ledger's bisect suspect is retired.)

`wdt_arm()` is now fully measured: decode ACPI/TCO/PWRM from config
space, enable the PMC's MSE, gate the GCS clear on a decoded PWRM
(0xCD = landed, 0xCE = skipped), arm at the decoded bases. Self-heal
link #2 closed: `omniosk-restore-boot.service` (enabled) restores
`default_entry: CachyOS/linux-cachyos` at every CachyOS boot — the
fire flips it to OMNIOSK, and a WDT/reset cycle now returns to
CachyOS and restores, no button.

Also this session: the serial chain (FTDI + F/F null modem) is proven
end-to-end (CHAINTEST marker + the live boot log); the ESP FAT was
corrupt (limine.conf read I/O-error — Limine's "config file not
found"), repaired with fsck + restored from on-disk backups; the
UDP/beacon + serial collectors run unattended.

## 2026-12-10 III / 12-11 — boot path made robust; the native loop parked

The boot chain was rebuilt from the ground up this session: the ESP
FAT corrupts under repeated hard power-cycles (limine.conf read
I/O-error -> Limine's "config file not found"), repaired twice via
SystemRescue over the serial wire; systemd-boot is now the PRIMARY
loader (CachyOS default, 10 s menu) with a chain-load entry for
Limine, so a broken Limine config can never block CachyOS and the
firmware-level one-shot (`bootctl set-oneshot omniosk.conf`) selects
the experiment. The firmware boots "Linux Boot Manager" first
(BootCurrent 0002 measured).

Kernel-side hardening committed (e2214e9): APs park with interrupts
disabled (the lidt/sti bring-up before the BSP's IDT was loaded =
silent triple-fault reset loop), IDT loaded before the AP publish,
timer_start before the MMIO span (the PIT outlives hangs -> the
software stall watchdog CF9 self-resets after 120 s), the heap
excludes the Limine BSP stack, and the CMOS needle is now a
five-marker rolling history with a run-start sentinel (a stale 0xD1
from a prior run masqueraded once and is now impossible).

Measured constants for the WDT: ACPI PMBASE 0x1800 (the old SMI_EN
0x3D0 was the VGA range — the iTCO never armed before), TCO base
0x400, PMC PWRM 0xFE000000 with memory decode OFF (the direct GCS
read froze the bus; MSE must be enabled first). The iTCO expiry
turns into an SMI (NO_REBOOT), so the chipset watchdog is NOT the
self-heal; the software stall watchdog is.

The native debugging resumes next session with the serial console
(proven: FTDI + F/F null modem, live boot log) as the primary
instrument. The last full native logs end in the pre-beacon span;
the last two fires produced no native run at all (the boot path was
the blocker, now fixed).

## 2026-12-11 IV — THE NATIVE SMOKE PASSES ON HARDWARE (the protocol root cause)

The pre-beacon "hang" was never a hang: the /OMNIOSK limine.conf entry
was being booted with `protocol: multiboot2` against the NATIVE ELF,
whose multiboot2 path panics instantly (invalid magic) on the screen
only. With the entry fixed to `protocol: limine` the full native smoke
ran on the M710q, live over the serial wire:

    NVME IDENT PASS / READ CONSISTENT / WRITE PASS (scratch) / GPT parsed
    NIC UDP fired / TIMER PASS / TASK PASS / SLEEP PASS / RING SMOKE PASS
    RX: cpus=4 aps=3 perap=0
    PERSIST PASS / RESET (default OS takes over)

It then ran 44 consecutive cycles (the firmware order was temporarily
Limine-first during a menu experiment) without a single failure before
one cycle hung -- incidental but real repeatability evidence. perap=0
remains: the APs are parked (cli/hlt) until the per-AP LAPIC timer
tranche.

Boot architecture, final: systemd-boot is the firmware default
(CachyOS, no menu); OMNIOSK is selected ONLY via `bootctl set-oneshot
omniosk.conf` (chain-load Limine); after any reset the board lands
CachyOS. The Limine menu itself cannot use this board's serial (only
the kernel writes the UART directly), so the menu is scraped via the
kernel's own log, and it is out of the normal path by design.

## 2026-12-11 V — B1 lands: the omni-order gateway seam (REQ-OS-009)

`crates/omni-order` (ADR-0025, the HFT tranche that needs no
hardware): `no_std`, no allocation, no `unsafe`, fixed-capacity
state. The gate matrix in the fixed ADR order (collar, qty,
notional, rate, self-trade, dedupe, kill switch) with one test per
gate plus the ordering and no-consume-on-reject properties; FIX 4.2
`NewOrderSingle` and OUCH-shaped encoders; the gateway seam where
venue encoding is a leaf (the same gate state serves both). 10
integration tests, clippy-clean under the estate's pedantic posture.

Next in this tranche: the session layer (heartbeats, seq gap
handling) on the omni-service seam, and the venue simulator fixture
for the wire path.

## 2026-12-12 I — the APs RUN: per-CPU cooperative schedulers on silicon

The AP stub now calls `ap_main` (Rust) instead of parking: each AP runs
its OWN `Scheduler` for a bounded 10,000 rounds on its Limine-provided
stack, then parks. Hardware measurement (serial, one-shot cycle):

    AP SCHED dispatched=00007530
    RX: ... cpus=4 aps=3 perap=0 apdisp=30000

apdisp=30000 = 3 APs x 10,000 dispatches: all three APs executed the
scheduler to completion on the i5-7400. The native QEMU gate now runs
`-smp 4` and ASSERTS the AP dispatch line, so the AP path is
gate-covered, not hardware-only.

Still parked: the per-AP LAPIC timer (`perap=0`). It returns with an
AP heartbeat instrument + a stall check that survives a CLI'd path
(the two things missing when it wedged the board).

## 2026-12-12 II - K6 first rung + the adoption finding

`reg_block!` landed in `omniosk` (declarative register DSL, zero new
deps, doc-tested). The planned adoption in the RTL8168 driver measured
a design gap: that driver is I/O-PORT based (the MMIO BAR is only
printed), with mixed widths, so the next rung is `port_block!` over
`PortIo` with explicit accessor names and width tokens - documented
in the DSL's module docs, not forced.

## 2026-12-12 III - S7 multi-core decode: attempted, banked, parked

The feed demo across cores (per-AP SPSC work rings, a synthetic SBE
frame pool, per-AP decode counters, a bounded BSP wait) was
implemented and gated, but the native QEMU gate hung after the first
LIMINE4 print with no AP-side serial evidence to name the cause (the
AP path has no serial-safe visibility; the AP fault gate is
memory-only by design). The work is banked as
docs/design/s7-multicore-decode-wip.patch and the tree restored to the
proven build (10eaf67e). Next session for this item: the AP trace
beacon FIRST (per-AP markers into the RX tag), then the decode
pipeline - the same instrument-before-fix rule that named the wdt_arm
freeze.

## 2026-12-13 - perap bisect (QEMU-reproducible): delivery, not the handler

The AP interrupt wedge was bisected entirely in the -smp 4 QEMU gate
(no board cycles):

| Variant | Result |
|---|---|
| LAPIC fully programmed (timer armed), interrupts OFF | OK |
| + sti, timer masked | OK |
| + the timer delivering (real handler) | RESET |
| + the timer delivering to a bare iretq stub | RESET |
| + a BSP IPI (vector 0x52) instead of the timer | RESET |
| + a never-returning park stub | RESET |

Conclusion: mere interrupt DELIVERY to an AP resets the machine; the
handler body, the LAPIC register writes, and sti alone are exonerated.
The fault is in the delivery mechanics (frame push / gate / stack).
Defensive fix landed: the heap now also excludes every AP's
Limine-provided stack (each AP's initial RSP is recorded by the stub) -
the BSP stack guard generalised. perap stays parked; the next
instrumented step is capturing the AP's fault vector from within the
delivery path (a memory-only gate already exists).

### perap bisect, correction (same day)

The bisect row "the timer delivering to a bare iretq stub: survived"
was measured against a STALE ESP image (manual QEMU runs reuse the
image the last gate built). Re-run through a keep-log gate that
rebuilds: delivery to a real or bare handler still wedges the boot.
The AP-stack exclusion in the heap stands as a real fix but is NOT
sufficient. perap stays parked; the wedge is in AP interrupt delivery
mechanics, root cause still unfound. Lesson recorded: manual QEMU
runs MUST go through a gate that rebuilds the image.

### perap: the segment-state hypothesis is dead (same day)

Instrumentation: each AP's CS/SS at stub entry is recorded and
reported (AP SEG). Measured on the -smp 4 gate: every AP enters with
CS=0x28, SS=0x30 -- exactly what the IDT gates deliver with. The
segment hypothesis is dead.

Also tested: the stub performing lidt of our IDT + full LAPIC
bring-up + sti (delivery to the 0x52 bare-iretq gate) with the BSP
setting IDT_DESC.base before the publish. Still wedges. Exonerated so
far: the handler body, the LAPIC register writes, sti alone, the gate
selector, the segment state, and the IDT contents/base/timing.

Remaining suspects (next session): the AP's interrupt STACK (Limine's
per-AP stack may be too small or misaligned for an interrupt frame
pushed by the microarchitecture -- try the stack-switch to a known
kernel stack BEFORE sti), and the IST mechanism (deliver vector 0x52
through an IST gate onto a dedicated kernel stack).

### perap: the stack-switch experiment (same day)

Switching each AP to a kernel-owned 16 KiB stack (a .bss region) before
sti WEDGED the boot by itself -- before any timer programming. Either
the switch code is wrong (the .bss.stack section directive behaved
differently in inline asm than in the boot assembly) or the region is
unmapped in Limine's tables. Both are checkable next session: dump the
switch's target address and the region's mapping, or reserve the
stacks the way the boot assembly does (.bss.stack is the boot's own
section -- it worked there).

perap state unchanged: parked. The suspects list stands (interrupt
stack, IST), with the added datum that the naive stack-switch is not
the fix.

### perap bisect, round 3 (2026-12-13/14): the hypothesis list is exhausted

Applied on the fresh session's clean tree, each gate-run separately:
minimal ISR (EOI only), bare-iretq gate (0x52), the AP_GO publish
barrier, the Rust stack-switch, masked-timer sti. ALL still wedge at
the first timer tick (or before the report). Exonerated now: the
handler body, the gate target, the publish race, the AP stack
ownership, the segment state, the IDT contents/timing, the LAPIC
register sequence.

The remaining difference between the BSP (whose PIT-delivered
interrupts work) and an AP (whose LAPIC-delivered interrupts reset):
the delivery VECTOR PATH itself -- IDT gates 0x50 vs 0x51/0x52 are
identical in construction, so the suspicion narrows to something
about the AP CPU's context that the BSP's context lacks. Next
session's first instrument: a #GP/#PF/#DF memory gate at vectors
0x0D/0x08/0x0E that records the vector + error code + CR2 into
AP_FAULT (the current fault gate only records at the Rust level, and
a triple fault leaves nothing).

Banked: docs/design/perap-bisect-state.patch (the full instrumented
bisect state, applies to the parked tree).

### perap: the instrumented wedge is committed (2026-12-13/14)

The wedge reproduces in the -smp 4 gate with the memory-only fault
recorder (0x08/0x0D/0x0E -> AP_FAULT/ERR/CR2 statics) in place: the
boot wedges at the first timer delivery, BEFORE the smoke-end report.
In QEMU the reset kills the log; on the BOARD the statics survive the
reset (readable via /dev/port from CachyOS) -- the next hardware
cycle carries the answer:

1. fire the native run (the one-shot flow),
2. let it wedge,
3. power-cycle + catch CachyOS,
4. read AP_FAULT (the vector), AP_FAULT_ERR, AP_FAULT_CR2 from CMOS
   statics via /dev/port.

That triple names the delivery fault precisely (GD/SS/selector/page)
and settles the tranche.

### perap: THE ROOT CAUSE IS EXTERNAL - the Dec 7 host upgrade (2026-12-15)

The wedge "regression" reproduced on the PROVEN tree (88bfb4a, twice
hardware-proven) - which exonerated the kernel and pointed at the
environment. The pacman log names the change: **Dec 7, 08:09-08:10**
- `edk2-ovmf 202608-1 -> 202611-1` (the OVMF firmware the QEMU gate
boots through)
- `qemu-full 11.1.3-1 -> 11.1.4-1`

Every gate run since Dec 7 boots through the NEW OVMF+QEMU. The APs'
handoff state (LAPIC mode, MTRR sync, stack placement, page-table
shape) is OVMF/Limine's responsibility - a new OVMF build can
legitimately change it, and the kernel's AP interrupt delivery would
fault exactly as observed. The proven hardware passes ran on the OLD
firmware path (the M710q's real firmware, unchanged).

Next session, decisive test: `pacman -U` the old edk2-ovmf 202608-1
+ qemu 11.1.3 packages (Arch cache or archive), re-run the gate. PASS
= root cause confirmed, the kernel is fine, and the fix is updating
the kernel's AP path for the new OVMF (likely x2APIC handling or the
LAPIC base change - read the new OVMF's handoff state first). FAIL =
keep digging in the kernel with the trap instruments.

The 44-cycle hardware pass was on the REAL board firmware - the
kernel works on real silicon. The QEMU gate is the instrument that
regressed.

## 2026-12-14 II - PERAP SOLVED: per-AP LAPIC timers live on hardware - perap=3

**THE FIX WAS ONE INSTRUCTION**: `lidt [rip + IDT_DESC]` in the AP
stub, before `sti`. The parked AP arrives with LIMINE'S IDTR (the
stub never loaded ours); the first timer tick then #GPs referencing
IDT entry 0x51 (the QEMU -d int log's #GP error code 0x28a decoded:
IDT bit set, index 0x51), #DFs, and triple-fault resets the machine.

Hardware result (the M710q, one-shot cycle):

    AP TICKS n=00000003
    RX: ... cpus=4 aps=3 perap=3 apdisp=30000
    PERSIST: PASS

perap=3: all three APs take their own LAPIC timer interrupts on real
silicon. The full smoke passed and the board returned to CachyOS
autonomously.

Why it took so long: the missing instruction produced an UNRECORDABLE
failure (triple fault resets before any gate can run), the QEMU
environment moved under the gate mid-investigation (the Dec 7
edk2-ovmf/qemu upgrade), and the error-code decode that named it
required the -d int CPU-state log -- the last instrument tried. The
exoneration table (handler, LAPIC writes, sti, selector, segments,
IDT contents, stack ownership, publish race) was each proven correct
by isolation; the missing lidt hid between "the IDT is valid" and
"the AP's IDTR is not".

Preemptive SMP is now UNBLOCKED: the APs have working interrupt
sources. Next: per-CPU data structures, the feed demo multi-core,
and the i210 line (purchase).

## 2026-12-14/15 III - THE FEED DEMO IS LIVE: multi-core SBE decode + nanosecond tick-to-trade

The operator-PC feed sender (`scripts/hardware/feed_send.py`, broadcast
UDP :9990, valid SBE frames via the omni-md schema) drove the board's
native run:

    RX: 8 feed, 7 dec, 7 trades bid=4295032523 lat=575ns max=1793ns n=8
        cpus=4 aps=3 perap=3 apdec=29,26,27 apdisp=3

- 8 live frames arrived at the NIC and demuxed (dst port 9990)
- 7 decoded through the AP pipeline (1 saturated/bounded)
- 7 fired the spread rule as trades
- **tick-to-trade 575 ns avg / 1793 ns max** (sub-microsecond)
- the decode work spread across the APs (apdec=29,26,27: the steal
  path redistributing)

Known tuning item: only 8 of the sender's ~8000 frames landed in the
RX poll window (the window is short vs the 80 s sender run) -- the
sender timing needs alignment with the NIC link/RX window for higher
counts. The DEC+TRADE+LATENCY chain is proven live and multi-core.

Also this cycle: the feed publisher ON THE BOARD was the wrong side
(the kernel watches FRAMES ARRIVING at its NIC; a publisher on the
same board never re-enters its own RX). The operator PC is the feed
source; the board is the consumer. The lane assignment is now in the
ledger.

### I340-T4 acceptance: PASSED (2026-12-14)

The I340-T4 installed in the M710q's x4 slot. Acceptance measured from
CachyOS:

    01:00.0-3  Intel 82580 Gigabit Network Connection [8086:150e] rev 01
               x4 functions -- the quad port, LnkSta 5GT/s x4
    03:00.0    Realtek RTL8111 [10ec:8168] -- the beacon NIC, present

ADR-0024's requirements all met (public 82580 datasheet, HW 1588, MSI-X,
x4 low-profile). The driver tranche (the DSL descriptor against the
82580 datasheet, the register accessors, the link bring-up) starts the
next session on this silicon.

### I340-T4 acceptance, part 2: the PTP hardware clock confirmed (2026-12-15)

`ethtool -T enp1s0f0`: hardware-transmit, hardware-receive,
hardware-raw-clock, IEEE 1588 "Precise" qualifier. Four /dev/ptp*
devices (ptp0-3 on 0000:01:00.0-3). The ADR-0026 PTP tranche's
hardware base is confirmed; the tick store's hardware-stamp column
and the servo both proceed.

### The register layer exonerated at the BINARY level (2026-12-15)

The bisect's blind spot found and closed: the earlier main.rs-only
sweeps kept the RTL8168 driver at HEAD (the DSL-generated register
layer) in EVERY variant — untested. The decisive test: HEAD's main.rs
+ the PRE-DSL rtl8168.rs (the hand-written register layer, 901 lines
vs the current 700+). Result: the built binary is BIT-IDENTICAL to
the DSL version's (sha 3ae15693 both) — the port_block! accessors
inline to the same in/out instructions as the hand-written w8/r8.

Consequence: the register layer is exonerated at the machine-code
level. The hardware wedge on the current build (3ae15693) is in
main.rs's own changes vs the 44-cycle-proven build: the pipeline
(decode_frame -> the AP rings), the per-CPU areas, the steal path,
the instrumentation, the AP-stack exclusion — the bisect window
narrows to exactly those.

Next session's first cycle: the serial capture LIVE (the udev rule
installed), the sender timed to the RX window, the current build —
the wedge (if it recurs) is captured live with the trace markers +
the recorder, and the main.rs bisect continues against a LIVE
capture instead of post-hoc logs.

### I340-T4: the identity-map experiment ANSWERED (2026-12-16)

The bridge-walking probe found the 82580 quad behind the root port on
bus 1 (bus=1 dev=0 fns 0-7, BAR0=0xf7200000) and the CTRL/STATUS reads
through Limine's base-revision-0 identity map WORKED:

    fn0 CTRL=0x08d00241 STATUS=0x80080780 (x4 functions)

The mapping answer: **device MMIO below 4 GiB IS mapped by the base
revision 0 identity map** — the register file is accessible with no
explicit mapping, no fault. The ADR-0023 scoping note ("device MMIO
above 4 GiB is NOT mapped") stands; below 4 GiB the full range is
mapped regardless of RAM/reserved classification.

The measured register values (port 0, the same for all four — the
quad shares the MAC's global state):
- CTRL 0x08d00241: the firmware-handoff config (the reset cleared,
  the speed/duplex bits set by the firmware's init)
- STATUS 0x80080780: bit 31 = the PCIe-mode indicator, the link
  fields carry the powered-down/no-cable state (no cable plugged
  into the card's ports yet)

The wedge after the reads: the run proceeded into the next stage and
wedged there — the serial capture died with the server restart
before the run, so the wedge point needs the next cycle's live
capture. The instruments are all in place (the trace markers, the
recorder, the CMOS needle, the AP_TICKS report).

Next increment: the decode counters' per-CPU migration cleanup, then
the driver tranche's descriptor rings (the 82580's packet-split
format, datasheet section 4.6).

### Session state (2026-12-15/16 close-out)

The SMP tranche: per-AP LAPIC timers (perap=3), per-CPU areas, per-AP
schedulers timer-ticked, steal-on-empty decode, the BSP tick unified —
all hardware-proven. The I340-T4: accepted, the PTP hardware clock
confirmed, the identity-map experiment answered (device MMIO below
4 GiB IS mapped by base rev 0), the bridge-walking probe landed, the
CTRL/STATUS register values measured and recorded.

The decode pipeline: the self-test 24/24 in-order, the steal path
redistributing by design (the per-AP split uneven), the decode-counter
semantics documented (decode events, not unique frames).

The next session opens with: the 82580 descriptor rings (the
packet-split format, datasheet section 4.6 — the ring structures in
the kernel), the PHY reset + link bring-up on the data-plane NIC, and
the feed demo re-run on real ingress. The lost instrument pieces (the
AP_GO barrier, the IDT dump, the Rust stack-switch) rebuild first —
each a small deliberate re-add.

The purchases: NONE (the I340-T4 covers the NIC tranche; the i350-T4
adds multi-venue ports later if wanted; the FPGA tower host is years
2-4).
