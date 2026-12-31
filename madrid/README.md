# Skyward for Xiaomi 18 Pro Max (madrid)

This port targets **CN hardware running Global OS4.0.5.0.XEOMIXM**, Android 17, with a 4 KiB kernel and an empty logical slot B. The recovery is a fragment of a version 4 `vendor_boot` image. The generic recovery-partition instructions in the upstream README do not apply.

**Keep Android in A. Never boot Android from the empty B, relock the bootloader, or use a full-ROM flashing script with this port.** A wrong image, an interrupted write or a slot change during an OTA can leave the phone unable to start. Save important data and keep a known-good way back to A before proceeding.

## What changes

- English is the default for madrid. An explicitly saved language takes priority. Other device profiles keep upstream language selection.
- The front display receives the UI and touch input. The rear display is separate. A dedicated front-panel worker processes GT9926 raw frames using the matching Xiaomi THP files. The worker has private mount and network namespaces and drops its capabilities. The boot image contains no touch controller firmware update.
- The recovery ramdisk carries the three 4 KiB touch drivers needed when B lacks a usable `vendor_dlkm`. It keeps the stock DTB, bootconfig, platform and 16 KiB fragments, SELinux policy, ADB keys and security properties.
- In B, **Back up slot A** selects the six boot-related partitions and nine logical partitions of A with verification. This optional export excludes userdata, EFS, modem, B and the bootloader. It cannot undo a write to B. The port limits UI slot changes to a known bootable, successful A and blocks cross-slot restores.

The underlying port has booted on a physical phone with buttons, ADB, front touch and a display sleep/wake cycle. The English default has been tested separately. The complete English image has not been boot-tested. Compatibility with other builds, 16 KiB kernels, a populated B, OTG storage or future OTAs is unverified.

## Manual installation

Use one USB-connected phone and current [Android SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools). On Windows, install a driver for both ADB and the bootloader. Start in fully booted Android A with USB debugging authorized. Keep at least 60% charge. Use a copy of the exact `vendor_boot_b` you are replacing as a rollback if you have one. The steps below do not create a backup.

1. Check the installed system before rebooting.

```sh
adb devices
adb shell getprop ro.product.device
adb shell getprop ro.product.name
adb shell getprop ro.boot.hwc
adb shell getprop ro.build.version.incremental
adb shell getprop ro.boot.slot_suffix
adb shell uname -r
adb shell getconf PAGESIZE
adb shell lpdump --slot=0
adb shell lpdump --slot=1
```

Require `madrid`, `madrid_global`, `CN`, `OS4.0.5.0.XEOMIXM`, `_a`, `6.18.21-android17-5-g73d8f0bd19e0-ab16191870-4k` and `4096`. Both metadata copies must show A as current, update state `none`, nine populated A logical partitions and nine B logical partitions with no extents. Stop on any mismatch or missing result.

2. Check the bootloader. Confirm that the USB serial matches Android.

```sh
adb reboot bootloader
fastboot devices
fastboot getvar product
fastboot getvar is-userspace
fastboot getvar unlocked
fastboot getvar current-slot
fastboot getvar slot-count
fastboot getvar snapshot-update-status
fastboot getvar slot-successful:a
fastboot getvar slot-unbootable:a
fastboot getvar slot-successful:b
fastboot getvar slot-unbootable:b
fastboot getvar slot-retry-count:b
fastboot getvar partition-size:vendor_boot_b
```

Require product `madrid`, bootloader fastboot (`is-userspace=no`), unlocked `yes`, current `a`, two slots and no snapshot update. A must be successful and bootable. B must be bootable, not marked successful, with at least two attempts and a `vendor_boot_b` size of `0x8000000` (128 MiB). Stop if any condition fails.

3. Verify the SHA-256 of your generated 128 MiB file against the build report. While A is still active, write only the recovery-bearing B partition.

```sh
fastboot flash vendor_boot_b vendor_boot.img
fastboot getvar current-slot
fastboot getvar slot-successful:a
```

Require both transfer and write to report `OKAY` and A to remain active and successful. For installation only, run `fastboot reboot` while A is active and stop here. Do not select B after a failed or uncertain flash.

4. To enter the installed recovery, repeat the checks above if starting a later session. Skip the flash if the same image is still installed. Use `fastboot set_active b`, then `fastboot getvar current-slot`. Only after confirming `b` run `fastboot reboot recovery`. Do not use a normal reboot in B. Keep the computer available for the return.

