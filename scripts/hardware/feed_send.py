#!/usr/bin/env python3
"""The live SBE feed sender (the operator-PC side of the feed demo).

Crafts valid SBE tick frames (omni-md schema: template 1, schema 1,
instrument/flags/bid/ask/ts at body offsets 8/12/16/24/32) inside
UDP/IP and sends them to the board's feed port (9990) as BROADCAST
(the board's stack is down during the native run -- the kernel's demux
matches the UDP dst port and deliberately ignores the dst IP).

Timing: start it ~30 s after firing the native one-shot; the kernel's
RX poll window spans most of the smoke (~60-90 s in).

Usage: feed_send.py [board-broadcast-ip] [seconds] [rate-hz]
"""
import socket
import struct
import sys
import time

BOARD = sys.argv[1] if len(sys.argv) > 1 else "192.168.1.255"  # broadcast: the board's stack is down
SECONDS = float(sys.argv[2]) if len(sys.argv) > 2 else 60.0
RATE = float(sys.argv[3]) if len(sys.argv) > 3 else 100.0
PORT = 9990

sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
period = 1.0 / RATE
sent = 0
# The multicast mode (2026-12-20): hours of continuous broadcast
# tripped the switch's broadcast storm control - broadcasts stopped
# reaching the board entirely (fn3 sniffer: 0 frames of any kind).
# Admin-scoped multicast (239.x) floods as unknown-multicast and is
# not subject to broadcast suppression; the kernel's demux matches
# the UDP dst port regardless of the dst IP.
# Usage: feed_send.py mcast <seconds> <rate-hz>
if len(sys.argv) > 1 and sys.argv[1] == "mcast":
    MCS = float(sys.argv[2]) if len(sys.argv) > 2 else 60.0
    MCR = float(sys.argv[3]) if len(sys.argv) > 3 else 100.0
    sock.setsockopt(socket.SOL_IP, socket.IP_MULTICAST_TTL, 2)
    t_end = time.monotonic() + MCS
    t0 = time.monotonic()
    sent = 0
    while time.monotonic() < t_end:
        n = int((time.monotonic() - t0) * MCR)
        body = struct.pack(
            "<HHHHIIQQQ",
            32, 1, 1, 0,
            n & 0xFFFFFFFF, 1,
            4295032500 + n, 4295033000 + n,
            int(time.time_ns()),
        )
        sock.sendto(body, ("239.10.10.10", PORT))
        sent += 1
        nxt = t0 + (n + 1) * MCR and time.monotonic()
        nxt = t0 + (sent + 1) / MCR
        if nxt > time.monotonic():
            time.sleep(nxt - time.monotonic())
    print(f"mcast sent {sent} frames over {MCS}s")
    sys.exit(0)

t_end = time.monotonic() + SECONDS
t0 = time.monotonic()

while time.monotonic() < t_end:
    n = int((time.monotonic() - t0) * RATE)
    body = struct.pack(
        "<HHHHIIQQQ",
        32,          # SBE block length
        1,           # template id (tick)
        1,           # schema id
        0,           # version
        n & 0xFFFFFFFF,                # instrument
        1,                             # flags
        4295032500 + n,                # bid
        4295033000 + n,                # ask
        int(time.time_ns()),           # ts
    )
    sock.sendto(body, (BOARD, PORT))
    sent += 1
    nxt = t0 + (n + 1) * period
    if nxt > time.monotonic():
        time.sleep(nxt - time.monotonic())

print(f"sent {sent} frames over {SECONDS}s")

