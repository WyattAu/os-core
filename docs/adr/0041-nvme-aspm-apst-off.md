# ADR-0041: Disable PCIe ASPM and NVMe APST on the target hardware

- Status: accepted
- Date: 2026-12-28
- Deciders: the OmnRisk data-plane session (the M710q bring-up)

## Context

The omniosk's NVMe persist (the tick segment + the receipt) completes
every write with status 0 yet the data never reaches NAND when the
writes happen more than ~9.4 minutes after drive power-on. The
elimination matrix (2026-12-27/28, ~20 instrumented cycles) cleared:
FUA, the explicit Flush, WCE-off, unique CIDs, a fresh queue pair,
the LBA range, burst pacing, APST-disable via SET-FEATURES, HMB
(hmpre=0 — the 256G SN720 has DRAM), NIC DMA starvation, and the
clean shutdown (CC.SHN=01, CSTS.SHST=complete). The dated canaries
proved no exit-time write ever verifiably committed.

The final probe: the window-restart (the full NVMe re-init at persist
entry) MACHINE-CHECKED (#12) during its DMA — the hardware reporting
the PCIe/DMA error itself.

The drive: WDC PC SN720 SDAPNTW-256G-1006 (15b7:5002), firmware
10112006D, on the M710q's Q170 (the LnkCap advertises ASPM L1 only;
the firmware enables it).

## The vendor evidence (the documented bug class)

- The linux-nvme list (2024-01): the WD NVMe SSDs freeze on the power
  saving — "does not wake up or wakes up too late after the deepest
  APST sleep state"; the Kingston quirk (538e4a8c571e) = the same bug
  class fixed in mainline.
- The mainline patch (2025-12): "PCI: Add quirk to disable ASPM L1
  for Sandisk SN740 NVMe SSDs" — SanDisk's own engineers Cc'd.
- The segno appliance #1795 (2026-11): the WD SN770 — "the drive
  stopped completing I/O", CSTS=0xffffffff, the EMPTY error log, the
  ZERO media errors, no thermal throttle — the same signature; the
  kernel's own message names the fix: `nvme_core.default_ps_max_latency_us=0
  pcie_aspm=off`.
- The WD Red SN700 (2025-11): fixed by `nvme_core.default_ps_max_latency_us=0
  pcie_aspm=off pcie_port_pm=off`.
- The Unraid thread: our exact model string ("SanDisk Extreme Pro /
  WD Black 2018/SN750/PC SN720") with ASPM L1 enabled and the
  power-state misbehavior.

## Decision

On the target hardware (the bare-metal boot, the driver owns the
controller):

1. `nvme::aspm_off()` runs at NVMe bring-up and at persist entry:
   it clears the ASPM field (the Link Control bits [1:0]) on the
   NVMe device and every root port / downstream bridge (the class
   0x0604) within the first 5 buses.
2. APST stays disabled: the Set-Features 0x0C with CDW11=0 at
   bring-up (the status checked).
3. The persist path stays on the driver's own I/O queue pair with
   FUA writes and the exit-path `shutdown_notify()` (the CC.SHN=01
   + the CSTS.SHST wait) before any reset.

## Consequences

- Positive: the write data actually reaches NAND at every point in
  the run; no silent status-0-into-the-void completions.
- Positive: the machine-check (#12) during the DMA — the wake-from-
  L1.2 failure — is eliminated with the link held in L0.
- Negative: the drive idles in PS0-PS2 (+~1 W, a few degrees) —
  acceptable: the console runs on mains power.
- Neutral: the power-saving features stay available to Linux on the
  dual-boot path (the kernel manages them itself).

## Verification

The next run cycle: the exit persist writes the receipt (LBA 4012)
inside the run; CachyOS reads it back after the reset. The dated
canaries (the nonce = TIMER_TICKS at write time) make every commit
falsifiable. If the receipt lands with wire_ns ≠ 0, the B2 gate
closes; if not, the ASPM theory joins the elimination matrix and
the segment rides the UDP beacon channel instead.
