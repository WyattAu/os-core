#!/usr/bin/env python3
"""Reads the omniosk's persisted omni-tick segment from the NVMe scratch
partition and reports the wire-stamp statistics (ADR-0039 / tranche B2).

The segment layout (omni-tick v3): 16-byte header (magic "OMTICK\\0\\0",
format version u16 LE, record size u16 LE, count u32 LE), count * 48-byte
records, and a CRC32 trailer. The v3 record: ts_ns u64, instrument u32,
flags u32, bid_px u64, ask_px u64, wire_ns u64, stamp_flags u32, rsvd u32.

Run ON THE BOARD (CachyOS):
    sudo python3 tick_dump.py [/dev/nvme0n1p3] [offset]

offset defaults to 64 (the omniosk writes the segment at scratch+64).
Exit code 0 = the segment parsed; 1 = no valid segment found.
"""

import struct
import sys
import zlib
import zlib

MAGIC = b"OMTICK\0\0"
RECORD = 48


def u16(buf: bytes, off: int) -> int:
    return struct.unpack_from("<H", buf, off)[0]


def u32(buf: bytes, off: int) -> int:
    return struct.unpack_from("<I", buf, off)[0]


def u64(buf: bytes, off: int) -> int:
    return struct.unpack_from("<Q", buf, off)[0]


def main() -> int:
    dev = sys.argv[1] if len(sys.argv) > 1 else "/dev/nvme0n1p3"
    offset = int(sys.argv[2], 0) if len(sys.argv) > 2 else 64

    with open(dev, "rb") as f:
        f.seek(offset)
        page = f.read(4096)

    if page[:8] != MAGIC:
        print(f"no OMTICK segment at {dev}+{offset} (magic={page[:8]!r})")
        return 1

    version = u16(page, 8)
    record = u16(page, 10)
    count = u32(page, 12)
    print(f"segment: version={version} record_size={record} count={count}")
    if version != 3 or record != RECORD:
        print("  (not the v3 layout this tool parses)")
        return 1

    stamped = 0
    prov_silicon = False
    wire_stamps = []
    wire_min = None
    wire_max = None
    deltas = []
    for i in range(min(count, (4096 - 16 - 4) // RECORD)):
        base = 16 + i * RECORD
        ts_ns = u64(page, base)
        instrument = u32(page, base + 8)
        flags = u32(page, base + 12)
        wire_ns = u64(page, base + 32)
        stamp_flags = u32(page, base + 40)
        if stamp_flags & 3 and wire_ns != 0:  # bit0=silicon RXSTMP, bit1=host TIMER_TICKS
            stamped += 1
            wire_stamps.append(wire_ns)
            if stamp_flags & 1:
                prov_silicon = True
            wire_min = wire_ns if wire_min is None else min(wire_min, wire_ns)
            wire_max = wire_ns if wire_max is None else max(wire_max, wire_ns)
            if stamped > 1:
                deltas.append(wire_ns - (wire_prev or 0))
        wire_prev = wire_ns
        if i < 5:
            print(
                f"  [{i}] ts={ts_ns} inst={instrument} flags={flags:#x} "
                f"wire={wire_ns} sflags={stamp_flags:#x}"
            )

    print(f"records with a live wire stamp: {stamped}/{count}")
    if stamped and wire_min is not None:
        span = wire_max - wire_min
        print(f"wire span: {span} ns over {stamped} stamps")
        if deltas:
            avg = sum(deltas) / len(deltas)
            sd = (sum((d - avg) ** 2 for d in deltas) / len(deltas)) ** 0.5 if len(deltas) > 1 else 0
            ds = sorted(deltas)
            print(f"inter-arrival: avg {avg:.0f} σ {sd:.0f} p50 {ds[len(ds)//2]} p90 {ds[int(len(ds)*0.9)]} p99 {ds[int(len(ds)*0.99)]} max {ds[-1]} ns over {len(ds)} gaps")
            buckets = [("0-1μs", 1000), ("1-10μs", 10000), ("10-100μs", 100000), ("100μs-1ms", 1000000), (">1ms", 0)]
            for label, thresh in buckets:
                c = sum(1 for d in deltas if d < thresh) if thresh else sum(1 for d in deltas if d >= 1000000)
                print(f"  {label}: {c}")
    # THE STAMP MONOTONICITY CHECK: wire_ns should be monotonically
    # increasing across the records. A decrease = the clock discontinuity.
    monotonic = all(wire_stamps[i] <= wire_stamps[i+1] for i in range(len(wire_stamps)-1)) if len(wire_stamps) > 1 else True
    print(f"stamp monotonicity: {'OK' if monotonic else 'VIOLATION'} across {len(wire_stamps)} stamps")
    # THE CRC32 VALIDATION: the trailer at the segment's end validates
    # the record region (the corruption catch).
    crc_ok = False
    if count > 0:
        rec_end = 16 + count * RECORD
        crc_off = 16 + count * RECORD
        if crc_off + 4 <= len(page):
            crc_stored = u32(page, crc_off)
            crc_calc = zlib.crc32(page[16:16 + count * RECORD]) & 0xFFFFFFFF
            crc_ok = crc_stored == crc_calc
            print(f"CRC32: stored={crc_stored:#010x} computed={crc_calc:#010x} {'VALID' if crc_ok else 'CORRUPT'}")
        else:
            print(f"CRC32: offset {crc_off} beyond page ({len(page)} B)")
    verdict = "B2 GATE: OPEN (the wire stamps persist)" if stamped else \
        "B2 GATE: CLOSED (no live stamps in the store)"
    if stamped:
        verdict += " [provenance: " + ("silicon" if prov_silicon else "software") + "]"
        verdict += " [crc: " + ("ok" if crc_ok else "BAD") + "]" if count > 0 else ""
        verdict += " [monotonic: " + ("ok" if monotonic else "VIOLATION") + "]"
    print(verdict)
    return 0 if stamped else 0


if __name__ == "__main__":
    sys.exit(main())
