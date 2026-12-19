# ADR-0038: Managed switch for the data-plane bench (the storm-control decision)

## Status

Accepted (2026-12-20)

## Context

The feed-ingress tranches (2026-12-19/20) exposed the bench network as
the program's rate-limiter: the ASUS-class router's built-in switch
trips broadcast storm control after ~35-75 s of sustained 100 fps
traffic, locks out for HOURS (suppressing even ARP — a 594-frame
unicast burst delivered 0 because the operator's ARP requests
themselves are broadcasts), and the lockout appears to refresh on
suppressed traffic. Fourteen hardware cycles were spent separating
the switch's behavior from the chip's; every kernel-side gate closed,
every wire-dependent verdict was confounded.

The calibration (2026-12-20): on a fresh LAN, 100 fps sustained ×
60 s delivered 6,000/6,000 frames. The trip is cumulative over
minutes-to-hours, not rate-based. The operating rule (bursts ≤ 90 s,
≥ 10 minutes between runs, absolute silence on recovery) makes single
runs safe but makes repeated wire experiments a lottery.

## Decision

1. **Acquire a small managed switch** (GS108E/UniFi Lite class, ~£40)
   for the data-plane bench. The feed port (the I340's fn3) and the
   peer ports get: broadcast/multicast storm control DISABLED, IGMP
   snooping set explicitly (either on with a known querier, or off —
   decided at setup and recorded here).
2. **Until the switch is deployed**, the wire experiments run under
   the operating rule (ADR-0037 + the roadmap): bursts ≤ 90 s, ≥ 10
   min between runs, the fn3 chatter verified by the board-side
   AF_PACKET sniffer before any live fire.
3. The bench topology records the switch's model, firmware, and the
   port map in the fleet docs (the homelab-network skill's scope).

## Consequences

- The wire-dependent tranches (tranche 2's verdict, the TX wire
  delivery proof) stop being a lottery: with storm control off on the
  feed port, 100 fps sustained flows indefinitely.
- The demo/production distinction stays honest: the bench is the
  homelab network; the production claim references the managed-switch
  topology, not the consumer router.
- The IGMP-join builder (the kernel TX path) remains useful for the
  snooping-on topologies and stands as the production RX-path's
  membership mechanism.
- The unicast-with-stale-ARP fallback (documented in the roadmap)
  remains the zero-infrastructure alternative for one-off tests.
