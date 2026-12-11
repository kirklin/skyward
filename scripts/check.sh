#!/bin/sh
# Everything checked before a change is believed: the tests on the computer,
# the checks on the code the computer runs, and the checks on the code only
# the phone runs. What only the phone can do — making filesystems, mounting
# partitions, setting encryption keys — is not here: that is the tests whose
# names begin with `on_the_phone`, run over adb, as README says.

set -eu

cd "$(dirname "$0")/.."

echo "== tests, as the computer runs them ==" >&2
cargo test --workspace

echo "== checks, as the computer runs the code ==" >&2
cargo clippy --workspace --all-targets -- -D warnings

echo "== checks, as the phone runs the code ==" >&2
scripts/clippy-android.sh
