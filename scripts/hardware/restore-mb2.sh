#!/usr/bin/env bash
# restore-mb2.sh — recover the M710q to the proven keyboard-free mb2
# loop after a native-protocol experiment hung it. Run ONCE after the
# board power-cycles back into CachyOS.
set -euo pipefail
HOST=wyatt@192.168.1.191
KEY=~/.ssh/break_glass_vps
MB2_ELF=/home/wyatt/dev/src/github.com/WyattAu/os-core/kernels/omniosk-kernel/target/x86_64-unknown-none/release/omniosk-kernel

ssh -i "$KEY" -o BatchMode=yes -o StrictHostKeyChecking=no "$HOST" 'bash -s' <<'EOF'
sudo -n cp /boot/limine.conf.mb2.bak /boot/limine.conf
sudo -n rm -f /boot/omniosk.elf   # native ELF occupies the path; the mb2 copy follows
EOF
scp -q -i "$KEY" -o BatchMode=yes -o StrictHostKeyChecking=no "$MB2_ELF" "$HOST:/tmp/omniosk-mb2.elf"
ssh -i "$KEY" -o BatchMode=yes -o StrictHostKeyChecking=no "$HOST" 'bash -s' <<'EOF'
sudo -n cp /tmp/omniosk-mb2.elf /boot/omniosk.elf && sudo -n sync /boot && rm -f /tmp/omniosk-mb2.elf
sudo -n grep -A3 "^/OMNIOSK" /boot/limine.conf
echo "restored: mb2 conf + mb2 ELF — the keyboard-free loop is live again"
EOF
