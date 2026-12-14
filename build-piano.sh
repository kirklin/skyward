#!/usr/bin/env bash
# Run in a Linux checkout with NDK r29, cargo-ndk 4.1.2 and lz4 installed.
# Arguments: path to the extracted piano directory, output directory.
set -euo pipefail
cd "$(dirname "$0")"
dump=$(realpath "${1:-../piano}")
out=$(realpath -m "${2:-../out/piano}")
rt="$dump/runtime_b"
mkdir -p "$out"
(
    cd "$dump"
    sha256sum --check - <<'SUMS'
56d144b7b41ec2b5832dc5b10927d9545398cfcc30e85684531665db968ca095  images/recovery_b.img
6eb05eabbea49b945708063c5ce6d2b70157e3828e9991da089b931202dee1dc  images/vendor_boot_b.img
f26ad044f5e17802d6499c8c222bb5bfcaf7b0f8f4a3f8a9ae23f36e253cdfec  runtime_b/vendor_dlkm/lib/modules/nt36532_touch.ko
e71b1530be80f91c15b4191aa29c37b1f96716dbf049723b39f5a9660417c31d  runtime_b/vendor_dlkm/lib/modules/xiaomi_touch.ko
b7999389d49decb14019e24ce68c6fbb0a388e26391b9b0ab913e285c5e44c6b  runtime_b/odm/firmware/novatek_nt36532_piano_fw_boe.bin
14b30bb7799d273f6c5d967376694c2cbd3056f3939135ceda70ebec64abfa7a  runtime_b/odm/firmware/novatek_nt36532_piano_fw_csot.bin
SUMS
)
cargo ndk -t arm64-v8a --platform 30 build --locked --release -p skyward
RUSTFLAGS="-C target-feature=+crt-static" cargo ndk -t arm64-v8a --platform 30 build --locked --release -p skyward-system-init --target-dir target/system-init
cargo build --locked --release -p skyward-pack
args=(--ramdisk-file system/etc/init/skyward-piano.rc=devices/local/piano.rc)
for mod in xiaomi_touch nt36532_touch; do
    args+=(--ramdisk-file "vendor/lib/modules/$mod.ko=$rt/vendor_dlkm/lib/modules/$mod.ko")
done
for panel in boe csot; do
    fw="novatek_nt36532_piano_fw_$panel.bin"
    args+=(--ramdisk-file "system/etc/firmware/$fw=$rt/odm/firmware/$fw")
done
target/release/skyward-pack recovery --stock "$dump/images/recovery_b.img" \
    --binary target/aarch64-linux-android/release/skyward \
    --system-init target/system-init/aarch64-linux-android/release/system-init \
    --config devices/local/piano.toml --font resources/fonts/MiSansVF.ttf \
    --mono resources/fonts/KirkMono-Regular.ttf --mono-license resources/fonts/KirkMono-OFL.txt \
    "${args[@]}" --out "$out/recovery.img"
test "$(stat -c %s "$out/recovery.img")" = 104857600
(cd "$out" && sha256sum recovery.img > SHA256SUMS)
