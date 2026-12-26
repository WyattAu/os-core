# ADR-0039: the tick record carries the wire-true silicon stamp

## Status

Accepted (2026-12-26)

## Context

The omni-tick record (ADR-0017) fixed the tick at 32 bytes: the
exchange timestamp (`ts_ns` — the sender's software clock), the
instrument, the flags, and the two prices. The hardware tranche then
proved a second, independent time source on the I340: the RXSTMP/H
latch (the SYSTIM domain), which timestamps every received frame in
silicon at the wire. Two domains, two truths: the exchange says when
it sent; the NIC says when the wire delivered. The latency tranche
(the wirelat instrument) needs BOTH persisted per record — the
software-only store cannot answer "how much of the latency was the
wire".

## Decision

The tick record grows 32 → 48 bytes (FORMAT_VERSION 2 → 3):

| offset | field | notes |
|---|---|---|
| 0..8 | `ts_ns` | unchanged (the exchange stamp) |
| 8..12 | `instrument` | unchanged |
| 12..16 | `flags` | unchanged |
| 16..24 | `bid_px` | unchanged |
| 24..32 | `ask_px` | unchanged |
| 32..40 | `wire_ns` | the RXSTMP latch at the consume (the SYSTIM domain); 0 = unstamped |
| 40..44 | `stamp_flags` | bit 0 = a live silicon latch; the rest reserved |
| 44..48 | `rsvd` | 0 on the wire |

The segment header already carries the record size and the format
version, so the older readers fail the open cleanly and the newer
ones size the records from the header. The v2 segments (32 B) are
rejected on open and the segment re-initializes fresh — the persisted
stores are per-run smoke artifacts, not archives.

The kernel stamps at the consume: the poller processes one frame per
window (measured), so the RXSTMP latch read in the decode path pairs
with that frame. `ts_ns` keeps the exchange meaning — the wire stamp
does NOT overwrite it.

## Consequences

- The store answers the wire-vs-exchange latency per record without
  the serial: the CachyOS scratch dump shows `wire_ns != 0` with the
  provenance bit set when the I340 path is live.
- The record cost rises 50% (the segment holds fewer ticks in the
  4 KiB page — ~80 vs ~120); acceptable for the smoke stores.
- The kani harnesses run over the actual encode/decode, so the
  format invariants carry to v3 unchanged.
- The SYSTIM domain is monotonic but not the epoch — cross-domain
  math (the wirelat map) stays out of the store; the raw latch value
  is the truth that persists.
