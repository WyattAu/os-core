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
