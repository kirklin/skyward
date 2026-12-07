#!/usr/bin/env bash
# Put the recovery's own modules where skyward-pack can carry them: a
# `main.json` and the whole program built for the phone, one folder each.
set -euo pipefail
cd "$(dirname "$0")/.."

: "${ANDROID_NDK_HOME:=${ANDROID_NDK_ROOT:-}}"
[ -n "$ANDROID_NDK_HOME" ] || { echo "set ANDROID_NDK_HOME to the NDK" >&2; exit 1; }

sh scripts/build-modules.sh

# A module taken out of the recovery must not stay behind in yesterday's
# staging folder: what is there is what the image carries. Each folder the
# recovery keeps in `resources/module` is one it carries.
rm -rf target/modules
for at in resources/module/*/; do
	id=$(basename "$at")
	mkdir -p "target/modules/$id"
	cp "resources/module/$id/main.json" "target/modules/$id/"
	cp "target/aarch64-linux-android/release/$id" "target/modules/$id/$id"
	echo "staged target/modules/$id"
done
