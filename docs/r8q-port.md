# Skyward → Galaxy S20 FE (r8q, SM-G780G) port log

This is the port's working log, kept as it was written step by step: a "local, uncommitted" mark below is from the
day a step was made, and every step marked done is in the code now. Since then the port has also taken Skyward
installing packages over USB and the WLAN, the WLAN brought up from memory, and backups without A/B slots; the
device file [`devices/r8q.toml`](../devices/r8q.toml) says what each setting was measured from.

Planned on 2026-12-10 by reading only: the Skyward source, the raphael port,
the TeamWin r8q tree, read-only adb queries on the phone (vendor/bootloader `G780GXXSHEYJ1`, kernel
`4.19.325-cip137` `d4f3e5d1e72c`) and the APK of the phone's `S20FEUpdates` app. Nothing was written to the phone.

The raw phone dumps are kept outside this repository because they contain the device's serial number.

- Base when the port began: upstream `v0.5.2` (`f1a8297`).

## 1. How Skyward fits this device

Skyward does not build a recovery from scratch. It takes the kernel and ramdisk of an existing recovery image and
puts its Rust program on top (`skyward-pack recovery --stock <recovery.img> …`). It runs the phone's own vendor
services (keymaster, wpa_supplicant, …) inside the recovery. Everything device-specific lives in
`devices/<codename>.toml`.

How r8q differs from the devices Skyward assumes:

| Topic | Skyward assumes | r8q | Source |
|---|---|---|---|
| Slot layout | A/B or virtual A/B | **No A/B, has super** (single slot, `qti_dynamic_partitions`) | TeamWin `BoardConfig.mk`, UN1CA `target/r8q/config.sh` |
| Boot image header | v3/v4 | **v2** (v1 + embedded recovery DTBO + DTB) | TeamWin `BoardConfig.mk` (`--header_version 2`) |
| Flashing | `fastboot flash recovery` | **Odin**, AP slot, `.tar` | Samsung |
| Reboot targets | bootloader, edl | **download** (Samsung), no bootloader | TeamWin `TW_NO_REBOOT_BOOTLOADER`, `TW_HAS_DOWNLOAD_MODE` |
| Stock image source | Xiaomi OTA `payload.bin`, HTTP range download | Samsung firmware, `recovery.img.lz4` inside the AP tar | `skyward-pack/src/main.rs` `stock` |
| Firmware partition | `modem` | **`apnhlos`** (vfat) | TeamWin `init.recovery.qcom.rc` |
| /data | f2fs/ext4, FBE v2 + metadata encryption, KeyMint | f2fs, `fileencryption=aes-256-xts:aes-256-cts:v2+inlinecrypt_optimized`, metadata encryption (`keydirectory=/metadata/vold/metadata_encryption`). Services: **Keymaster 4.0** (`vendor.keymaster-4-0`, `keymaster-sb-4-0`), Gatekeeper 1.0, QSEECom. `ro.board.first_api_level=30` | the phone's `/vendor/etc/fstab.qcom` and `getprop` (measured). TeamWin's fstab is outdated (`ice`). |
| Touch and keys | loaded as modules | built into the kernel: `sec_touchscreen`, `gpio_keys`, `qpnp_pon`. No `/vendor/lib/modules` | `getevent -pl` (measured) |
| Vibration | kernel force-feedback events | `/sys/class/timed_output/vibrator` (Samsung) | measured |
| recovery partition | — | 82,694,144 bytes (`sda24`) | `/proc/partitions`, matches TeamWin |

## 2. Changes needed in upstream code (by file)

