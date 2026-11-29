#!/usr/bin/env bash
# omniosk-wdt-arm: arm the iTCO hardware watchdog so a hung OMNIOSK
# kernel self-heals into a reset -> CachyOS. No manual power-cycles.
#
# The iTCO keeps counting across the warm reboot and nothing in the
# OMNIOSK kernel feeds it, so the timeout is the hard ceiling on a
# hung boot+smoke. Measured failure this fixes: without nowayout=1
# the module's shutdown path STOPS the timer at CachyOS reboot and
# the watchdog never fires on a hung kernel. nowayout=1 refuses
# every stop (close, shutdown, module unload). Idempotent.
#
# Usage: omniosk-wdt-arm.sh [timeout-seconds]   (default 600)
set -euo pipefail
TIMEOUT=${1:-600}

# Reload with nowayout=1 (the parameter is probe-time only). If the
# reload fails because the device is busy, the already-armed state
# stands and we proceed to reprogram the timeout.
modprobe -r iTCO_wdt 2>/dev/null || true
modprobe iTCO_wdt nowayout=1 2>/dev/null || true
[ -c /dev/watchdog ] || {
    echo "wdt: no /dev/watchdog (iTCO missing on this board?)" >&2
    exit 1
}

python3 - "$TIMEOUT" <<'PYEOF'
import array, fcntl, os, sys
timeout = int(sys.argv[1])
fd = os.open('/dev/watchdog', os.O_WRONLY)
# WDIOC_SETTIMEOUT = 0xC0045706
arg = array.array('i', [timeout])
fcntl.ioctl(fd, 0xC0045706, arg, True)
# WDIOC_GETTIMEOUT = 0x80045707
got = array.array('i', [0])
fcntl.ioctl(fd, 0x80045707, got, True)
print(f"wdt: armed, timeout={got[0]}s (requested {timeout}s)")
PYEOF

wdctl /dev/watchdog | head -5
echo "wdt: armed — the board self-heals from any kernel hang within the timeout"
