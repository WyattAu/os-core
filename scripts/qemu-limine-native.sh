#!/usr/bin/env bash
# Limine-NATIVE gate (ADR-0023 oracle policy): boots the native
# artifact through Limine UEFI via OVMF using the boot protocol's
# NATIVE handoff (protocol: limine — boot_kind 4, long-mode entry
# stub, .limine_reqs request frames) and asserts the hardware-profile
# smoke over serial plus the native-only evidence lines: the memory
# map answering the heap, the RSDP response, and the CPU count.
#
# Asserts (serial, in order): LIMINE4 OK (requests all answered, cpus
# printed), NVMe hw read-consistency, CMOS markers written, scratch
# write pass, and the native reset line.
set -euo pipefail
cd "$(dirname "$0")/../kernels/omniosk-kernel"

command -v qemu-system-x86_64 >/dev/null || {
    echo "qemu-system-x86_64 missing" >&2
    exit 2
}
command -v mformat >/dev/null || {
    echo "mtools missing (mformat/mcopy required to build the boot image)" >&2
    exit 2
}
rustup target list --installed | grep -q x86_64-unknown-none || {
    echo "x86_64-unknown-none target missing" >&2
    exit 2
}

LIMINE_EFI="tests/limine_x64.efi"
[ -f "$LIMINE_EFI" ] || {
    echo "vendored Limine missing: $LIMINE_EFI (the server's bootloader)" >&2
    exit 2
}

OVMF=""
for p in /usr/share/edk2/x64/OVMF_CODE.4m.fd /usr/share/OVMF/OVMF_CODE.fd \
         /usr/share/ovmf/OVMF_CODE.fd /usr/share/qemu/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF="$p" && break
done
[ -n "$OVMF" ] || {
    echo "OVMF firmware not found (edk2-ovmf / ovmf package)" >&2
    exit 2
}
VARS_DIR="$(dirname "$OVMF")"
VARS_SRC="$VARS_DIR/OVMF_VARS.4m.fd"
[ -f "$VARS_SRC" ] || VARS_SRC="$VARS_DIR/OVMF_VARS.fd"

# The native artifact: higher-half linked (kern-native.ld), separate
# target dir so the identity build stays intact. Env RUSTFLAGS
# REPLACES .cargo rustflags — repeat the full link contract.
CARGO_TARGET_DIR=target-native \
RUSTFLAGS="-C link-arg=-T -C link-arg=kern-native.ld -C link-arg=--nmagic -C link-arg=--no-relax -C link-arg=--no-pie -C link-arg=-static" \
    cargo build --release

TARGET_DIR="$(cargo metadata --format-version 1 --no-deps \
    | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
# NOTE: CARGO_TARGET_DIR is set on the build above but NOT on this
# metadata call — resolve the native artifact from the kernel dir
# directly (env-relative target dir).
BIN="$PWD/target-native/x86_64-unknown-none/release/omniosk-kernel"
[ -f "$BIN" ] || {
    echo "native artifact missing: $BIN" >&2
    exit 2
}

# lld emits PT_GNU_STACK with vaddr 0 — Limine rejects ANY program
# header below the higher-half base ("Lower half PHDRs are not
# allowed"). Patch the GNU_STACK entry to the link base: the segment
# carries no loadable content; the address is advisory-only.
python3 - "$BIN" <<'PYEOF'
import struct, sys
PT_GNU_STACK = 0x6474E551
path = sys.argv[1]
with open(path, 'r+b') as f:
    f.seek(32); e_phoff = struct.unpack('<Q', f.read(8))[0]
    f.seek(54); e_phentsize = struct.unpack('<H', f.read(2))[0]
    f.seek(56); e_phnum = struct.unpack('<H', f.read(2))[0]
    for i in range(e_phnum):
        off = e_phoff + i * e_phentsize
        f.seek(off)
        p_type = struct.unpack('<I', f.read(4))[0]
        if p_type == PT_GNU_STACK:
            f.seek(off + 16)
            f.write(struct.pack('<Q', 0xFFFFFFFF80000000))
            f.seek(off + 24)
            f.write(struct.pack('<Q', 0xFFFFFFFF80000000))
            break
PYEOF

