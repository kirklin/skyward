#!/usr/bin/env bash
# Copyright (c) 2026 The Skyward Authors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Read-only before/after check of a phone's partitions, for testing a recovery port.
#
#   scripts/partition-sums.sh take    <adb-serial> <device.toml> <out.txt>
#   scripts/partition-sums.sh compare <before.txt> <after.txt>
#
# `take` needs the phone in a recovery whose adb shell is root (Skyward's or a TWRP-based one). It
# reads, never writes: the SHA-256 of every partition the device's configuration protects, plus
# boot, recovery, dtbo, vbmeta, metadata and misc. Whole storage devices (sda, sdb, ...) are left
# out, as they are as large as the storage. `compare` prints each partition whose sum changed and
# exits 1 if any did.
set -euo pipefail

usage() { sed -n '5,13p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }

take() {
    local serial=$1 config=$2 out=$3
    local names
    names=$(python3 -I - "$config" <<'EOF'
import sys, tomllib
cfg = tomllib.load(open(sys.argv[1], "rb"))
held = cfg.get("partitions", {}).get("protected", [])
extra = ["boot", "recovery", "dtbo", "vbmeta", "metadata", "misc"]
whole = {"sda", "sdb", "sdc", "sdd", "sde", "sdf", "mmcblk0"}
seen = []
for n in held + extra:
    if n not in whole and n not in seen:
        seen.append(n)
print(" ".join(seen))
EOF
)
    [ "$(adb -s "$serial" shell id -u | tr -d '\r')" = 0 ] || { echo "adb shell on $serial is not root: start the phone in recovery" >&2; exit 1; }
    # One shell for all, so the list is read in one pass; a partition the phone lacks says so.
    adb -s "$serial" shell "for p in $names; do d=/dev/block/by-name/\$p; if [ -e \$d ]; then printf '%s ' \$p; sha256sum \$d | cut -d' ' -f1; else echo \"\$p missing\"; fi; done" \
        | tr -d '\r' >"$out"
    echo "$(wc -l <"$out" | tr -d ' ') partitions summed into $out"
}

compare() {
    local before=$1 after=$2 changed=0
    while read -r name sum; do
        now=$(awk -v n="$name" '$1 == n { print $2 }' "$after")
        if [ "$now" != "$sum" ]; then
            echo "CHANGED $name: $sum -> ${now:-absent}"
            changed=1
        fi
    done <"$before"
    [ $changed = 0 ] && echo "no partition changed"
    return $changed
}

case "${1:-}" in
    take) [ $# = 4 ] || usage; take "$2" "$3" "$4" ;;
    compare) [ $# = 3 ] || usage; compare "$2" "$3" ;;
    *) usage ;;
esac
