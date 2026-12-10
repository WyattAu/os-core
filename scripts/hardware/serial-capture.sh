#!/usr/bin/env bash
# serial-capture.sh — the board's COM1 console captured to a log file.
#
# Usage: sudo ./serial-capture.sh [baud]   (default 115200)
# The screen session logs every byte to /tmp/omniosk-serial.log.
# Detach: Ctrl-A then K (kills), or Ctrl-A then D (backgrounds it);
# the log keeps filling either way. Reattach: screen -r.
set -euo pipefail
BAUD=${1:-115200}
DEV=/dev/ttyUSB0
LOG=/tmp/omniosk-serial.log

[ -c "$DEV" ] || { echo "no $DEV" >&2; exit 1; }
: > "$LOG" 2>/dev/null || true
chmod 666 "$LOG" 2>/dev/null || true

echo "capturing $DEV @ $BAUD 8N1 → $LOG  (Ctrl-A K to quit)"
exec screen -L -Logfile "$LOG" "$DEV" "$BAUD"