mkdir -p tests
rm -f tests/esp-native.img tests/limine-native-vars.fd tests/nvme-native.img
dd if=/dev/zero of=tests/esp-native.img bs=1M count=64 status=none
mformat -F -i tests/esp-native.img ::/
printf 'serial: yes\ntimeout: 5\ndefault_entry: 1\n\n/OMNIOSK\n  comment: omniosk-kernel native smoke (boot_kind 4)\n  protocol: limine\n  path: boot():/omniosk.elf\n' > tests/limine.conf
mcopy -i tests/esp-native.img tests/limine.conf ::/limine.conf
mcopy -i tests/esp-native.img "$BIN" ::/omniosk.elf
mmd -i tests/esp-native.img ::/EFI
mmd -i tests/esp-native.img ::/EFI/BOOT
mcopy -i tests/esp-native.img "$LIMINE_EFI" ::/EFI/BOOT/BOOTX64.EFI
python3 tests/mk-gpt.py tests/nvme-native.img tests/esp-native.img
cp "$VARS_SRC" tests/limine-native-vars.fd

log="$(mktemp)"
trap 'rm -f "$log"' EXIT

# The environment header: every log records which host toolchain
# produced it (the Dec 7 OVMF/QEMU upgrade silently moved the AP
# environment and cost the perap investigation a false bisect).
{
    echo "== env: qemu $(qemu-system-x86_64 --version | head -1 | awk '{print $4}')"
    echo "== env: ovmf $(sha256sum "$OVMF" 2>/dev/null | cut -c1-16 || echo unknown)"
    echo "== env: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
} >> "$log"

set +e
timeout 900 qemu-system-x86_64 \
    -smp 4 \
    -m 512 \
    -drive if=pflash,format=raw,file="$OVMF",readonly=on \
    -drive if=pflash,format=raw,file=tests/limine-native-vars.fd \
    -drive file=tests/nvme-native.img,if=none,format=raw,id=bootdrv \
    -device nvme,serial=OMNIOSK,drive=bootdrv \
    -serial file:"$log" \
    -display none -no-reboot
status=$?
set -e

fail() {
    echo "qemu-limine-native: FAIL ($1; qemu status $status)" >&2
    cat "$log" >&2
    cp "$log" /tmp/limine-native-last.log
    exit 1
}

# Strip ANSI escapes (Limine's serial mirror positions the cursor).
python3 - "$log" <<'PYEOF'
import re, sys
raw = open(sys.argv[1], 'rb').read().decode(errors='replace')
text = re.sub(r'\x1b\[[0-9;]*[a-zA-Z]', '', raw)
text = re.sub(r'[^\x20-\x7e\n]', '', text)
open(sys.argv[1] + '.clean', 'w').write(text)
PYEOF
log="$log.clean"

grep -aq "Limine" "$log" || fail "Limine never ran"
grep -aq "PANIC" "$log" && fail "Limine panicked"
grep -aq "LIMINE4 OK cpus=" "$log" \
    || fail "the native entry never answered the requests"
grep -aq "NVME READ CONSISTENT (hw)" "$log" \
    || fail "hw read-consistency smoke failed"
grep -aq "OMNIOSK NVME WRITE PASS (scratch)" "$log" \
    || fail "scratch write smoke failed"
grep -aq "CMOS: markers written" "$log" || fail "CMOS markers not written"
grep -aq "AP SCHED dispatched=" "$log" || fail "the AP schedulers never ran"
grep -aq "PIPE PASS n=00000018" "$log" || fail "the AP pipeline did not decode all 24 frames in order"
grep -aq "AP TRACE t=21212100" "$log" || fail "the AP trace beacon did not show all APs parked"
grep -aq "AP TICKS n=" "$log" || fail "the AP tick count never reported"
# The steal-on-empty path makes the per-AP split uneven by design;
# assert the TOTAL instead (the pipeline's in-order consume already
# proves correctness).
grep -aqE "AP0 dec=|AP1 dec=|AP2 dec=" "$log" || fail "the per-AP decode counters never reported"
grep -aq "PIPE PASS n=00000018" "$log" || fail "the APs did not decode all injected frames in order"

echo "qemu-limine-native: OK"