5. Finish all operations in Skyward. From recovery, run `adb reboot bootloader`. If ADB is unavailable, hold Power and Volume Down to enter bootloader fastboot. Verify the serial, product, `is-userspace=no`, no snapshot update, `slot-unbootable:a=no` and `slot-successful:a=yes` before switching back from B.

```sh
fastboot set_active a
fastboot getvar current-slot
fastboot getvar slot-unbootable:a
fastboot getvar slot-retry-count:a
```

After selection the successful flag can be reset. Require current slot `a`, unbootable `no` and a positive retry count. Only then run `fastboot reboot`. Android may turn off USB debugging. If any check fails, stop in the bootloader.

## Build from source

Use [upstream Skyward](https://github.com/kirklin/skyward/tree/99785c206255ca791ecbda7babbb6be8f42b0d2b), this port and your own matching Global 5 factory images. The builder checks the input files and the packed ramdisk. An internal AVB descriptor with algorithm NONE verifies the image hash. The external stock vbmeta does not authenticate the modified image.

| Variable | Required input |
| --- | --- |
| `MADRID_STOCK` | Stock `vendor_boot.img` with SHA-256 `0f3d3afa8b53b8ba697a3ec14511641fe3cc7da2236231b3f3ac585013141c18` |
| `MADRID_MODULES` | A flat folder with `xiaomi_touch.ko`, `goodix_core_9926.ko` and `goodix_core.ko` from `lib/modules` of the factory 4 KiB vendor_dlkm image |
| `MADRID_THP` | A flat folder with the 11 files listed under `THP` in [build.py](build.py), extracted from factory odm using their original basenames |
| `OUT` | Absolute path to a new empty directory outside Git |
| `CC` | Absolute path to clang in the NDK r29 LLVM toolchain |

The verified factory payload uses `vendor_dlkm.img` SHA-256 `22555a18b5180b78dc4b504ed438271f511eb58c110036772b7f76cccd4f33a4` and `odm.img` SHA-256 `50330cb6a52b8b365056de47b1cb024509e4e8fe54a17868456915b8a42a9e5e`. Extract the files from the EROFS images. No factory binaries are included in this repository.

Use Python 3.11+ in a virtual environment, Rust 1.100.0 with the aarch64-linux-android target, cargo-ndk and Android NDK r29. Run in a POSIX shell at the repository root.

```sh
set -eu
: "${OUT:?}" "${MADRID_STOCK:?}" "${MADRID_MODULES:?}" "${MADRID_THP:?}" "${CC:?}"
export OUT MADRID_STOCK MADRID_MODULES MADRID_THP
python -m pip install -r madrid/requirements.txt
export CARGO_TARGET_DIR="$OUT/cargo"
cargo ndk -t arm64-v8a --platform 30 build --locked --release -p skyward
cargo ndk -t arm64-v8a --platform 30 build --locked --release -p skyward-system-init --target-dir "$OUT/init"
python madrid/test_image.py -v
rustc --edition=2024 --test crates/skyward/src/madrid.rs -o "$OUT/policy-tests"
"$OUT/policy-tests"
"$CC" --target=aarch64-linux-android30 -O2 -fPIE -pie -fstack-protector-strong \
  -Wall -Wextra -Werror -Wl,-z,max-page-size=16384 -Wl,-z,relro,-z,now \
  -Wl,--build-id=sha1 -o "$OUT/madrid-thp" madrid/thp.c -ldl -llog
python madrid/build.py --worker "$OUT/madrid-thp" --thp "$MADRID_THP" --stock "$MADRID_STOCK" \
  --modules "$MADRID_MODULES" \
  --binary "$OUT/cargo/aarch64-linux-android/release/skyward" \
  --system-init "$OUT/init/aarch64-linux-android/release/system-init" \
  --out "$OUT/vendor_boot.img"
```

The output files are `vendor_boot.img` and `vendor_boot.json`. The builder never contacts a phone. Keep the generated files outside the source tree. No automated release or OTA support is provided for madrid.

## Credits

The profile and dual-display adaptation draw on [Logic Studio's device tree](https://github.com/Logic-Studio/device_xiaomi_madrid/tree/e42062f3bc8a58430dd0997491602a73017cdd5a7db55da254eac26fc5ec0970). See [their MIT notice](LICENSE.Logic-Studio) and the [Skyward license](../LICENSE).
