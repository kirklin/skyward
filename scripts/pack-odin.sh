#!/usr/bin/env bash
# Copyright (c) 2026 The Skyward Authors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Pack partition images for Samsung's Odin, AP slot, as Samsung packs its own AP file: each image
# compressed with LZ4 (frame format, 4 MiB blocks, content size recorded), the files in a ustar
# archive, and the archive's MD5 appended as a last line, "<md5>  <name>.tar".
#
#   scripts/pack-odin.sh <out.tar.md5> <partition>.img [<partition>.img ...]
#
# Each image keeps its file name, which names the partition Odin writes it to: recovery.img goes to
# recovery. Needs lz4 (brew install lz4) and a tar that writes ustar (macOS's bsdtar or GNU tar).
set -euo pipefail

[ $# -ge 2 ] || { sed -n '5,12p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
out=$1; shift
case "$out" in *.tar.md5) ;; *) echo "the output's name ends in .tar.md5" >&2; exit 2 ;; esac
command -v lz4 >/dev/null || { echo "lz4 is not installed" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
names=()
for image in "$@"; do
    name=$(basename "$image")
    case "$name" in *.img) ;; *) echo "$name: Odin takes partition images named <partition>.img" >&2; exit 1 ;; esac
    lz4 -q -B6 --content-size -f "$image" "$work/$name.lz4"
    names+=("$name.lz4")
done

tarname=$(basename "${out%.md5}")
# No owners, times or extended attributes of this computer in the archive.
if tar --version 2>/dev/null | grep -q bsdtar; then
    COPYFILE_DISABLE=1 tar --format ustar --uid 0 --gid 0 --uname root --gname root --no-xattrs --no-mac-metadata \
        -cf "$work/$tarname" -C "$work" "${names[@]}"
else
    tar --format ustar --owner 0 --group 0 --numeric-owner --no-xattrs -cf "$work/$tarname" -C "$work" "${names[@]}"
fi
sum=$( (md5sum "$work/$tarname" 2>/dev/null || md5 -r "$work/$tarname") | cut -d' ' -f1)
cat "$work/$tarname" >"$out"
printf '%s  %s\n' "$sum" "$tarname" >>"$out"
echo "$out: ${names[*]}, md5 $sum"
