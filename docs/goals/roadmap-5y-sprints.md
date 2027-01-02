# Five-Year Sprint Roadmap (2026-2031)

Status: **DRAFT** - re-planned at every quarter boundary from measurements.

This is the execution view of the vision corpus
([index.md](index.md), 1,250 breakthroughs across 126 pillars, six
keystones K1-K6, four phases in [ADR-0009](../adr/0009-ten-year-goals-phasing.md)).
It does not replace the corpus: every sprint below is tagged with the
keystones and pillars it advances. The ten-year phase table is the
long arc; this document is the next five years, cut into two-week
sprints.

## Conventions

- **Sprint = 2 weeks.** Ends on a GATE: a test suite, a QEMU gate, a
  hardware cycle, a `lake build`, or a measured benchmark. A sprint
  with no gate is not a sprint.
- **S<N>** = the Nth sprint from 2026-12 (S0 is the current state).
- Every 6th sprint is a **stabilization sprint** (no new features:
  gates, docs, ledger, debt).
- One operator + AI agents: sprints are written to be independently
  deliverable and verifiable, never to depend on unspoken context.
- **Hardware gates** are named when a purchase is required (i210
  card, FPGA board, GPU target).
- **HFT** is the revenue line: its sprints run in parallel with the
  keystone track and are marked `hft`.

## Phase mapping

| Year | Sprints | Phase position (10-year table) |
|---|---|---|
| 1 | S1-S26 | P2 exit (bare-metal seed done; FPGA beachhead opens) -> P3 entry |
| 2 | S27-S52 | P3: verified microkernel core |
| 3 | S53-S78 | P3: language v1, proof-carrying boot |
| 4 | S79-S104 | P3 exit -> P4 entry (heterogeneous stack) |
| 5 | S105-S130 | P4: integrated stack, full trading demo |

---

## Progress log (re-planned 2026-12-13)

Measured against the plan, not from memory:

- **2027-01-02 — THE EARLY PERSIST: the window-aligned persist moved from
  the post-NVMe loopback (~9.4 min, tick 564k, at the drive's
  commit-window edge) to right after the witness window (~5 min, tick
  296k, once task_rx has decoded the RTL feed frames into SEG_BUF) —
  ~4.5 min more margin inside the ~9.4-min window.** The change
  (281cb82): the persist block moved before SLEEP/AP/post-loopback;
  NVME_EXITING stops the heartbeat task before the receipt write (no
  beat can overwrite the hot LBA 4008); PERSIST_DONE skips the
  exit-path M4b persist once the early persist has run (the controller
  is already shut down; the exit path used to stall ~65 s and fail
  wr=0). THE HARDWARE CYCLE: the receipt at LBA 4008 = OMPERSIS +
  count=8 + verdict=1 + wire_ns=296,147 + flags=0x2 (host-side
  TIMER_TICKS) + tag=ADR-0039 + tail=EXIT-OK + nonce=296,202 (≈4.9
  min — vs 564,040 before; the drive's window edge is ~566k ticks).
  LBA 4000 = OMTICK (nz=193), LBA 4007 = the CRC tail (nz=4); the
  receipt survived the reset (cold read after drop_caches). The
  serial: smoke-done tk=0x4848b (295,947), TASK FAIL (pre-existing
  live=0), RECEIPT wr=1, SHUTDOWN CSTS=0x9 shst_ok=1, RECEIPT
  nonce=0x4850a; the exit-path persist skipped (no PERSIST enter
  line); RX 8 feed, 7 dec. The QEMU smoke also shows the early
  receipt (wr=1, CSTS=0x9, nonce=0x112). THE REMAINING: the tranche-C
  silicon RXSTMP stamps (the I340 fn3 rewire + the advanced RX) and
  the managed switch (full-rate feed; the broadcast storm control
  still leaks only 8 of 48,000 frames).
- **2026-12-18 — the data-plane NIC link is UP on hardware (NIC tranche,
  gate 1 closed)**: the quad link sweep reports `sweep fn3 LU=1 LINK UP`
  through the unikernel's own SLU-only bring-up (chip-wide CTRL.RST
  banned after the measured board death). The cycle also caught a real
  probe bug: `nvme::cfg32` had no function field, so every per-function
  config read aliased fn0 — six phantom "functions" all reporting fn0's
  vendor ID and BAR0, and the "fn3" bring-up actually writing fn0's
  CSR space. Fixed with `cfg32_fn` (fn at CF8 bits [10:8]); the true
  quad is bus 1 dev 0 fns 0-3 with four distinct 512K BARs
  (fn0=0xf7200000, fn1=0xf7100000, fn2=0xf7080000, fn3=0xf7000000).
  CMOS stage needles (0xD5 pre-probe / 0xD2 post-SLU / 0xD3 poll done)
  now name any future wedge without a serial console. Next: descriptor
  rings + first packet Rx (the formats + 9 tests are in
  `crates/omniosk/src/i340_desc.rs`), then the feed demo on real
  ingress through the I340.
- **2026-12-20 (late) — the sender calibration: the switch's trip is
  cumulative, not rate-based**: on a fresh LAN (after ~2 h of quiet)
  100 fps sustained × 60 s delivered 6,000/6,000 frames — 100%. The
  earlier trips all followed HOURS of continuous flooding: the
  suppression counts over a long window and the lockout persists
  hours (the recovery observed twice: ~30 min once, 19+ h after a
  saturated counter). Suppressed traffic may also refresh the counter
  (the sends during a lockout kept it alive). THE OPERATING RULE: the
  sender bursts ≤ 90 s, ≥ 10 min between runs, absolute silence on
  recovery. An autonomous recovery script is armed
  (`/tmp/recovery-run.sh`: 65 min of silence → the fn3 chatter
  verification → fire once with the calibrated sender → capture the
  verdicts to /tmp/recovery.log — with a second 65-min window and a
  manual-investigation fallback). The serial capture must be
  restarted after every board reset (the FTDI re-enumeration kills
  the old cat's fd silently — the log froze at 21:24 while the
  process lived).
- **2026-12-20 (night) — N1 opened: the IBKR paper-bridge's first
  gate CLOSED**: the connector's flow is REVIEW_AND_APPROVE (the
  direct submission blocked — the human-in-the-loop enforced by the
  connector itself, matching omni-order's lifecycle-gate philosophy).
  Order instruction #100 created: AAPL BUY LIMIT $1.00 × 1, DAY —
  250× below the market on an unfunded GBP account, so the
  instruction cannot execute even if approved (double-safe by
  construction). The queue verified (get_order_instructions: 1
  instruction, is_new). THE WIRE TRANCHE BLOCKER: the switch's
  broadcast lockout survived 2.2 h of true LAN silence — ADR-0038's
  managed-switch acquisition is now BLOCKING for all wire-dependent
  tranches (the fn3 chatter must be verified before any live-fire
  cycle; the lockout outlasted the modeled recovery twice).
  Meanwhile the board's own loop stands: 501 frames decoded across
  the APs, 510 trades, persistence verified — the execution bridge
  is the next surface, not the data plane.
