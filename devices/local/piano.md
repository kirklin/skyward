# Xiaomi Pad 8 Pro (piano)

This local port uses the Chinese OS4.0.5.0.XPYCNXM build. The configuration
lives under `devices/local/` because the release workflow expects a full OTA
URL for each top-level device file. This build takes local inputs instead.

## Build

Use a Linux checkout with the [project toolchain](../../README.md#building),
cargo-ndk 4.1.2, GNU coreutils and lz4. Set ANDROID_NDK_HOME to NDK r29.
From the repository root, run the following with two absolute paths.

```sh
./build-piano.sh /path/to/piano /path/to/output
```

The first directory must contain the following files from the same stock
build. Use full, unmodified partition dumps for the images. The script
checks each SHA-256 before compiling. The vendor boot image is checked
for compatibility with the first-stage modules and stays on the device.

```text
images/recovery_b.img
images/vendor_boot_b.img
runtime_b/vendor_dlkm/lib/modules/xiaomi_touch.ko
runtime_b/vendor_dlkm/lib/modules/nt36532_touch.ko
runtime_b/odm/firmware/novatek_nt36532_piano_fw_boe.bin
runtime_b/odm/firmware/novatek_nt36532_piano_fw_csot.bin
```

The output directory receives `recovery.img` and `SHA256SUMS`. Keep the
stock images elsewhere for rollback. The 100 MiB recovery partition uses
a v4 header and contains no kernel. The image requires an unlocked bootloader.

## Hardware checks

The native DSI mode is 3200 × 2136. The Novatek controller reports portrait
coordinates. Skyward rotates those coordinates counterclockwise for scanout.
The NT36532 driver needs raw frames enabled. The installed system's
`/odm/bin/touch_report_debug` processes those frames with the panel-specific
configuration in `/odm/firmware`. Touch therefore depends on a working ODM
partition even though both firmware variants are included in the ramdisk.

Boot, display, touch and ADB were checked on a BOE panel. MiWeaver and
tee-supplicant started on the tablet. Credential decryption, the CSOT
panel, Wi-Fi and MTP still need testing.
