#!/usr/bin/env bash
# serial-capture.sh — the board's COM1 console captured to a log file.
#
# Usage: sudo ./serial-capture.sh [baud]   (default 115200)
# Every byte the board writes lands in /tmp/omniosk-serial.log.
# Stop: Ctrl-C. The log keeps everything captured so far.
set -euo pipefail
BAUD=${1:-115200}
DEV=/dev/ttyUSB0
LOG=/tmp/omniosk-serial.log

[ -c "$DEV" ] || { echo "no $DEV" >&2; exit 1; }
: > "$LOG" 2>/dev/null || true
chmod 666 "$LOG" 2>/dev/null || true

echo "capturing $DEV @ $BAUD 8N1 → $LOG  (Ctrl-C to stop)"
stty -F "$DEV" "$BAUD" raw -echo
exec cat "$DEV" >> "$LOG"