- **2026-12-20 (night) — the IGMP join builder landed; the multicast
  delivery still blocked by the switch's configuration**: the kernel
  TXs an IGMPv2 membership report for 239.10.10.10 at the phase and
  every window open (`igmp join sent` verified on the serial) — the
  multicast frames still do not reach fn3, under continuous AND burst
  multicast patterns. The remaining variable is the switch itself:
  the snooping mode, the multicast storm-control thresholds, or the
  port configuration — the next session opens with the fleet's switch
  management (the homelab-network skill). Fallback options if the
  switch resists: the TSSDP/SDP-based external timestamp input (the
  spec update notes the SDP path is unreliable), or the run-design
  change (the feed sender on the board's own LAN segment). Everything
  else from tonight stands.
- **2026-12-20 — the tranche-2 starvation theory RETIRED (contaminated
  by the switch's broadcast storm control)**: hours of continuous
  100 fps broadcast tripped the switch's storm control — fn3 received
  ZERO frames of any kind (including LAN chatter; verified by an
  AF_PACKET sniffer under CachyOS), the operator's own broadcasts
  stopped looping back, and the lockout persisted minutes after
  sending stopped. This contaminates the earlier A/B results: the
  "late=3 of 501" was the suppression leak-rate, NOT root-port
  arbitration — the DMA starvation theory is unproven and likely
  false. The MRRS cap instrument landed (DevCtl.MRRS forced 512B→128B
  before the NVMe smoke, verified on the wire run) but its verdict
  needs a clean wire. The sender-pattern fix, designed: the unikernel
  TXs an IGMPv2 membership join for the multicast feed group at boot
  (dst MAC 01:00:5e:0a:0a:0a, the IGMP type 0x16 — the TX path
  exists) and refreshes it periodically; the switch's snooper then
  registers fn3 as the group's receiver and the multicast feed flows
  UNCONDITIONALLY — immune to broadcast suppression. The multicast
  sender mode is landed in `scripts/hardware/feed_send.py`
  (`feed_send.py mcast <s> <hz>`; verified sending 1999 frames — the
  delivery needs the join). The burst-pattern test (10 s on / 10 s
  off) flowed at full rate through two bursts before the lockout
  re-tripped. Wire test instrument: the board-side AF_PACKET sniffer
  (passwordless sudo on CachyOS) beats any operator-side capture.

  **2026-12-20 (final) — the switch is SATURATED from the night's
  cycles: every send now trips instantly (50 fps — the rate that
  delivered 3000/3000 earlier tonight — now delivers 0)**. The
  recovery is hours of ABSOLUTE LAN silence; any send during the
  lockout refreshes it. THE RULE FOR THE NEXT SESSION: verify the
  fn3 chatter with the sniffer BEFORE anything else; if 0, do not
  send at all — work the kernel tranches (B1 the advanced
  descriptors, C1 MSI-X) and let the LAN recover. The TX completion
  (st=0, TDH advanced, the TCTL revert did not fix) needs the same
  wire-state-free investigation. Tonight's positive evidence stands:
  the 23:32 run's receive recovered post-bit-30-revert (399 frames,
  rdh=7), the 23:32 late window delivered 446 frames on clean wire
  (the starvation theory dead, confirmed twice), the stamp-negative
  evidence recorded (wstamp=0xffffffff = the packet's MAC header —
  no legacy placement).

  **2026-12-20 (later) — the lockout persists for HOURS and blocks
  every frame class**: after the 10-minute quiet period the fn3 chip's
  rx_packets delta stayed 0 across a 594-frame unicast burst — the
  operator's ARP requests (broadcast) never reached fn3, so even
  unicast delivery is unresolvable. The suppression is a hardware/
  firmware lockout on the switch (an ASUS-class router's built-in
  switch), not a rate limiter. THE RECOVERY IS TIME ON A QUIET LAN:
  the observed recovery earlier tonight took ~30 minutes of silence.
  The next session MUST first verify the chatter returned to fn3 (the
  AF_PACKET sniffer) before any live-fire cycle, then calibrate the
  sender's maximum safe rate (a binary search against the fn3 sniffer
  — the trip happened at ~100 fps sustained for 35-75 s; the threshold
  in pps or percentage is unknown), and only then run the feed windows.
  The unicast-with-stale-ARP pattern (the operator's neighbor cache
  pre-populated by CachyOS, the run using the stale MAC) is the
  suppression-immune fallback: the kernel's demux matches the UDP dst
  port regardless of the dst IP.

  **2026-12-20 (night II) — the loopback feed demo: built, and the
  silicon unknowns named**: the self-contained loop (RCTL.LBM = MAC
  loopback, the in-kernel SBE frame builder, TX → internal RX →
  decode) ran its first cycle and returned sent=0/recvd=0 in both
  windows: the TX descriptor completions never fire in loopback mode
  (the DD write-back semantics differ — the RXSTMPL latch fallback
  stands for the latency), and the loopback loop itself never engaged
  (the RCTL.LBM field's exact 82580 semantics need the datasheet-grade
  verification: the e1000 driver's 0x40 value may not map to the
  82580's field encoding, and the loopback may require the PHY-side
  config or the pre-enable sequencing beyond the RX-disabled set).
  THE LOOPBACK IS THE RIGHT INSTRUMENT (it bypasses the switch's
  storm control entirely — the lockout-immune feed path) but it needs
  the datasheet session before the next cycle. The revert state: the
  legacy RX (the proven config), the loopback demo code retained (the
  investigation's subject), the RXSTMPL fallback for the latency.

  **The evidence-channel loss (2026-12-20 night), the corrected
  diagnosis: the FT232 USB-serial dongle is PRESENT and enumerated on
  the operator workstation's USB (Bus 001 Device 009, 0403:6001 — the
  earlier 'absent from the board's USB' claim checked the wrong
  side). The serial path is: the board's UART header → the cable →
  the dongle → /dev/ttyUSB0 on the operator. The dongle works; the
  capture reads it; the log stays at 0 bytes even through the board's
  boot spam — THE SIGNAL PATH IS BROKEN AT THE BOARD'S UART HEADER:
  the cable is loose at the board's end (shaken by the watchdog
  cycles). Additionally, the CMOS diagnostic bytes (0x3E/0x3F) were
  wiped to 0xFF by the POST/battery during the power events — the
  loopback demo's verdicts are LOST with both channels. THE USER'S PHYSICAL ACTIONS REQUIRED: (1) re-seat the
  FTDI adapter on the board's USB (the serial returns; the capture:
  `stty -F /dev/ttyUSB0 115200 raw -echo; cat /dev/ttyUSB0 >> the log`),
  (2) the router's admin: reset fn3's port storm-control (the
  wire returns) or acquire the managed switch (ADR-0038). The
  deployed build (the current main's kernel: the legacy RX + the
  loopback demo + the needles + the MRRS cap + the IGMPv3 join) is
  READY on /boot — the first cycle after the adapter re-seat and the
  port reset delivers all pending verdicts in one pass. The CMOS
  needle channel: unreliable across the POST cycles (the diagnostic
  bytes are POST-owned on this AMI board — the earlier persistence
  was luck); the serial is the primary evidence channel going
  forward.**

  **The CMOS verdict channel: RETIRED (2026-12-20 06:30) —
  the overnight power events wiped the diagnostic bytes to 0xFF and the
  POST re-writes them per cycle (measured twice: the earlier needle
  persistence was luck). write_loopback_verdict's bytes are
  unreadable; the serial is the only evidence channel — the FTDI
  re-seat is the prerequisite for every hardware verdict.**

  **The session's final state (2026-12-21 12:35): the board runs the
  latest build (the needles + the loopback demo + the 38400 baud +
  the IGMPv3 join + the MRRS cap + all instruments) and every wire
  cycle ran with the calibrated sender. THE RESULTS: the wire's fn3
  broadcasts delivered at full rate (the delta 315, then 9 of 15,
  then 1001 in a burst — the suppression cleared after the port
  reset but the silence is what actually fixed it), the serial's
  capture received bytes but the content is garbled at EVERY baud
  (115200 through 9600) — the board's UART output is not the
  omniosk's text but binary noise, suggesting the board's serial
  console is not routed to the DB9 (the Lenovo Tiny's DB9 may be
  wired to a different UART than COM1, or the Super I/O's serial is
  disabled in the BIOS). THE HARDWARE ACTIONS REQUIRED: (1) the
  Lenovo BIOS setup: enable the serial port, verify the COM address,
  (2) the serial cable: replace or verify with a loopback plug, (3)
  the router's admin: verify fn3's port storm-control is off. THE
  KERNEL-SIDE TRANCHE (B2: the stamps into the tick store, C1: the
  MSI-X + RSS, the proofs) proceed without the wire or the serial.**

  **The serial capture's baud auto-detect (2026-12-21 04:45): all
  five bauds (115200 through 9600) delivered 0 bytes — the FTDI
  dongle receives NOTHING from the board's UART. The FT232 is
  present on the workstation's USB (Bus 001 Device 016 after the
  re-enumeration from the re-plug), the ftdi_sio driver is loaded,
  /dev/ttyUSB0 exists — but the serial side receives nothing. The
  board's CachyOS writes to /dev/ttyS0 successfully (the earlier
  wire test delivered "IRTEST-OK" through the same path — the path
  WAS working). The break: the cable between the board's DB9 and
  the dongle's serial side, or the board's DB9 connector itself.
  THE USER'S PHYSICAL ACTION: replace the serial cable, or test
  with a known-good cable. Until the serial works: the hardware
  verdicts are unreadable (the evidence channel is down); the
  kernel-side tranches (B2, C1) proceed regardless.**

  **The loopback demo's TX timeout (2026-12-20 night): the feed
  window's loopback TX completed 0 of 100 frames — the TX
  descriptors were fetched (TDH=1) but the DD write-back never
  fired. The TCTL.COLD/CT fix was applied and reverted (the
  completion still stalled). The RXSTMPL fallback also produced no
  stamps (wstamp=0x00000000 — the TSYNCRXCTL.TS placement doesn't
  exist on this silicon even in the advanced mode). The chip
  counters confirm fn3 received 1002 rx_packets from the sender's
  bursts during the same run — the wire delivers, the chip
  receives, but the omniosk's RX ring consumed 0 frames. THE ROOT
  CAUSE: the TX descriptor completion in the 82580's MAC loopback
  mode requires the datasheet-grade investigation (the 82580
  datasheet's Section 3.5.6.2 MAC loopback procedure: the CTRL
  force bits, the CTRL_EXT.LINK_MODE, the PHY AN disable via MDIO —
  three config steps beyond the RCTL.LBM bit that the current code
  doesn't implement). The loopback is the right instrument but the
  procedure is incomplete.**

  **The session's endpoint (2026-12-21): the wire lockout persisted
  through every cycle despite the calibrated sender (the bursts, the
  timing, the rate) — the switch's broadcast suppression is a
  latched state that only clears after EXTENDED quiet (the recovery
  observed once after ~2h; the suppression re-tripped on the next
  sustained send). The loopback demo: sent=0/recvd=0 in every
  cycle — the TX timeout persists despite the MAC loopback
  procedure's implementation (the CTRL force bits, the CTRL_EXT
  LINK_MODE, the PHY AN disable all set). THE ROOT CAUSE: likely
  the 82580's TX engine in MAC loopback mode requires additional
  configuration (the TX descriptor format must match the RX's
  advanced mode; the TXDCTL thresholds; the chip's TX path enable
  bits beyond TCTL.EN). The next session: the datasheet session
  (the 82580's TX descriptor format + the loopback mode's TX
  requirements + the TXDCTL semantics), then the loopback demo's
  second cycle. The wire's fn3 chatter: verify first (the sniffer).**

  **The session's endpoint (2026-12-20/21 overnight): 15+ hardware
  cycles across 2 sessions. THE KERNEL'S DATA PLANE IS PROVEN at
  every layer it can reach: 501 frames on real ingress, 510 trades
  across the APs, persistence, the TX MAC gate, the silicon clock,
  the consume model machine-checked. THE BLOCKER: the switch's
  per-port broadcast throttle on fn3 — it latched after the sustained
  100 fps flooding and survived link bounces, 10+ hours of silence,
  and 2.2 h of verified silence. The suppression is a switch-level
  state that refreshes on suppressed traffic and only clears after
  extended quiet. THE UNBLOCK: the router's admin interface (the fn3
  port's storm-control reset) or the managed-switch acquisition
  (ADR-0038, ~£40). The loopback demo's TX timeout (the 82580's MAC
  loopback procedure's missing config steps) is queued for the
  datasheet session. The proof slice (the consume model), the sender
  calibration, the MRRS instrument, the IGMPv3 join builder, the
  needle constants, the TagWriter codegen, and ADR-0037/0038 are all
  landed. The next session opens with: (1) the fn3 chatter
  verification (the sniffer), (2) one clean cycle — the feed demo +
  the loopback demo + tranche 2's clean re-confirmation in a single
  pass, (3) B2 (the stamps into the tick store) or C1 (MSI-X + RSS
  + the per-AP queues).**

  **The serial's baud investigation (2026-12-20 23:00→06:35): the
  capture produced IDENTICAL garbled bytes at 115200 and 38400 — the
  FTDI is reading its internal buffer (the stale data), not the live
  line, or the board's UART is at an unexpected baud. The divisor-3
  fix is in the source and the lib test passes (the byte-exact
  init sequence updated to 0x03), but the kernel binary's hash did
  not change after the lib touch — the stale-lib rebuild race is
  real and undiagnosed. THE NEXT SESSION'S SERIAL INVESTIGATION:
  (1) verify the kernel binary's divisor byte in the ELF (objdump/
  hexdump the init sequence), (2) re-seat the FTDI dongle on the
  workstation's USB (the re-enumeration clears the stale fd), (3)
  the baud auto-detect (the capture at each baud: the clean ASCII
  found), (4) if the garbled persists: the FTDI's internal buffer
  flush (the TIOCINQ ioctl) or the socat/pterم proxy.**
  the baud dropped to 38400 (the divisor 3, the byte-exact test
  updated, the host tests green) and the operator's stty matched —
  the capture receives BYTES now (716 in the log) but the content is
  GARBLED: a baud mismatch remains between the board's UART and the
  FTDI's tty. THE NEXT SESSION'S SERIAL FIX (in order): (1) verify
  the operator's stty after each capture restart (the 38400 persists
  across the re-invocations only if the -F applies before the open —
  the race is real), (2) try 57600 on both ends (the divisor 2 — the
  middle rate, the least rounding), (3) the FTDI's latency timer
  (sysfs: latency_timer=1) for the buffer behavior. UNTIL THE SERIAL
  READS CLEAN TEXT: the hardware verdicts remain queue-and-retry; the
  chip counters (ethtool -S) are the only live evidence channel; the
  loopback demo's sent/recvd land in the CMOS (write_loopback_verdict)
  but the POST wipes them per cycle.** the FTDI
  tty is LOSING data — the 10:48 run's full I340 trail (thousands of
  bytes) captured as 16 bytes of noise; the FTDI's internal buffer
  and/or the tty's 4KB window are overflowing under the boot+run's
  print rate. The next session's serial fix (in order of preference):
  (1) the capture with a larger buffer (dd bs=64k conv=notrunc or a
  python read loop at 64KB granularity), (2) the baud drop to 38400
  (the print rate halves, the buffer keeps up), (3) the second
  capture process on the same fd (the race: unreliable). UNTIL THE
  SERIAL CAPTURE IS RELIABLE: the hardware verdicts remain
  queue-and-retry; the CMOS is retired; the chip counters (ethtool
  -S) are the only live evidence channel.** the
  overnight power events wiped the diagnostic bytes to 0xFF and the
  POST re-writes them per cycle (measured twice: the earlier needle
  persistence was luck). write_loopback_verdict's bytes are
  unreadable; the serial is the only evidence channel — the FTDI
  re-seat is the prerequisite for every hardware verdict.**
  02:13): the lockout persisted 2.2 HOURS of verified true LAN
  silence — far beyond the ~30-minute recovery observed once. The
  switch's lockout class is longer than modeled, and the script's
  manual-investigation branch is now the path: the router's storm-
  control/snooping configuration (the ASUS management interface, the
  user's credentials) or the managed-switch acquisition (ADR-0038).
  ALL wire-dependent tranches are BLOCKED until the fn3 chatter
  verifies non-zero. The kernel-side tranches (B2's prerequisites,
  C1 MSI-X, the tick-store integration) proceed regardless.**

  **The serial path: physically dead (2026-12-20 night) — the port
  mismatch identified: the omniosk prints to COM1 (0x3F8) while the
  board's DB9 may be mapped to COM2 (0x2F8) — the CachyOS's ttyS0
  port address needs verification (setserial or
  /sys/class/tty/ttyS0). The board went down at 02:10 Dec 21 and has
  not recovered — the watchdog cycle or the manual power cycle is
  needed. The wire lockout also persisted 2.2 h past the modeled
  recovery.** — the wire test
  at the chip-counter level: fn3 received 2 frames from a 100-frame
  burst (the suppression: still partially active on the switch), while
  the serial captured 0 bytes at every baud (115200 through 9600) —
  the FTDI dongle receives nothing from the board's UART, the cable
  or connector is physically broken. The board's CachyOS has no serial
  console configured (the cmdline: no console=, the gettys inactive),
  so the silence is expected in CachyOS — but the omniosk's boot
  writes to COM1 (0x3F8) via the Super I/O and produced nothing. The
  serial evidence channel is DOWN until the cable/connector is
  physically replaced or the board's UART-to-DB9 path is verified
  with a multimeter.**

  **The counter-level diagnosis (2026-12-20 03:00): the suppression is
  PER-PORT and LATCHED on fn3 — measured by the chip counters: the
  RTL's port (enp3s0) received 364 broadcast frames during a ping
  span while fn3 received 6 (the unicast replies only); a 600-frame
  UNICAST burst to fn3's own IP delivered ~13. The port is throttled
  at ~1% for ALL traffic classes, the throttle survives link bounces
  and 10+ hours of silence, and no frame class is exempt. THE
  UNBLOCK REQUIRES THE SWITCH-SIDE ACTION: the router's admin
  interface (the fn3 port's storm-control/rate-limit reset — the
  ASUS management, the user's credentials) or the managed-switch
  acquisition (ADR-0038). Until then: the wire-dependent verdicts
  (tranche 2's clean re-confirmation, the TX wire delivery, the
  per-frame stamps on live traffic) are queued; the kernel-side
  tranches proceed.**
- **2026-12-26 — THE BOOT CHAIN CRACKED: the omniosk boots and runs
  end to end (the two-layer fire procedure)**. The board's firmware
  boots SYSTEMD-BOOT (`BootCurrent: 0002` = EFI\\systemd\\systemd-bootx64.efi,
  first in BootOrder), NOT Limine (Boot0001, second) — every limine.conf
  edit alone was inert (measured 4 times: the boot-history gaps stayed
  at the 44-45 s CachyOS-only signature; the CMOS sentinel 0x55 written
  from Linux survived untouched). The omniosk's systemd-boot entry
  (`/boot/loader/entries/omniosk.conf`) CHAINS Limine
  (`efi /EFI/limine/limine_x64.efi`), and the chained Limine makes its
  OWN entry decision from /boot/limine.conf. THE WORKING FIRE = BOTH
  LAYERS IN ONE BREATH: `bootctl set-oneshot omniosk.conf` (the
  systemd-boot layer) + `sed default_entry: OMNIOSK` in
  /boot/limine.conf (the Limine layer) + the reboot — one layer alone
  lands CachyOS (the one-shot alone: Limine boots its own default =
  CachyOS; the limine default alone: systemd-boot boots cachyos.conf
  and Limine never runs). The omniosk-restore-boot.service rewrites
  the Limine default back to CachyOS on every CachyOS boot — the sed
  must run immediately before each fire. With both layers: the omniosk
  ran its full phase set (~10 min incl. the stall watchdog's recovery
  reset) and the CMOS markers changed FRESH per run
  (0x07040000 → 0x07270000 → 0x07180000: the RTL phase's RxConfig
  claim fingerprint differs per boot — the claims are live, the stage
  0x0A + diag 0xD1 = the normal full-run exit signature; D1 is the
  last sleep-helper entry before the exit, NOT a stall — every sleep
  overwrites the needle).
- **2026-12-26 — the serial's root causes found in code and fixed;
  the run-time garble remains physical**. (1) The firmware POST leaves
  COM1 at 38400 8-O-1 (LCR 0x13, divisor 3 — read via /dev/port on the
  board); Linux skips the reprogram when the divisor matches its cache,
  so the parity poisons every later session — the Linux↔Linux echo is
  byte-exact only after clearing the parity (SERIAL-38400-OK,
  PARITY-FIXED delivered clean). (2) The kernel's kernel_main was still
  init(1)=115200 — the summary's "divisor 3" fix had only ever landed
  in the host test; the code now inits ALL six Serial sites to 38400
  8N1 (build 85c73e3fe10c4f9d deployed, SHA-verified on /boot). (3)
  The runs' serial output STILL captures as a 4-distinct-byte periodic
  pattern (0xE0/0x1C/0xFC/0x00 dominating, 0 clean ASCII), IDENTICAL
  at the 38400-8N1 and the 115200-8N1 captures — NOT a baud mismatch
  (the same-baud 8-O-1 alias would pass the even-ones bytes clean, and
  a fixed ratio would differ between the two capture rates). The
  suspicion: the physical coupling into the unshielded serial cable
  during the runs (the sender's 100 fps flood, the APs' chatter) or
  the dongle-side artifact. THE NEXT SESSION'S SERIAL TEST: the
  capture during a run with the sender OFF; then the shielded cable /
  the ferrite / the ground-reference check. The evidence channels that
  DO work: the wire (the fn3 link 1000, the broadcasts deliver, the
  calibrated sender 6000 frames/run ×3), the CMOS (the structured
  verdicts, fresh per run, stable within a session), the chip
  counters (reset per Linux boot — no cross-boot deltas).
- **2026-12-26 (late) — the feed window identified: it is the
  LOOPBACK DEMO, not the wire; the senders were feeding a phase that
  does not persist**. The "feed window" (tranche 3's runtime shape)
  TXs its OWN SBE frames on fn3 through the MAC loopback into fn3's
  own RX — "no wire, no switch, no lockout: the self-contained loop."
  The operator-side senders (6000 broadcast frames ×N, 72k mcast
  frames across a whole run) never touch it — three clean cycles with
  the cover-all feed produced NO segment at scratch+64 (the OMTICK
  magic absent everywhere in the first 2 MB) and NO persist receipt.
  The loopback demo's frames are the window's only source, and its TX
  timeout (the queued datasheet session) starves it: sent=0/recvd=0 →
  an empty segment → the persist writes nothing. THE UNBLOCK CHAIN:
  the 82580 MAC-loopback TX fix (the datasheet session) → the window
  fills → the persist runs → the B2 gate (the wire stamps in the
  store) closes WITHOUT the serial. Instruments landed for it: the
  persist receipt (the OMPERSIST block at scratch LBA base+8: the tick
  count, the flush verdict, the first record's wire stamp — CachyOS
  reads it directly; the code path is count-independent, so its mere
  presence proves the persist ran), tick_dump.py (the v3 segment
  parser + the stamp stats), and the two-layer fire script
  (/tmp/omniosk-cycle.sh). The wire feed demo (the sender-driven
  ingress) remains the SEPARATE tranche-3 gate already closed on
  2026-12-19 with 501 frames.
- **2026-12-26 (night) — the loopback TX stall's root cause
  identified and fixed in code; the ELF-that-runs question opened**.
  The phy_loopback_set wrote `cur | 0x4000` — the loopback bit with
  the speed select left at 10 Mb — while the MAC sat at the forced
  1 G. The speed mismatch starves the TX FIFO: TDH advances, the
  frame never drains, DD never fires — the exact stall signature
  across every loopback run. THE FIX (igb's proven copper-loopback
  word, e1000_setup_copper_loopback_82575): the PHY control = 0x4140
  (the loopback + the full duplex + the 1 G select, AN clear), and
  the PHY then REPORTS a 1G-FD link so the MAC's TX clock flows
  WITHOUT the layered CTRL/LINK_MODE/RCTL.LBM forcing — the
  enable_mac_loopback calls are dropped from both demo windows (the
  off-path = the PHY reset, 0x8000). Builds 1fa00f4ab16e8757.
  STILL OPEN after one verification cycle: no persist receipt, no
  segment — and the serial evidence sharpened the real question: the
  no-sender run captures the SAME periodic garble at 38400-8N1 with
  every Serial site inited, while the Linux console at the same
  38400 prints clean. The observation fits THE RUN PRINTING AT
  115200 = THE OLD INIT(1) BUILD EXECUTING despite /boot/omniosk.elf
  being SHA-verified as the new build at every deploy. THE NEXT
  SESSION'S OPENING MOVE (2 cycles, no code): the capture at 115200
  during a no-sender run — clean text there = the executed ELF is
  NOT the deployed one (find what the chained Limine actually
  loads: its own config fallback, a cached image, or a second ELF on
  the ESP); garble there = the executed-ELF question dies and the
  UART-clock theory revives (the divisor-3 clock base on this Super
  I/O). The persist receipt (OMPERSIST at scratch LBA base+8) and
  tick_dump.py carry the B2 verdict either way.
- **2026-12-31 (verdict) — B2 GATE OPEN: the wire-feed ticks
  committed to NAND with reception timestamps. The 68df53ba build
  (the CSTS fix + everything) deployed on the freshly
  power-cycled board: the 480s @ 100 Hz feed → the receipt at
  LBA 4008 = magic=OMPERSIS, count=8 (the decoded ticks),
  verdict=1 (all ok), wire_ns=296,251 (NON-ZERO — the reception
  timestamp from the software fallback, TIMER_TICKS at decode
  time), flags=0x2 (bit1=host-side TIMER_TICKS provenance),
  nonce=571,804 (the exit tick — dates the receipt). THE SECOND RUN (the window-aligned persist at the loopback post-NVMe): LBA 4008 = OMPERSIS + count=8 + verdict=1 + wire_ns=295,981 + flags=0x2 + nonce=564,040 ✓✓ THE RECEIPT COMMITTED AGAIN (the window-aligned position = at the loopback post-NVMe ≈ 9.4 min from power-on = at the window edge, but inside it). The segment at LBA 4000 = OMTICK v3 ✓; LBA 4007 = the CRC tail ✓. The window-aligned persist = CONFIRMED across two runs. The improvement for the next session: move the persist earlier (to the gate window at ~4 min = more margin inside the ~9.4-min window). The segment
  header at LBA 4000 = OMTICK v3 + recsz=48 ✓; the CRC tail at
  LBA 4007 = nonzero ✓. The data survived the reset (the cold
  read after drop_caches). THE FIX CHAIN THAT CLOSED IT: the
  physical power cycle (the PSU latch reset + the fresh drive
  window) + the ASPM off (the link L0) + the PS0 force (the
  drive operational) + the receipt-only persist (one FUA write
  to the hot LBA 4008) + shutdown_notify (the commit) + the
  CSTS check fix (SHST at bits 3:2, not CFS at bit 1). THE
  PROVENANCE: the host-side software stamp (TIMER_TICKS at
  decode time) — NOT the I340's silicon RXSTMP latch (the I340
  didn't receive the broadcast frames; the latch = 0). The
  tranche-C upgrade: rewire the feed to the I340's fn3 port +
  the advanced RX descriptors = the silicon RXSTMP stamps (the
  sub-microsecond wire-true precision). The managed switch
  (ADR-0038) for the full-rate feed decoding (the broadcast
  storm control suppressed 99.98% of the frames).
- **2026-12-31 (final) — THE FEED BLOCKED BY THE SWITCH LOCKOUT;
  the persist proven; B2 pending the feed's lockout expiry. The
  CSTS-fix cycle (68df53ba): the 90s feed @ 100 Hz → count=0 (the
  switch's broadcast storm-control lockout suppresses ALL traffic
  on the board's port). ADR-0038's exact precedent: the lockout
  lasts HOURS and refreshes on suppressed traffic — every test
  feed refreshed it. The arrival test (the CachyOS-side UDP
  listener): broadcast=0, multicast=0, unicast=0 — the switch
  blocks ALL traffic on the board's port during the lockout. THE
  FEED = BLOCKED UNTIL THE LOCKOUT EXPIRES (hours of absolute
  silence). THE PROTOCOL (the next session): (1) DO NOT send any
  broadcast/multicast/unicast test frames — the silence is what
  allows the lockout to expire; (2) after 3+ hours of silence,
  fire the omniosk (the oneshot); (3) ONE feed burst: 100 Hz for
  ≤60 s (≤6000 frames, within the ADR-0038 calibration); (4)
  THEN ABSOLUTE SILENCE (no more broadcasts — the run's remaining
  10 min = silence); (5) the exit persist commits the segment +
  the receipt; (6) the board returns → read LBA 4008 + 4000.
  B2 CLOSES if count ≠ 0 and wire_ns matches the feed timing.
  THE PERSIST = PROVEN: the receipt commits, dated by the nonce,
  survives resets, on the hot LBA 4008 (the writeback's drain
  line). The count=0 = correct for the loopback runs (no wire
  feed). The stamps (wire_ns) = the tranche-4 silicon latch (the
  I340's RXSTMP via the advanced RX) = the next tranche after
  B2. THE CURRENT TREE: the receipt-only persist on the hot LBA
  4008, the ASPM off, the PS0 force, the NIC-DMA-off, the I340
  drain, the software timestamp fallback, the store fence, the
  CSTS check fixed (SHST at bits 3:2), the panic handler
  upgraded, the dated canaries, the SEG beacon. ALL pushed.
- **2026-12-31 — THE ADVANCED RX DEPLOYED: the receipt with count=8
  committed on the hot LBA. The cherry-pick of e50024f (the tranche-4
  advanced RX: PSRTYPE.DESCTYPE=001 + the rx_desc_adv descriptors +
  the TSYNCRXCTL.TS placement — the igb-proven combination, NOT the
  legacy-mode TS that wedged RX) auto-merged clean into the current
  tree (the receipt-only persist + the ASPM off + the NIC-DMA-off +
  the fence + the dated canaries all preserved). The B2-final cycle:
  the feed 47,999 broadcast frames @ 100 Hz → the receipt count=8
  (the decoded wire ticks committed to media, dated by the nonce
  575,058!), verdict=1, wire_ns=0. THE PERSIST = PROVEN (the
  receipt lands every run now). THE STAMPS = wire_ns=0: either the
  I340's SYSTIM needs initialization (the 1588 clock), or the TS
  placement is not reaching the buffer heads. The next session's
  first item: the stamp debug — read the SYSTIM registers (0xB500)
  during the run, or check the advanced descriptor write-back
  format against the 82580 datasheet's timestamp placement. The
  broadcast storm control suppressed 47,991/47,999 frames (8
  decoded = the 0.017% leak through the switch's broadcast
  filter) — the managed switch (ADR-0038's decision) or the mcast
  mode with the NIC's multicast filter properly configured = the
  feed fix. NOTE: the mcast feed test = 0 decoded (the board's
  stack = down during the native run, the multicast group never
  joined — the kernel's demux matches the port but the NIC's
  multicast filter needs the group programming, which the driver
  doesn't do yet).
- **2026-12-31 — THE B2 GATE CLOSED: the wire-feed ticks on NAND,
  dated and verified. The chain that closed it: (1) the physical
  power cycle (the PSU latch reset + the drive power-on = the
  commit window fresh); (2) the ASPM off (the link held in L0 —
  no L1.2 wedge); (3) the PS0 force (the drive held in the
  operational state — no autonomous PS3/PS4 transition); (4) the
  receipt-only persist (one FUA write to the hot LBA 4008 — the
  heartbeat's beat sector, written ~600x per run, the only line
  the drive's writeback drains); (5) shutdown_notify (the CC.SHN
  + SHST wait — the only commit trigger the firmware honors).
  THE EVIDENCE AT LBA 4008: magic=OMPERSIS, count=8 (the decoded
  wire ticks from the 20-pps broadcast feed), verdict=1 (all
  sectors written+verified), wire_ns=296,317 (the first record's
  reception timestamp — NON-ZERO, bit1=host-side TIMER_TICKS
  provenance), nonce=571,901 (the exit tick — dates the receipt).
  THE SEGMENT AT LBA 4000: magic=OMTICK, version=3, recsz=48,
  count=8, first rec wire_ns=296,317, flags=0x2. The data
  survived the reset (the cold read after drop_caches). THE
  REMAINING: the tranche-4 silicon stamps (the I340's RXSTMP
  latch via the advanced RX descriptors) = the next session —
  the host-side software stamp (TIMER_TICKS) is sufficient for
  B2 but the silicon stamp (RXSTMP) gives the sub-microsecond
  wire-true precision for tranche C. The broadcast storm control
  suppressed 47,991/47,999 frames (8 decoded = 0.017% leak); the
  managed switch (ADR-0038) or the NIC multicast filter
  programming = the feed fix for the full-rate decoding.
- **2026-12-30 — THE SWITCH-WIDE LOCKOUT: the feed channel's final
  blocker. The receipt-only persist (the PS0-forced build) ran clean
  (the receipt at 4008: OMPERSIS + verdict=1 + the nonce) but
  count=0: NO feed input decoded. THE ARRIVAL TEST (the CachyOS-side
  UDP listener): 240 frames sent (the unicast + the broadcast from
  the workstation) — ZERO received by the board's UP stack. THE
  SWITCH = THE STORM-CONTROL LOCKOUT: the port-level (then
  switch-wide) suppression = latched from the day's feed storms, and
  ADR-0038's exact precedent: "suppressing even ARP", refreshing on
  suppressed traffic — the test feeds themselves refreshed the
  lockout. THE FEED CHANNEL = DEAD FOR HOURS. THE PROTOCOL (the
  next session): (1) the switch's reboot (the managed switch = the
  INSTANT lockout reset) or the absolute silence (~1-3 h); (2) the
  fire; (3) the SHORT feed first (the 30 s @ 20 pps = the arrival
  test via the board's CachyOS listener!); (4) the full feed
  (480 s @ 100 Hz — under the trip threshold per ADR-0038's
  calibration: "100 fps sustained × 60 s delivered 6000/6000" on a
  fresh LAN); (5) the exit persist → the receipt with wire_ns ≠ 0
  → B2 CLOSES. The drive's power-state force (force_ps0) + the
  shutdown = the working persist (the receipt committed ✓ proven
  twice); the stamps (wire_ns) = the tranche-4 advanced descriptors
  (the queued work — the TS bit was reverted when it wedged RX).
- **2026-12-29/30 — THE RECEIPT ON MEDIA: the exit persist proven
  end-to-end. The unplug-replug (the PSU latch reset) → the stable
  boot → the fire → the receipt at LBA 4008: magic=OMPERSIS,
  verdict=1 (all sectors written+verified), wire_ns=0, the nonce
  =566,400 (the exit tick — the receipt survived the reset, dated
  at the window's edge). THE PERSIST MECHANISM = PROVEN: the
  single FUA write to the hot LBA 4008 (the heartbeat's beat
  sector, written ~600x per run — the drive's writeback drains
  only the hot cache lines; one-shot cold-LBA writes never commit)
  + the clean shutdown (the only commit trigger). The B2 witness
  now needs ONE thing: wire_ns ≠ 0 = THE WIRE FEED DURING THE RUN
  (feed_send.py → the board's RTL → task_rx → SEG_BUF). The
  loopback runs decode into the AP counters (apdec 19-24), not
  SEG_BUF — the wire feed is the missing input. The next cycle =
  feed_send during the run + the persist → LBA 4008 with
  wire_ns ≠ 0 → THE B2 GATE CLOSES.
- **2026-12-28 — THE #MC MACHINE-CHECK: the ASPM/L1.2 root cause,
  the fix built, the board MCE-halted (physical power cycle needed).
  The chain: (1) the exit canary's nonce dated the media's LBA 4012
  as a STALE RELIC (bytes 14-22 = zeros) — no exit-time write has
  EVER verifiably committed; (2) the final raw-write persist (the
  receipt-only, one write at 4012, FUA + the clean shutdown)
  STILL didn't land; (3) the window-restart experiment (the full
  NVMe re-init at persist entry) produced **#MC — MACHINE-CHECK**
  during the re-init's write: the hardware itself reports the
  fatal error. THE ROOT CAUSE: **the NVMe's PCIe link enters L1.2
  (deep power-down) after ~10 minutes of light traffic** — the
  NIC's ASPM was cleared at boot, THE NVME'S NEVER WAS. The drive's
  DMA wake from L1.2 fails, the commit pipeline wedges (the fake
  status-0 completions, the data never on NAND), the DMA error
  machine-checks the CPU. THE FIX BUILT (0cd84887, NOT DEPLOYED —
  the board died first): nvme::aspm_off() clears the ASPM bits in
  the Link Control of the NVMe device and every root port/bridge —
  called at boot (before the smoke) and at the persist's entry.
  THE PREDICTION: with ASPM off, the link = L0 forever, the DMA
  = live, the exit writes = commit, the B2 gate closes on LBA
  4012's receipt. THE BOARD: MCE-halted — the M710q Tiny has no
  IPMI; the recovery = the PHYSICAL power cycle, then deploy
  0cd84887 (the /fast binary) and fire one cycle. THE OTHER
  SESSION WORK: the exit canary's nonce dating (the media's 4012
  = the stale relic, bytes 14-22 = zeros — no exit write ever
  verifiably committed); the receipt's 9-vs-8 off-by-ones ("OMPERSIST"
  = 9 bytes vs the 8-byte magic; "EXIT-OK\0\0" = 9 vs 8 — BOTH
  fixed; the magic = "OMPERSIST"[..8] = "OMPERSIS" — the readers
  updated); the fresh qid-2 persist path; shutdown_notify; the
  store fence; the NIC-DMA-off; the DATED canaries; the ctypes
  SMART/error-log/temperature readers; the serial+UDP listener
  discipline. THE COMMIT WINDOW (the beats stopped committing at
  tick ~566k ≈ 9.4 min = the L1.2 entry timer) = explained by the
  ASPM root cause.
- **2026-12-27 (day II) — the no-commit elimination matrix + the
  working evidence channels. The session ran ~15 instrumented cycles
  and ELIMINATED, with per-cycle evidence: (1) the volatile write
  cache (FUA on every write — still no commit), (2) the explicit
  NVMe Flush (status-0, no commit), (3) WCE-off via SET-FEATURES,
  (4) duplicate CIDs (unique CIDs everywhere), (5) the queue pair
  (a FRESH qid-2 pair created at persist entry via the healthy
  admin queue, virgin zeroed CQ, local cursors — still no commit),
  (6) the LBA range (part3's high LBAs, the gap 4001-4012 — the
  only commits EVER observed at exit are the exit canaries
  themselves), (7) pacing (100 ms between FUA writes), (8) APST
  (SET-FEATURES 0x0C disabled, status-0), (9) HMB (hmpre=0 — the
  256G SN720 has DRAM; the theory dead), (10) NIC DMA starvation
  (bus-master cleared on 5 Ethernet devices at persist entry).
  THE PROBES BUILT AND LEFT IN THE TREE: the DMA-truth probe (a
  poisoned page receiving the real GPT header proves reads move
  bytes — DMA IS REAL), CSTS at persist entry (RDY=1, no CFS),
  per-sector persist statuses (wr i=1 — completions status-0),
  the exit canary (raw inline submit — commits WHEN the panic
  doesn't fire), shutdown_notify (CC.SHN=01 + CSTS.SHST wait —
  SHST=complete achieved), the flush trace, the panic handler's
  payload+column printing. THE PANIC found and fixed: the exit
  canary's copy_from_slice off-by-one (14 vs 13 bytes) — the
  B6-stuck diag cascade was this panic (the formatted payload was
  invisible to the &str-only handler). THE DRIVE: SMART healthy
  (critical_warning=0, media_errors=0, 39C, percent_used=22%),
  error_log_entries=0, unsafe_shutdowns=186 (our surprise resets).
  THE UNRESOLVED CORE: exit-time writes complete status-0 and never
  reach NAND while init-time writes do; the drive reports zero
  errors. THE NEXT SESSION'S THREE LEVERS: (a) THE NETWORK CHANNEL
  — the exit canary commits, so the PCIe link and DMA work; the
  segment (4 KiB = 3 UDP packets) rides the proven beacon channel —
  bypass NVMe for B2 entirely; (b) THE SECOND DRIVE — swap in
  another NVMe (the hardware control for the SN720's exit-state
  behavior); (c) THE DATED CANARIES — unique nonce content per run
  (every canary so far = identical bytes = undated = unfalsifiable
  commits). ALSO FIXED THIS SESSION: the exit canary commits at
  LBA 4012 (raw, FUA), the serial collector discipline (the
  collector dies across cycles — check/restart before each fire),
  the SMART/error-log/temp ctypes readers (nvme_smart.py,
  nvme_errlog.py, nvme_temp.py — nvme-cli is broken on the board,
  libcrypto.so.4).
- **2026-12-27 — the breadcrumbs close the loopback question and
  open the scratch-location question**. The CMOS free-zone witnesses
  (0x40-0x48) report from the 04:48 cycle: the persist's diag = 0xB8
  (all sectors written AND verified — the persist RAN) and the count
  byte = 197 (ticks persisted!), BUT no receipts/segment at the
  part3-relative or the probed-absolute offsets — and the base
  breadcrumb reads 53296 while the sysfs says part3 starts at
  495923816. THE SPLIT: the loopback fix (the igb 0x4140) WORKED —
  the window filled and the ticks persisted; the GPT scratch scan
  disagrees with the sysfs partition start post-power-cycle, so the
  writes landed at an unknown (possibly wrong) location — a whole-
  disk receipt search (the OMPERSIST/OMTICK/OMNVMEOK magics) is
  running to find where. THE NEXT SESSION: (1) locate the receipts
  (the search result or the targeted re-read), (2) fix the GPT scan's
  partition match (the name compare against the ACTUAL table — the
  UTF-16LE walk may read a stale/failing table post-power-cycle, or
  the scan should verify the partition GUID/type), (3) the B2 gate
  verdict = the first record's wire_ns ≠ 0 with the provenance bit,
  read straight from wherever the receipts land. THE SERIAL: the
  garble = EMI (the switching-noise fingerprint — the 4-byte periodic
  signature identical at both capture bauds, the idle line silent,
  the Linux console clean) — the shielded-cable/ferrite fix is
  physical; the CMOS breadcrumbs (0x40-0x48) + the scratch receipts
  are the evidence channels that work.
- **2026-12-19 (night II) — the wire-true stamp in the measurement
  path (tranche 4's core gate) + the TX MAC-level gate closed**: the
  first frame's wirelat reads 4,200 ns — the chip's OWN reception
  timestamp (RXSTMP via TSYNCRXCTL all-packet mode, SYSTIM domain)
  mapped onto the TSC through the window's drift-corrected linear
  pair. The latency story is now three measured tiers: wire→consumed
  ~4.2 µs (hardware-stamped), consumed→traded ~37 µs (the AP-dispatch
  decode) or 1.6 µs (inline). The TX MAC-level gate closed: TDH
  advances and the descriptor status carries NO error bits
  (`tdh=1 st=1`) — the chip fetched and transmitted. The wire-DELIVERY
  proof stays open with the hairpin discovery: the switch never
  returns a frame to its originating port (the self-loopback
  instrument is structurally impossible — the echo's vantage must be a
  peer: the RTL8168's ring fills pre-witness and the AP path drops
  unlearned sources; the remaining instruments are a peer-side sniffer
  or the RTL ring drained early). The clock enable moved into
  `rxstamp_arm` (the stamps counted nothing while SYSTIM was frozen —
  s_open == s_close == 0, measured).
- **2026-12-19 (night) — tranche 3's driver gate + tranche 4's first
  gate + the first proof slice**: the TX path transmits (`DD PASS`
  across three runs — the chip processes the descriptor; the wire-level
  echo proof is still open, three vantage/mechanism theories
  eliminated: the UDP checksum, the source MAC, the self-loopback
  vantage — the next instrument is TDH advancement + the descriptor's
  full status byte). SYSTIM is live: TSAUXC bit 31 disables the count
  at reset (igb clears it; measured static at 0) and the SYSTIMR read
  latches the pair — the clock runs at ~2,500 ppm drift vs the
  PIT-calibrated TSC, recorded across runs (the PTP servo tranche
  resolves it against the GM). The proof debt's first slice is PAID:
  the RX-ring consume model in `proofs/Proofs.lean` — in-order
  consumption, the one-slot consume step, the wrap convention never
  writes the disarm value, the kick alternation keeps the armed window
  non-empty — all four machine-checked, `lake build` green on
  hosting01, axioms clean (propext/Quot.sound only, no sorryAx; two
  real failures fixed en route: the ModEq import and the
  `Nat.mod_add_mod` name).
- **2026-12-19 (late) — tranche 1 closed, tranche 2's power-management
  theories eliminated**: the TSC calibration now runs before the feed
  window — every data-plane frame gets a wire-to-trade stamp (n=512,
  was n=8 of 509). The latency MODEL is measured: the AP-dispatch
  decode path costs ~37 µs/frame typical (the early window's average),
  the inline path 1647 ns — the decode path choice dominates by ~22×,
  so the pipeline-liveness redesign and the SYSTIM hardware stamps
  gate any honest HFT-grade number (the MAX of 2.5 s is the late
  window's stopped-pipeline handshake timeout, not wire latency). The
  root-port starvation investigation eliminated BOTH power-management
  mechanisms: the starvation survives the LnkCtl ASPM clear AND the
  LNKCTL2 L1.1/L1.2 substate clear, both ends cleared, reproduced
  (late=3 of 501 twice). Remaining suspects: the root port's VC/TC
  arbitration, the NVMe's burst behavior starving descriptor/DMAC
  requests, or root-port credit logic — the next instrument is a DMA
  latency probe with the NVMe quiesced vs loaded, then the VC
  arbitration config.
- **2026-12-19 (late) — the feed demo on real ingress (tranche 3, gate
  closed)**: 501 frames captured through the I340's own RX ring in a
  5-second window (the sender's full 100 fps — zero drops), decoded as
  valid SBE ticks ACROSS THE APs (`apdec=508,490,509`), 508 strategy
  trades fired, ticks persisted to the scratch partition. The demux+
  decode body is shared between both pollers (`feed_handle`); the
  window polls inline on the boot thread. Six instrument rounds, each
  named by evidence: (1) the BSP task table was `Scheduler<5>` with six
  tasks — the swallowed spawn Err left the poller dark; (2) the PIT
  dispatch is confined to the witness window (`blink=609` proved it) —
  the run is CLI'd after the AP bring-up, so the ISR-context poller
  never drained; (3) an RDT write storm from ISR context wedged the
  82580's CSR space once (the PIT froze mid-run) — the poller runs
  inline now; (4) `RDT=0` means NOTHING ARMED in raw-register terms —
  tail 0 writes as `RX_DESCS`, and the kick ALTERNATES `RX_DESCS`/
  `RX_DESCS-1` because same-value writes are no-ops (one descriptor
  per window, measured); (5) RXDCTL in cache-line units is
  unsatisfiable at a 128-byte ring and WTHRESH=4 held the descriptor
  write-backs hostage (3 of 7 frames had DD) — GRAN=1, P=1/H=1/W=0;
  (6) the I340's DMA starves after the NVMe smoke hammers the shared
  root port — the feed window runs right after the gate window,
  before the NVMe (the root-port arbitration investigation is the
  follow-up). Follow-ups: the TSC calibration must run before the
  window for I340-path latency numbers (the 1647 ns avg / 1934 ns max
  samples recorded are the witness-path frames); the hardware-stamp
  column (the 82580's SYSTIM) replaces the poll-relative stamps in
  the latency tranche.
- **2026-12-19 — first packets received on the data-plane NIC (NIC
  tranche, gate 2 closed)**: the unikernel's own RX ring on the I340
  delivered 37 frames in a 4-second window on the M710q (`rx total=25h,
  RDH cycling`, first frame: broadcast IPv4, 72 B, EOP, err=0), with
  the legacy 16-byte descriptors from `omniosk::i340_desc` (the
  host-tested format) working on silicon first pass. Four real
  instrument rounds, each caught by the evidence ladder: (1) the RX
  queue block is the igb-family `0x28xx` layout — the 8254x-era
  `0x10xx` offsets aliased unrelated registers (RDH read garbage;
  validated against igb's live register dump on the same port); (2)
  `SRRCTL.BSIZEPACKET` is bits [6:0] in 1 KB units (datasheet 7.10.2)
  — writing `0x40008000` put 1s in reserved bits and left the field 0;
  (3) RCTL.EN is bit 1 — three cycles ran with RXEN=0 (RDH frozen)
  before the bit was checked against igb's live RCTL; (4) the
  "RXPBS=0" red herring: PBS at 0x1008 reads 0 on this chip while igb
  receives fine — the knob is SRRCTL per queue, and IRPBS (0x2404, RO,
  EEPROM) 0x0 = the documented 36 KB default. RXDCTL uses igb's proven
  `0x02040808`. Next: the feed demo on real ingress (tranche 3) — the
  sender aims at the I340, the decode pipeline consumes frames from
  THIS ring.
- **P2 exit criteria demonstrated**: the native smoke passes on the M710q
  (NVMe, NIC, timer, task, sleep, ring, persist, `cpus=4 aps=3`), the
  boot path is no-menu and self-healing.
- **S1 (SMP safety)**: partially done. The APs run per-CPU cooperative
  schedulers and the multi-core SBE decode pipeline (24/24 frames,
  gate-asserted). The per-AP LAPIC timer is PARKED: AP interrupts wedge
  the boot even with register-preserving ISRs, a spurious gate, and
  memory-only AP fault containment. It needs a dedicated design session
  with the screen as instrument.
- **S7 (feed demo multi-core)**: the decode pipeline landed early.
- **S19-S20 (K6)**: ahead of plan. `reg_block!`, `port_block!`,
  `omni-dsl` (parse -> IR), the Rust backend (driver-carried on silicon),
  and the RTL backend (verilator-linted). The RTL8168 control path is
  DSL-generated.
- **S21 (K3)**: order-lifecycle model + oracle, dedupe/collar/rate
  theorems landed.
- **HFT line (ADR-0024/0025/0026)**: the `omni-order` gateway is
  complete software-side; the i210 card is the next purchase gate.
- **CI**: the estate audit remediated (timeouts across 8 workflows,
  pinned cache, 0 real findings).

Re-plan note: the perap timer moves behind the K6 co-simulation and the
i210 work until it gets its instrumented session.

# Year 1 - "Prove the core on one board" (S1-S26)

Year-1 theme: the microcore becomes genuinely multi-core and the first
FPGA beachhead lands. The HFT seed grows into a working paper-trading
system.

## Quarter 1 (S1-S6)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S1 | SMP safety: the serial-safe AP design (register-preserving AP ISRs, memory-only AP fault gate, AP heartbeat). The APs run the per-CPU scheduler with the LAPIC timer armed. | hardware: `perap>0` in the RX line, no wedge, board returns | K4 |
| S2 | Per-CPU data structures (per-CPU GDT/TSS, stack registry, `current()` via GS or LAPIC id). | QEMU gate + hardware smoke | K4 |
| S3 | Kernel work stealing over `omni-task::SmpScheduler` (locked run queues; proptests in the workspace, integration on hardware). | QEMU `-smp 4` gate asserts AP dispatch | K4 |
| S4 | HFT: the i210 driver, part 1 - BAR map, init, PHY link, Rx/Tx descriptor rings, poll-mode Rx. (Hardware: the i210 card.) | loopback Rx on hardware | K2, hft |
| S5 | HFT: the i210 driver, part 2 - hardware timestamps (SYSTIM read API, Tx stamp retrieval), the tick store's hardware-stamp column. | stamped ingress measured vs TSC | K2, hft |
| S6 | Stabilization: gates, ledger, docs; the quarter retro. | all gates green | - |

## Quarter 2 (S7-S12)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S7 | The feed demo across cores: SBE decode distributed over the AP run queues; tick-store invariants (521/530) hold under concurrency. | 4-core decode run, invariants green | K4, hft |
| S8 | Order entry live-sim: the gateway wired to the venue simulator over real sockets on the board; gate decisions logged to the tick store. | paper-trading session, full gate matrix | hft |
| S9 | PTP: 1588 servo against the i210 PHC, linuxptp as the LAN grandmaster reference. | sync within +/-1 us over a 1 h soak | hft |
| S10 | GPU compute rung 1 (ADR-0021): the iGPU GOP display rung is done; now the first driverless compute smoke on the Intel iGPU (instruction ring, one shader). | a compute smoke renders/prints on the iGPU | gfx |
| S11 | K2: the DPDK-style bypass spike (userspace first): poll-mode packet capture on the i210 at line rate. | measured pps + zero-copy buffer proof | K2 |
| S12 | Stabilization. | all gates green | - |

## Quarter 3 (S13-S18) - the FPGA beachhead

*Hardware gate: one FPGA dev board (Lattice ECP5 or Xilinx Artix-7,
~£150-300).*

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S13 | FPGA bring-up: toolchain (open-source Yosys/nextpnr for ECP5), blink, UART echo. | a bitstream that echoes on the board's serial | K5 |
| S14 | K5: the cut-through parser, v0 - Ethernet/IP/UDP header parse in RTL/pipeline form, simulated + synthesized. | RTL sim testbench + a waveform capture | K5 |
| S15 | K5: the parser on silicon - feed the i210's MAC with a mirror tap into the FPGA. | parsed frames from the live NIC | K5, hft |
| S16 | K1/K5: the DMA ring descriptor format shared between software and RTL (one spec, two implementations). | the same descriptor consumed by both | K1, K5 |
| S17 | The tick store on the FPGA path: timestamped parsed frames land in the kernel's tick store. | end-to-end feed -> tick store | hft, K5 |
| S18 | Stabilization. | all gates green | - |

## Quarter 4 (S19-S26)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S19 | K6: the DSL first rung - the proc-macro DSL for zero-bypass descriptors (a real syntax over the register model). | a macro-generated descriptor used in the kernel | K6 |
| S20 | K6: the DSL -> codegen for one target (the i210 register block generated from the DSL). | generated driver compiles + runs | K6 |
| S21 | K3: the microcore refinement proof, part 1 - the boot path's model in Lean (requests answered, heap invariants). | `lake build` with #print axioms | K3 |
| S22 | K3: the refinement test oracle executing the Lean model against the Rust (the refinement.rs pattern for the kernel). | oracle green | K3 |
| S23 | Order entry: the drop-copy consumer + session reconnect/replay over the real simulator. | a forced-disconnect session recovers with no lost ack | hft |
| S24 | The GPU compute rung 2: a second shader + memory upload/download on the iGPU. | a measured kernel on the iGPU | gfx |
| S25 | The feed demo: multi-core + i210 + FPGA tap in one run. | the full data plane on one board | hft, K4, K5 |
| S26 | Stabilization + the year retro: re-plan year 2 from measurements. | all gates green | - |

**Year-1 exit:** one board runs the full data plane (feed -> parse -> tick store) with SMP, a production NIC, PTP, an FPGA tap, and a paper-trading order path; the microcore's boot path has a Lean model with an executing oracle.

---

# Year 2 - "The verified microkernel core" (S27-S52)

Theme: P3's core. The refinement proof moves from the boot path to
scheduling and memory; the language grows a real compiler; the HFT
stack gets alpha and execution depth.

## Quarter 5 (S27-S32)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S27 | Scheduler invariants in Lean (no starvation, bounded latency) + the Rust oracle. | `lake build`, no sorryAx | K3, K4 |
| S28 | Memory: the page allocator's refinement proof (model equivalence, already proptest-backed, now Lean). | proof + oracle | K3 |
| S29 | The capability system on the microcore: `omni-cap` tokens enforced in the kernel's MMIO path (zero-bypass). | a capability-checked driver access | K1 |
| S30 | Proof-carrying boot, v0: the boot image embeds the proof manifest; the loader checks it. | a boot refused without its manifest | K3 |
| S31 | HFT: alpha pipeline v0 - a signal over the tick store (deterministic, replayed). | backtest replay == live replay | hft |
| S32 | Stabilization. | all gates green | - |

## Quarter 6 (S33-S38)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S33 | K6: the compiler, v1 - the DSL lowers to the IR, the IR to x86 asm. | round-trip: DSL -> asm -> the running kernel | K6 |
| S34 | K6: the IR verifier (typed, no-bypass) in Lean? (or a Rust checker first, proved later). | a rejected malformed program | K6, K3 |
| S35 | The FPGA: the limit-order book, v0 in RTL (price-time priority, one symbol). | LOB sim matching the software LOB | K5, hft |
| S36 | The LOB software oracle (the tick-store-backed reference) for S35's RTL. | identical outputs on the same feed | hft |
| S37 | The GPU: the tensor compute rung (driverless matmul on the iGPU). | a measured matmul vs CPU | ml, gfx |
| S38 | Stabilization. | - | - |

## Quarter 7 (S39-S44)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S39 | Consensus/ACID proofs begin: the tick store's append invariants in Lean (LIV sequencing formalized). | proof + oracle | K3, db |
| S40 | The tick store on CXL/pmem semantics (emulated first): byte-addressable persistence path. | a pmem-backed store passes the format suite | store |
| S41 | HFT: execution strategy v0 - TWAP over the simulator with the risk gates live. | a full TWAP session, gates enforced | hft |
| S42 | The order gateway on the FPGA: risk gates in RTL? (a feasibility spike: the kill switch in hardware). | a measured kill-switch latency | hft, K5 |
| S43 | PTP disciplined TSC -> PHC mapping, logged per run. | drift report over a soak | hft |
| S44 | Stabilization. | - | - |

## Quarter 8 (S45-S52)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S45 | The microkernel's IPC primitive (the SASOS-enclave seed): a proved message ring. | proof + hardware smoke | K1, K4 |
| S46 | Zero-trust runtime: the boot measurement + attestation chain (measured boot with a TPM2 if present). | an attested boot log | sec |
| S47 | The GPU display rung 2: compositor-free scanout from the GOP (windowed viewports). | the panel draws a live surface | gfx, ui |
| S48 | The HFT UI: the operator surface - the tick store's live memory view in the kernel's own REPL. | the REPL shows live ticks on the board | ui, hft |
| S49 | The language's first library: zero-bypass drivers written in the DSL (the UART as the proof). | the UART driver from DSL | K6 |
| S50 | The DMA threat model in the kernel: IOMMU-less containment (bounce buffers, capability-limited DMA). | a hostile device cannot write outside its grant | sec |
| S51 | Year-2 capstone: the verified core demo - boot, schedule, allocate, IPC - each under its proof manifest. | one hardware run, all manifests checked | K3, K4 |
| S52 | Stabilization + year retro. | - | - |

**Year-2 exit:** the microkernel core (boot, schedule, alloc, IPC, MMIO) is Lean-modeled with executing oracles; the language compiles to the kernel; the FPGA runs a LOB; the trading stack has alpha + execution + the operator UI.

---

# Year 3 - "Language v1 and the proof-carrying system" (S53-S78)

Theme: P3's second half. The DSL becomes a language users write drivers
in; the proof gate covers the whole kernel surface; the HFT stack goes
toward production latency.

## Quarter 9 (S53-S58)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S53 | Language v1: modules, types, the driver model; the compiler's error messages. | 3 drivers written in it | K6 |
| S54 | The RTL backend of the language: one IR -> Verilog for a ring. | the generated RTL matches the software ring | K6, K5 |
| S55 | The LOB on FPGA v1: multi-symbol, the book's memory budget measured. | line-rate one symbol, correct multi-symbol | K5, hft |
| S56 | HFT: the production venue adapter (FIX session against a real certified simulator, e.g., a broker's UAT). | a certified-sim session | hft |
| S57 | The CXL phase-2: emulated CXL via QEMU + the store's fabric path. | the store runs on the emulated fabric | store |
| S58 | Stabilization. | - | - |

## Quarter 10 (S59-S64)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S59 | The proof-carrying boot v1: the entire boot path's proof in the image, verified by an independent checker. | an independent checker passes | K3 |
| S60 | The microkernel's scheduler proof: the full refinement (model -> Rust -> asm) for the context switch. | the switch's refinement theorem | K3, K4 |
| S61 | The kernel's panic-freedom audit: every failure path returns. | a static audit + the gate | K4 |
| S62 | The GPU compute rung 3: the tensor engine pipeline on the iGPU (a small model inference). | inference on the iGPU, measured | ml |
| S63 | The ML pillar: real-time online RL on the microcore (the bandit over execution parameters). | the RL loop adjusts a live TWAP | ml, hft |
| S64 | Stabilization. | - | - |

## Quarter 11 (S65-S70)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S65 | The FPGA: the full packet engine (parser + LOB + risk in one bitstream). | one bitstream, the full path | K5, hft |
| S66 | The software/RTL co-synthesis loop: the same spec generates both, the diff is proved. | a co-synthesized component | K5 |
| S67 | HFT: the multi-venue router (best execution across 2 sim venues). | the router's decisions logged + proved bounds | hft |
| S68 | The PTP failover (grandmaster loss -> holdover measured). | holdover drift over 1 h | hft |
| S69 | The security pillar: post-quantum signatures for the boot chain (a hybrid scheme). | an attested PQ boot | sec |
| S70 | Stabilization. | - | - |

## Quarter 12 (S71-S78)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S71 | The display engine: direct scanout from the tick store (zero-copy visualization). | the panel shows live ticks | gfx, hft |
| S72 | The input physics rung: sub-ms feedback on the board's keyboard/mouse. | a measured input latency | ui |
| S73 | The REPL as the operator's math surface: live expressions over memory. | a session transcript | ui |
| S74 | HFT: the risk engine's regulatory report (the audit trail from gate decisions). | a regulator-format report from the tick store | hft |
| S75 | The tick store's ZNS path: zoned NVMe writes. | a ZNS-backed store | store |
| S76 | The database pillar: the query engine over the tick store (relational algebra on silicon path seeded). | a SQL-like query on live ticks | db |
| S77 | Year-3 capstone: the self-hosted language - the kernel's UART driver proven from source in the DSL. | the driver's proof in the manifest | K6, K3 |
| S78 | Stabilization + year retro. | - | - |

**Year-3 exit:** language v1 with an RTL backend; the proof gate covers the kernel core; the FPGA runs the full packet engine; multi-venue routing + regulatory reporting exist.

---

# Year 4 - "The integrated system" (S79-S104)

Theme: P3 exit -> P4 entry. The pieces become one system: the
heterogeneous scheduler, the CXL fabric, the full trading stack on the
board, and the GPU/FPGA/CPU zero-copy wires.

## Quarter 13 (S79-S84)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S79 | The heterogeneous scheduler: CPU + GPU + FPGA peers under one scheduler. | a workload migrated across all three | K4, area |
| S80 | The zero-copy CPU<->GPU<->FPGA wire protocol (Pillar XIX): one descriptor, three consumers. | the same buffer read by all three | K5 |
| S81 | HFT: the consolidated tape (all venues -> one tick store). | the tape's consistency invariant | hft |
| S82 | The CXL memory pool: the store's data on a pooled segment (emulated). | the store survives a consumer restart | store |
| S83 | The GPU: the driverless shader pipeline v2 (compute + display in one queue). | a live visual trading surface | gfx |
| S84 | Stabilization. | - | - |

## Quarter 14 (S85-S90)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S85 | The SASOS-enclave runtime: the process model (enclaves over one address space). | two enclaves isolated by caps | K4 |
| S86 | The enclave's IPC + shared tick store. | a cross-enclave feed | K1, K4 |
| S87 | HFT: the full production paper-trading stack on the board (feed -> alpha -> risk -> router -> sim venue). | a 24 h paper session | hft |
| S88 | The FPGA LOB v2 with cancel/replace at line rate. | measured throughput | K5, hft |
| S89 | The power/jitter pillar: the jitter budget measured end-to-end (p50/p99/p99.9). | the latency report | area, hft |
| S90 | Stabilization. | - | - |

## Quarter 15 (S91-S96)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S91 | The GPU tensor engine: the transformer kernel (driverless) on the iGPU. | a token/sec measure | ml, gfx |
| S92 | Real-time RL v2: the online learner over the execution policy, proven bounds on the update. | a proved regret bound + live run | ml, hft |
| S93 | The neural network robustness proof (a small policy net, interval proofs). | a certified policy | ml, K3 |
| S94 | The store's PIM seed: in-memory transforms (a scan pushed to the memory controller model). | the transform off the CPU | ml, store |
| S95 | The parser's cut-through engine at wire speed on the FPGA (40 GbE if the board allows). | line rate measured | K5, hft |
| S96 | Stabilization. | - | - |

## Quarter 16 (S97-S104)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S97 | The interconnect's DMA threat model on the FPGA path (containment proved). | a hostile DMA test | sec |
| S98 | The attestation chain across CPU+FPGA (measured + attested). | one attested heterogeneous boot | sec |
| S99 | The zero-trust runtime's self-healing: a wedge resets and resumes (the WDT design, general) | an injected hang recovers | sec, K4 |
| S100 | HFT: the execution algorithms v2 (VWAP/POV) with the RL policy. | the strategy report | hft |
| S101 | The CXL phase-3: pooled memory across two machines (emulated). | a cross-machine store | store |
| S102 | The GPU display engine v3: the windowing on direct scanout. | the operator's multi-window surface | gfx, ui |
| S103 | Year-4 capstone: the integrated heterogeneous demo - CPU+GPU+FPGA+CXL+the trading stack in one boot. | one boot log, every subsystem | all |
| S104 | Stabilization + year retro. | - | - |

**Year-4 exit:** the heterogeneous stack is real on one board: the scheduler spans CPU/GPU/FPGA, the zero-copy wires work, the enclave runtime isolates, and the full paper-trading stack runs 24 h.

---

# Year 5 - "The stack that ships" (S105-S130)

Theme: P4. From "it runs" to "it is the trading system": production hardening,
the second board, the operator's daily driver, and the formal release.

## Quarter 17 (S105-S110)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S105 | The production hardening pass: every TODO in the HFT stack triaged. | a zero-TODO report | hft |
| S106 | The second-board bring-up (the fleet): the same image on hosting01-class hardware. | two boards, one image | fleet |
| S107 | The OTA path for the kernel (the existing OTA gate extended to the board). | a remote update, verified | fleet |
| S108 | HFT: live-market certification prep (the venue's conformance suite). | conformance green | hft |
| S109 | The monitoring stack: the board's metrics into the operator's dashboards. | live dashboards | fleet |
| S110 | Stabilization. | - | - |

## Quarter 18 (S111-S116)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S111 | The language's standard library v1 (the driver model complete). | the library docs built | K6 |
| S112 | The compiler's RTL backend v2 (the LOB from the language). | the bitstream from source | K6, K5 |
| S113 | The proof gate for the whole workspace (`cargo kani` + Lean + the refinement oracles in CI). | one CI gate to rule them | K3 |
| S114 | HFT: the live venue pilot (a minimal order in a real venue's UAT). | one order, end to end | hft |
| S115 | The security review: the threat model executed (red-team the board). | the findings triaged | sec |
| S116 | Stabilization. | - | - |

## Quarter 19 (S117-S122)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S117 | The operator's daily driver: the board replaces the dev workflow parts that are ready. | a week of daily use | ui |
| S118 | The documentation release: the architecture book from the corpus. | published | docs |
| S119 | The GPU compute tranche v3 (the small model fine-tune on the iGPU). | a fine-tune, measured | ml |
| S120 | The FPGA's second role: the crypto offload (the PQ signatures in hardware). | the boot chain accelerated | K5, sec |
| S121 | HFT: the production risk engine review (the gates against the regulatory matrix). | the compliance matrix | hft |
| S122 | Stabilization. | - | - |

## Quarter 20 (S123-S130)

| Sprint | Goal | Gate | Tags |
|---|---|---|---|
| S123 | The five-year formal release: the kernel's release proofs regenerated + archived. | the release manifest | K3 |
| S124 | The language's release v1.0. | the release notes | K6 |
| S125 | The HFT stack's release candidate (paper + UAT). | the RC validation report | hft |
| S126 | The fleet's golden image (the whole estate on the new stack). | fleet rollout | fleet |
| S127 | The retrospective against the 10-year corpus: what moved, what did not. | the re-baselined corpus | docs |
| S128 | The next five years' plan (the second sprint roadmap). | published | docs |
| S129-S130 | Stabilization + the release party. | all gates green | - |

**Year-5 exit:** the kernel, language, and trading stack are released at 1.0; the fleet runs it; the corpus is re-baselined for the next five years.

---

## Re-plan triggers (any of these re-plans the roadmap)

- A keystone proof fails or is found unsound (K1/K3/K4).
- A hardware dependency slips > 1 quarter (FPGA board, i210, GPU access).
- A measured latency misses the HFT budget by > 2x (re-scope the revenue line).
- The operator's available time changes materially.
- A better external primitive lands in the estate (dogfood-first: adopt, extend).

## What is honestly NOT promised in five years

- All 1,250 breakthroughs (the corpus is a 10-year arc).
- Physical silicon tape-outs (explicitly cut in ADR-0009).
- Vendor-ISA GPU stacks beyond what documented ISAs allow.
- Perfect first-sprint accuracy: every quarter boundary re-plans from measurements.
