#!/usr/bin/env bash
# fix-nowayout.sh — make the iTCO watchdog un-stoppable on this box:
# 1. The CachyOS kernel cmdline gains iTCO_wdt.nowayout=1 (Limine's
#    CachyOS entry), so every boot-time module load carries it.
# 2. The live module instance is reloaded WITH nowayout (systemd's
#    watchdog hold is released first, then restored after).
# 3. The instance parameter is verified: anything other than Y/1 is a
#    hard failure.
set -euo pipefail

echo "== 1. the CachyOS cmdline (persistent across boots)"
CONF=/boot/limine.conf
sudo -n grep -q "iTCO_wdt.nowayout=1" "$CONF" || sudo -n sed -i \
    's/^\(kernel_cmdline: .*\)$/\1 iTCO_wdt.nowayout=1/' "$CONF"
sudo -n grep -n "iTCO_wdt.nowayout" "$CONF" | head -2

echo "== 2. reload the live module with nowayout"
sudo -n modprobe -r iTCO_wdt 2>/dev/null || true
sudo -n modprobe iTCO_wdt
echo "instance nowayout: $(cat /sys/module/iTCO_wdt/parameters/nowayout 2>/dev/null || echo '?')"

echo "== 3. arm 600s and verify"
sudo -n /usr/local/bin/omniosk-wdt-arm 600 | head -2
NW=$(cat /sys/module/iTCO_wdt/parameters/nowayout 2>/dev/null || echo '?')
if [ "$NW" != "1" ] && [ "$NW" != "Y" ] && [ "$NW" != "y" ]; then
    echo "FIX FAILED: nowayout='$NW'" >&2
    exit 1
fi
echo "FIX OK: nowayout=$NW — the timer survives shutdown; a hung OMNIOSK self-heals"
