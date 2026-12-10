# ADR-0025: Order entry tranche — FIX/OUCH behind one gateway seam with pre-trade risk gates

## Status

Accepted (2026-12-10) — HFT-lens adjustment: order entry is an
explicit tranche, not an emergent property of the data plane.

## Context

The kernel side of the trading path is measured: tick-to-trade
119–213 ns (persist + read-back proven on hardware). What does not
exist yet is the outbound half: protocol encoding, session state, and
the pre-trade risk gates that make the path production-legal. The
existing estate provides the inbound plan: the tick store
(ADR-0017/0018), LIV sequencing, lock-free tick log (521), monotonic
invariant (530).

## Decision

1. **One gateway seam, two encodings.** FIX 4.2 (compatibility, admin,
   drop-copy) and OUCH (binary venue protocol, latency path) both sit
   behind a single order-gateway interface: `submit(intent) ->
   gate -> encode -> wire`. Venue encoding is a leaf, not a branch —
   switching venues never touches the gates.
2. **Risk gates execute BEFORE the wire write, in this order**:
   price collar (max deviation from the reference), quantity cap
   (fat finger), notional cap, order-rate throttle, self-trade
   prevention, clOrdID dedupe (idempotent resubmit), then the kill
   switch check. Any gate breach rejects the intent without touching
   the wire and logs the decision to the tick store — gate decisions
   are as traceable as ticks (per the LIV sequencing rule).
3. **Session layer is data-plane, not kernel core.** Heartbeats,
   sequence-number gap handling, resend/poss-dup follow the ADR-0017
   server-task seam. The kernel core never parses FIX.
4. **Latency budget**: encode + all gates < 1 µs kernel-side
   (measured on landing; tick-to-trade's 119–213 ns is the floor to
   protect). The gate matrix runs before any venue test.
5. **Test-first**: the gate matrix is a QEMU-gate fixture (breach
   cases: each gate individually, the kill switch, resubmit dedupe);
   the venue side starts with a simulator, never a live venue, until
   the full matrix passes.

## Consequences

- No new hardware required — this tranche proceeds on the existing
  board (loopback/second NIC via ADR-0024 when it lands) and in QEMU.
- The gates' reject path is on the hot path's cold branch; the accept
  path pays one branch per gate — measured, not assumed, on landing.
- Live-venue work requires the kill switch proven in hardware first
  (the iTCO WDT gives the box-level backstop; the gateway kill switch
  is the order-level one).
