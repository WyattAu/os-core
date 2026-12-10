#!/usr/bin/env bash
# native-recover-and-fire.sh — run on the operator PC. Waits for the
# M710q's power-cycle to land back in CachyOS, then: (1) reads the last
# hang's CMOS breadcrumbs, (2) proves the serial chain by sending a
# marker from Linux on every ttyS port, (3) deploys the native ELF +
# limine protocol, restarts the feed publisher, arms the WDT, and
# fires the native boot, (4) monitors serial + beacons + network for
# 12 minutes and reports CHAIN-OK / the hang line / the autonomous
# return.
set -uo pipefail
HOST=wyatt@192.168.1.191
KEY=~/.ssh/break_glass_vps
ELF=/home/wyatt/dev/src/github.com/WyattAu/os-core/kernels/omniosk-kernel/target-native/x86_64-unknown-none/release/omniosk-kernel
SLOG=/tmp/omniosk-serial.log
ULOG=/tmp/opencode/omniosk-udp.log

echo "$(date +%H:%M:%S) waiting for the board (power-cycle it now)"
up=0
for i in $(seq 1 240); do
  sleep 15
  if ping -c1 -W2 192.168.1.191 >/dev/null 2>&1; then up=1; break; fi
done
[ "$up" = 1 ] || { echo "BOARD STILL DOWN after 60 min — abort"; exit 1; }
echo "$(date +%H:%M:%S) board up"

# --- 1. landing state: breadcrumbs from the last hang + ttyS inventory
ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=no "$HOST" 'bash -s' <<'EOF' 2>&1 | head -14
echo "-- last-hang CMOS:"; sudo -n python3 /home/wyatt/cmos_read.py 2>/dev/null | head -6
echo "-- ttyS:"; ls /dev/ttyS* 2>/dev/null | tr '\n' ' '; echo
sudo -n dmesg | grep -iE "ttyS[0-9]" | head -3
echo "-- omniosk units (re-arm race check):"
systemctl list-units --all --no-pager 2>/dev/null | grep -i omniosk | head -3
# break the stuck-boot-entry race: clear any OMNIOSK default/oneshot
sudo -n bootctl set-default '' 2>/dev/null && echo "boot default cleared"
sudo -n bootctl list --no-pager 2>/dev/null | grep -E "entry|title" | head -4
EOF

# --- 2. serial chain proof: marker out of each ttyS port from Linux
SBASE=$(wc -c < "$SLOG" 2>/dev/null || echo 0)
ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=no "$HOST" 'bash -s' <<'EOF' 2>&1 | head -4
for p in /dev/ttyS0 /dev/ttyS1 /dev/ttyS2 /dev/ttyS3 /dev/ttyS4 /dev/ttyS5; do
  [ -c "$p" ] || continue
  sudo -n stty -F "$p" 115200 raw -echo 2>/dev/null || continue
  sudo -n sh -c "printf 'CHAINTEST-$p\\r\\n' > $p" 2>/dev/null || continue
  echo "sent $p"
done
EOF
sleep 3
if grep -aq CHAINTEST "$SLOG" 2>/dev/null; then
  echo "SERIAL CHAIN: OK — $(grep -a CHAINTEST "$SLOG" | head -2 | tr '\n' ' ')"
  CHAIN=OK
else
  echo "SERIAL CHAIN: FAIL (grew $(( $(wc -c < "$SLOG") - SBASE )) bytes) — native boot proceeds anyway; beacons carry the evidence"
  CHAIN=FAIL
fi

# --- 3. deploy the native artifact + fire
sha=$(sha256sum "$ELF" | cut -c1-16)
echo "deploying native ELF $sha"
scp -q -i "$KEY" -o BatchMode=yes -o StrictHostKeyChecking=no "$ELF" "$HOST:/tmp/omniosk-native.elf" || { echo "scp FAILED"; exit 1; }
ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=no "$HOST" 'bash -s' <<'EOF' 2>&1 | head -8
[ -f /boot/limine.conf.mb2.bak ] || sudo -n cp /boot/limine.conf /boot/limine.conf.mb2.bak 2>/dev/null
# the 2026-12-10 finding: the board lost limine.conf entirely ("config
# file not found" at boot) — recreate it if absent so the fire lands
[ -f /boot/limine.conf ] || printf 'serial: yes\ntimeout: 5\ndefault_entry: 1\n\n/OMNIOSK\n  comment: omniosk-kernel native smoke (boot_kind 4)\n  protocol: limine\n  path: boot():/omniosk.elf\n' | sudo -n tee /boot/limine.conf >/dev/null
sudo -n cp /tmp/omniosk-native.elf /boot/omniosk.elf && sudo -n rm -f /tmp/omniosk-native.elf
sudo -n sync /boot
sudo -n sed -i 's/^protocol:.*/protocol: limine/' /boot/limine.conf
sudo -n grep -A2 "OMNIOSK" /boot/limine.conf | head -3
sudo -n sha256sum /boot/omniosk.elf | cut -c1-16
sudo -n bash -c 'pkill -f feed-md-pub 2>/dev/null; nohup python3 /home/wyatt/feed-md-pub.py >/dev/null 2>&1 &' 2>/dev/null || echo "feed restart skipped"
sudo -n /usr/local/bin/omniosk-wdt-arm 600 2>/dev/null | head -1 || echo "wdt arm skipped"
sudo -n bootctl set-oneshot OMNIOSK && echo armed
sudo -n systemctl reboot && echo "FIRED $(date +%H:%M:%S)"
EOF

# --- 4. monitor: 12 min — serial bytes, beacons, autonomous return
sleep 45
ubase=$(wc -c < "$ULOG" 2>/dev/null || echo 0)
result=HUNG
for i in $(seq 1 20); do
  sleep 30
  if ping -c1 -W2 192.168.1.191 >/dev/null 2>&1; then result=RETURNED; break; fi
done
echo "== RESULT: native run $result at $(date +%H:%M:%S) =="
echo "-- serial bytes total: $(wc -c < "$SLOG") (chain $CHAIN)"
python3 - "$SLOG" <<'PY'
import re, sys
raw = open(sys.argv[1], 'rb').read().decode(errors='replace')
text = re.sub(r'[^\x20-\x7e\n]', '', raw)
print("-- serial tail:"); print(text[-800:] if text.strip() else "(empty)")
PY
[ -f "$ULOG" ] && { echo "-- beacons:"; tail -6 "$ULOG"; }
exit 0