| # | What | Where | Status / source |
|---|---|---|---|
| K1 | **Header v0–v2 boot image** read/write | `crates/skyward-bootimg/src/image.rs` | **Done (local, uncommitted).** Written from AOSP `bootimg.h`/mkbootimg, not from the raphael port: v0, v1 and v2 with any page size; second, recovery DTBO and DTB kept; the DTBO offset and the SHA-1 `id` recomputed as mkbootimg does. Works around two abootimg-oxide 0.5.2 issues: `dtb_position` ignores the second-stage size, and `recovery_dtbo_addr` is really the DTBO offset and is not updated by the library. Stock `recovery.img` and `boot.img` (`G780GXXSHEYJ1`) round-trip byte for byte (73,748,480 and 55,877,632 bytes). 7 new tests; 957 workspace tests and both clippy runs pass. |
| K1b | **gzip ramdisk** | `crates/skyward-bootimg/src/ramdisk.rs` | **Done (local, uncommitted).** `Compression::of` tells gzip from LZ4 by its magic; `Ramdisk::decode` reads both (gzip as a multi-member stream); `encode_as` writes either, gzip at level 9 with no time or name, so the same entries pack the same. `skyward-pack recovery` and `repack` write the ramdisk the way the stock one came, so the phone's own kernel unpacks it as before; Xiaomi devices keep LZ4. The stock r8q recovery ramdisk (427 entries) unpacks, repacks and unpacks to the same archive; repacked it is 14,094,114 bytes against the stock 14,149,851. |
| K1c | **Interface typeface for r8q: Open Sans** | `resources/fonts/OpenSansVF.ttf`, `crates/skyward-ui/src/{font,lang,pages}.rs`, `app/{mod,act,state}.rs`, `skyward/src/ui.rs`, `skyward-pack` | **Done (local, uncommitted).** MiSans (20 MB, Xiaomi's licence) stays the upstream default; only the r8q image is packed with Open Sans (520 KB, OFL-1.1, from google/fonts `8b0a1d0f`, SHA-256 `36643644…b878`) and its `OpenSans-OFL.txt`, at the same ramdisk path `skyward/MiSansVF.ttf` plus the new optional `skyward/interface-license.txt` (`--font-license`). The licence page reads the typeface's name, copyright and licence from the font itself and, for an OFL font, shows the OFL row instead of the MiSans paragraph. Languages whose own name the typeface cannot draw (Chinese, Japanese with Open Sans) are left off the language page and give way to English; with MiSans none is left out (tested). **Fixed a crash**: rows centre text on the ink of 中, and a typeface without it panicked on the first frame; such a typeface now takes 中's MiSans box in proportion to its own capital height (MiSans unchanged, tested). The preview renders all 254 Turkish pages with Open Sans with the same 4 fit warnings as MiSans. |
| K0 | **Partition guard and read-only mode** | `crates/skyward-block/src/guard.rs` (new), `skyward-config` (`[partitions] protected`, `ramdisk::READ_ONLY`), every block-device write site, `skyward/src/ui.rs`, `skyward-pack --read-only`, `scripts/partition-sums.sh` | **Done (local, uncommitted).** See section 3a. Device-neutral: a device with no `protected` list and an image packed without `--read-only` behave exactly as before. 8 new tests. |
| K2 | **Zip install on a non-A/B device** | `crates/skyward-install/src/run.rs:474` and `:566`: `current_slot()?.context("not an A/B phone")` | Solved in the raphael port: r6/test61 installed a stock MIUI zip on the non-A/B layout. Its changes can be reviewed and reused (GPL-3.0, keeping attribution). See section 2a. **Also needed:** the ROM zip's first assertion is `grep -q v2 /etc/recovery.fstab || abort("E3000: This package does not support your currently installed recovery.")`. Neither Samsung's stock recovery fstab nor UN1CA's `target/r8q/installer/recovery.fstab` contains `v2`; the phone's own `/vendor/etc/fstab.qcom` does (`fileencryption=aes-256-xts:aes-256-cts:v2+inlinecrypt_optimized`). The r8q image must carry an `/etc/recovery.fstab` written from the phone's fstab. |
| K3 | **Re-flashing Skyward** ("Flash Skyward again") without slots | `run.rs:635` `kept.wanted(next)` | Assumes A/B. Needs a path that writes the single `recovery` partition. |
| K4 | **Reboot to download mode** | `skyward-sys` `Power::Download`, `skyward-config` `[device] download_mode`, `skyward/src/ui.rs` `power`, `rescue_target`, `skyward-ui` reboot page | **Done (local, uncommitted).** `reboot,download` is what Samsung's kernel maps to `PON_RESTART_REASON_DOWNLOAD` (`drivers/samsung/debug/sec_debug.c`). With `download_mode = true` (r8q only) the reboot page lists "Download" in the bootloader's place and no EDL, the bootloader target (fastboot page, `adb reboot bootloader`, `adb reboot download`) powers to Download, and EDL is refused. Without it, as before (tested both ways). |
| K5 | **Odin package** | `scripts/pack-odin.sh` | **Done (local, uncommitted).** LZ4 frame with 4 MiB blocks and content size (`B6I`, the same frame header as Samsung's own `recovery.img.lz4`), ustar with root owner and no macOS metadata, trailing `<md5>  <name>.tar`. Checked: the MD5 line verifies, and the stock recovery packed and unpacked comes back byte for byte. |
| K6 | Taking the stock image out of Samsung firmware | `skyward-pack stock` only reads Xiaomi `payload.bin` | Not needed at first: `recovery --stock` takes a local file. Extract `recovery.img.lz4` from the AP tar by hand. A Samsung path for `stock` can come later. |
| K7 | `avbctl` and the slot suffix | `crates/skyward-install/src/commands/avbctl.rs:95` | Check with a test that an empty suffix is handled correctly. |
| K8 | Decryption | `crates/skyward-crypto` | The layout is FBE v2 + metadata encryption, close to what Skyward already decrypts on newer devices. But the key service is HIDL **Keymaster 4.0** (Samsung + QTI StrongBox), not KeyMint. Raphael's `keymaster.rs` talks to HIDL Keymaster 4.0 and can serve as a reference. The ROM's `CHANGES.md` says Android 17 vold rejects this vendor's auth token format; expect the same mismatch in recovery. **Last phase**; OrangeFox cannot decrypt today either. |
| K9 | Dual boot | `skyward-systems` | Needs `init_boot` and A/B. **Out of scope.** |
| K11 | **Battery reading stopped the recovery** | `crates/skyward-info/src/lib.rs` `said_online` | **Done (local, uncommitted), found on the phone.** Skyward reads the `online` file of every power supply but the battery, and Samsung's `max77705-fuelgauge` answers it with EINVAL. `skyward info` failed with it, and `ui.rs` reads the same at start with `?`, so the recovery would have stopped before its first frame. EINVAL is now taken as offline, as NotFound and WouldBlock were; tested. |
| K12 | **SELinux in Samsung's stock recovery** | `skyward-pack/src/sepolicy.rs` (new), `skyward-config` `[selinux] permissive` | **Done, found on the phone (A1 first boot).** Samsung loads `/sepolicy` with no permissive domain and its kernel logs no denials. Skyward made `/skyward/run` but could not open `recovery.log` in it (EACCES as root), exited, and init restarted it every 5 s: the phone stayed on its logo, and the PMIC's "recovery" restart reason kept it there through forced restarts. The packer now sets the `recovery` type's bit (value 765) in the policy's permissive map, and only that; the rest of the policy is byte for byte the stock one (checked). 4 tests. |
| K13 | **Startup on a phone without A/B** | `skyward/src/main.rs` `recovery()` | **Done.** `prepare(&cfg, booted_slot()?)` would have stopped the recovery next ("not an A/B device"). With `ab = false` the pages start without the partitions in super, logged. Mapping super on a single-slot phone is part of K2. |
| K14 | **Read-only mode cannot strand the phone** | `skyward/src/main.rs` | **Done.** In read-only mode a failed recovery starts the system (after logging) instead of being restarted forever, and the recovery starts the system on its own after 10 minutes in any case. |
| K15 | **Other startup checks, found by reading the code against the phone** | `skyward-ui/src/surface.rs`, `skyward/src/ui.rs` `Backlight`, `skyward-config` `[display] backlight_normal_max`, `skyward/src/main.rs` | **Done.** (1) The display set-up required a `dsc_mode` connector property for DSC panels; Samsung's driver has none (its panel is `sde_dualpipe_dscmerge`), so it is optional now, and `frame_trigger_mode` without `posted_start` is skipped. (2) The backlight's normal maximum was read from Xiaomi-only device-tree properties (`mi,*`) and would have failed; the device file can give it (`backlight_normal_max = 255` for r8q, max 486, to measure). (3) A failed recovery in read-only mode offers adb for 3 minutes before starting the system, so its log can be read. (4) `su` (adbd's root shell) is permissive too. |
| K16 | **A1b on the phone: UI up, no adb** | `devices/r8q.toml` `[selinux]`, `skyward/src/ui.rs` | **Done.** Read from the next Android boot's bug report (`LAST KMSG (/proc/last_kmsg)`): Skyward came up (guard marked 74 partitions in read-only mode, clock set, pages in English), but adbd aborted (signal 6) within 30 ms of each start, so the port stayed at `none` and the computer saw no device. adbd starts as root and moves its shell to `u:r:su:s0`, which a user-build policy does not let adbd do; `adbd` is now permissive too. Separately, opening Advanced → Update stopped the recovery ("only an A/B phone has an update to merge"); ReadUpdate, Mount, Unmount and Relabel now say so on a phone without slots and carry on. A1c: `1f87e338…08bb7`. |
| K17 | **A1c on the phone: accepted, read-only** | — | **Passed (2026-12-10).** Flashed with Heimdall (Download mode, `sudo`; macOS's CDC-ACM driver holds the port otherwise). UI, touch and Turkish pages; adb as root (`u:r:su:s0`, SELinux enforcing with only recovery/adbd/su permissive); `ro.product.device=r8q`; reboot page offers Download and no EDL; guard in read-only mode holds 74 partitions, `efs`, `xbl`, `persist`, `sda` marked read-only, none missing. **Partition sums at the start and the end of the session are identical (54 partitions).** Open: adb drops when Skyward switches the port to MTP+adb (`sys.usb.config_disable` is unset on Samsung, so `skyward-mtp.rc` never starts adbd); turning file transfer off brings adb back. Backlight: raw 42 of max 486 at the default setting. Lesson: never run `/system/bin/recovery <cmd>` from a shell on the phone: called by that name it starts a second recovery service (it did, failed on the DRM commit and was killed); copy it to `/tmp/skyward` first. |
| K18 | **K2: installing on a phone without A/B** | `skyward-install/src/run.rs` `run_script`, `cache_writable`; `skyward-vab` `mount_single`, `release_single`; `skyward/src/main.rs`, `ui.rs` `detach` | **Code done, not tried on the phone (needs a writable image).** Without slots: the partitions in super are mapped and mounted read-only from metadata slot 0 at start (`/vendor`, `/odm`, `/mnt/system`, `/mnt/product`), so the phone's fstab reads; before a script they are unmounted and left mapped read-only, so Android's updater can take them apart and remap them (`update_dynamic_partitions`, `map_partition`) and the kernel update script finds `/dev/block/mapper/system`; no slot mapping, no keep/reflash (one recovery partition), no dual-boot check; `/cache` is mounted writable first (only where writing is allowed), so the kernel update's `boot.bak` lands on disk, not in memory; image flashing says it is not supported yet instead of stopping. Checked against the ROM's `updater-script` and the kernel zip's `update-binary`: every command they run is in the stock ramdisk or Skyward (`unzip -o -q -d` tested), `ro.boot.dynamic_partitions=true` is in the stock `prop.default`. |
| K19 | **adb beside file transfer; the recovery binary from a shell** | `skyward/src/main.rs` | **Done.** `sys.usb.config_disable` is set to 0 at start where it is unset, so `skyward-mtp.rc` starts adbd beside MTP. `/system/bin/recovery` started with arguments reads them as a command line instead of starting a second service. A1d (read-only, with K18 and K19): `9e33728e…0321c`. |
| K20 | **The stock recovery kernel reads no EROFS** | measured on the phone (A1d) | All four partitions in super (system, vendor, product, odm) are EROFS (magic `e2e1f5e0` at 1024, read from super), and Samsung's 4.19.113 recovery kernel has ext4 and f2fs only: `mount_single` cannot mount any of them, so the phone's own fstab and the installed system cannot be read. The ROM's updater writes blocks and is not affected. The fstab now falls back to the recovery's own `/system/etc/recovery.fstab` (it has `/cache`), so a kernel update's `boot.bak` still lands on disk (tested). **The real fix is A4: the device's own kernel, which has EROFS.** |
| K21 | **A4a: the device's own kernel in the recovery** | `skyward-pack recovery --kernel --dtb --recovery-dtbo` | **Passed on the phone (2026-12-10).** Boots `4.19.325-cip137-st21-perf-g5d2bb38bd6ac`; EROFS in `/proc/filesystems`; `mount_single` mounted system on `/mnt/system`, vendor on `/vendor`, product on `/product`, odm on `/odm` (all erofs, ro); `/vendor/etc/fstab.qcom` reads (`/cache`, `/data`, `/metadata`); the installed ROM reads (`ro.s20fe.rom_abi=1`, `ro.unica.version=3.2.1-2026.12.10-ota-test`); adb root, MTP beside adb; no panic, `kupdate` window 180 s not hit. **54 partition sums identical at the start and end of the session.** Open: the About page's Android version and patch are empty (`installed_props` wants a slot). Was: Kernel `4.19.325-cip137-st21-perf-g5d2bb38bd6ac` (gzip, 21.7 MB) and its DTB from the kernel release `kernel-2026.12.10` (checksums verified against its `SHA256SUMS`), recovery DTBO = the ROM's `dtbo.img` table (12 entries, 5,128,629 B): the same kernel, DTB and DTBO Android boots with. Command line identical to the stock recovery's. Header OS version/patch kept from the stock recovery. Read-only. `5230526d…5c31`, 48 MB of 82.7 MB used. |
| K22 | **A2: first real install, passed (2026-12-11)** | — | Writable image (own kernel), written from OrangeFox with `dd`. `adb sideload S20FE-kernel-2026.12.10.zip`: `/cache` mounted writable for the script, the script read the installed ROM (ABI 1) through `/dev/block/mapper/system`, installed in `full` mode, backed up the old boot to `/cache/kupdate/boot.bak` (on disk, `ec5e21a8…`), read back the new one (`1eb7f0a6…`). Android booted `4.19.325-cip137-st21-perf-g5d2bb38bd6ac`. Partition sums: of the 52 protected, only `persist`/`mdm1m9kefs2` (written by OrangeFox before Skyward ran) and `param` (the bootloader, every start) changed. |
| K23 | **Samsung's sticky recovery restart reason** | `skyward-install/src/commands/reboot.rs`, `[device] reboot_command` | **Done, not yet tried.** Read from the kernel (`sec_debug.c`, `msm-poweroff.c`): `reboot,recovery` sets the PMIC reason RECOVERY, and only a reboot with no reason, one starting with `adb`, or one in Samsung's table writes NORMALBOOT; anything else, `reboot,shell` from the stock `/system/bin/reboot` among them, leaves RECOVERY standing, so `adb reboot` in recovery came back to the recovery. Skyward's `reboot` (linked in place of the stock one when the device asks) gives no reason for no target, as Skyward's own "System" does, and passes every target through unchanged. Samsung's protection stays: a crash or forced restart in recovery, and the `kupdate` panic net (which writes RECOVERY itself), go through no userspace reboot. |
| K24 | **A kernel update's way back** | `skyward/src/kupdate.rs`, `skyward-ui` home row, `skyward-install` `targets_without_slots` | **Done, not yet tried.** Where `/cache/kupdate/pending` names the kernel in `boot` (its `new_sha256`) and `boot.bak` matches both `boot.bak.sha256` and `pending.old_sha256`, the home page shows "Kernel update not confirmed yet" (orange); where the last start in `/proc/last_kmsg` (after its last `Linux version`) holds `kupdate: panic `, "The new kernel didn't start" (red). Tapping installs `boot.bak` as an image: on a phone without slots an image goes only to boot, dtbo or recovery (`Place::Single`), the user swipes to confirm, the guard is asked before a read-only mark is lifted, and the write is read back. Nothing is put back on its own; read-only mode does not start the system after such a panic. `/cache` stays mounted read-only for the image install. After a restore the row goes, as `boot` no longer holds the new kernel. Open: what the Kernel updates app does with `pending` after a restore (it is left as it is). |
| K25 | **About page, dsmsd, vbmeta_samsung** | `skyward-info` `installed_props_without_slots`; top-level `stopped`; `[partitions] protected` | **Done, not yet tried.** The installed system's properties are read from `/mnt/system`, `/vendor`, `/product`, `/odm` (Android version, patch, `ro.vendor.build.version.incremental`). `stopped = ["dsmsd"]`: the packer writes `system/etc/init/skyward-device.rc` (`on boot / stop dsmsd`), as Samsung's dsmsd exits at once in recovery and init restarted it every 5 s. `vbmeta_samsung` joins the 52 protected partitions (53). |
| K26 | **Sideload from a shell; a bad request no longer stops the recovery** | `skyward-sys/src/control.rs`, `skyward/src/ui.rs` `take_in`, `sideload_asked`; `skyward-ui` `App::sideload_asked`; `skyward-install/src/commands/twrp.rs`; `skyward-config` `ramdisk::COMMANDS` | **Done, tested on the computer, not yet on the phone.** Found 2026-12-12: another session could not start sideload from adb, which `install.ps1` does with `twrp sideload` (OrangeFox, TWRP), and the recovery socket took only `f`/`r`. Worse, a byte it did not know, or a connection that sent nothing for 1 s, was an error that ended the pages' loop (`c.requests()?`): any program on the socket could stop the recovery. Now (1) such a connection is logged and let go, a byte asking for nothing is answered `refused:`, and at most 8 connections are taken a turn; (2) `s` asks for sideload and is answered in one line, `ok`, `busy: <work under way>` or `refused: <why>`, checked against every kind of work the recovery may have under way and against file transfer, and written **before** the port leaves adb for sideload, which takes the asking shell with it; sideload starts only once that answer has been written, so a `twrp` that gave up waiting leaves no sideload behind it; (3) `/system/bin/twrp` links to the recovery binary: `twrp sideload` asks and ends 0 on `ok`, 2 on `busy`/`refused` with the reason, 3 when no answer came (check `adb get-state`), 1 for any other command; (4) `/system/bin/skyward` links to it too, so `skyward sideload` does the same under Skyward's own name, for our scripts and agents (`twrp` stays for scripts written for TWRP/OrangeFox). With `skyward` on the path, `skyward recovery` from a shell is refused while the service runs (it would start a second one, as in K17). `ok` means accepted: the shell that asked may close before it prints it, and `adb get-state` = `sideload` is what tells. Not limited to r8q: every device's image links `twrp` and takes `s`. The service ignores SIGPIPE (only the linked commands set it back), so a program that hangs up early cannot stop it. The sideload USB id is `0xD001` in the stock `init.rc` (`configfs=1` branch) as OrangeFox's, so `install.ps1`'s check holds. A `twrp` run against an image older than this one finds no command; `s` sent by hand to such an image stops its recovery. |
| K27 | **Format Data / factory reset** | `skyward-crypto/src/encryption.rs` `made_here`, `skyward/src/wipe.rs` `reformat_of`, `devices/r8q.toml` `[wipe] data_made_here`, `careful_reset` | **Done, not yet tried (never run on the phone).** Both are device options, off by default: a phone whose configuration does not set them (every Xiaomi one) resets exactly as before. The vendor's `/data` line is not `formattable` and has `keydirectory=/metadata/vold/metadata_encryption` (metadata encryption, dm-default-key), so the reset was refused. Now `/data` is made here as a plain f2fs, the table's way, and `/metadata` is made afresh after it, as AOSP's recovery (`WipeData`: data, cache, metadata) and Samsung's stock recovery (`time format /metadata`) do. Why the next boot works, read from the ROM's own binaries: Samsung's `libfs_mgr.so` skips the raw mount and maps the old key (`mountFstab`) only while `/metadata/vold/metadata_encryption/key/encrypted_key` or `/metadata/sec_backup/metadata_encryption/key/encrypted_key` exists; both go with `/metadata`. With no key, AOSP's path runs: the plain f2fs mounts read-only, `encryptFstab` → vold `encrypt_inplace` under a new key (Samsung's vold has it, with an `encrypt_done` marker). A zeroed partition would not do here: not `formattable`, so `mountFstab` runs, and finds no key. This is the path this phone's first install already took: the stock G780G table has `fileencryption=ice` and no `keydirectory`, so there was no key in `/metadata` when OrangeFox's Format Data (which does not touch `/metadata`: `TW_INCLUDE_CRYPTO := false`) made the plain f2fs, and the ROM encrypted it in place on first boot. A key whose `keydirectory` is not under `/metadata` is still refused. If the first boot is cut off while it encrypts, the phone goes back to the recovery: run Format Data again. Android's `--wipe_data` (Settings → reset) and the rescue wipe take the same path now. Before anything is written, the reset finds both partitions and `make_f2fs`/`mke2fs` and lets go of `/data` and `/metadata`; any failure there stops it with nothing erased (`Stop::Unready`). A failure after writing has begun says so (`Stop::Unfinished`): the phone may not start, run the reset again before starting it. The reset and image flashing now refuse a battery under 20% (15% charging), as installs do, and making the cache partition afresh (reset or filesystem page) keeps a kernel update's way back (`/cache/kupdate`) whole and the mark of a cut-off install, besides the logs. |
| K10 | Vibration | `crates/skyward/src/haptics.rs` (force-feedback) | Needs a second path for Samsung `timed_output` (`/sys/class/timed_output/vibrator/enable`, `intensity`). Low priority. |

### 2a. Compatibility with the Kernel updates app (`S20FEUpdates`)

The flow below was read from the strings in the phone's `/system/priv-app/S20FEUpdates/S20FEUpdates.apk`
(package `io.github.yatogamiraito.s20feupdates`):

1. Downloads `https://raw.githubusercontent.com/YatogamiRaito/s20fe-kernel/ota/updates.json` and its `.sig`, and
   verifies the signature.
2. Downloads `kupdate.zip` to `/cache` and prepares `/cache/recovery/block.map` with `uncrypt`.
3. Sends `--update_package=@/cache/recovery/block.map` with `RecoverySystem.rebootRecoveryWithCommand`. The command
   is written to the BCB in misc.
4. Result files: `/cache/recovery/kupdate-result.txt`, `/cache/recovery/kupdate-probe.txt`.

What Skyward already has:
- The exact command appears in a test in `crates/skyward-sys/src/bcb.rs`:
  `asked("boot-recovery", &["--update_package=@/cache/recovery/block.map", …])` → `Work::Update`.
- `crates/skyward-install/src/asked.rs`: on a phone with a separate `cache` partition it finds the map at
  `/cache/recovery/block.map`. r8q has a `cache` partition (measured).
- **Missing piece is K2:** the `Work::Update` install asks for an A/B slot at `run.rs:566`. Once that is fixed the flow
  is expected to work. The zip's `update-binary` must be tried in Skyward's environment (toybox and the commands
  Skyward provides). `/cache` must be mounted writable so the zip can write `kupdate-result.txt`.

The kernel side of the `kupdate` safety net (`drivers/power/reset/msm-poweroff.c`) writes no BCB. It only leaves the
same restart reason as `adb reboot recovery`, so it does not depend on the recovery. Screen to add in Skyward (A3):
when the recovery starts without a command, `/cache/kupdate/boot.bak` exists and the last boot ended in a panic,
offer "go back to the previous kernel".

## 3a. Safety (K0)

What can go wrong when a recovery port is tested, worst last, and what holds it back:

| Risk | Outcome | Held back by |
|---|---|---|
| Skyward does not start | Android still starts; Odin puts OrangeFox back | nothing needed |
| A wrong write to boot, dtbo, vbmeta or super | Android does not start; Odin, then reinstall | read-only mode first; per-partition sums before/after |
| Data wiped or metadata broken | data lost (it is encrypted) | backups; wipes refused in read-only mode |
| EFS/IMEI partitions written | no network, IMEI lost | **guard**: never written |
| Bootloader partitions or a whole disk written | hard brick | **guard**: never written |

The guard (`skyward-block/src/guard.rs`):

- **Configuration.** `[partitions] protected` in `devices/<codename>.toml` names partitions the recovery never writes. Empty
  unless named, so upstream devices are unchanged. On Xiaomi A/B phones a list must not name bootloader partitions, since
  their own OTA writes the inactive slot's. r8q holds 52: the whole disks `sda`–`sdd`, the boot chain and firmware,
  and the identity/calibration partitions (efs, sec_efs, persist, modemst1/2, fsg, fsc, mdm1m9kefs*, param, steady,
  keydata, keyrefuge, keystore, ssd). It leaves writable what the ROM and kernel zips write (super, boot, dtbo, prism)
  and what the recovery needs (recovery, cache, userdata, metadata, misc), plus logs, optics, persistent and vbmeta.
- **Two layers.** At start (`ui::run`) each held partition is marked read-only in the kernel (`BLKROSET`), so a write
  through its block device fails with EPERM from anything, an install script's `dd` included. Skyward's own writes ask
  the guard first: flashing images (`install/image.rs`), re-flashing itself (`keep.rs`, before it lifts the mark),
  discards and mkfs (`block/erase.rs`), restoring backups, `avbctl`, the `zstd` an install script runs, super metadata,
  dual-boot areas. That also covers what the kernel's mark does not stop on 4.19: `BLKDISCARD`, and a mark taken off.
- **By device number.** A partition is held by whatever path reaches it (`/dev/block/sda24`, `by-name/recovery`, a
  link made later). Programs an install script starts read the same list from the ramdisk's `skyward/device.toml`.
- **Read-only mode.** `skyward-pack recovery --read-only` puts `skyward/read-only` in the ramdisk. Skyward then refuses
  a write to every device but misc, whatever path reaches it (logical partitions through device-mapper and loop
  devices included), and refuses to start installing, wiping or restoring. It marks read-only in the kernel every
  by-name partition but misc and the filesystems it mounts itself (userdata, metadata, cache), so those still mount
  and its own settings (`/metadata/skyward/settings.json`) and logs are still written as files. Misc stays writable:
  the recovery clears its command there, or the phone would loop into recovery.
- **Marked before anything mounts.** The recovery marks before it mounts persist for the clock, so persist's journal
  is never replayed (a replay writes it; with the mark, a mount that needs one fails and the clock is left unset,
  which is not fatal). A held partition already mounted writable is left unmarked and logged, as the mark would
  fail its filesystem's next write (efs, sec_efs and persist have `errors=panic`). The stock recovery's init mounts
  none of them (checked in its rc files).
- **Fails closed.** With the read-only mark present, read-only mode holds whatever else goes wrong (no by-name folder:
  every device is refused, misc too). A configuration that does not parse is held as read-only mode. Names in
  `protected` the phone has no partition of are logged (`guard: held, but the phone has no partition of: …`).
- **Not covered:** a root adb shell can lift the mark on purpose; file-level changes in mounted filesystems (file
  manager) are the user's own; a filesystem or hardware fault.

Before/after check: `scripts/partition-sums.sh take <serial> devices/r8q.toml before.txt` in recovery (root adb), the
test, `take … after.txt`, then `compare before.txt after.txt`. Reads only.

On-phone acceptance of K0 (first boot, read-only image): `dmesg | grep guard:` says read-only mode and lists the marked partitions; `dd` of one
block to a held partition fails with EPERM; installing a zip stops with the read-only message; sums unchanged.

## 3. Lessons from the raphael port (chen2940/Skyward_rapheal, r6, `384aa50`)

- 149 files differ from upstream 0.5.1 and 27 files are new. One person wrote it in about two weeks. It is the
  closest existing example of a non-A/B Qualcomm device.
- **Their self-built recovery kernel did not boot.** `docs/raphael-skyward-kernel.md` says "启动门槛：未通过"
  (boot gate: not passed), so they continued with another (TWRP-derived) kernel. Lesson for us: **start with
  Samsung's stock recovery kernel**, and switch to our own kernel only after Skyward boots.
- They deliberately enable each new feature read-only first, then try the writing operations one by one, each with
  a way back. We should follow the same approach.
- Their packed image keeps the stock AVB properties (`com.android.build.boot.os_version`, `…security_patch`), which
  keymaster checks. We must carry these over from the stock recovery too.

## 4. Phases and acceptance criteria

**A0 — On a computer, no phone**
- Toolchain: `rust-toolchain.toml` wants Rust 1.100.0 with the `aarch64-linux-android` target; the README wants
  NDK r29 and `cargo-ndk`. The current development Mac has Rust 1.95 and NDK r27/r28.
- `cargo test --workspace`, and `skyward-preview` PNG output of the pages at the r8q screen size.
- Acceptance: tests pass, `devices/r8q.toml` is read, the preview is correct at 1080×2400.

**A1 — First boot** (Samsung stock recovery kernel + Skyward)
- Base: the `recovery.img` of firmware **`G780GXXSHEYJ1`**. This is the newest SM-G780G build found: Android 13,
  October 2025 security patch. The phone's bootloader and vendor are on the same build (measured). Keymaster checks
  the security patch date in the recovery's AVB properties, so taking the base from the same build as the vendor is
  the safest choice. `G780GXXU3DVK5` is the oldest build the ROM accepts; it is older.
- Do K1, K4 and K5. Flash only `recovery` with Odin, **packed with `--read-only` first**. Way back: keep the current
  OrangeFox `.tar` at hand. Before: back up data and, in OrangeFox, the EFS group to the computer; take partition sums.
- Acceptance: display, touch, power/volume keys, `adb shell`, `uname -r`, reboot (system, recovery, download).

**A2 — Install paths** (K2, K3, K7)
- ROM zip and kernel zip (`S20FE-kernel-*.zip`) through `adb sideload`; a zip from internal storage.
- **The Kernel updates app's path:** the package and `block.map` in `/cache`. Skyward already has
  `skyward-install/src/blockmap.rs` and `asked.rs`.
- `install.ps1` expects USB PID `D001` during sideload. Check Skyward's sideload USB ID and adapt either the script
  or Skyward.
- Acceptance: ROM update with data kept, kernel update, `kupdate` panic → recovery → writing `boot.bak` back.

**A3 — ROM integration**
- A screen that shows the `kupdate` panic and a one-tap "go back to the previous kernel" button.
- Refuse installs on models other than SM-G780G (SM-G781x).
- Skyward self-update from this project's GitHub releases.
- Acceptance: each on a real device, including its way back.

**A4 — Our own kernel**
- Replace the base kernel with `s20fe-kernel` (`Image.gz` + `dtb` + recovery DTBO). Because of raphael's boot
  failure, first build a test image that changes only the kernel and keeps the ramdisk byte for byte.
- Acceptance: the same A1 and A2 tests. After this, no third-party recovery remains in the release.

**A5 — Extras**
- EFS/IMEI backup (`[backup] efs`), Wi-Fi (QCA6390), MTP, decryption (K8).

### The ROM zip (`S20FE-OneUI9-2026.12.09-2.zip`, SHA-256 `b3080557…ab54`, verified)

Read from its `updater-script` (UN1CA 3.2.1-2026.12.09-2, AOSP `update-binary`, static aarch64):

- Asserts, in order: `getprop("ro.product.device") == "r8q"`; `grep -q v2 /etc/recovery.fstab` (E3000, see K2);
  bootloader not older than `G780GXXU3DVK5`.
- Writes: dynamic partitions in super (`update_dynamic_partitions` with `dynamic_partitions_op_list`, then
  `block_image_update` through `map_partition` for system 6,035,046,400 B, vendor 1,132,904,448 B, product
  934,187,008 B, odm 704,512 B); `dtbo.img` and `boot.img` to `/dev/block/bootdevice/by-name/{dtbo,boot}`; mounts
  `prism` (ext4) and edits one file in it with `sed`. Nothing else: none of the 52 protected partitions.
- Needs from the recovery: `/system/bin/{grep,test,sed}` (present in the stock ramdisk as toybox links) and
  `ro.product.device`, which init derives from `ro.product.{system,vendor}.device=r8q` in the stock `prop.default`
  (to confirm on the phone).
- This zip is K2's acceptance test.

### Stock recovery image (`G780GXXSHEYJ1`, region TUR)

Taken from `AP_G780GXXSHEYJ1_…_meta_OS13.tar.md5` (Samsung trailing MD5 `178332e78de8ac7de0e8dfbb9eca0427`, verified).

| | `recovery.img` |
|---|---|
| SHA-256 | `7940aca8784d944d64d87fb054aaa4df38ff2792919323c805dd795794bfb9ca` |
| Size | 82,694,144 bytes, exactly the partition size |
| Header | **v2**, page size 4096, header size 1660, name `SRPUB26A017` |
| Kernel | uncompressed `Image`, 53,479,436 bytes, `4.19.113-27223811`, built 2025-09-30. The same kernel as stock `boot.img` |
| Ramdisk | gzip cpio, 428 entries: `init`, `system/bin/recovery`, `system/bin/adbd`, `init.recovery.qcom.rc`, `init.recovery.samsung.rc`, `system/etc/init/hw/init.rc`, sepolicy and `*_contexts` |
| Recovery DTBO | 4,530,027 bytes at offset 67,637,248 (magic `d7b7ab1e`) |
| DTB | 1,580,275 bytes (magic `d00dfeed`) |
| OS version / patch | 11.0.0 / 2025-10 (header fields) |
| After payload | `SEANDROIDENFORCE` + `SignerVer02` (Samsung signature block) |
| AVB footer | hash descriptor for `recovery`, SHA-256, algorithm 2 (SHA256_RSA4096); **no** `com.android.build.*` property descriptors, unlike Xiaomi. The patch level comes from the header. |

`skyward-pack list recovery.img` fails with `header version 2 predates the ramdisk-only layout`, which confirms K1.
K1 must keep the recovery DTBO, DTB, OS version and patch fields, and decide what to do with the Samsung signature
block. An unlocked bootloader boots unsigned images with a warning.

## 5. License and distribution

- Skyward is GPL-3.0-or-later. The fork's source is public; that is enough, no separate source archive is needed.
- Code taken from the raphael port is GPL-3.0 as well. Keep the attribution.
- `resources/fonts/MiSansVF.ttf` is under Xiaomi's MiSans license and stays the upstream default. The r8q image is packed
  with `resources/fonts/OpenSansVF.ttf` and `--font-license resources/fonts/OpenSans-OFL.txt` instead (see K1c).
- **Security:** adb in Skyward is a root shell that asks for no authorization (README). This matters more once
  decryption is added; say so plainly in the release notes.

### Space in the recovery partition

The partition is 82,694,144 bytes and the stock image ends at 73,748,480, leaving about 8.9 MB. Measured with gzip -9:
Skyward's binary (10.5 MB) packs to 5.0 MB; with MiSans and Kirk Mono the additions would pack to 19.5 MB and not fit,
with Open Sans, Kirk Mono and both licence files to 5.5 MB. `skyward-system-init` is not counted yet. If room runs short, the stock
kernel is an uncompressed 53 MB `Image`; TeamWin's r8q recovery boots a gzipped kernel on the same bootloader.

## 4a. The A1 image (read-only first boot), built 2026-12-10

`~/Desktop/r8q-skyward-a1/` (outside the repository): `recovery.img` (82,694,144 B, SHA-256 `b057223b…81c7`) and
`Skyward-r8q-A1-salt-okunur.tar.md5` for Odin's AP slot (`0c825802…5298`), listed in its `SHA256SUMS`. Built with:

```sh
skyward-pack recovery --stock recovery.img(G780GXXSHEYJ1) --binary skyward --system-init system-init \
  --config devices/r8q.toml --font resources/fonts/OpenSansVF.ttf --font-license resources/fonts/OpenSans-OFL.txt \
  --mono resources/fonts/KirkMono-Regular.ttf --mono-license resources/fonts/KirkMono-OFL.txt \
  --recovery-fstab devices/r8q.recovery.fstab --read-only --out recovery.img
scripts/pack-odin.sh Skyward-r8q-A1-salt-okunur.tar.md5 recovery.img
```

Checked on the computer: header v2; kernel, recovery DTBO, DTB, OS version/patch and command line byte for byte the
stock ones; DTBO offset moved with the larger ramdisk (73,277,440) and the SHA-1 id right; gzip ramdisk of 443
entries (Skyward as `system/bin/recovery`, its command links, `skyward/device.toml` = `devices/r8q.toml`, Open Sans
with its licence, `skyward/read-only`, the `v2` recovery.fstab, adb root props, `ro.product.{system,vendor}.device`
kept); unsigned AVB footer, rollback index 0 as stock; about 3.3 MB of the partition left.

Test on the phone (needs the user's go-ahead: it writes the recovery partition):

1. Before: `scripts/partition-sums.sh take` already done in OrangeFox (`ozet-baslangic.txt`), EFS copied.
2. Odin, AP = the `.tar.md5`, nothing else; auto-reboot off. Then from Android `adb reboot recovery`.
3. If the screen stays dark or the phone loops: hold Volume Down + Power to restart; Android starts as before
   (only recovery was written). Flash OrangeFox back with Odin; in OrangeFox read `/sys/fs/pstore/console-ramoops*`.
4. Acceptance: picture and touch; keys; `adb shell id -u` is 0; `dmesg | grep guard:` says read-only mode and that
   the guard marked before the clock; `skyward guard --read-only`; `blockdev --getro` is 0 on userdata, metadata,
   cache and recovery (marking the whole LUNs sda–sdd must not mark their partitions); `getprop ro.product.device` is
   r8q; the reboot page lists Download and no EDL; installing is refused with the read-only message. Back in OrangeFox,
   `partition-sums.sh take` + `compare`: **none of the 52 protected partitions, nor boot, dtbo or vbmeta, changed.**
   `recovery` will show as changed (it was flashed, twice), and `misc` and `metadata` may (the recovery clears its
   command and keeps its settings there).
5. While Skyward A1 is installed, ROM updates and kernel OTAs do not work (read-only). Put OrangeFox back after.

## 4b. Next test on the phone: A2b (writable, built 2026-12-11)

`recovery.img` SHA-256 `84e4eded70a77e57c74d88d9030d4059afe613b555357327da408dbdef5c16aa`, packed like A2 (own kernel, DTB,
the ROM's DTBO, `--recovery-fstab`) from this branch. Write it as A2 was (OrangeFox `dd`, or Download mode). Check:

1. `dmesg | grep skyward:`: guard holds 53 partitions; system, vendor, product, odm mounted.
2. About page: Android version and security patch shown.
3. No `dsmsd` restarts in `dmesg` (`init: ... 'dsmsd'`).
4. `adb reboot` with no target from Skyward starts Android, not the recovery (K23); `adb reboot recovery` still the recovery.
5. Way back (K24), only while `pending` still names the kernel in boot (it does if Android was not unlocked since an
   update): home page shows the orange row; tap it, check the flash page offers **boot** only, cancel or swipe. After
   a restore, Android starts on the previous kernel, and `/cache/kupdate/boot.bak` is what `boot` holds.
6. Partition sums before/after (`scripts/partition-sums.sh`): no protected partition changed.

## 5a. Checked on the phone, in OrangeFox, without flashing (2026-12-10)

The phone was rebooted into OrangeFox and read with root adb; nothing was written to its partitions. Raw output
stays outside the repository (it holds the serial number, and the EFS copies hold the IMEI).

- **EFS copies.** efs, sec_efs, persist, modemst1/2, fsg, fsc, mdm1m9kefs1/2/3/c, param, steady, keydata and
  keyrefuge (130 MB) copied to the computer, each checked against the SHA-256 the phone computes. persist needed a
  second copy: the first was taken while OrangeFox mounted it.
- **Baseline sums** of 54 partitions (`scripts/partition-sums.sh`).
- **Skyward runs on the phone.** The aarch64 build, pushed to `/tmp` (RAM) and removed after: `bcb` reads misc
  (empty); `lp --slot 0` reads super (system 6,035,062,784 B, vendor, product, odm in `qti_dynamic_partitions`);
  `kms` finds the DSI panel `ss_dsi_panel_EA8079B_AMS646YB01_FHD`, 1080×2400, command mode, 120 and 60 Hz;
  `slot` says not A/B; `info` failed on the fuel gauge (K11) and works with the fix.
- **Guard.** `skyward guard --config r8q.toml` finds all 52 protected names, none missing, each with its device
  number (efs 8:9, xbl 8:17, …). `skyward guard --read-only` would mark 78 of the 82 partitions.
- **OrangeFox's working setup.** Its `/etc/recovery.fstab` passes the ROM's `v2` check through the userdata line
  (`fileencryption=aes-256-xts:aes-256-cts:v2+inlinecrypt_optimized`), the same as the phone's `fstab.qcom`. In
  recovery adb its USB gadget is `18d1:d001` on `a600000.dwc3`, what `install.ps1` expects.
- **Hardware in recovery.** Touch `sec_touchscreen` (multitouch), keys `gpio_keys` and `qpnp_pon`; no
  `timed_output` vibrator under this kernel; backlight `panel0-backlight`; battery full 4,034,000 / design
  4,500,000 µAh, cycle count not readable (`battery_cycle=-1`).
- **Kernel's read-only mark.** On a loop device over a file in `/tmp`, a write after `blockdev --setro` copied 0
  bytes. `blkdiscard` is not in OrangeFox, so discard was not tried (the guard refuses it anyway).
- **Kernel updates.** No `/cache/kupdate` yet: the kernel OTA has not run on this phone. misc is empty.

## 6. Read-only data collected from the phone (2026-12-10, done)

The findings are in the table in section 1 and in `devices/r8q.toml`. `/proc/bus/input/devices` and
`/sys/class/leds` are not readable by the shell user (permission denied). The commands can be run again later; all
of them only read, with no `settings put`, `setprop` or writes:

```sh
S="adb -s <serial> shell"
$S ls -l /dev/block/by-name/                              # partition names: efs, sec_efs, persist, apnhlos, recovery…
$S cat /proc/partitions
$S getevent -pl                                           # touch and key device names
$S cat /proc/bus/input/devices
$S ls /vendor/lib/modules; $S cat /proc/modules           # loadable modules
$S cat /vendor/etc/fstab.qcom                             # real fstab (data and metadata options)
$S ls /vendor/etc/init/ /vendor/etc/init/hw/              # keymaster, gatekeeper, qseecomd service definitions
$S ls /vendor/etc/vintf/manifest/
$S ls /sys/class/power_supply/battery/                    # battery health and cycle files
$S ls /sys/class/leds/ /sys/class/timed_output/ 2>/dev/null  # vibration motor
$S getprop | grep -iE "usb|bootloader|vendor.build|security_patch"
```

## 7. Open questions

1. ~~What does the Kernel updates app write to the recovery?~~ Resolved, see 2a. The app's source is not in any public
   repository (read from the APK). Having it would help when testing the Skyward side.
2. ~~Which base firmware?~~ `G780GXXSHEYJ1` (see A1), downloaded and unpacked; the images Skyward needs are kept with
   the maintainer's working files, not in this repository.
3. ~~Toolchain~~ Installed 2026-12-10: Rust 1.100.0 with `aarch64-linux-android`, NDK r29 (29.0.14206865), `cargo-ndk`
   4.1.2. Windows builds go through WSL.
4. Should the `mdm1m9kefs1/2/3/c` partitions be part of the EFS backup? Their names suggest an external Qualcomm modem
   EFS; whether SM-G780G actually uses them is not verified.
5. After the way back restores `boot.bak`, what does the Kernel updates app make of the `pending` record it left?
   Skyward reads `pending` and never changes it. To be checked on the phone after the first restore (A2b, step 5).
