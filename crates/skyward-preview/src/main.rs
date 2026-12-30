use anyhow::{anyhow, Result};
use skyward_config::DeviceConfig;
use skyward_info::{Battery, Boot, Charge, Cpu, DeviceInfo, PatchLevel, Storage};
use skyward_install::{
    Candidate as FlashCandidate, Failure, Filesystem, ImageKind, Outcome, Place as FlashPlace, Ramdisk, Reflash, Refusal, Stage,
    Target as FlashTarget,
};
use skyward_net::download::{Failure as DownloadFailure, Progress};
use skyward_net::github::{Build, Newest};
use skyward_net::reach::Reach;
use skyward_net::release::{Release, Unanswered};
use skyward_net::saved::{Saved, SavedNetworks, Secret};
use skyward_net::supplicant::Security;
use skyward_net::wlan::{Bands, Joined, Link, Network, Power, Stage as Joining, Traffic, Wlan};
use skyward_systems::{Named, Other, Overview, Who};
use skyward_ui::app::{
    Action, Adding, App, Asked, BackupAt, BackupEnd, BackupEntry, BackupField, BackupJob, BackupRefusal, Choice, Clip, Damage, Data, DownloadEnd,
    DownloadJob, EraseStop, Field, FileKind, FileOp, FileRow, FileSums, FileTask, FolderRefused, FsAction, FsRow, Have, Held, Install, ItemEnd, JobEnd,
    Keep, Key, Keys, LeftOut, LeftOutWhy, LogSources, Missing, MountFailure, MountRow, Naming, Part, PartKind, PartStop, Pick, Place, Region, Screen,
    SkywardEnd, SkywardJob, SkywardStage, Source, State,
    SystemChoice, SystemsWork, Target, TermEnd, TextChoice, Touch, UsbDrive, UsbLink, SCREEN_OFF, TARGETS, listed,
};
use skyward_ui::app::{NotUnlocked, Order, SortBy};
use skyward_ui::canvas::Drawn;
use skyward_ui::editor::{EditAct, EditKey, EditPart};
use skyward_ui::widgets::{self, Bar, Bolt, Cap, Layer};
use skyward_ui::term::{TermAct, TermKey, TermPart};
use skyward_ui::{editor, fmt, pages, term, Canvas, Ctx, Fonts, Lang, Theme};
use skyward_vab::{BootSlots, FailureCode, Hold, Slot, SnapshotState, Standing};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

mod matcher;

const CLOCK: &str = "23:46";

/// The language the pages are drawn in, as `--lang` names its locale;
/// simplified Chinese where it names none.
static LANG: OnceLock<Lang> = OnceLock::new();

fn lang() -> Lang {
    *LANG.get().expect("the language is chosen before any page is drawn")
}

/// What a shell in the recovery writes for a few commands, colours and all.
const SHELL_SAMPLE: &[u8] = b"ishtar:/ # getprop ro.product.device\r\nishtar\r\n\
ishtar:/ # ls --color=always /\r\n\
\x1b[1;34macct\x1b[0m  \x1b[1;34mapex\x1b[0m  \x1b[1;36mbin\x1b[0m  \x1b[1;34mconfig\x1b[0m  \x1b[1;34mdata\x1b[0m  \x1b[1;34mdev\x1b[0m\r\n\
\x1b[1;36metc\x1b[0m  \x1b[1;32minit\x1b[0m  \x1b[1;34mmetadata\x1b[0m  \x1b[1;34mmnt\x1b[0m  \x1b[1;34modm\x1b[0m\r\n\
\x1b[1;34mproc\x1b[0m  \x1b[1;34msys\x1b[0m  \x1b[1;34msystem\x1b[0m  \x1b[1;34mtmp\x1b[0m  \x1b[1;34mvendor\x1b[0m\r\n\
ishtar:/ # df -h /metadata\r\n\
Filesystem      Size Used Avail Use% Mounted on\r\n\
/dev/block/sda9  59M 7.0M   52M  12% /metadata\r\n\
ishtar:/ # ";

/// A script as the editor shows it: an indented line, a comment in
/// Chinese, and lines long enough to wrap.
const EDITOR_SAMPLE: &str = "#!/system/bin/sh\n\
# 开机完成后调整调度器与刷新率\n\
for cpu in /sys/devices/system/cpu/cpu[0-7]; do\n\
\techo schedutil > $cpu/cpufreq/scaling_governor\n\
done\n\
setprop persist.vendor.display.enable_optimize_refresh 1\n\
echo \"调度器已调整，刷新率设置写入 /data/local/tmp/refresh.log\" >> /data/local/tmp/refresh.log\n";

/// Files as a phone keeps them, for the colors of what each says.
const JSON_SAMPLE: &str = "{\n  \"id\": \"zygisk-next\",\n  \"name\": \"模块 Next\",\n  \"versionCode\": 512,\n  \"enabled\": true,\n  \"paths\": [\n    \"/data/adb/modules\",\n    \"/data/adb/ksu\\u0020bin\"\n  ],\n  \"limits\": {\n    \"memory\": 1.5e3,\n    \"owner\": null\n  }\n}\n";
const XML_SAMPLE: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- What the app may do -->\n<manifest package=\"com.android.settings\"\n    android:versionCode=\"35\">\n  <uses-permission\n      android:name=\"android.permission.REBOOT\"/>\n  <application android:label=\"@string/app_name\"\n      android:persistent=\"true\">\n    <!-- The page that opens first,\n         from the launcher. -->\n    <activity android:name=\".Main\">\n      Fast &amp; plain\n    </activity>\n  </application>\n</manifest>\n";
const SMALI_SAMPLE: &str = ".class public Lcom/android/server/Watchdog;\n.super Ljava/lang/Thread;\n\n# how long it waits, in ms\n.field static final WAIT:J = 0x7530L\n\n.method public isRooted()Z\n    .registers 3\n\n    const-string v0, \"ro.debuggable\"\n    invoke-static {v0}, Landroid/os/Prop;->get(Ljava/lang/String;)Z\n    move-result v1\n    if-eqz v1, :cond_0\n    const/4 v1, 0x0\n    :cond_0\n    return v1\n.end method\n";
const CODE_SAMPLE: &str = "package com.example;\n\nimport java.util.List;\n\n/** Counts what is due. */\npublic final class Counter {\n    private static final int MOST = 64;\n\n    @Override\n    public int count(List<String> all) {\n        int n = 0;\n        for (String one : all) {\n            if (one.startsWith(\"due\")) { // still open\n                n += one.length() > 3 ? 1 : 0;\n            }\n        }\n        return Math.min(n, MOST);\n    }\n}\n";
const PROP_SAMPLE: &str = "# begin common build properties\nro.build.version.incremental=OS3.0.12.0.WPKCNXM\nro.build.date.utc=1760063201\nro.debuggable=0\nro.adb.secure=1\npersist.sys.usb.config=mtp,adb\nro.product.system.name=missi_phone_cn_a_really_long_name_that_runs_past_the_page\nro.config.ringtone=Mi.ogg\nro.config.alarm_alert=Alarm.ogg\ndalvik.vm.heapsize=512m\n# end common build properties\nro.vendor.touch.rate=300\n";

/// A settings file saved on Windows in an old encoding: a line end of
/// CR LF among plain ones, a tab, a control character, and letters in
/// Latin-1, which are not UTF-8.
const EDITOR_STRAY: &[u8] = b"[caf\xc3\xa9]\r\nname = Fran\xc3\xa7ois\nmenu\t= cr\xc3\xa8me br\xc3\xbbl\xe9e\nbell = \x07\nprice = 4,50 \xa4\n";

/// What fsck.f2fs says as it repairs a data partition with one check that
/// failed and was fixed.
const FSCK_SAMPLE: &str = "Info: Force to fix corruption\n\
Info: total FS sectors = 57982464 (226494 MB)\n\
Info: checkpoint state = 285 :  allow_nocrc nat_bits compacted_summary orphan_inodes umount\n\
\n\
[FSCK] Unreachable nat entries                       [Ok..] [0x0]\n\
[FSCK] SIT valid block bitmap checking                [Ok..]\n\
[FSCK] Hard link checking for regular file           [Ok..] [0x2b]\n\
[FSCK] valid_block_count matching with CP            [Fail] [0x2f0b1d3]\n\
[FSCK] valid_node_count matching with CP (de lookup) [Ok..] [0x3c4a1]\n\
[FSCK] valid_inode_count matched with CP             [Ok..] [0x3b2f0]\n\
[FSCK] free segment_count matched with CP            [Ok..] [0x6b17]\n\
[FSCK] other corrupted bugs                          [Ok..]\n\
\n\
Done: 41.618725 secs\n";

/// What fsck.f2fs says as it gives up on a data partition it could not
/// mend.
const FSCK_FAILED_SAMPLE: &str = "Info: Force to fix corruption\n\
Info: total FS sectors = 57982464 (226494 MB)\n\
Info: checkpoint state = 46 :  crc compacted_summary orphan_inodes sudden-power-off\n\
\n\
[FSCK] Unreachable nat entries                       [Fail] [0x1c]\n\
[FSCK] SIT valid block bitmap checking                [Fail]\n\
[FSCK] Hard link checking for regular file           [Ok..] [0x2b]\n\
[FSCK] valid_block_count matching with CP            [Fail] [0x2f0b1d3]\n\
[FSCK] other corrupted bugs                          [Fail]\n\
\n\
Done: 38.204116 secs\n";

/// The 13 Ultra's partitions as the filesystem page lists them, its data
/// partition open or closed.
fn phone_filesystems(open: bool) -> Vec<FsRow> {
    vec![
        FsRow {
            name: "data".into(),
            mount_point: "/data".into(),
            filesystem: open.then(|| "f2fs".into()),
            size: 237_498_597_376,
            others: Vec::new(),
        },
        FsRow { name: "metadata".into(), mount_point: "/metadata".into(), filesystem: Some("f2fs".into()), size: 64 << 20, others: Vec::new() },
    ]
}

/// The systems of a 17 Ultra with a second system installed, HyperOS
/// starting.
fn two_systems() -> Overview {
    Overview {
        installed: Named { name: "HyperOS 3".into(), version: Some("OS3.0.308.0.WMACNXM".into()) },
        other: Some(Other { id: "ubuntu-touch".into(), name: "Ubuntu Touch".into(), version: "24.04-1.x".into(), size: 32_000_000_000 }),
        other_starts: false,
        changed: false,
        held: skyward_systems::Held::Recorded,
    }
}

/// The data partition as the wipe pages measure one in use: what each part
/// takes, a second user, and a root tool's modules.
fn measured(app: &mut App) {
    for (part, bytes) in [
        (Part::Data, 187_400_000_000),
        (Part::Modules, 48_300_000),
        (Part::Updates, 0),
        (Part::Logs, 212_000_000),
        (Part::SystemCaches, 96_400_000),
        (Part::Art, 1_870_000_000),
        (Part::Systems, 32_000_000_000),
        (Part::AppCaches, 6_210_000_000),
        (Part::AppData, 52_700_000_000),
        (Part::Storage, 67_300_000_000),
        (Part::Media, 68_100_000_000),
        (Part::Settings, 2_840_000_000),
        (Part::Apps, 71_300_000_000),
    ] {
        app.wipe_measured(part, bytes);
    }
    app.wipe_others(vec![10]);
    app.wipe_modules(true);
}

/// File name, page, dark theme, readings, where the data partition stands,
/// pattern drawn.
type Shot<'a> = (&'a str, Screen, bool, &'a DeviceInfo, Data, &'a [usize]);

/// File name, dark theme, readings, a mount that failed, and the partitions
/// left unmounted.
type MountShot<'a> = (&'a str, bool, &'a DeviceInfo, Option<MountFailure>, &'a [&'a str]);

/// File name, page, dark theme, and what to set before the page is drawn.
type PageShot<'a> = (&'a str, Screen, bool, &'a dyn Fn(&mut App));

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(args.get(1).map(String::as_str).unwrap_or("preview-out"));
    std::fs::create_dir_all(&out)?;
    let lang = match args.iter().position(|a| a == "--lang") {
        Some(k) => Lang::for_locale(args.get(k + 1).ok_or_else(|| anyhow!("--lang needs a locale"))?)?,
        None => Lang::Hans,
    };
    LANG.set(lang).expect("the language is chosen once");
    skyward_ui::canvas::watch_texts();

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let font_path = font_path()?;
    let fonts = Fonts::load(&font_path, 0, root.join("resources/fonts/KirkMono-Regular.ttf"))?;
    eprintln!("font: {}", font_path.display());
    for (tag, min, def, max) in fonts.axes() {
        eprintln!("axis {tag}: {min}..{max} (default {def})");
    }

    let cfg = DeviceConfig::load(root.join("devices/nezha.toml"))?;
    let (w, h) = (cfg.display.width, cfg.display.height);
    let ppd = cfg.display.density as f32 / 160.0;
    let light = Theme::light(w, h, ppd);

    match args.get(2).map(String::as_str) {
        Some("--calibrate") => {
            let path = out.join("calibrate.png");
            write_png(&path, &calibrate(&fonts, &light)?)?;
            println!("wrote {}", path.display());
            return Ok(());
        }
        Some("--match") => {
            let probes = args.get(3).ok_or_else(|| anyhow!("--match needs a probe file"))?;
            return matcher::run(&fonts, Path::new(probes));
        }
        Some("--tablet") => {
            let panel = match args.get(3).filter(|a| !a.starts_with("--")) {
                Some(arg) => Panel::named(arg)?,
                None => Panel::DEFAULT,
            };
            return render_tablet(&out, &cfg, &fonts, lang, panel);
        }
        _ => {}
    }

    let info = nezha(&cfg);
    let pending = DeviceInfo { snapshot: SnapshotState::Snapshotted, ..info.clone() };
    let pattern = Data::Locked { user: 0, keys: Keys::Pattern, checking: false };
    // Whole pages, the way a long screenshot shows them. The About page's
    // field is drawn only on screen, so it appears among the moments below.
    let shots: [Shot; 12] = [
        ("01-decrypt-dark", Screen::Decrypt, true, &info, pattern, &[0, 3, 4, 5, 8]),
        ("02-home-light", Screen::Home, false, &info, Data::Open, &[]),
        ("03-home-dark-update-pending", Screen::Home, true, &pending, Data::Open, &[]),
        ("04-settings-light", Screen::Settings, false, &info, Data::Open, &[]),
        ("05-settings-dark", Screen::Settings, true, &info, Data::Open, &[]),
        ("06-reboot-dark", Screen::Reboot, true, &info, Data::Open, &[]),
        ("07-wipe-light", Screen::Wipe, false, &info, Data::Open, &[]),
        ("09-specs-light", Screen::Specs, false, &info, Data::Open, &[]),
        ("10-specs-dark", Screen::Specs, true, &info, Data::Open, &[]),
        ("11-install-light", Screen::Install, false, &info, Data::Open, &[]),
        ("12-install-dark-update-pending", Screen::Install, true, &pending, Data::Open, &[]),
        ("13-screen-off-light", Screen::ScreenOff, false, &info, Data::Open, &[]),
    ];
    for (name, screen, dark, info, data, pattern) in shots {
        let mut app = App::new(screen, w, h, ppd);
        app.state.lang = lang;
        app.state.dark = dark;
        app.state.data = data;
        app.state.pattern = pattern.to_vec();
        let path = out.join(format!("{name}.png"));
        write_png(&path, &whole_page(&mut app, &fonts, info))?;
        println!("wrote {}", path.display());
    }

    // The screen kept on, which warns about burn-in.
    let mut app = opened(Screen::ScreenOff, w, h, ppd);
    app.state.dark = true;
    app.state.screen_off = SCREEN_OFF.iter().position(Option::is_none).expect("one choice keeps the screen on");
    let path = out.join("14-screen-off-never-dark.png");
    write_png(&path, &whole_page(&mut app, &fonts, &info))?;
    println!("wrote {}", path.display());

    // The reboot page with emergency download chosen: what the phone does
    // there and how it is brought out, above that target's own control.
    for (name, dark) in [("06-reboot-edl-light", false), ("06-reboot-edl-dark", true)] {
        let mut app = opened(Screen::Reboot, w, h, ppd);
        app.state.dark = dark;
        app.state.reboot = TARGETS.iter().position(|t| *t == Target::Edl).expect("the reboot page lists emergency download");
        let path = out.join(format!("{name}.png"));
        write_png(&path, &whole_page(&mut app, &fonts, &info))?;
        println!("wrote {}", path.display());
    }

    // The sideload page through an install, as the installer tells it.
    let recovery = ImageKind::Boot { kernel: false, ramdisk: Ramdisk::Recovery };
    let candidate = |name: &str, place, capacity: u64, needs: u64, likely: bool| FlashCandidate {
        target: FlashTarget { name: name.into(), place, likely },
        capacity,
        fits: needs <= capacity,
    };
    let offered = |name: &str, place, capacity: u64, needs: u64| candidate(name, place, capacity, needs, true);
    // The logical partitions of a Xiaomi 13 Ultra with what each holds, a
    // filesystem image named for `named` first, and what each can be made
    // to hold for an image that needs `needs` bytes in a super with `free`
    // bytes free.
    let logical = |named: Option<&str>, free: u64, needs: u64| -> Vec<FlashCandidate> {
        let mut all = [
            ("mi_ext", 110_592),
            ("odm", 2_088_161_280),
            ("product", 296_919_040),
            ("system", 917_504_000),
            ("system_dlkm", 348_160),
            ("system_ext", 832_126_976),
            ("vendor", 1_571_065_856),
            ("vendor_dlkm", 41_537_536),
        ]
        .map(|(name, holds): (&str, u64)| candidate(name, FlashPlace::Logical, holds + free, needs, named == Some(name)))
        .to_vec();
        all.sort_by_key(|c| !c.target.likely);
        all
    };
    // The partitions a Xiaomi 13 Ultra has in both slots, by name, with
    // what each holds.
    let in_both_slots = |needs: u64| -> Vec<FlashCandidate> {
        [
            ("abl", 8_388_608),
            ("aop", 524_288),
            ("aop_config", 524_288),
            ("bluetooth", 4_194_304),
            ("boot", 201_326_592),
            ("cpucp", 1_048_576),
            ("devcfg", 131_072),
            ("dsp", 67_108_864),
            ("dtbo", 8_388_608),
            ("featenabler", 131_072),
            ("hyp", 8_388_608),
            ("imagefv", 2_097_152),
            ("init_boot", 8_388_608),
            ("keymaster", 524_288),
            ("modem", 419_430_400),
            ("qupfw", 81_920),
            ("recovery", 104_857_600),
            ("shrm", 131_072),
            ("tz", 4_194_304),
            ("uefi", 5_242_880),
            ("uefisecapp", 2_097_152),
            ("vbmeta", 65_536),
            ("vbmeta_system", 65_536),
            ("vbmeta_vendor", 65_536),
            ("vendor_boot", 104_857_600),
            ("xbl", 6_291_456),
            ("xbl_config", 524_288),
            ("xbl_ramdump", 2_097_152),
        ]
        .map(|(name, holds): (&str, u64)| candidate(name, FlashPlace::Slotted, holds, needs, false))
        .to_vec()
    };
    let installing: [(&str, bool, Install); 27] = [
        ("30-sideload-waiting", false, Install::Waiting),
        ("31-sideload-checking", false, Install::Checking { size: 7_103_043_868, stage: None }),
        (
            "31-sideload-verifying-dark",
            true,
            Install::Checking { size: 25_166_592, stage: Some(Stage::Signature { done: 10_485_760, total: 25_164_934 }) },
        ),
        (
            "32-sideload-choosing",
            false,
            Install::Choosing(Choice::new(recovery, 43_257_856, vec![offered("recovery", FlashPlace::Slotted, 104_857_600, 43_257_856)])),
        ),
        (
            "204-flash-choosing-logical",
            false,
            Install::Choosing(Choice::new(
                ImageKind::Filesystem(Filesystem::Erofs),
                1_610_612_736,
                logical(Some("vendor"), 4_294_967_296, 1_610_612_736),
            )),
        ),
        // In a super with little left free, most of its partitions cannot
        // be made as large as the image.
        (
            "204-flash-choosing-logical-short-dark",
            true,
            Install::Choosing(Choice::new(
                ImageKind::Filesystem(Filesystem::Erofs),
                1_610_612_736,
                logical(Some("vendor"), 62_914_560, 1_610_612_736),
            )),
        ),
        // A filesystem adb sideload sent, which has no name: it goes to no
        // partition until one is chosen.
        (
            "204-flash-choosing-logical-unpicked-dark",
            true,
            Install::Choosing(Choice::new(ImageKind::Filesystem(Filesystem::Ext4), 943_718_400, logical(None, 4_294_967_296, 943_718_400))),
        ),
        // What adb sideload sent tells neither what it is nor a name, and
        // can go to any partition a name could send it to.
        (
            "204-flash-choosing-unpicked",
            false,
            Install::Choosing(Choice::new(
                ImageKind::Other,
                5_242_880,
                in_both_slots(5_242_880).into_iter().chain(logical(None, 4_294_967_296, 5_242_880)).collect(),
            )),
        ),
        (
            "204-flash-choosing-super-dark",
            true,
            Install::Choosing(Choice::new(
                ImageKind::Super,
                9_663_676_416,
                vec![offered("super", FlashPlace::Single, 9_663_676_416, 9_663_676_416)],
            )),
        ),
        (
            "204-flash-choosing-named",
            false,
            Install::Choosing(Choice {
                pick: Pick::Both,
                ..Choice::new(ImageKind::Other, 314_572_800, vec![offered("modem", FlashPlace::Slotted, 419_430_400, 314_572_800)])
            }),
        ),
        // A recovery with a kernel of its own, larger than the recovery
        // partition, goes to boot.
        (
            "204-flash-choosing-too-small",
            false,
            Install::Choosing(Choice::new(
                ImageKind::Boot { kernel: true, ramdisk: Ramdisk::Recovery },
                134_217_728,
                vec![
                    offered("recovery", FlashPlace::Slotted, 104_857_600, 134_217_728),
                    offered("boot", FlashPlace::Slotted, 201_326_592, 134_217_728),
                ],
            )),
        ),
        (
            "204-flash-choosing-none-fits",
            false,
            Install::Choosing(Choice::new(ImageKind::Dtbo, 25_165_824, vec![offered("dtbo", FlashPlace::Slotted, 8_388_608, 25_165_824)])),
        ),
        ("204-flash-resizing-dark", true, Install::Flashing { partition: "vendor".into(), stage: Some(Stage::Resizing) }),
        (
            "204-flash-flashed-super",
            false,
            Install::Finished { outcome: Outcome::Flashed { partition: "super".into(), slots: Vec::new() }, damage: None },
        ),
        (
            "33-sideload-writing-dark",
            true,
            Install::Updating {
                version: Some("OS4.0.5.0.XPACNXM".into()),
                stage: Some(Stage::Writing { done: 2_934_000_000, total: 7_103_041_280 }),
                overwriting: true,
            },
        ),
        (
            "34-sideload-verifying",
            false,
            Install::Updating {
                version: Some("OS4.0.5.0.XPACNXM".into()),
                stage: Some(Stage::Verifying { index: 6, count: 21, partition: "system".into() }),
                overwriting: false,
            },
        ),
        ("35-sideload-flashing", false, Install::Flashing { partition: "boot".into(), stage: Some(Stage::Flashing { done: 300, total: 800 }) }),
        ("36-sideload-installed", false, Install::Finished { outcome: Outcome::Installed { slot: Slot::A, wipe: false }, damage: None }),
        ("96-sideload-light-wipes", false, Install::Confirming { version: Some("OS3.0.306.0.WMACNXM".into()), wipe: true }),
        ("18-install-ready", false, Install::Confirming { version: Some("OS3.0.306.0.WMACNXM".into()), wipe: false }),
        (
            "37-sideload-flashed-recovery-dark",
            true,
            Install::Finished { outcome: Outcome::Flashed { partition: "recovery".into(), slots: vec![Slot::A, Slot::B] }, damage: None },
        ),
        (
            "38-sideload-refused",
            false,
            Install::Finished { outcome: Outcome::Refused(Refusal::OtherDevice("ishtar".into())), damage: None },
        ),
        (
            "39-sideload-failed",
            false,
            Install::Finished { outcome: Outcome::Failed(Failure::Engine(9)), damage: Some(Damage::System) },
        ),
        (
            "40-sideload-error-dark",
            true,
            Install::Finished {
                outcome: Outcome::Failed(Failure::Error("set USB up for sideload: open ep0: Device or resource busy (os error 16)".into())),
                damage: None,
            },
        ),
        (
            "199-sideload-system-choosing",
            false,
            Install::SystemChoosing(SystemChoice {
                name: "Ubuntu Touch".into(),
                version: "24.04-1.x".into(),
                sizes: [5, 8, 16, 32, 64].map(|gb: u64| gb * 1_000_000_000).to_vec(),
                size: 3,
            }),
        ),
        (
            "200-sideload-system-writing-dark",
            true,
            Install::Systeming { name: "Ubuntu Touch".into(), stage: Some(Stage::Root { done: 1_610_612_736, total: 9_663_676_416 }) },
        ),
        ("201-sideload-system-installed", false, Install::Finished { outcome: Outcome::SystemInstalled { name: "Ubuntu Touch".into() }, damage: None }),
    ];
    for (name, dark, install) in installing {
        let mut app = opened(Screen::Installing, w, h, ppd);
        app.state.dark = dark;
        app.state.install = install;
        let path = out.join(format!("{name}.png"));
        write_png(&path, &whole_page(&mut app, &fonts, &info))?;
        println!("wrote {}", path.display());
    }

    // The mount page as it opens after boot, after an unmount that failed,
    // and while an update waits to merge, with some partitions unmounted.
    let busy = MountFailure {
        mounting: false,
        base: "vendor".into(),
        detail: "unmount /vendor: Device or resource busy (os error 16)".into(),
    };
    let mounting: [MountShot; 3] = [
        ("15-mount-light", false, &info, None, &[]),
        ("16-mount-dark-unmount-failed", true, &info, Some(busy), &[]),
        ("17-mount-light-update-pending", false, &pending, None, &["product", "system_ext"]),
    ];
    for (name, dark, info, failure, unmounted) in mounting {
        let mut app = opened(Screen::Mount, w, h, ppd);
        app.state.dark = dark;
        app.set_mounts(Ok(sample_mounts(unmounted)));
        if let Some(failure) = failure {
            app.mount_failed(failure);
        }
        let path = out.join(format!("{name}.png"));
        write_png(&path, &whole_page(&mut app, &fonts, info))?;
        println!("wrote {}", path.display());
    }

    // The pages the remaining features open, each with what it would show.
    let made = |place, made, size, parts, system: &str| {
        let device = cfg.device.codename.clone();
        let held = Held { made, name: None, note: None, size, parts, device, system: Some(system.into()), slot: Some(Slot::B), left_out: Vec::new() };
        BackupEntry { place, name: fmt::stamp(made, State::default().zone()), held: Ok(held) }
    };
    // The same backup as its user called it, with what was noted of it.
    let called = |mut entry: BackupEntry, name: &str, note: Option<&str>| {
        let held = entry.held.as_mut().expect("a backup made here reads");
        held.name = Some(name.into());
        held.note = note.map(String::from);
        entry
    };
    // What a backup left out: folders the system encrypts anew at each
    // start, a file that went while it was read, and one that did not read.
    let left_out = || -> Vec<LeftOut> {
        let no_key = ["/data/extm", "/data/vendor/mem_reclaim", "/data/misc/swap_keys", "/data/vendor/extm", "/data/system/mcd", "/data/miuilog", "/data/vendor/zram"];
        let mut out: Vec<LeftOut> = no_key.into_iter().map(|path| LeftOut { path: path.into(), why: LeftOutWhy::NoKey }).collect();
        out.push(LeftOut { path: "/data/system/dropbox/system_app_anr@1792348011.txt.gz".into(), why: LeftOutWhy::Changed });
        out.push(LeftOut {
            path: "/data/media/0/DCIM/Camera/VID_20261019_183012.mp4".into(),
            why: LeftOutWhy::Failed("read it: Input/output error (os error 5)".into()),
        });
        out
    };
    let partial = {
        let mut entry = made(Place::Storage, 1_792_348_260, 58_214_000_000, [true; 5], "OS4.0.4.0.XPACNXM");
        let held = entry.held.as_mut().expect("a backup made here reads");
        held.left_out = left_out();
        held.slot = Some(Slot::A);
        entry
    };
    let backups = vec![
        made(Place::Storage, 1_792_348_260, 58_214_000_000, [true; 5], "OS4.0.4.0.XPACNXM"),
        made(Place::UsbDrive, 1_791_830_000, 141_000_000, [true, false, false, false, false], "OS4.0.3.0.XPACNXM"),
        BackupEntry {
            place: Place::Storage,
            name: "20261020-221500".into(),
            held: Err("read /sdcard/Skyward/backups/20261020-221500/backup.toml: No such file or directory (os error 2)".into()),
        },
    ];
    // Backups called something: in a word or two, at a length that takes
    // more than one line, and in one word longer than a line; one with a
    // long note; and one called nothing among them.
    let long_note = "Stock OS4.0.4.0 with Magisk 28.1 and the LSPosed modules still on. The banking apps are signed in and the authenticator is not moved yet, so restore data and internal storage together.";
    let named = vec![
        called(made(Place::Storage, 1_792_348_260, 58_214_000_000, [true; 5], "OS4.0.4.0.XPACNXM"), "Before OS4", Some(long_note)),
        called(
            made(Place::Storage, 1_792_200_000, 9_480_000_000, [true, true, false, false, true], "OS4.0.4.0.XPACNXM"),
            "Stock boot and system before trying the custom kernel and the camera patch from the forum",
            None,
        ),
        called(
            made(Place::UsbDrive, 1_792_100_000, 141_000_000, [true, false, false, false, false], "OS4.0.3.0.XPACNXM"),
            "boot_init_boot_vendor_boot_dtbo_vbmeta_recovery_OS4.0.3.0.XPACNXM_untouched",
            Some("rooted"),
        ),
        made(Place::UsbDrive, 1_791_830_000, 141_000_000, [true, false, false, false, false], "OS4.0.3.0.XPACNXM"),
    ];
    let naming = |app: &mut App, of: Option<&BackupEntry>, name: &str, note: &str, field| {
        app.state.restore = of.map(|entry| (entry.clone(), [true; 5]));
        app.state.naming = Some(Naming { of: of.map(|entry| (entry.place, entry.name.clone())), name: name.into(), note: note.into(), field });
    };
    // What a backup of the slot's partitions and the baseband goes through.
    let plan = || -> Vec<(String, u64)> {
        [
            ("boot", 100_663_296),
            ("init_boot", 8_388_608),
            ("vendor_boot", 100_663_296),
            ("dtbo", 25_165_824),
            ("vbmeta", 65_536),
            ("vbmeta_system", 65_536),
            ("recovery", 104_857_600),
            ("system", 1_253_212_160),
            ("system_ext", 702_984_192),
            ("product", 4_312_031_232),
            ("vendor", 2_101_317_632),
            ("odm", 1_420_455_936),
            ("vendor_dlkm", 104_177_664),
            ("system_dlkm", 26_177_536),
            ("modemst1", 2_097_152),
            ("modemst2", 2_097_152),
            ("fsg", 8_388_608),
            ("fsc", 131_072),
            ("persist", 67_108_864),
        ]
        .map(|(name, size)| (name.to_string(), size))
        .to_vec()
    };
    let job = |restore, plan: Vec<(String, u64)>, at, outcome| {
        Some(BackupJob { restore, place: Place::Storage, checks: true, plan, at, outcome, stopping: false })
    };
    let reset_asked = || Asked { reason: Some("factroy_reset(1217)".into()), ..Asked::default() };
    let in_download = |app: &mut App, name: &str| {
        app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
        app.state.file = sample_download().into_iter().find(|e| e.name == name);
        let path = format!("/sdcard/Download/{name}");
        app.file_inspected(&path, Some("root".into()), Some("media_rw".into()), Some("u:object_r:media_rw_data_file:s0".into()));
        app.folder_measured(&path, Some(1_288_490_188));
    };
    let ota = "/sdcard/Download/OTA_ishtar_OS3.0.305.0.WMACNXM_20260412_full_package_signed_for_recovery_install.zip";
    let copying = || FileTask::Copy { paths: vec![ota.into()], into: "/sdcard/Skyward".into() };
    let from_storage = |app: &mut App, install: Install| {
        app.state.source = Source::File(Place::Storage);
        app.state.install = install;
    };
    // What a ROM's install script shows as it runs, in the ways scripts lay
    // their lines out; the failing one stops on writing vendor.
    let said = |failed: bool| -> Vec<String> {
        let mut lines = vec![
            " ",
            "******************************",
            "  Example ROM 2.1 for ishtar",
            "******************************",
            " ",
            "- 正在检查设备型号",
            "- Mounting system and vendor",
            "- Flashing boot to /dev/block/by-name/boot_b",
            "- Flashing dtbo and vendor_boot to the inactive slot, which takes a few seconds on most devices",
            "  Partition      Size       State",
            "  system_b       1.17 GiB   written",
        ];
        lines.extend(match failed {
            false => ["  vendor_b       1.96 GiB   written", "- Cleaning up", "- Done"].as_slice(),
            true => ["! Could not write vendor_b", "! Installation aborted"].as_slice(),
        });
        lines.into_iter().map(String::from).collect()
    };
    let script = |app: &mut App, install: Install, failed: bool| {
        from_storage(app, install);
        app.state.package_name = Some("ExampleROM-2.1-ishtar.zip".into());
        app.state.script_output = said(failed);
    };
    let usb_page = Screen::Choose(Place::UsbDrive);
    let adding = |app: &mut App, name: &str, security: Security, field: Field, choosing: bool| {
        app.state.adding = Some(Adding { name: name.into(), security, field, choosing });
    };
    let pages: [PageShot; 238] = [
        ("11-install-light-locked", Screen::Install, false, &|app| {
            app.state.data = Data::Locked { user: 0, keys: Keys::Digits, checking: false };
        }),
        ("11-install-light-dual-boot", Screen::Install, false, &|app| app.state.dual_boot = true),
        ("11-install-dark-usb", Screen::Install, true, &|app| {
            app.set_usb_drive(Some(UsbDrive::Shown));
        }),
        ("19-choose-usb-light-absent", usb_page, false, &|_| {}),
        ("19-choose-usb-dark-unreadable", usb_page, true, &|app| {
            let why = "sdg holds no filesystem the kernel reads: sdg1 as vfat: Invalid argument (os error 22); sdg1 as exfat: Invalid argument (os error 22); sdg1 as ntfs3: No such device (os error 19); sdg1 as ext4: Invalid argument (os error 22); sdg1 as f2fs: Invalid argument (os error 22)";
            app.set_usb_drive(Some(UsbDrive::Unreadable(why.into())));
        }),
        ("19-choose-usb-light", usb_page, false, &|app| {
            app.set_usb_drive(Some(UsbDrive::Shown));
            let made = 1_790_380_800;
            let rows = vec![folder("ROMs", 4, made), file("boot.img", 100_663_296, made), file("ishtar-ota-OS3.0.306.0.WMACNXM.zip", 7_103_043_868, made)];
            app.set_place(Place::UsbDrive, String::new(), Ok(rows), LISTED);
        }),
        ("20-install-usb-checking", Screen::Installing, false, &|app| {
            app.state.source = Source::File(Place::UsbDrive);
            app.state.install = Install::Checking { size: 7_103_043_868, stage: None };
        }),
        ("19-choose-storage-light", Screen::Choose(Place::Storage), false, &|app| {
            app.set_place(Place::Storage, "Download".into(), Ok(sample_download()), LISTED)
        }),
        ("19-choose-storage-dark-empty", Screen::Choose(Place::Storage), true, &|app| {
            app.set_place(Place::Storage, "Download/Skyward".into(), Ok(vec![file("notes.txt", 2_048, LISTED - 600)]), LISTED)
        }),
        ("20-install-storage-checking", Screen::Installing, false, &|app| {
            from_storage(app, Install::Checking { size: 7_014_220_000, stage: None })
        }),
        ("20-install-storage-writing-dark", Screen::Installing, true, &|app| {
            let stage = Some(Stage::Writing { done: 2_934_000_000, total: 7_014_220_000 });
            from_storage(app, Install::Updating { version: Some("OS3.0.305.0.WMACNXM".into()), stage, overwriting: false })
        }),
        ("20-install-storage-refused", Screen::Installing, false, &|app| {
            from_storage(app, Install::Finished { outcome: Outcome::Refused(Refusal::Unknown), damage: None })
        }),
        ("20-install-storage-failed", Screen::Installing, false, &|app| {
            let gone = "read /sdcard/Download/OTA_ishtar_OS3.0.305.0.WMACNXM.zip: Input/output error (os error 5)";
            from_storage(app, Install::Finished { outcome: Outcome::Failed(Failure::Unreadable(gone.into())), damage: Some(Damage::System) })
        }),
        ("20-install-script-confirming", Screen::Installing, false, &|app| {
            script(app, Install::ConfirmingScript, false);
            app.state.script_output.clear();
        }),
        ("20-install-script-running-dark", Screen::Installing, true, &|app| {
            script(app, Install::Scripting { stage: Some(Stage::Script { thousandths: 420 }), running: true }, false);
            app.state.script_output.truncate(9);
        }),
        ("20-install-script-ran", Screen::Installing, false, &|app| {
            script(app, Install::Finished { outcome: Outcome::Ran { wipe_cache: false }, damage: None }, false)
        }),
        ("20-install-script-failed-dark", Screen::Installing, true, &|app| {
            script(app, Install::Finished { outcome: Outcome::Failed(Failure::Script(1)), damage: Some(Damage::Script) }, true)
        }),
        ("20-install-script-reflashing", Screen::Installing, false, &|app| {
            let stage = Some(Stage::Reflashing { done: 52_428_800, total: 209_715_200 });
            script(app, Install::Scripting { stage, running: true }, false)
        }),
        ("20-install-script-ran-reflashed-dark", Screen::Installing, true, &|app| {
            script(app, Install::Finished { outcome: Outcome::Ran { wipe_cache: false }, damage: None }, false);
            app.state.reflash = Some(Reflash::Written(vec![Slot::A, Slot::B]));
        }),
        ("20-install-script-reflash-failed", Screen::Installing, false, &|app| {
            script(app, Install::Finished { outcome: Outcome::Failed(Failure::Script(1)), damage: Some(Damage::Script) }, true);
            let why = "write /dev/block/by-name/recovery_a: Input/output error (os error 5)";
            app.state.reflash = Some(Reflash::Failed(why.into()));
        }),
        ("20-install-script-verifying", Screen::Installing, false, &|app| {
            let stage = Some(Stage::Signature { done: 10_485_760, total: 25_164_934 });
            script(app, Install::Checking { size: 25_166_592, stage }, false);
            app.state.script_output.clear();
        }),
        ("20-install-script-unsigned-dark", Screen::Installing, true, &|app| {
            script(app, Install::Finished { outcome: Outcome::Refused(Refusal::Unsigned), damage: None }, false);
            app.state.script_output.clear();
        }),
        ("20-install-script-unverified", Screen::Installing, false, &|app| {
            script(app, Install::Finished { outcome: Outcome::Refused(Refusal::Unverified), damage: None }, false);
            app.state.script_output.clear();
        }),
        ("11-install-dark-signature", Screen::Install, true, &|app| {
            app.state.recovery_partitions = true;
            app.state.check_signature = true;
        }),
        ("20-install-storage-installed-reflashed", Screen::Installing, false, &|app| {
            from_storage(app, Install::Finished { outcome: Outcome::Installed { slot: Slot::A, wipe: false }, damage: None });
            app.state.reflash = Some(Reflash::Written(vec![Slot::A]));
        }),
        ("11-install-light-recovery-partitions", Screen::Install, false, &|app| app.state.recovery_partitions = true),
        ("41-search-light", Screen::Search, false, &|_| {}),
        ("42-search-light-found", Screen::Search, false, &|app| app.state.search = "b".into()),
        ("43-search-dark-pinyin", Screen::Search, true, &|app| app.state.search = "zd".into()),
        ("44-backup-light", Screen::Backup, false, &|_| {}),
        ("45-backup-dark", Screen::Backup, true, &|app| {
            app.set_usb_drive(Some(UsbDrive::Shown));
            app.state.backup_to = Place::UsbDrive;
        }),
        ("46-restore-light-none", Screen::Restore, false, &|_| {}),
        ("47-restore-light", Screen::Restore, false, &|app| app.set_backups(backups.clone())),
        ("48-restore-backup-light", Screen::RestoreBackup, false, &|app| {
            app.state.restore = Some((backups[0].clone(), [true, false, true, true, true]));
        }),
        ("48-restore-backup-dark-deleting", Screen::RestoreBackup, true, &|app| {
            app.state.restore = Some((backups[0].clone(), [true, true, false, false, true]));
            app.state.asking_delete = true;
        }),
        ("48-restore-backup-light-other-version", Screen::RestoreBackup, false, &|app| {
            app.state.restore = Some((backups[1].clone(), [true, false, false, false, false]));
        }),
        ("48-restore-backup-light-unreadable", Screen::RestoreBackup, false, &|app| {
            app.state.restore = Some((backups[2].clone(), [false; 5]));
        }),
        ("48-restore-backup-light-left-out", Screen::RestoreBackup, false, &|app| {
            app.state.restore = Some((partial.clone(), [true, true, true, true, false]));
        }),
        ("250-backup-light-named", Screen::Backup, false, &|app| {
            app.state.backup_name = Some("Before OS4".into());
            app.state.backup_note = Some(long_note.into());
        }),
        ("251-restore-light-named", Screen::Restore, false, &|app| app.set_backups(named.clone())),
        ("252-restore-backup-light-named", Screen::RestoreBackup, false, &|app| {
            app.state.restore = Some((named[0].clone(), [true; 5]));
        }),
        ("253-restore-backup-dark-long-name", Screen::RestoreBackup, true, &|app| {
            app.state.restore = Some((named[2].clone(), [true, false, false, false, false]));
        }),
        ("254-backup-name-light-unnamed", Screen::BackupName, false, &|app| naming(app, None, "", "", BackupField::Name)),
        ("255-backup-name-dark", Screen::BackupName, true, &|app| naming(app, None, "Before OS4", "rooted", BackupField::Name)),
        ("256-backup-name-light-long-note", Screen::BackupName, false, &|app| {
            naming(app, Some(&named[0]), "Before OS4", long_note, BackupField::Note)
        }),
        ("100-backup-job-light-measuring", Screen::BackupJob, false, &|app| app.state.backup_job = job(false, Vec::new(), None, None)),
        ("101-backup-job-light", Screen::BackupJob, false, &|app| {
            app.state.backup_job = job(false, plan(), Some(BackupAt { item: 9, done: 1_820_000_000, of: 4_312_031_232, checking: false }), None)
        }),
        ("102-backup-job-dark-checking", Screen::BackupJob, true, &|app| {
            app.state.backup_job = job(false, plan(), Some(BackupAt { item: 11, done: 300_000_000, of: 1_420_455_936, checking: true }), None)
        }),
        ("103-backup-job-light-saved", Screen::BackupJob, false, &|app| {
            let saved = BackupEnd::Saved { name: "20261021-200110".into(), left_out: Vec::new() };
            app.state.backup_job = job(false, plan(), None, Some(saved))
        }),
        ("103-backup-job-light-saved-left-out", Screen::BackupJob, false, &|app| {
            let saved = BackupEnd::Saved { name: "20261021-200110".into(), left_out: left_out() };
            app.state.backup_job = job(false, plan(), None, Some(saved))
        }),
        ("104-restore-job-light-low-charge", Screen::BackupJob, false, &|app| {
            let low = BackupRefusal::LowCharge { level: 12, charging: false };
            app.state.backup_job = job(true, Vec::new(), None, Some(BackupEnd::Refused(low)))
        }),
        ("104-backup-job-light-room", Screen::BackupJob, false, &|app| {
            let room = BackupRefusal::Room { needed: 52_400_000_000, free: 31_200_000_000 };
            app.state.backup_job = job(false, Vec::new(), None, Some(BackupEnd::Refused(room)))
        }),
        ("105-restore-job-light-checking", Screen::BackupJob, false, &|app| {
            app.state.backup_job = job(true, plan(), Some(BackupAt { item: 3, done: 12_000_000, of: 25_165_824, checking: true }), None)
        }),
        ("106-restore-job-dark-writing", Screen::BackupJob, true, &|app| {
            app.state.backup_job = job(true, plan(), Some(BackupAt { item: 10, done: 2_600_000_000, of: 4_202_635_264, checking: false }), None)
        }),
        ("107-restore-job-light-done", Screen::BackupJob, false, &|app| {
            let unmade = vec!["/data/user/10".into(), "/data/user_de/10".into(), "/data/misc_ce/10".into()];
            app.state.backup_job = job(true, plan(), None, Some(BackupEnd::Restored { unmade }))
        }),
        ("108-restore-job-light-failed", Screen::BackupJob, false, &|app| {
            let at = Some(BackupAt { item: 8, done: 400_000_000, of: 1_405_968_384, checking: false });
            app.state.backup_job = job(true, plan(), at, Some(BackupEnd::Failed("write /dev/block/dm-61: Input/output error (os error 5)".into())))
        }),
        ("109-restore-job-dark-refused", Screen::BackupJob, true, &|app| {
            let older = BackupRefusal::OlderAndroid { was: "17".into(), now: "16".into() };
            app.state.backup_job = job(true, Vec::new(), None, Some(BackupEnd::Refused(older)))
        }),
        ("49-advanced-light", Screen::Advanced, false, &|_| {}),
        ("50-files-light", Screen::Files, false, &|app| app.set_files("/".into(), Ok(sample_root()), LISTED)),
        ("51-files-dark", Screen::Files, true, &|app| app.set_files("/".into(), Ok(sample_root()), LISTED)),
        ("52-file-info-light", Screen::FileInfo, false, &|app| app.state.file = sample_root().into_iter().find(|e| e.name == "init.environ.rc")),
        ("52-file-permissions-dark", Screen::Permissions, true, &|app| {
            app.state.file = sample_root().into_iter().find(|e| e.name == "init.environ.rc")
        }),
        ("61-files-names-light", Screen::Files, false, &|app| app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED)),
        ("110-files-types-light", Screen::Files, false, &|app| app.set_files("/sdcard/Download".into(), Ok(sample_types()), LISTED)),
        ("110-files-types-dark", Screen::Files, true, &|app| app.set_files("/sdcard/Download".into(), Ok(sample_types()), LISTED)),
        ("62-files-empty-light", Screen::Files, false, &|app| app.set_files("/cust".into(), Ok(Vec::new()), LISTED)),
        ("63-files-unreadable-dark", Screen::Files, true, &|app| {
            app.set_files("/sys/kernel/debug".into(), Err("read /sys/kernel/debug: Permission denied (os error 13)".into()), LISTED)
        }),
        ("53-terminal-light", Screen::Terminal, false, &|app| {
            let (rows, cols) = app.term_size(&fonts);
            app.term_started(rows, cols);
            app.term_output(SHELL_SAMPLE);
        }),
        ("54-terminal-dark-symbols", Screen::Terminal, true, &|app| {
            let (rows, cols) = app.term_size(&fonts);
            app.term_started(rows, cols);
            app.term_output(SHELL_SAMPLE);
            app.state.layer = Layer::Symbols;
        }),
        ("124-editor-light", Screen::Files, false, &|app| {
            app.text_opened(&fonts, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
        }),
        ("125-editor-dark-long", Screen::Files, true, &|app| {
            let path = "/vendor/etc/init/hw/init.target.performance.rc";
            app.text_opened(&fonts, path.into(), Ok(Some(editor_config().into_bytes())), 0);
        }),
        ("270-new-file-light", Screen::NewFile, false, &|app| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            app.state.new_name = "notes.txt".into();
        }),
        ("127-relabel-light", Screen::Relabel, false, &|_| {}),
        ("128-relabel-dark-closed", Screen::Relabel, true, &|app| app.state.data = Data::Closed),
        ("129-relabel-light-running", Screen::Relabel, false, &|app| {
            app.relabel_started();
            app.relabel_progress(48_213, 131_908, 6);
        }),
        ("130-relabel-dark-done", Screen::Relabel, true, &|app| {
            app.relabel_started();
            app.relabel_progress(131_908, 131_908, 37);
            app.relabel_ended(JobEnd::Done, 0);
        }),
        ("131-home-light-wlan", Screen::Home, false, &|app| app.state.wlan = Some(joined(Joining::Connected(router_link())))),
        ("132-wlan-light-off", Screen::Wlan, false, &|app| app.state.wlan = Some(Wlan::default())),
        ("133-wlan-dark-starting", Screen::Wlan, true, &|app| app.state.wlan = Some(Wlan { power: Power::Starting, ..Wlan::default() })),
        ("134-wlan-light-nearby", Screen::Wlan, false, &|app| app.state.wlan = Some(Wlan { power: Power::On, networks: nearby(), joined: None })),
        ("135-wlan-light-joined", Screen::Wlan, false, &|app| app.state.wlan = Some(joined(Joining::Connected(router_link())))),
        ("136-wlan-dark-wrong-password", Screen::Wlan, true, &|app| app.state.wlan = Some(joined(Joining::WrongPassword))),
        ("137-wlan-light-addressing", Screen::Wlan, false, &|app| app.state.wlan = Some(joined(Joining::Addressing))),
        ("138-wlan-light-failed", Screen::Wlan, false, &|app| {
            let why = "wpa_supplicant ended as it started: exit status: 255".into();
            app.state.wlan = Some(Wlan { power: Power::Failed(why), ..Wlan::default() });
        }),
        ("139-wlan-password-light", Screen::WlanPassword, false, &|app| {
            app.state.joining = Some(nearby()[0].clone());
            app.state.password = "skyward2024".into();
        }),
        ("140-wlan-password-dark-shown", Screen::WlanPassword, true, &|app| {
            app.state.joining = Some(nearby()[2].clone());
            app.state.password = "skyward2024".into();
            app.state.show_password = true;
        }),
        ("141-wlan-network-light", Screen::WlanNetwork, false, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.details = Some(nearby()[0].clone());
        }),
        ("142-wlan-network-dark", Screen::WlanNetwork, true, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.details = Some(nearby()[0].clone());
        }),
        ("152-wlan-network-light-nearby", Screen::WlanNetwork, false, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.details = Some(nearby()[7].clone());
        }),
        ("153-wlan-light-searching", Screen::Wlan, false, &|app| app.state.wlan = Some(Wlan { power: Power::On, ..Wlan::default() })),
        ("154-wlan-add-light", Screen::WlanAdd, false, &|app| adding(app, "", Security::Open, Field::Name, false)),
        ("155-wlan-add-light-password", Screen::WlanAdd, false, &|app| {
            adding(app, "Skyward-Attic", Security::Psk, Field::Password, false);
            app.state.password = "skyward2024".into();
        }),
        ("156-wlan-add-light-choosing", Screen::WlanAdd, false, &|app| adding(app, "Skyward-Attic", Security::Psk, Field::Name, true)),
        ("157-wlan-add-dark-choosing", Screen::WlanAdd, true, &|app| {
            adding(app, "Skyward-Attic", Security::Open, Field::Name, true);
            app.state.held = vec![Action::PickSecurity(Security::Sae)];
        }),
        ("158-wlan-light-traffic", Screen::Wlan, false, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.traffic = Traffic { rx: 5000, tx: 2188 };
        }),
        ("182-wlan-light-login", Screen::Wlan, false, &|app| {
            let login = Reach::Login(Some("http://192.168.64.254:2060/redirect/?pip=192.168.72.76".into()));
            app.state.wlan = Some(joined(Joining::Connected(Link { reach: Some(login), ..router_link() })));
        }),
        ("205-wlan-light-saved", Screen::Wlan, false, &|app| {
            app.state.wlan = Some(Wlan { power: Power::On, networks: nearby(), joined: None });
            app.state.saved = kept_networks();
            app.state.left = vec![b"Skyward".to_vec()];
        }),
        ("206-wlan-dark-saved-joined", Screen::Wlan, true, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.saved = kept_networks();
        }),
        ("207-wlan-network-light-saved-joined", Screen::WlanNetwork, false, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.saved = kept_networks();
            app.state.details = Some(nearby()[0].clone());
        }),
        ("208-wlan-network-dark-saved-nearby", Screen::WlanNetwork, true, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.saved = kept_networks();
            app.state.details = Some(nearby()[8].clone());
        }),
        ("209-wlan-network-light-saved-away", Screen::WlanNetwork, false, &|app| {
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.state.saved = kept_networks();
            let away = &app.state.saved.all()[2];
            app.state.details = Some(Network {
                ssid: away.ssid.clone(),
                name: away.name(),
                signal: 0,
                frequency: 0,
                bands: Bands::default(),
                security: away.security,
            });
        }),
        ("159-filesystems-light", Screen::Filesystems, false, &|app| app.set_filesystems(Ok(phone_filesystems(true)))),
        ("160-filesystems-dark-closed", Screen::Filesystems, true, &|app| {
            app.state.data = Data::Closed;
            app.set_filesystems(Ok(phone_filesystems(false)));
        }),
        ("161-filesystem-light-data", Screen::Filesystem, false, &|app| app.set_filesystems(Ok(phone_filesystems(true)))),
        ("162-filesystem-dark-cache", Screen::Filesystem, true, &|app| {
            let mut rows = phone_filesystems(true);
            rows.push(FsRow {
                name: "cache".into(),
                mount_point: "/cache".into(),
                filesystem: Some("ext4".into()),
                size: 512 << 20,
                others: vec!["f2fs".into()],
            });
            app.set_filesystems(Ok(rows));
            app.state.cache_partition = true;
            app.state.fs_chosen = 2;
            app.state.fs_action = FsAction::Remake("f2fs".into());
        }),
        ("163-part-work-light-repairing", Screen::Filesystem, false, &|app| {
            app.set_filesystems(Ok(phone_filesystems(true)));
            app.part_work_started(PartKind::Repair, false);
            app.part_listed(vec!["data".into()]);
            app.part_at(0);
        }),
        ("164-part-work-dark-repaired", Screen::Filesystem, true, &|app| {
            app.set_filesystems(Ok(phone_filesystems(true)));
            app.part_work_started(PartKind::Repair, false);
            app.part_listed(vec!["data".into()]);
            app.part_ended(0, ItemEnd::Fixed, FSCK_SAMPLE);
            app.part_work_ended(Ok(()), 0);
        }),
        ("165-part-work-light-unshare-done", Screen::Home, false, &|app| {
            app.part_work_started(PartKind::Unshare, true);
            app.part_listed(["system", "system_ext", "product", "vendor", "odm"].map(String::from).to_vec());
            for k in 0..5 {
                app.part_ended(k, ItemEnd::NotShared("erofs".into()), "");
            }
            app.part_work_ended(Ok(()), 0);
        }),
        ("166-part-work-dark-disable-refused", Screen::Home, true, &|app| {
            app.set_asked(Asked { reason: Some("wipe_ab".into()), ..Asked::default() });
            app.part_work_started(PartKind::Disable, true);
            app.part_work_ended(Err(PartStop::Refused(Refusal::Unverified)), 0);
        }),
        ("167-part-work-light-disable-erasing", Screen::Home, false, &|app| {
            app.part_work_started(PartKind::Disable, true);
            app.part_listed(["userdata", "metadata", "super"].map(String::from).to_vec());
            app.part_ended(0, ItemEnd::Erased, "");
            app.part_at(1);
        }),
        ("168-installing-light-asked-locked", Screen::Home, false, &|app| {
            app.start_asked(false, "/sdcard/Download/ishtar-ota_full-OS3.0.308.0.WMACNXM-user-16.0.zip".into());
            app.asked_locked(0, 0);
        }),
        ("169-installing-dark-asked-opening", Screen::Home, true, &|app| {
            app.set_asked(Asked { reason: Some("update".into()), ..Asked::default() });
            app.start_asked(true, "@/cache/recovery/block.map".into());
            app.asked_opening();
        }),
        ("170-installing-light-rescue-waiting", Screen::Home, false, &|app| {
            app.start_rescue();
            app.install(skyward_install::Event::Waiting, 0);
        }),
        ("171-installing-dark-rescue-wiping", Screen::Home, true, &|app| {
            app.start_rescue();
            app.rescue_wiping();
        }),
        ("172-installing-light-rescue-installed", Screen::Home, false, &|app| {
            app.start_rescue();
            app.install(skyward_install::Event::Done(Outcome::Installed { slot: Slot::B, wipe: false }), 0);
        }),
        ("173-installing-light-asked-installed", Screen::Home, false, &|app| {
            app.start_asked(false, "@/cache/recovery/block.map".into());
            app.install(skyward_install::Event::Finished(Outcome::Installed { slot: Slot::B, wipe: false }), 0);
        }),
        ("174-installing-dark-asked-panicked", Screen::Home, true, &|app| {
            app.start_asked(false, "@/cache/recovery/block.map".into());
            app.install(skyward_install::Event::Finished(Outcome::Refused(Refusal::Panicked)), 0);
        }),
        ("175-installing-light-asked-image", Screen::Home, false, &|app| {
            app.start_asked(false, "/data/ota_package/boot.img".into());
            app.install(skyward_install::Event::Finished(Outcome::Refused(Refusal::Image)), 0);
        }),
        ("176-part-work-light-repair-failed", Screen::Filesystem, false, &|app| {
            app.set_filesystems(Ok(phone_filesystems(false)));
            app.part_work_started(PartKind::Repair, false);
            app.part_listed(vec!["data".into()]);
            app.part_ended(0, ItemEnd::Failed(None), FSCK_FAILED_SAMPLE);
            app.part_work_ended(Ok(()), 0);
        }),
        ("177-part-work-dark-repair-unreached", Screen::Filesystem, true, &|app| {
            app.set_filesystems(Ok(phone_filesystems(false)));
            app.part_work_started(PartKind::Repair, false);
            app.part_listed(vec!["data".into()]);
            let why = "android.hardware.security.keymint.IKeyMintDevice/default is not running; the phone's key service has to be started first";
            app.part_ended(0, ItemEnd::Failed(Some(why.into())), "");
            app.part_work_ended(Ok(()), 0);
        }),
        ("178-file-info-light-package", Screen::FileInfo, false, &|app| {
            in_download(app, "OTA_ishtar_OS3.0.305.0.WMACNXM_20260412_full_package_signed_for_recovery_install.zip")
        }),
        ("179-file-info-dark-image", Screen::FileInfo, true, &|app| in_download(app, "skyward-recovery-ishtar.img")),
        // A file's checksums being worked out, and as they stand once they
        // are.
        ("297-file-info-dark-summing", Screen::FileInfo, true, &|app| {
            in_download(app, "OTA_ishtar_OS3.0.305.0.WMACNXM_20260412_full_package_signed_for_recovery_install.zip");
            app.state.file_more.sums = FileSums::Working(0.42);
        }),
        ("298-file-info-light-sums", Screen::FileInfo, false, &|app| {
            in_download(app, "skyward-recovery-ishtar.img");
            app.state.file_more.sums = FileSums::Known {
                md5: "9e107d9d372bb6826bd81d3542a419d6".into(),
                sha256: "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592".into(),
            };
        }),
        ("180-install-opened-light-checking", Screen::Installing, false, &|app| {
            app.state.source = Source::Opened { drive: false };
            app.state.install = Install::Checking { size: 7_014_220_000, stage: None };
        }),
        ("181-install-opened-dark-usb", Screen::Installing, true, &|app| {
            app.state.source = Source::Opened { drive: true };
            app.state.install = Install::Checking { size: 104_857_600, stage: None };
        }),
        ("143-update-light-offline", Screen::Update, false, &|app| {
            app.state.update_server = true;
            app.state.wlan = Some(Wlan::default());
        }),
        ("144-update-light-newer", Screen::Update, false, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Nothing);
        }),
        ("145-update-dark-downloading", Screen::Update, true, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Nothing);
            app.state.download = Some(DownloadJob {
                progress: Some(Progress::Downloading { done: 2_843_210_752, total: 7_572_375_802 }),
                rate: 23_400_000,
                waiting: false,
                outcome: None,
                stopping: false,
            });
        }),
        ("146-update-light-checking-part", Screen::Update, false, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Part(2_843_210_752));
            let progress = Some(Progress::Checking { done: 1_022_000_000, total: 2_843_210_752 });
            app.state.download = Some(DownloadJob { progress, rate: 0, waiting: false, outcome: None, stopping: false });
        }),
        ("234-update-dark-waiting", Screen::Update, true, &|app| {
            app.state.update_server = true;
            app.state.wlan = Some(joined(Joining::Joining));
            app.update_checked(Ok(Some(newest())), Have::Part(2_843_210_752));
            let progress = Some(Progress::Downloading { done: 2_843_210_752, total: 7_572_375_802 });
            app.state.download = Some(DownloadJob { progress, rate: 0, waiting: true, outcome: None, stopping: false });
        }),
        ("235-update-light-waiting-unstarted", Screen::Update, false, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Part(2_843_210_752));
            app.state.download = Some(DownloadJob { progress: None, rate: 0, waiting: true, outcome: None, stopping: false });
        }),
        ("236-advanced-light-waiting", Screen::Advanced, false, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Part(2_843_210_752));
            let progress = Some(Progress::Downloading { done: 2_843_210_752, total: 7_572_375_802 });
            app.state.download = Some(DownloadJob { progress, rate: 0, waiting: true, outcome: None, stopping: false });
        }),
        ("147-update-light-paused", Screen::Update, false, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Part(2_843_210_752));
            app.state.download = Some(DownloadJob { progress: None, rate: 0, waiting: false, outcome: Some(DownloadEnd::Stopped), stopping: false });
        }),
        ("148-update-light-no-room", Screen::Update, false, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Nothing);
            let full = DownloadFailure::NoRoom { needed: 7_572_375_802, free: 3_104_000_000 };
            app.state.download = Some(DownloadJob { progress: None, rate: 0, waiting: false, outcome: Some(DownloadEnd::Failed(full)), stopping: false });
        }),
        ("149-update-dark-downloaded", Screen::Update, true, &|app| {
            online(app);
            app.update_checked(Ok(Some(newest())), Have::Whole(7_572_375_802));
        }),
        ("150-update-light-latest", Screen::Update, false, &|app| {
            online(app);
            app.update_checked(Ok(Some(Release { version: "OS4.0.4.0.XPACNXM".into(), ..newest() })), Have::Nothing);
        }),
        ("151-update-light-unanswered", Screen::Update, false, &|app| {
            online(app);
            let why = "ask https://update.miui.com/updates/miotaV3.php: io: the DNS server at 192.168.1.1:53 did not answer";
            app.update_checked(Err(Unanswered::Failed(why.into())), Have::Nothing);
        }),
        ("183-update-light-login", Screen::Update, false, &|app| {
            online(app);
            app.update_checked(Err(Unanswered::Login), Have::Nothing);
        }),
        ("190-skyward-update-light-offline", Screen::SkywardUpdate, false, &|app| {
            app.state.recovery_partitions = true;
            app.state.wlan = Some(Wlan::default());
        }),
        ("191-skyward-update-light-newer", Screen::SkywardUpdate, false, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(skyward_newest()));
        }),
        ("192-skyward-update-dark-downloading", Screen::SkywardUpdate, true, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(skyward_newest()));
            let stage = Some(SkywardStage::Download(Progress::Downloading { done: 17_104_000, total: 43_145_196 }));
            app.state.skyward_job = Some(SkywardJob { stage, rate: 3_260_000, waiting: false, outcome: None, stopping: false });
        }),
        ("237-skyward-update-light-waiting", Screen::SkywardUpdate, false, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(skyward_newest()));
            let stage = Some(SkywardStage::Download(Progress::Downloading { done: 17_104_000, total: 43_145_196 }));
            app.state.skyward_job = Some(SkywardJob { stage, rate: 0, waiting: true, outcome: None, stopping: false });
        }),
        ("193-skyward-update-light-writing", Screen::SkywardUpdate, false, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(skyward_newest()));
            let stage = Some(SkywardStage::Write { done: 140_000_000, total: 419_430_400 });
            app.state.skyward_job = Some(SkywardJob { stage, rate: 0, waiting: false, outcome: None, stopping: false });
        }),
        ("194-skyward-update-light-updated", Screen::SkywardUpdate, false, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(skyward_newest()));
            let outcome = Some(SkywardEnd::Updated(vec![Slot::A, Slot::B]));
            app.state.skyward_job = Some(SkywardJob { stage: None, rate: 0, waiting: false, outcome, stopping: false });
        }),
        ("195-skyward-update-dark-latest", Screen::SkywardUpdate, true, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(Newest { version: "0.1.3".into(), newer: false, ..skyward_newest() }));
        }),
        ("196-skyward-update-light-write-failed", Screen::SkywardUpdate, false, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(skyward_newest()));
            let why = "/dev/block/by-name/recovery_a reads back different from what was written";
            let outcome = Some(SkywardEnd::WriteFailed(vec![Slot::A], why.into()));
            app.state.skyward_job = Some(SkywardJob { stage: None, rate: 0, waiting: false, outcome, stopping: false });
        }),
        ("197-skyward-update-light-unanswered", Screen::SkywardUpdate, false, &|app| {
            skyward_online(app);
            let why = "GitHub answered 403 Forbidden: API rate limit exceeded for 203.0.113.7. (But here's the good news: Authenticated requests get a higher rate limit.)";
            app.skyward_checked(Err(Unanswered::Failed(why.into())));
        }),
        ("198-settings-light-skyward-newer", Screen::Settings, false, &|app| {
            skyward_online(app);
            app.skyward_checked(Ok(skyward_newest()));
        }),
        // adb turned off: its switch, alone and with file transfer off
        // too, and what an install from a computer says of where the port
        // goes and comes back to.
        ("234-settings-light-adb-off", Screen::Settings, false, &|app| app.state.adb = false),
        ("235-settings-dark-usb-off", Screen::Settings, true, &|app| {
            app.state.adb = false;
            app.state.file_transfer = false;
        }),
        ("236-installing-light-sideload-switching-adb-off", Screen::Home, false, &|app| {
            app.state.adb = false;
            app.start_sideload();
        }),
        ("237-installing-light-sideload-waiting-adb-off", Screen::Home, false, &|app| {
            app.state.adb = false;
            app.start_sideload();
            app.install(skyward_install::Event::Waiting, 0);
        }),
        ("238-installing-dark-rescue-switching-adb-off", Screen::Home, true, &|app| {
            app.state.adb = false;
            app.start_rescue();
        }),
        ("239-installing-dark-rescue-waiting-adb-off", Screen::Home, true, &|app| {
            app.state.adb = false;
            app.start_rescue();
            app.install(skyward_install::Event::Waiting, 0);
        }),
        ("75-terminal-light-ended", Screen::Terminal, false, &|app| {
            let (rows, cols) = app.term_size(&fonts);
            app.term_started(rows, cols);
            app.term_output(b"ishtar:/ # exit\r\n");
            app.term_ended(TermEnd::Exited(0));
        }),
        ("55-language-light", Screen::Language, false, &|_| {}),
        ("56-time-zone-light-system", Screen::TimeZone, false, &|app| app.set_system_zone("Asia/Shanghai").expect("a zone the recovery carries")),
        ("56-time-zone-light-system-unlisted", Screen::TimeZone, false, &|app| app.set_system_zone("Asia/Kabul").expect("a zone the recovery carries")),
        ("56-time-zone-dark-chosen", Screen::TimeZone, true, &|app| {
            app.set_system_zone("Europe/Rome").expect("a zone the recovery carries");
            app.state.follow_system_zone = false;
            app.state.time_zone = listed("Europe/London").expect("London is listed");
        }),
        ("56-time-zone-light-no-system", Screen::TimeZone, false, &|_| {}),
        ("56-time-zones-light-americas", Screen::TimeZones(Region::Americas), false, &|_| {}),
        ("56-time-zones-dark-europe-africa", Screen::TimeZones(Region::EuropeAfrica), true, &|app| {
            app.state.time_zone = listed("Europe/London").expect("London is listed");
        }),
        ("56-time-zones-light-russia", Screen::TimeZones(Region::Russia), false, &|_| {}),
        ("56-time-zones-light-asia", Screen::TimeZones(Region::Asia), false, &|_| {}),
        ("56-time-zones-light-oceania", Screen::TimeZones(Region::Oceania), false, &|_| {}),
        ("57-logs-light", Screen::Logs, false, &|app| app.set_log_sources(LogSources { system: true, kept: 2 })),
        ("113-update-light-waiting", Screen::Update, false, &|app| app.set_update(Standing::Waiting)),
        ("114-update-dark-merging", Screen::Update, true, &|app| app.set_update(Standing::Merging(0.37))),
        ("115-update-light-installed", Screen::Update, false, &|app| app.set_update(Standing::Installed(Slot::A))),
        // Installed by an updater that has slot A start next only as it
        // restarts the phone itself.
        ("118-update-light-installed-unswitched", Screen::Update, false, &|app| {
            app.set_update(Standing::Installed(Slot::A));
            app.set_boot_slots(Ok(BootSlots { active: Slot::B, bootable: [false, true], successful: [false, true] }));
        }),
        ("116-update-dark-failed", Screen::Update, true, &|app| app.set_update(Standing::Failed(FailureCode::ExpectedMergeTarget))),
        ("117-advanced-light-merged", Screen::Advanced, false, &|app| app.set_update(Standing::Merged)),
        ("58-license-light", Screen::License, false, &|_| {}),
        ("59-font-license-light", Screen::FontLicense, false, &|_| {}),
        ("60-slot-dark", Screen::Slot, true, &|app| {
            app.set_boot_slots(Ok(BootSlots { active: Slot::B, bootable: [false, true], successful: [true, true] }));
            app.state.next_slot = Some(Slot::A);
        }),
        ("60-slot-light-unread", Screen::Slot, false, &|app| {
            app.set_boot_slots(Err("android.hardware.boot.IBootControl/default is not running; the phone's boot control has to be started first".into()))
        }),
        ("202-systems-light", Screen::Systems, false, &|app| app.set_systems(Ok(two_systems()))),
        ("202-systems-light-picked", Screen::Systems, false, &|app| {
            app.set_systems(Ok(two_systems()));
            app.state.system_pick = Some(Who::Other);
        }),
        ("202-systems-dark", Screen::Systems, true, &|app| app.set_systems(Ok(two_systems()))),
        ("202-systems-dark-second-starts", Screen::Systems, true, &|app| {
            app.set_systems(Ok(Overview { other_starts: true, changed: true, ..two_systems() }));
            app.state.asking_delete = true;
        }),
        ("202-systems-light-empty", Screen::Systems, false, &|app| app.set_systems(Ok(Overview { other: None, ..two_systems() }))),
        ("202-systems-dark-switching", Screen::Systems, true, &|app| {
            app.set_systems(Ok(two_systems()));
            app.state.systems_work = Some(SystemsWork::Switching(Who::Other));
        }),
        ("202-systems-light-stopped", Screen::Systems, false, &|app| {
            app.set_systems(Ok(Overview { other_starts: true, ..two_systems() }));
            app.state.system_notice = Some("the root holds no program /sbin/init to start".into());
            app.state.data = Data::Closed;
        }),
        ("203-home-light-systems", Screen::Home, false, &|app| {
            app.state.dual_boot = true;
            app.set_systems(Ok(Overview { other_starts: true, ..two_systems() }));
            app.state.system_notice = Some("the root holds no program /sbin/init to start".into());
        }),
        ("70-erase-light", Screen::Erase, false, &|app| {
            app.set_asked(reset_asked());
            app.erase_started(true, true, vec![Part::Data, Part::Metadata]);
            app.erase_at(Part::Metadata);
        }),
        ("71-erase-dark-failed", Screen::Erase, true, &|app| {
            app.set_asked(reset_asked());
            app.erase_started(true, true, vec![Part::Data, Part::Metadata]);
            app.erase_at(Part::Metadata);
            app.erase_ended(
                Err(EraseStop::Failed(
                    Part::Metadata,
                    "/system/bin/make_f2fs -g android -O project_quota,extra_attr /dev/block/by-name/metadata ended with exit status: 1: Error: Device size is not sufficient for F2FS volume".into(),
                )),
                0,
            );
        }),
        ("72-erase-light-no-cache", Screen::Erase, false, &|app| {
            app.erase_started(false, true, Vec::new());
            app.erase_ended(Err(EraseStop::NoCache), 0);
        }),
        ("73-cant-start-light", Screen::CantStart, false, &|app| {
            app.set_asked(Asked { reason: Some("RescueParty".into()), ..Asked::default() })
        }),
        ("74-unhandled-dark", Screen::Unhandled, true, &|app| {
            app.set_asked(Asked { unhandled: Some("--update_package=/data/ota_package/update.zip".into()), ..Asked::default() })
        }),
        ("76-files-picked-light", Screen::Files, false, &|app| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            app.state.clip = Some(Clip { op: FileOp::Move, paths: vec!["/sdcard/README.txt".into()] });
        }),
        ("213-files-ticking-light", Screen::Files, false, &|app| ticking(app, &SEVERAL)),
        ("214-files-ticking-dark-none", Screen::Files, true, &|app| ticking(app, &[])),
        ("215-files-picked-dark-several", Screen::Files, true, &|app| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            app.state.clip = Some(Clip { op: FileOp::Copy, paths: several_picked() });
        }),
        ("216-delete-entries-light", Screen::DeleteEntries, false, &|app| ticking(app, &SEVERAL)),
        ("217-delete-entries-dark", Screen::DeleteEntries, true, &|app| {
            let all: Vec<String> = sample_download().into_iter().map(|row| row.name).collect();
            ticking(app, &all.iter().map(String::as_str).collect::<Vec<_>>());
        }),
        ("77-folder-info-dark", Screen::FileInfo, true, &|app| in_download(app, "安装包")),
        ("78-file-info-light-deleting", Screen::FileInfo, false, &|app| {
            in_download(app, "README.txt");
            app.state.asking_delete = true;
        }),
        ("79-rename-light", Screen::Rename, false, &|app| {
            in_download(app, "README.txt");
            app.state.new_name = "README-old.txt".into();
        }),
        ("229-new-folder-light", Screen::NewFolder, false, &|app| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            app.state.new_name = "Backups".into();
        }),
        ("230-new-folder-dark-unnamed", Screen::NewFolder, true, &|app| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
        }),
        ("80-clash-dark", Screen::Clash, true, &|app| {
            app.file_clash(FileOp::Copy, vec!["/sdcard/README.txt".into()], "/sdcard/Download".into(), vec!["README.txt".into()], false)
        }),
        ("80-clash-light-folders", Screen::Clash, false, &|app| {
            app.file_clash(FileOp::Move, vec!["/sdcard/Download/DCIM".into()], "/sdcard".into(), vec!["DCIM".into()], true)
        }),
        // Several names taken, a folder's among them, and then files' only.
        ("218-clash-light-several", Screen::Clash, false, &|app| {
            app.file_clash(FileOp::Move, several_picked(), "/sdcard/Skyward".into(), SEVERAL.map(String::from).to_vec(), true)
        }),
        ("218-clash-dark-several-files", Screen::Clash, true, &|app| {
            let files = &SEVERAL[1..];
            let paths = files.iter().map(|name| format!("/sdcard/Download/{name}")).collect();
            app.file_clash(FileOp::Copy, paths, "/sdcard/Skyward".into(), files.iter().map(|name| name.to_string()).collect(), false)
        }),
        ("81-file-job-light", Screen::Files, false, &|app| {
            app.file_job_started(copying());
            app.file_progress((2_934_000_000, 7_014_220_000), (0, 1), 0);
        }),
        ("82-file-job-dark-measuring", Screen::Files, true, &|app| {
            app.file_job_started(FileTask::Delete { paths: vec!["/sdcard/DCIM".into()] })
        }),
        ("83-file-job-light-stopped", Screen::Files, false, &|app| {
            app.file_job_started(copying());
            app.file_progress((2_934_000_000, 7_014_220_000), (0, 1), 0);
            app.file_job_ended(JobEnd::Stopped, 0);
        }),
        ("84-file-job-dark-failed", Screen::Files, true, &|app| {
            app.file_job_started(FileTask::Move { paths: vec!["/tmp/skyward.log".into()], into: "/sdcard/Download".into() });
            app.file_progress((0, 18_000), (0, 1), 0);
            app.file_job_ended(JobEnd::Failed("make /sdcard/Download/skyward.log: Read-only file system (os error 30)".into()), 0);
        }),
        ("219-file-job-dark-several", Screen::Files, true, &|app| {
            app.file_job_started(FileTask::Copy { paths: several_picked(), into: "/sdcard/Skyward".into() });
            app.file_progress((412_000_000, 1_210_000_000), (37, 70), 1);
        }),
        ("220-file-job-light-several-stopped", Screen::Files, false, &|app| {
            app.file_job_started(FileTask::Move { paths: several_picked(), into: "/sdcard/Skyward".into() });
            app.file_progress((412_000_000, 1_210_000_000), (37, 70), 1);
            app.file_job_ended(JobEnd::Stopped, 0);
        }),
        ("221-file-job-dark-several-failed", Screen::Files, true, &|app| {
            app.file_job_started(FileTask::Delete { paths: several_picked() });
            app.file_progress((0, 0), (69, 70), 2);
            app.file_job_ended(JobEnd::Failed("remove /sdcard/Download/README.txt: Read-only file system (os error 30)".into()), 0);
        }),
        ("85-decrypt-light-opening", Screen::Decrypt, false, &|app| app.state.data = Data::Opening),
        ("86-decrypt-light-digits", Screen::Decrypt, false, &|app| {
            app.data_waiting(Some((0, Keys::Digits)));
            app.state.code = "123".into();
        }),
        ("87-decrypt-dark-letters", Screen::Decrypt, true, &|app| app.data_waiting(Some((10, Keys::Letters)))),
        ("88-decrypt-light-checking", Screen::Decrypt, false, &|app| {
            app.state.data = Data::Locked { user: 0, keys: Keys::Digits, checking: true };
        }),
        ("89-decrypt-light-open", Screen::Decrypt, false, &|app| app.data_waiting(None)),
        ("90-decrypt-dark-failed", Screen::Decrypt, true, &|app| {
            app.data_failed("android.hardware.security.keymint.IKeyMintDevice/default is not running".into())
        }),
        ("91-wipe-light-measured", Screen::Wipe, false, &|app| {
            measured(app);
            app.state.cache_partition = true;
            app.state.wipe = [false, false, true, true, true, true, false, false, false];
        }),
        ("91-wipe-light-backups-second-system", Screen::Wipe, false, &|app| {
            app.state.dual_boot = true;
            app.set_systems(Ok(two_systems()));
            app.set_backups(backups.clone());
            measured(app);
            app.state.wipe[1] = true;
        }),
        ("280-reset-light", Screen::FactoryReset, false, &|app| {
            app.state.dual_boot = true;
            app.set_systems(Ok(two_systems()));
            app.set_backups(backups.clone());
            measured(app);
        }),
        ("281-reset-dark-keep-storage", Screen::FactoryReset, true, &|app| {
            app.state.dual_boot = true;
            app.set_systems(Ok(two_systems()));
            app.set_backups(backups.clone());
            measured(app);
            app.state.cache_partition = true;
            app.state.reset_keep = Some(Keep::Storage);
        }),
        ("282-reset-light-keep-backups", Screen::FactoryReset, false, &|app| {
            app.state.dual_boot = true;
            app.set_systems(Ok(two_systems()));
            app.set_backups(backups.clone());
            measured(app);
            app.state.reset_keep = Some(Keep::Backups);
            app.state.keep_systems = false;
        }),
        ("283-reset-dark-keep-nothing", Screen::FactoryReset, true, &|app| {
            app.state.dual_boot = true;
            app.set_systems(Ok(two_systems()));
            app.set_backups(backups.clone());
            measured(app);
            app.state.cache_partition = true;
            app.state.reset_keep = Some(Keep::Nothing);
        }),
        ("284-reset-light-needs-decrypt", Screen::FactoryReset, false, &|app| {
            app.state.data = Data::Locked { user: 0, keys: Keys::Pattern, checking: false };
            app.wipe_measured(Part::Data, 187_400_000_000);
            app.state.reset_keep = Some(Keep::Storage);
        }),
        ("285-reset-dark-unfinished", Screen::FactoryReset, true, &|app| {
            app.state.data = Data::Locked { user: 0, keys: Keys::Digits, checking: false };
            app.reset_cut_off(Keep::Backups, true);
        }),
        ("286-reset-light-held", Screen::FactoryReset, false, &|app| {
            measured(app);
            app.reset_held(Some(Hold::Merging));
            app.state.reset_keep = Some(Keep::Storage);
        }),
        ("287-erase-light-keeping", Screen::Erase, false, &|app| {
            app.reset_started(Keep::Storage, true, false, vec![Part::Apps, Part::Settings, Part::Storage, Part::Cache]);
            app.erase_size(71_300_000_000);
            app.erase_at(Part::Settings);
            app.erase_size(2_840_000_000);
            app.erase_progress(18_204, 61_377);
        }),
        ("288-erase-dark-kept", Screen::Erase, true, &|app| {
            app.state.dual_boot = true;
            app.set_systems(Ok(two_systems()));
            app.reset_started(Keep::Storage, true, false, vec![Part::Apps, Part::Settings, Part::Storage]);
            app.erase_size(71_300_000_000);
            app.erase_at(Part::Settings);
            app.erase_size(2_840_000_000);
            app.erase_at(Part::Storage);
            app.erase_size(9_120_000_000);
            app.erase_ended(Ok(()), 0);
        }),
        ("289-erase-light-kept-asked", Screen::Erase, false, &|app| {
            app.set_asked(reset_asked());
            app.set_backups(backups.clone());
            app.reset_started(Keep::Backups, false, true, vec![Part::Systems, Part::Apps, Part::Settings, Part::Storage, Part::Cache]);
            app.erase_at(Part::Apps);
            app.erase_size(71_300_000_000);
            app.erase_at(Part::Settings);
            app.erase_size(2_840_000_000);
            app.erase_at(Part::Storage);
            app.erase_size(43_500_000_000);
            app.erase_ended(Ok(()), 0);
        }),
        ("91-home-light-missing", Screen::Home, false, &|app| {
            app.started_without(Missing::Vibration);
            app.started_without(Missing::Details);
        }),
        ("92-wipe-dark-parts-cache", Screen::Wipe, true, &|app| {
            app.state.cache_partition = true;
            app.state.phone_logs = 7;
            app.state.wipe = [false, true, false, true, true, false, true, false, true];
        }),
        ("93-erase-light-media", Screen::Erase, false, &|app| {
            app.erase_started(false, false, vec![Part::Media, Part::AppCaches, Part::SystemCaches, Part::Logs]);
            app.erase_at(Part::AppCaches);
            app.erase_progress(41_380, 128_906);
        }),
        ("94-erase-light-reset-done", Screen::Erase, false, &|app| {
            app.erase_started(true, false, vec![Part::Data, Part::Metadata]);
            app.erase_ended(Ok(()), 0);
        }),
        ("95-erase-dark-merging", Screen::Erase, true, &|app| {
            app.erase_started(true, false, Vec::new());
            app.erase_ended(Err(EraseStop::Update(Hold::Merging)), 0);
        }),
        ("97-decrypt-light-erased", Screen::Decrypt, false, &|app| app.state.data = Data::Erased),
        ("98-erase-light-closed", Screen::Erase, false, &|app| {
            app.erase_started(false, false, vec![Part::Art]);
            app.erase_ended(Err(EraseStop::Closed("android.hardware.security.keymint.IKeyMintDevice/default is not running".into())), 0);
        }),
        ("99-erase-dark-locked", Screen::Erase, true, &|app| {
            app.erase_started(false, false, vec![Part::AppData, Part::AppCaches]);
            app.erase_ended(Err(EraseStop::Locked(vec![0, 999])), 0);
        }),
    ];
    // The decrypt page once the phone's secure hardware has turned down
    // what was entered: said wrong, a pattern still on the grid, and held
    // off, for a time counted down or one it did not tell the length of.
    let turned_down: [PageShot; 11] = [
        ("210-decrypt-light-wrong-pattern", Screen::Decrypt, false, &|app| {
            app.data_waiting(Some((0, Keys::Pattern)));
            app.state.pattern = vec![0, 3, 4, 5, 8];
            app.unlock_failed(NotUnlocked::Wrong, 0);
        }),
        ("210-decrypt-dark-wrong-pattern", Screen::Decrypt, true, &|app| {
            app.data_waiting(Some((10, Keys::Pattern)));
            app.state.pattern = vec![0, 3, 4, 5, 8];
            app.unlock_failed(NotUnlocked::Wrong, 0);
        }),
        ("210-decrypt-light-wrong-digits", Screen::Decrypt, false, &|app| {
            app.data_waiting(Some((0, Keys::Digits)));
            app.unlock_failed(NotUnlocked::Wrong, 0);
        }),
        ("210-decrypt-dark-wrong-letters", Screen::Decrypt, true, &|app| {
            app.data_waiting(Some((0, Keys::Letters)));
            app.unlock_failed(NotUnlocked::Wrong, 0);
        }),
        ("211-decrypt-light-held-off-pattern", Screen::Decrypt, false, &|app| {
            app.data_waiting(Some((0, Keys::Pattern)));
            app.unlock_failed(NotUnlocked::HeldOff(Some(30_000)), 0);
        }),
        ("211-decrypt-dark-held-off-pattern-wrong", Screen::Decrypt, true, &|app| {
            app.data_waiting(Some((0, Keys::Pattern)));
            app.state.pattern = vec![0, 3, 4, 5, 8];
            app.unlock_failed(NotUnlocked::HeldOff(Some(30_000)), 0);
        }),
        ("211-decrypt-light-held-off-digits", Screen::Decrypt, false, &|app| {
            app.data_waiting(Some((0, Keys::Digits)));
            app.unlock_failed(NotUnlocked::HeldOff(Some(30_000)), 0);
        }),
        ("211-decrypt-dark-held-off-digits-a-day", Screen::Decrypt, true, &|app| {
            app.data_waiting(Some((10, Keys::Digits)));
            app.unlock_failed(NotUnlocked::HeldOff(Some(86_400_000)), 0);
        }),
        ("211-decrypt-light-held-off-letters-a-second", Screen::Decrypt, false, &|app| {
            app.data_waiting(Some((0, Keys::Letters)));
            app.unlock_failed(NotUnlocked::HeldOff(Some(1000)), 0);
        }),
        ("211-decrypt-dark-held-off-letters", Screen::Decrypt, true, &|app| {
            app.data_waiting(Some((0, Keys::Letters)));
            app.unlock_failed(NotUnlocked::HeldOff(Some(30_000)), 0);
        }),
        ("212-decrypt-light-try-later-digits", Screen::Decrypt, false, &|app| {
            app.data_waiting(Some((0, Keys::Digits)));
            app.unlock_failed(NotUnlocked::HeldOff(None), 0);
        }),
    ];
    for (name, screen, dark, set) in pages.into_iter().chain(turned_down) {
        let mut app = opened(screen, w, h, ppd);
        app.state.dark = dark;
        set(&mut app);
        let path = out.join(format!("{name}.png"));
        write_png(&path, &whole_page(&mut app, &fonts, &info))?;
        println!("wrote {}", path.display());
    }

    // The panel mid-gesture, to set beside recordings of the same moves.
    let moments: [Moment; 78] = [
        ("08-about-light", Screen::About, false, &|_, _| 2000),
        ("08-about-dark", Screen::About, true, &|_, _| 2000),
        ("08-about-light-later", Screen::About, false, &|_, _| 9000),
        ("21-settings-scrolled", Screen::Settings, false, &|app, f| drag(app, f, 1900.0, 1300.0)),
        ("22-settings-scrolled-dark", Screen::Settings, true, &|app, f| drag(app, f, 1900.0, 1300.0)),
        ("23-specs-title-fading", Screen::Specs, false, &|app, f| drag(app, f, 1900.0, 1870.0)),
        ("24-specs-title-gone", Screen::Specs, false, &|app, f| drag(app, f, 1900.0, 1820.0)),
        ("25-specs-under-bar", Screen::Specs, false, &|app, f| drag(app, f, 1900.0, 1450.0)),
        ("26-reboot-pulled-down", Screen::Reboot, false, &|app, f| hold(app, f, 900.0, 1700.0)),
        ("27-back-cue-short", Screen::Home, false, &|app, f| swipe_in(app, f, &info, 133.0)),
        ("28-back-cue-armed", Screen::Home, false, &|app, f| swipe_in(app, f, &info, 323.0)),
        ("29-about-scrolled", Screen::About, false, &|app, f| drag(app, f, 1900.0, 1500.0)),
        ("64-files-scrolled", Screen::Files, false, &|app, f| {
            app.set_files("/system/bin".into(), Ok(sample_bin()), LISTED);
            app.frame(f, &info);
            drag(app, f, 2000.0, 700.0)
        }),
        ("65-files-scrolled-dark", Screen::Files, true, &|app, f| {
            app.set_files("/system/bin".into(), Ok(sample_bin()), LISTED);
            app.frame(f, &info);
            drag(app, f, 2000.0, 700.0)
        }),
        // The file manager's bar: its two buttons, then the entries being
        // ticked, with how many are in the title and the button that ticks
        // them all.
        ("222-files-bar-light", Screen::Files, false, &|app, _| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            1000
        }),
        ("223-files-ticking-bar-light", Screen::Files, false, &|app, _| {
            ticking(app, &SEVERAL);
            1000
        }),
        ("224-files-ticking-bar-dark-none", Screen::Files, true, &|app, _| {
            ticking(app, &[]);
            1000
        }),
        // The list the bar's second button opens: its choices, the second
        // under a finger, the first lit by the keys, and those left while
        // entries are picked.
        ("225-files-menu-light", Screen::Files, false, &|app, _| {
            app.state.folder_menu = true;
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            1000
        }),
        ("226-files-menu-dark-held", Screen::Files, true, &|app, f| {
            app.state.folder_menu = true;
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            let (x, y) = app.frame(f, &info).menu.as_ref().expect("the list is open").hits[1].rect.centre();
            app.touch(Touch::Down(0, x, y), f, 1000);
            1100
        }),
        ("227-files-menu-dark-keys", Screen::Files, true, &|app, f| {
            app.state.folder_menu = true;
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            keys_down(app, f, &info, 1)
        }),
        ("228-files-menu-light-picked", Screen::Files, false, &|app, _| {
            app.state.folder_menu = true;
            app.state.clip = Some(Clip { op: FileOp::Move, paths: several_picked() });
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            1000
        }),
        // The largest first, and hidden entries left out.
        ("294-files-menu-light-largest", Screen::Files, false, &|app, _| {
            app.state.order = Order { by: SortBy::Size, down: true };
            app.state.show_hidden = false;
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            app.state.folder_menu = true;
            1000
        }),
        // A file to install chosen among the newest, the order's own list
        // open.
        ("295-choose-dark-menu", Screen::Choose(Place::Storage), true, &|app, _| {
            app.state.order = Order { by: SortBy::Modified, down: true };
            app.set_place(Place::Storage, "Download".into(), Ok(sample_download()), LISTED);
            app.state.folder_menu = true;
            1000
        }),
        // An entry of a folder that cannot be looked at, listed among the
        // others.
        ("296-files-dark-unreadable", Screen::Files, true, &|app, _| {
            let lost = FileRow { name: "lost.bin".into(), kind: FileKind::Unreadable, size: 0, modified: 0, mode: 0, uid: 0, gid: 0 };
            app.set_files("/sdcard/Download".into(), Ok(sample_download().into_iter().chain([lost]).collect()), LISTED);
            1000
        }),
        // Picked entries turned down in a folder that is one of them, the
        // reason over the bar that put them there.
        ("233-files-picked-light-inside-itself", Screen::Files, false, &|app, f| {
            app.state.clip = Some(Clip { op: FileOp::Move, paths: several_picked() });
            app.set_files("/sdcard/Download/安装包".into(), Ok(sample_bin()), LISTED);
            let (x, y) = {
                let dock = app.frame(f, &info).dock.as_ref().expect("the bar of picked entries");
                let (x, y) = dock.hits.iter().find(|h| h.action == Action::Paste).expect("the bar pastes").rect.centre();
                (x, h as f32 - dock.canvas.h as f32 + y)
            };
            app.touch(Touch::Down(0, x, y), f, 1000);
            app.touch(Touch::Up(0), f, 1060);
            1100
        }),
        // A field's cursor put between two characters by a tap, and held
        // by a finger past the start of a field too narrow for its name,
        // which comes back under the finger.
        ("79-rename-light-cursor-inside", Screen::Rename, false, &|app, f| {
            in_download(app, "README.txt");
            app.state.new_name = "README-old.txt".into();
            app.refresh();
            let field = app.frame(f, &info).fields[0].1.clone();
            let y = field.rect.centre().1;
            app.touch(Touch::Down(0, field.x + field.room * 0.16, y), f, 1000);
            app.touch(Touch::Up(0), f, 1060);
            1200
        }),
        ("79-rename-dark-cursor-held-back", Screen::Rename, true, &|app, f| {
            in_download(app, "README.txt");
            app.state.new_name = "skyward-v0.6.0-ishtar-OS3.0.308.0.WMACNXM-recovery-backup.img".into();
            app.refresh();
            let field = app.frame(f, &info).fields[0].1.clone();
            let y = field.rect.centre().1;
            app.touch(Touch::Down(0, field.x + field.room / 2.0, y), f, 1000);
            app.touch(Touch::Move(0, field.x - 30.0, y), f, 1040);
            1500
        }),
        // A folder's name turned down as it is typed, and the folder turned
        // down where it would go.
        ("231-new-folder-light-taken", Screen::NewFolder, false, &|app, f| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            app.state.new_name = "Skyward".into();
            app.refresh();
            type_keys(app, f, &info, &[Cap::Enter], 1000)
        }),
        ("232-new-folder-dark-read-only", Screen::NewFolder, true, &|app, _| {
            app.set_files("/mnt/usb/DCIM".into(), Ok(sample_download()), LISTED);
            app.state.new_name = "Backups".into();
            app.refresh();
            app.folder_made(Err(FolderRefused::ReadOnly), 1000);
            1100
        }),
        // The fastboot page starts worked with the keys, its first choice lit.
        ("68-fastboot-light", Screen::Fastboot, false, &|app, _| {
            app.set_fastboot(true, UsbLink::Connected);
            0
        }),
        ("69-fastboot-dark-unplugged", Screen::Fastboot, true, &|app, f| {
            app.set_fastboot(true, UsbLink::Unplugged);
            keys_down(app, f, &info, 1)
        }),
        // The home page's search bar folding away under a finger: its words
        // fading, then the bar, folded whole once let go past halfway, and
        // past that the large title going.
        ("184-home-search-folding-light", Screen::Home, false, &|app, f| hold(app, f, 1900.0, 1834.0)),
        ("185-home-search-folding-dark-late", Screen::Home, true, &|app, f| hold(app, f, 1900.0, 1790.0)),
        ("186-home-search-folded-light", Screen::Home, false, &|app, f| drag(app, f, 1900.0, 1750.0)),
        ("187-home-title-going-dark", Screen::Home, true, &|app, f| {
            // The WLAN's row and a restart into the other slot make the page
            // long enough to go on past the fold.
            app.state.wlan = Some(joined(Joining::Connected(router_link())));
            app.set_boot_slots(Ok(BootSlots { active: Slot::A, bootable: [true, true], successful: [true, true] }));
            app.frame(f, &info);
            hold(app, f, 1900.0, 1700.0)
        }),
        ("111-home-keys-light", Screen::Home, false, &|app, f| keys_down(app, f, &info, 3)),
        ("112-home-keys-dark", Screen::Home, true, &|app, f| keys_down(app, f, &info, 9)),
        // A row held down until dark, then let go: the page it opens slides
        // in over it.
        ("119-home-row-held-light", Screen::Home, false, &|app, f| {
            finger_on(app, f, &info, Action::Open(Screen::Settings), 1000);
            frames(app, f, &info, 1000, 1400);
            1400
        }),
        ("120-home-row-opens-light", Screen::Home, false, &|app, f| {
            finger_on(app, f, &info, Action::Open(Screen::Settings), 1000);
            frames(app, f, &info, 1000, 1400);
            app.touch(Touch::Up(0), f, 1400);
            frames(app, f, &info, 1400, 1440);
            1450
        }),
        // `<` held down, then let go: the page slides off over the one gone
        // back to.
        ("121-settings-back-held-dark", Screen::Home, true, &|app, f| {
            finger_on(app, f, &info, Action::Open(Screen::Settings), 1000);
            app.touch(Touch::Up(0), f, 1050);
            frames(app, f, &info, 1050, 2000);
            finger_on(app, f, &info, Action::Back, 2000);
            frames(app, f, &info, 2000, 2100);
            2100
        }),
        ("122-settings-goes-back-dark", Screen::Home, true, &|app, f| {
            finger_on(app, f, &info, Action::Open(Screen::Settings), 1000);
            app.touch(Touch::Up(0), f, 1050);
            frames(app, f, &info, 1050, 2000);
            finger_on(app, f, &info, Action::Back, 2000);
            frames(app, f, &info, 2000, 2100);
            app.touch(Touch::Up(0), f, 2100);
            frames(app, f, &info, 2100, 2160);
            2170
        }),
        // A tap past the end of the first line, then " -x" typed there: the
        // round button to save comes up, and the cursor stands after it.
        ("126-editor-changed-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            tap_text(app, f, 0, 30, 100);
            let keys = [Cap::Space, Cap::Show(Layer::Digits), Cap::Char('-'), Cap::Show(Layer::Letters), Cap::Char('x')];
            let at = type_keys(app, f, &info, &keys, 600);
            alone(app, at)
        }),
        // A path held on the terminal: it is selected between its handles,
        // with what can be done with it over it, and Ctrl is on.
        ("290-terminal-selection-light", Screen::Terminal, false, &|app, f| {
            let at = terminal(app, f, SHELL_SAMPLE);
            let at = tap_on(app, f, &info, Action::Term(TermPart::Key(TermKey::Ctrl)), at);
            let at = hold_cell(app, f, 8, 6, at + 200);
            alone(app, at)
        }),
        // Scrolled back through a long listing: the mark shows how far,
        // and the button over it goes to the end again.
        ("291-terminal-dark-back", Screen::Terminal, true, &|app, f| {
            let at = terminal(app, f, shell_log().as_bytes());
            // A drag goes by the page as it was last drawn.
            app.frame(f, &info);
            let (x, y) = cell_spot(app, f, 4, 10);
            app.touch(Touch::Down(0, x, y), f, at);
            app.touch(Touch::Move(0, x, y + 900.0), f, at + 400);
            app.touch(Touch::Up(0), f, at + 900);
            alone(app, at + 1000)
        }),
        // The keyboard put away and the type at its smallest: a table made
        // for eighty columns fits.
        ("292-terminal-light-small", Screen::Terminal, false, &|app, f| {
            app.state.term_text = 7;
            let at = terminal(app, f, shell_log().as_bytes());
            let at = tap_on(app, f, &info, Action::Term(TermPart::Key(TermKey::Keyboard)), at);
            alone(app, at)
        }),
        // The list the terminal's round button opens, with something
        // copied, and the type at its largest.
        ("293-terminal-dark-menu", Screen::Terminal, true, &|app, f| {
            app.state.term_text = 20;
            app.state.text_clip = Some("/data/adb".into());
            let at = terminal(app, f, SHELL_SAMPLE);
            let at = tap_on(app, f, &info, Action::Term(TermPart::Do(TermAct::Menu)), at);
            alone(app, at)
        }),
        // The keyboard up under the editor's keys on its symbols, with
        // nothing typed: nothing is there to undo.
        ("257-editor-dark-symbols", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/vendor/etc/init/hw/init.target.performance.rc".into(), Ok(Some(editor_config().into_bytes())), 0);
            tap_text(app, f, 6, 12, 100);
            let at = type_keys(app, f, &info, &[Cap::Show(Layer::Digits), Cap::Show(Layer::Symbols)], 600);
            alone(app, at)
        }),
        // A word held while the file is read: it is selected between its
        // two handles, with what can be done with it over it.
        ("258-editor-selection-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            let at = hold_text(app, f, 4, 12, 100);
            alone(app, at)
        }),
        // A word copied, then another tapped twice with the keyboard up:
        // putting in what was copied is offered too.
        ("259-editor-selection-dark-paste", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            let at = hold_text(app, f, 4, 12, 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Copy)), at);
            tap_text(app, f, 6, 2, at + 1000);
            let at = tap_text(app, f, 6, 2, at + 1150);
            alone(app, at + 200)
        }),
        // An end of the selection dragged down two rows and held there.
        ("260-editor-handle-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            let at = hold_text(app, f, 2, 5, 100);
            let handle = app.frame(f, &info).hits.iter().find(|h| h.action == Action::Edit(EditPart::Handle(true))).expect("the selection has a handle").rect;
            let (x, y) = handle.centre();
            let pitch = text_spot(app, f, 1, 0).1 - text_spot(app, f, 0, 0).1;
            app.touch(Touch::Down(0, x, y), f, at);
            for k in 1..=8u64 {
                app.touch(Touch::Move(0, x + 12.0 * k as f32, y + pitch * 2.0 * k as f32 / 8.0), f, at + 20 * k);
            }
            alone(app, at + 200)
        }),
        // The list the editor's round button opens, and with something
        // copied and the choice that puts it in under a finger.
        ("261-editor-menu-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Menu)), 100)
        }),
        ("262-editor-menu-dark-held", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            let at = hold_text(app, f, 4, 12, 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Copy)), at);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Menu)), at);
            alone(app, at);
            let (x, y) = app.frame(f, &info).menu.as_ref().expect("the list is open").hits[2].rect.centre();
            app.touch(Touch::Down(0, x, y), f, at);
            at + 100
        }),
        // Finding: what is looked for typed, its matches marked and the
        // first selected; then what matches nothing, with what to put in
        // its place being typed.
        ("263-editor-find-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/vendor/etc/init/hw/init.target.performance.rc".into(), Ok(Some(editor_config().into_bytes())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Find)), 100);
            let at = type_keys(app, f, &info, &"sched".chars().map(Cap::Char).collect::<Vec<_>>(), at);
            alone(app, at)
        }),
        ("264-editor-find-dark-none", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/vendor/etc/init/hw/init.target.performance.rc".into(), Ok(Some(editor_config().into_bytes())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Find)), 100);
            let at = type_keys(app, f, &info, &"walt".chars().map(Cap::Char).collect::<Vec<_>>(), at);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Into(editor::Field::With))), at);
            let at = type_keys(app, f, &info, &"schedutil".chars().map(Cap::Char).collect::<Vec<_>>(), at);
            alone(app, at)
        }),
        // Every match replaced at once, and how many there were.
        ("265-editor-replaced-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/vendor/etc/init/hw/init.target.performance.rc".into(), Ok(Some(editor_config().into_bytes())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Find)), 100);
            let at = type_keys(app, f, &info, &"schedutil".chars().map(Cap::Char).collect::<Vec<_>>(), at);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Into(editor::Field::With))), at);
            let at = type_keys(app, f, &info, &"walt".chars().map(Cap::Char).collect::<Vec<_>>(), at);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::ReplaceAll)), at);
            alone(app, at)
        }),
        // Going to a line: the bar as it opens, asking for a number the
        // file has, and with one typed.
        ("266-editor-goto-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/vendor/etc/init/hw/init.target.performance.rc".into(), Ok(Some(editor_config().into_bytes())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Menu)), 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Goto)), at);
            alone(app, at)
        }),
        ("267-editor-goto-dark-typed", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/vendor/etc/init/hw/init.target.performance.rc".into(), Ok(Some(editor_config().into_bytes())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Menu)), 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Goto)), at);
            let at = type_keys(app, f, &info, &"187".chars().map(Cap::Char).collect::<Vec<_>>(), at);
            alone(app, at)
        }),
        // A file with Windows line ends in part, a control character and
        // bytes outside UTF-8: each shows as what stands for it, and the
        // page tells of the bytes as it opens.
        ("268-editor-stray-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/sdcard/Download/caf\u{e9}.ini".into(), Ok(Some(EDITOR_STRAY.to_vec())), 0);
            1200
        }),
        // Going back from a file with changes not saved asks what to do
        // with them.
        ("269-unsaved-light", Screen::Files, false, &|app, f| unsaved(app, f, &info)),
        ("271-unsaved-dark", Screen::Files, true, &|app, f| unsaved(app, f, &info)),
        // A file just made, open and empty with the keyboard up; and one
        // turned down where it would go.
        ("272-editor-new-file-dark", Screen::Files, true, &|app, f| {
            app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
            let at = tap_on(app, f, &info, Action::OpenFolderMenu, 100);
            let at = tap_on(app, f, &info, Action::NewFile, at);
            app.state.new_name = "notes.txt".into();
            app.file_made(f, Ok("notes.txt".into()), at);
            frames(app, f, &info, at, at + 1000);
            alone(app, at + 1000)
        }),
        ("273-new-file-dark-read-only", Screen::NewFile, true, &|app, f| {
            app.set_files("/mnt/usb/DCIM".into(), Ok(sample_download()), LISTED);
            app.state.new_name = "notes.txt".into();
            app.refresh();
            app.file_made(f, Err(FolderRefused::ReadOnly), 1000);
            1100
        }),
        // A key of the editor's rows under a finger, after something was
        // typed and taken back: there is something to do again, and
        // nothing more to undo.
        ("274-editor-keys-held-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            tap_text(app, f, 4, 4, 100);
            let at = type_keys(app, f, &info, &[Cap::Char('x')], 600);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Key(EditKey::Undo)), at);
            alone(app, at);
            finger_on(app, f, &info, Action::Edit(EditPart::Key(EditKey::Right)), at);
            at + 100
        }),
        // What files of several kinds say, in its colors: read, then with
        // the pages of the editor's keys over the keyboard and the cursor's
        // handle under it.
        ("299-editor-json-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/data/adb/modules/zygisk/config.json".into(), Ok(Some(JSON_SAMPLE.into())), 0);
            100
        }),
        ("300-editor-xml-dark", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/sdcard/MT2/apks/AndroidManifest.xml".into(), Ok(Some(XML_SAMPLE.into())), 0);
            100
        }),
        ("301-editor-smali-light-marks", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/sdcard/smali/com/android/server/Watchdog.smali".into(), Ok(Some(SMALI_SAMPLE.into())), 0);
            keys_page(app, f, &info, (6, 12), 1)
        }),
        ("302-editor-code-dark-lines", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/sdcard/src/com/example/Counter.java".into(), Ok(Some(CODE_SAMPLE.into())), 0);
            keys_page(app, f, &info, (10, 16), 2)
        }),
        // The cursor after a bracket that closes: the two that go together
        // stand out.
        ("303-editor-brackets-light-go", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/sdcard/src/com/example/Counter.java".into(), Ok(Some(CODE_SAMPLE.into())), 0);
            app.frame(f, &info);
            app.state.editor.as_mut().expect("the file is open").set_wrap(false);
            keys_page(app, f, &info, (5, 27), 3)
        }),
        // Lines left to run on, the view moved across them; the mark of the
        // choice in the list.
        ("304-editor-across-dark", Screen::Files, true, &|app, f| {
            app.state.edit_wrap = false;
            app.text_opened(f, "/system/build.prop".into(), Ok(Some(PROP_SAMPLE.into())), 0);
            app.frame(f, &info);
            let (x, y) = text_spot(app, f, 8, 20);
            app.touch(Touch::Down(0, x, y), f, 100);
            for k in 1..=10u64 {
                app.touch(Touch::Move(0, x - w as f32 * 0.03 * k as f32, y), f, 100 + 40 * k);
            }
            app.touch(Touch::Up(0), f, 1500);
            alone(app, 1600)
        }),
        // Selecting with the arrows: the key that has them lit, how much is
        // selected over the card.
        ("305-editor-selecting-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/system/build.prop".into(), Ok(Some(PROP_SAMPLE.into())), 0);
            tap_text(app, f, 3, 3, 100);
            let mut at = tap_on(app, f, &info, Action::Edit(EditPart::Key(EditKey::Select)), 1000);
            for key in [EditKey::Down, EditKey::Down, EditKey::End] {
                at = tap_on(app, f, &info, Action::Edit(EditPart::Key(key)), at);
            }
            alone(app, at)
        }),
        // Finding by a pattern in the lines selected; and by one that is
        // none.
        ("306-editor-find-dark-pattern", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/system/build.prop".into(), Ok(Some(PROP_SAMPLE.into())), 0);
            tap_text(app, f, 0, 0, 100);
            let ed = app.state.editor.as_mut().expect("the file is open");
            ed.select_line(1, false);
            ed.select_line(5, true);
            app.refresh();
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Find)), 1000);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Rule(editor::Rule::Regex))), at);
            let ed = app.state.editor.as_mut().expect("the file is open");
            r"=\d+$".chars().for_each(|ch| ed.bar_typed(Some(ch)));
            ed.find(true);
            alone(app, at)
        }),
        ("307-editor-find-light-invalid", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/system/build.prop".into(), Ok(Some(PROP_SAMPLE.into())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Find)), 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Rule(editor::Rule::Regex))), at);
            let ed = app.state.editor.as_mut().expect("the file is open");
            r"ro\.(\w+".chars().for_each(|ch| ed.bar_typed(Some(ch)));
            alone(app, at)
        }),
        // The largest type, with what can be done at the cursor.
        ("308-editor-large-dark-paste", Screen::Files, true, &|app, f| {
            app.state.edit_text = *editor::TEXT_DP.end();
            app.state.text_clip = Some("setprop".into());
            app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
            tap_text(app, f, 1, 4, 100);
            let grip = app.frame(f, &info).hits.iter().find(|h| h.action == Action::Edit(EditPart::Grip)).expect("the cursor has its handle").rect;
            let (x, y) = grip.centre();
            app.touch(Touch::Down(0, x, y), f, 1000);
            app.touch(Touch::Up(0), f, 1060);
            alone(app, 1100)
        }),
        // The page of the text's details: of a file read in an encoding of
        // its own, with the list of encodings open, and of one with changes
        // not saved.
        ("309-text-details-light", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/sdcard/Download/readme.txt".into(), Ok(Some(b"\xc4\xe3\xba\xc3\xca\xc0\xbd\xe7\r\n  a\r\n    b\r\n".to_vec())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Menu)), 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Details)), at);
            frames(app, f, &info, at, at + 1000);
            alone(app, at + 1000)
        }),
        ("310-text-details-dark-encodings", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/system/build.prop".into(), Ok(Some(PROP_SAMPLE.into())), 0);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Menu)), 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Details)), at);
            frames(app, f, &info, at, at + 1000);
            let at = tap_on(app, f, &info, Action::ChooseText(TextChoice::SaveAs), at + 1000);
            alone(app, at)
        }),
        ("311-text-details-light-changed", Screen::Files, false, &|app, f| {
            app.text_opened(f, "/system/build.prop".into(), Ok(Some(PROP_SAMPLE.into())), 0);
            app.state.editor.as_mut().expect("the file is open").insert('#');
            app.refresh();
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Menu)), 100);
            let at = tap_on(app, f, &info, Action::Edit(EditPart::Do(EditAct::Details)), at);
            frames(app, f, &info, at, at + 1000);
            alone(app, at + 1000)
        }),
        // The mark that shows where the view stands, dragged half way down
        // a long file and held.
        ("275-editor-thumb-dark", Screen::Files, true, &|app, f| {
            app.text_opened(f, "/vendor/etc/init/hw/init.target.performance.rc".into(), Ok(Some(editor_config().into_bytes())), 0);
            let thumb = app.frame(f, &info).hits.iter().find(|h| h.action == Action::Edit(EditPart::Thumb)).expect("a long file shows the mark").rect;
            let (x, y) = thumb.centre();
            app.touch(Touch::Down(0, x, y), f, 100);
            for k in 1..=10u64 {
                app.touch(Touch::Move(0, x, y + h as f32 * 0.035 * k as f32), f, 100 + 20 * k);
            }
            alone(app, 400)
        }),
        // Shift held by one finger, with a letter typed by another and a
        // second letter under that finger still: both keys show held, and
        // the letters stay capitals.
        ("205-search-shift-held-light", Screen::Search, false, &|app, f| {
            finger_on(app, f, &info, Action::Type(Cap::Shift), 1000);
            for (cap, at) in [(Cap::Char('b'), 1100), (Cap::Char('a'), 1300)] {
                app.touch(Touch::Up(1), f, at - 20);
                let key = app.frame(f, &info).hits.iter().find(|h| h.action == Action::Type(cap)).expect("the key is on the page").rect;
                let (x, y) = key.centre();
                app.touch(Touch::Down(1, x, y), f, at);
            }
            1400
        }),
    ];
    for (name, screen, dark, act) in moments {
        let mut app = opened(screen, w, h, ppd);
        app.set_screen_corners(cfg.display.corner_radius as f32);
        app.state.dark = dark;
        app.frame(&fonts, &info);
        app.tick(0);
        let now = act(&mut app, &fonts);
        // Time passes frame by frame, as on the panel.
        for ms in (0..now).step_by(16) {
            app.tick(ms);
        }
        app.tick(now);
        let mut c = Canvas::new(w, h);
        app.compose(&mut c, &fonts, &info, CLOCK, now);
        let path = out.join(format!("{name}.png"));
        write_png(&path, &c)?;
        println!("wrote {}", path.display());
    }

    // The home page's card with each notice it gives: a battery too low to
    // install on, an update waiting to merge, and a restart into the other
    // slot; the data partition still shut.
    let battery = info.battery.clone().map(|b| Battery { level: 12, charge: Charge::Discharging, ..b });
    let wanting = DeviceInfo { battery, snapshot: SnapshotState::Snapshotted, ..info.clone() };
    for (name, dark) in [("188-home-notices-light", false), ("189-home-notices-dark", true)] {
        let mut app = App::new(Screen::Home, w, h, ppd);
        app.state.lang = lang;
        app.state.dark = dark;
        app.set_boot_slots(Ok(BootSlots { active: Slot::A, bootable: [true, true], successful: [true, true] }));
        let path = out.join(format!("{name}.png"));
        write_png(&path, &whole_page(&mut app, &fonts, &wanting))?;
        println!("wrote {}", path.display());
    }

    // The status bar's battery in each state, light and dark, one bar a row.
    for (name, theme) in [("66-battery-light", light), ("67-battery-dark", Theme::dark(w, h, ppd))] {
        let path = out.join(format!("{name}.png"));
        write_png(&path, &battery_states(&fonts, &theme))?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

/// Status bars over the page colour, one for each state the battery shows:
/// charging, quickly too, plain levels with the cable out, low ones, full.
fn battery_states(f: &Fonts, t: &Theme) -> Canvas {
    let (charging, quick) = (Some(Bolt::Charging), Some(Bolt::Quick));
    let states: [(u8, Option<Bolt>); 9] =
        [(50, charging), (50, quick), (15, charging), (100, charging), (100, None), (50, None), (30, None), (15, None), (5, None)];
    let row = t.m.dp(52.0).round() as u32;
    let mut sheet = Canvas::new(t.m.w, row * states.len() as u32);
    for (k, &battery) in states.iter().enumerate() {
        let mut bar = Canvas::new(t.m.w, row);
        bar.clear(t.pal.bg);
        widgets::status_bar(&mut bar, t, f, &Bar { clock: CLOCK, battery: Some(battery), wlan: None, data: None, slot: None, temp: None }, t.pal.status);
        sheet.put(&bar, (row as usize * k) as i32);
    }
    sheet
}

/// File name, page, dark theme, and the touches leading up to the moment,
/// which return the time it is shown at.
type Moment<'a> = (&'a str, Screen, bool, &'a dyn Fn(&mut App, &Fonts) -> u64);

/// Drag from `y0` to `y1` at x = 600 and rest before lifting, so the page
/// stays where the finger left it; returns a time after the bar has
/// settled.
fn drag(app: &mut App, f: &Fonts, y0: f32, y1: f32) -> u64 {
    app.touch(Touch::Down(0, 600.0, y0), f, 0);
    for k in 1..=10u64 {
        app.touch(Touch::Move(0, 600.0 + (k % 2) as f32, y0 + (y1 - y0) * k as f32 / 10.0), f, 40 * k);
    }
    app.touch(Touch::Up(0), f, 800);
    for ms in (800..2000).step_by(8) {
        app.tick(ms);
    }
    2000
}

/// Put a finger down at `at` on the control doing `action`, on the page
/// drawn: `<`, or one of the page's own.
fn finger_on(app: &mut App, f: &Fonts, info: &DeviceInfo, action: Action, at: u64) {
    let t = app.theme();
    let rect = match action {
        Action::Back => widgets::back_rect(&t),
        _ => app.frame(f, info).hits.iter().find(|h| h.action == action).expect("the control is on the page").rect,
    };
    let (x, y) = rect.centre();
    app.touch(Touch::Down(0, x, y), f, at);
}

/// Tap each of `keys` on the page's keyboard, 120 ms apart from `from`;
/// returns a time just after the last.
fn type_keys(app: &mut App, f: &Fonts, info: &DeviceInfo, keys: &[Cap], from: u64) -> u64 {
    let mut at = from;
    for &cap in keys {
        finger_on(app, f, info, Action::Type(cap), at);
        app.touch(Touch::Up(0), f, at + 60);
        at += 120;
    }
    at
}

/// Tap the control doing `action` at `at`: a choice of the list open under
/// a round button of the bar, such a button, or a control of the page.
/// Returns a time just after.
fn tap_on(app: &mut App, f: &Fonts, info: &DeviceInfo, action: Action, at: u64) -> u64 {
    let t = app.theme();
    let frame = app.frame(f, info);
    let choice = frame.menu.as_ref().and_then(|menu| menu.hits.iter().find(|h| h.action == action)).map(|h| h.rect);
    let button = frame.answering().find(|&(_, does)| does == action).map(|(place, _)| widgets::button_rect(&t, place));
    let control = frame.hits.iter().find(|h| h.action == action).map(|h| h.rect);
    let (x, y) = choice.or(button).or(control).expect("the control is on the page").centre();
    app.touch(Touch::Down(0, x, y), f, at);
    app.touch(Touch::Up(0), f, at + 60);
    at + 120
}

/// Have the page drawn whole for its picture and forget the texts drawn on
/// the way to it, which stood where the picture's own now stand: what is
/// said of the picture is said of the texts it shows. Passes `at` on.
fn alone(app: &mut App, at: u64) -> u64 {
    skyward_ui::canvas::take_watched();
    app.refresh();
    at
}

/// Tap the editor's text at row and column `(row, col)` of its view and
/// turn to page `page` of its keys; returns a time after.
fn keys_page(app: &mut App, f: &Fonts, info: &DeviceInfo, (row, col): (usize, usize), page: usize) -> u64 {
    let at = tap_text(app, f, row, col, 100);
    app.state.editor.as_mut().expect("the file is open").page = page;
    app.refresh();
    app.frame(f, info);
    alone(app, at + 1000)
}

/// Where the editor page shows the middle of column `col` of the row
/// `row` of its view.
fn text_spot(app: &App, f: &Fonts, row: usize, col: usize) -> (f32, f32) {
    let t = app.theme();
    let ed = app.state.editor.as_ref().expect("the editor page shows a file");
    let l = editor::layout(&t, editor::em(f), app.state.edit_text, ed.under());
    (l.text_x(ed) + (col as f32 + 0.5) * l.cell, l.row_y(ed, row as isize) + l.pitch / 2.0)
}

/// Start the terminal page's shell and have it write `text`; returns a
/// time after.
fn terminal(app: &mut App, f: &Fonts, text: &[u8]) -> u64 {
    let (rows, cols) = app.term_size(f);
    app.term_started(rows, cols);
    app.term_output(text);
    100
}

/// Where the terminal page, its keyboard up, shows the middle of column
/// `col` of the row `row` of its view.
fn cell_spot(app: &App, f: &Fonts, row: u16, col: u16) -> (f32, f32) {
    let l = term::layout(&app.theme(), term::em(f), app.state.term_text, true);
    let (x, y) = l.at(row, col);
    (x + l.cell / 2.0, y + l.pitch / 2.0)
}

/// Hold the terminal's screen at column `col` of the row `row` of its view
/// from `at` until the word there is selected, and let go; returns a time
/// after.
fn hold_cell(app: &mut App, f: &Fonts, row: u16, col: u16, at: u64) -> u64 {
    let (x, y) = cell_spot(app, f, row, col);
    app.touch(Touch::Down(0, x, y), f, at);
    app.tick(at + 500);
    app.touch(Touch::Up(0), f, at + 560);
    at + 620
}

/// A long listing as a shell writes it: files with Chinese names among
/// them, then the mounts, in a table wider than a phone's screen.
fn shell_log() -> String {
    let mut out = String::from("ishtar:/ # ls -l /sdcard/Download\r\n");
    for (n, name) in ["开机动画.zip", "boot-ishtar-15.0.21.img", "说明 first.txt", "magisk_patched.img", "壁纸.png"].iter().cycle().take(60).enumerate() {
        out.push_str(&format!("-rw-rw---- 1 u0_a214 media_rw {:>9} 2026-10-{:02} 09:41 {name}\r\n", 104_857 * (n + 3), n % 28 + 1));
    }
    out.push_str("ishtar:/ # df -h | grep -v tmpfs\r\n");
    out.push_str("Filesystem                          Size  Used Avail Use% Mounted on\r\n");
    for (dev, size, used, free, share, at) in [
        ("/dev/block/mapper/system_b", "1.0G", "1.0G", "0", "100%", "/system_root"),
        ("/dev/block/mapper/vendor_b", "2.4G", "2.4G", "0", "100%", "/vendor"),
        ("/dev/block/sda9", "59M", "7.0M", "52M", "12%", "/metadata"),
        ("/dev/block/dm-52", "462G", "118G", "344G", "26%", "/data"),
    ] {
        out.push_str(&format!("{dev:<34} {size:>5} {used:>5} {free:>5} \x1b[1;33m{share:>4}\x1b[0m {at}\r\n"));
    }
    out + "ishtar:/ # "
}

/// Tap the editor's text at column `col` of the row `row` of its view;
/// returns a time just after.
fn tap_text(app: &mut App, f: &Fonts, row: usize, col: usize, at: u64) -> u64 {
    let (x, y) = text_spot(app, f, row, col);
    app.touch(Touch::Down(0, x, y), f, at);
    app.touch(Touch::Up(0), f, at + 60);
    at + 120
}

/// Hold the editor's text at column `col` of the row `row` of its view
/// until the word there is selected, then let it go; returns a time just
/// after.
fn hold_text(app: &mut App, f: &Fonts, row: usize, col: usize, at: u64) -> u64 {
    let (x, y) = text_spot(app, f, row, col);
    app.touch(Touch::Down(0, x, y), f, at);
    app.tick(at + 500);
    app.touch(Touch::Up(0), f, at + 560);
    at + 620
}

/// Open the sample script in the editor, change it, and go back: the
/// page that asks what to do with the changes comes up. Returns a time
/// after it has.
fn unsaved(app: &mut App, f: &Fonts, info: &DeviceInfo) -> u64 {
    app.text_opened(f, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), 0);
    app.state.editor.as_mut().expect("the script opened").insert('#');
    app.refresh();
    frames(app, f, info, 0, 1000);
    finger_on(app, f, info, Action::Back, 1000);
    app.touch(Touch::Up(0), f, 1060);
    frames(app, f, info, 1060, 2200);
    alone(app, 2200)
}

/// A configuration file of some two hundred lines, as the editor shows a
/// long file: an init script that sets up each processor core.
fn editor_config() -> String {
    let mut text = String::from("# Performance tuning applied once the system has started\non property:sys.boot_completed=1\n");
    for cpu in 0..8 {
        let cluster = match cpu {
            0..=2 => "silver",
            3..=6 => "gold",
            _ => "prime",
        };
        text.push_str(&format!("\n    # cpu{cpu}, of the {cluster} cluster\n"));
        for (file, value) in [
            ("scaling_governor", "schedutil".to_string()),
            ("scaling_min_freq", format!("{}", 300_000 + cpu * 76_800)),
            ("scaling_max_freq", format!("{}", 2_016_000 + cpu * 167_300)),
            ("schedutil/up_rate_limit_us", "500".to_string()),
            ("schedutil/down_rate_limit_us", "20000".to_string()),
            ("schedutil/hispeed_load", "90".to_string()),
            ("schedutil/pl", "1".to_string()),
        ] {
            text.push_str(&format!("    write /sys/devices/system/cpu/cpu{cpu}/cpufreq/{file} {value}\n"));
        }
        for state in 0..4 {
            text.push_str(&format!("    write /sys/devices/system/cpu/cpu{cpu}/cpuidle/state{state}/disable 0\n"));
        }
        text.push_str(&format!("    chown system system /sys/devices/system/cpu/cpu{cpu}/online\n"));
        text.push_str(&format!("    chmod 0664 /sys/devices/system/cpu/cpu{cpu}/online\n"));
        for group in ["top-app", "foreground", "background", "system-background", "restricted"] {
            text.push_str(&format!("    write /dev/cpuset/{group}/cpus 0-{cpu}\n"));
        }
        text.push_str("    setprop vendor.perf.cluster.tuned 1\n");
    }
    text
}

/// Draw a frame every 8 ms from `from` to `to`, as the panel does.
fn frames(app: &mut App, f: &Fonts, info: &DeviceInfo, from: u64, to: u64) {
    let t = app.theme();
    let mut c = Canvas::new(t.m.w, t.m.h);
    for ms in (from..=to).step_by(8) {
        app.tick(ms);
        app.compose(&mut c, f, info, CLOCK, ms);
    }
}

/// Press the volume key that moves the light down the page `times` times,
/// a second apart, on the page drawn; returns a time after the page has
/// come to rest.
fn keys_down(app: &mut App, f: &Fonts, info: &DeviceInfo, times: u64) -> u64 {
    for k in 0..times {
        app.frame(f, info);
        app.key(Key::VolumeDown, k * 1000);
        app.key_up(Key::VolumeDown, k * 1000 + 100);
        for ms in (k * 1000..(k + 1) * 1000).step_by(16) {
            app.tick(ms);
        }
    }
    times * 1000
}

/// Pull from `y0` to `y1` at x = 600 and keep the finger down.
fn hold(app: &mut App, f: &Fonts, y0: f32, y1: f32) -> u64 {
    app.touch(Touch::Down(0, 600.0, y0), f, 0);
    for k in 1..=10u64 {
        app.touch(Touch::Move(0, 600.0, y0 + (y1 - y0) * k as f32 / 10.0), f, 40 * k);
    }
    400
}

/// Open the reboot page from the home page, which leaves a page to go back
/// to, then swipe in from the left edge at y = 1300 to `x` and keep the
/// finger down, the way the 17U recordings were made.
fn swipe_in(app: &mut App, f: &Fonts, info: &DeviceInfo, x: f32) -> u64 {
    let hits = &app.frame(f, info).hits;
    let (rx, ry) = hits.iter().find(|h| h.action == Action::Open(Screen::Reboot)).expect("the home page opens the reboot page").rect.centre();
    app.touch(Touch::Down(0, rx, ry), f, 0);
    app.touch(Touch::Up(0), f, 0);
    app.touch(Touch::Down(0, 3.0, 1300.0), f, 0);
    for k in 1..=8u64 {
        app.touch(Touch::Move(0, 3.0 + (x - 3.0) * k as f32 / 8.0, 1300.0 + k as f32), f, 8 * k);
    }
    64
}

/// The slot's partitions on a Xiaomi 13 Ultra, in the order super lists
/// them and where the recovery mounts them, all mounted but `unmounted`.
/// The touch programs run from odm.
fn sample_mounts(unmounted: &[&str]) -> Vec<MountRow> {
    let partitions = [
        ("odm", "/odm"),
        ("product", "/mnt/product"),
        ("system", "/mnt/system"),
        ("system_dlkm", "/system_dlkm"),
        ("system_ext", "/mnt/system_ext"),
        ("vendor", "/vendor"),
        ("vendor_dlkm", "/vendor_dlkm"),
        ("mi_ext", "/mnt/mi_ext"),
    ];
    partitions
        .iter()
        .map(|&(base, point)| {
            let mounted = !unmounted.contains(&base);
            let holders = if mounted && base == "odm" { vec!["touch_report".into(), "touchsensor".into()] } else { Vec::new() };
            MountRow { base: base.into(), point: point.into(), mounted, holders }
        })
        .collect()
}

/// When the previews' folders are listed: 2026-10-19 23:46 in Beijing, the
/// time their status bar shows.
const LISTED: i64 = 1_792_424_760;

/// The ramdisk's timestamp on every file a recovery image carries.
const RAMDISK_TIME: i64 = 1_230_768_000;

fn link(name: &str, target: &str, folder: bool) -> FileRow {
    let kind = FileKind::Link { target: target.into(), folder };
    FileRow { name: name.into(), kind, size: target.len() as u64, modified: RAMDISK_TIME, mode: 0o120_777, uid: 0, gid: 0 }
}

fn folder(name: &str, items: usize, modified: i64) -> FileRow {
    FileRow { name: name.into(), kind: FileKind::Folder { items: Some(items) }, size: 4096, modified, mode: 0o040_755, uid: 0, gid: 0 }
}

fn file(name: &str, size: u64, modified: i64) -> FileRow {
    FileRow { name: name.into(), kind: FileKind::File, size, modified, mode: 0o100_644, uid: 0, gid: 0 }
}

/// Part of the root folder of a Xiaomi 13 Ultra, as `ls -la /` lists it,
/// in the file manager's order.
fn sample_root() -> Vec<FileRow> {
    let made = RAMDISK_TIME;
    vec![
        folder("apex", 31, made),
        link("bin", "/system/bin", true),
        link("cache", "/data/cache", true),
        folder("data", 0, made),
        folder("dev", 142, LISTED - 3600),
        link("etc", "/system/etc", true),
        folder("metadata", 9, made),
        folder("mnt", 14, LISTED - 3600),
        folder("odm", 7, made),
        folder("proc", 612, LISTED - 3600),
        folder("product", 0, made),
        link("sdcard", "/storage/self/primary", true),
        folder("system", 9, made),
        folder("vendor", 11, made),
        link("init", "/system/bin/init", false),
        FileRow { name: "init.environ.rc".into(), kind: FileKind::File, size: 621, modified: made, mode: 0o100_750, uid: 0, gid: 2000 },
    ]
}

/// A download folder whose names take one line, two, or more than two.
fn sample_download() -> Vec<FileRow> {
    let (today, this_year, earlier) = (LISTED - 4 * 3600, 1_790_380_800, 1_667_692_800);
    vec![
        folder("Skyward", 3, today),
        folder("安装包", 68, this_year),
        file("1d9bf122-130e-4db7-ae55-460c84819f0e.pdf", 1_090_000, this_year),
        file("2021一带一路暨金砖大赛之物联网技术及其在智慧城市与工业互联网领域的应用创新赛表彰文件.pdf", 634_960, earlier),
        file("OTA_ishtar_OS3.0.305.0.WMACNXM_20260412_full_package_signed_for_recovery_install.zip", 7_014_220_000, this_year),
        file("README.txt", 900, today),
        file("skyward-recovery-ishtar.img", 104_857_600, today),
    ]
}

/// Three entries of `sample_download` to work on together.
const SEVERAL: [&str; 3] =
    ["安装包", "2021一带一路暨金砖大赛之物联网技术及其在智慧城市与工业互联网领域的应用创新赛表彰文件.pdf", "README.txt"];

/// The paths of those three, picked to copy or move.
fn several_picked() -> Vec<String> {
    SEVERAL.map(|name| format!("/sdcard/Download/{name}")).to_vec()
}

/// The file manager showing `sample_download` with its entries being
/// ticked, those named `names` already.
fn ticking(app: &mut App, names: &[&str]) {
    app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
    app.state.ticked = Some(names.iter().map(|name| name.to_string()).collect());
}

/// A folder holding a file of each type the list draws an icon of its own
/// for, and one it does not know, in the file manager's order.
fn sample_types() -> Vec<FileRow> {
    let made = LISTED - 2 * 3600;
    let mut rows: Vec<FileRow> = [
        ("boot.img", 100_663_296),
        ("IMG_20261021_143005.jpg", 4_812_000),
        ("update-ishtar.zip", 1_402_000_000),
        ("app-release.apk", 11_300_000),
        ("recovery.log", 486_000),
        ("VID_20261020_201512.mp4", 182_400_000),
        ("会议录音.m4a", 8_900_000),
        ("build.prop", 3_200),
        ("年度报告.docx", 268_000),
        ("预算.xlsx", 54_000),
        ("方案汇报.pptx", 6_100_000),
        ("用户手册.pdf", 2_300_000),
        ("persist.bak", 33_554_432),
    ]
    .into_iter()
    .map(|(name, size)| file(name, size, made))
    .collect();
    rows.sort_by_key(|r| r.name.to_lowercase());
    rows
}

/// A Xiaomi 13 Ultra's /system/bin: programs, and the links to toybox that
/// stand for its commands, in the file manager's order.
fn sample_bin() -> Vec<FileRow> {
    let programs = [
        "abb", "am", "app_process32", "app_process64", "applypatch", "appops", "appwidget", "atrace", "audioserver", "auditctl",
        "blkid", "bmgr", "bootanimation", "bootstat", "bpfloader", "bugreport", "bugreportz", "cameraserver", "cmd", "content",
        "crash_dump32", "crash_dump64", "debuggerd", "device_config", "dmctl", "dpm", "dumpstate", "dumpsys", "e2fsck", "e2fsdroid",
        "fsck.f2fs", "fsck_msdos", "gatekeeperd", "gpuservice", "hid", "idmap2", "ime", "incident", "incidentd", "init", "input",
        "installd", "ip", "iptables", "keystore2", "lmkd", "locksettings", "logcat", "logd", "lpdump", "lshal", "make_f2fs",
        "mediaserver", "mke2fs", "monkey", "netd", "odsign", "perfetto", "ping", "pm", "reboot", "resize2fs", "run-as",
        "screencap", "screenrecord", "sdcard", "sensorservice", "service", "servicemanager", "settings", "sgdisk", "sh",
        "simpleperf", "sm", "snapshotctl", "storaged", "surfaceflinger", "svc", "tombstoned", "toolbox", "toybox", "traced",
        "tune2fs", "uiautomator", "uncrypt", "update_engine", "update_verifier", "vdc", "vold", "wificond", "wm",
    ];
    let commands = [
        "base64", "basename", "cat", "chcon", "chmod", "chown", "cmp", "cp", "cut", "date", "dd", "df", "diff", "dirname", "dmesg",
        "du", "echo", "env", "expr", "find", "free", "getprop", "grep", "head", "hostname", "id", "ifconfig", "insmod", "kill",
        "ln", "ls", "lsmod", "lsof", "md5sum", "mkdir", "mount", "mv", "netstat", "nohup", "pgrep", "pidof", "pkill", "printf",
        "ps", "pwd", "readlink", "rm", "rmdir", "sed", "sendevent", "seq", "setprop", "sleep", "sort", "start", "stat", "stop",
        "tail", "tar", "tee", "top", "touch", "tr", "umount", "uname", "uptime", "wc", "which", "xargs", "xxd",
    ];
    let mut rows = vec![folder("hw", 34, RAMDISK_TIME)];
    let mut rest: Vec<FileRow> = programs
        .iter()
        .enumerate()
        .map(|(k, name)| FileRow { mode: 0o100_755, gid: 2000, ..file(name, 18_000 + 7_919 * k as u64 % 900_000, RAMDISK_TIME) })
        .chain(commands.iter().map(|name| link(name, "toybox", false)))
        .collect();
    rest.sort_by_key(|r| r.name.to_lowercase());
    rows.extend(rest);
    rows
}

/// Networks in range, as the 13 Ultra's supplicant found them on
/// 2026-10-22, the strongest of each.
fn nearby() -> Vec<Network> {
    let n = |name: &str, signal: i32, frequency: u32, also: Option<u32>, security: Security| {
        let b = Bands::of(frequency);
        let bands = match also.map(Bands::of) {
            Some(o) => Bands { ghz2: b.ghz2 || o.ghz2, ghz5: b.ghz5 || o.ghz5, ghz6: b.ghz6 || o.ghz6 },
            None => b,
        };
        Network { ssid: name.as_bytes().to_vec(), name: name.into(), signal, frequency, bands, security }
    };
    vec![
        n("Skyward", -30, 2462, Some(5805), Security::Psk),
        n("Skyward-Guest", -36, 2447, Some(5180), Security::Psk),
        n("Skyward-IoT", -38, 2447, None, Security::Psk),
        n("Skyward-Lab", -45, 2452, None, Security::Psk),
        n("Skyward客厅", -50, 5180, None, Security::Psk),
        n("Skyward-Mesh", -62, 2452, None, Security::Psk),
        n("Skyward-Office", -68, 2412, None, Security::Psk),
        n("Skyward-5G", -68, 5745, None, Security::Psk),
        n("Skyward-Family", -71, 2462, None, Security::Sae),
        n("Skyward-Garage", -77, 2437, None, Security::Psk),
        n("Skyward书房", -80, 2437, None, Security::Psk),
        n("Skyward-Open", -84, 2412, None, Security::Open),
    ]
}

/// The first of [`nearby`] chosen, and how joining it goes.
fn joined(stage: Joining) -> Wlan {
    let n = nearby();
    let j = Joined { ssid: n[0].ssid.clone(), name: n[0].name.clone(), security: n[0].security, stage };
    Wlan { power: Power::On, networks: n, joined: Some(j) }
}

/// Networks joined before: two of [`nearby`], and two out of range, one of
/// them added by hand as it hides its name.
fn kept_networks() -> SavedNetworks {
    let k = |name: &str, security: Security, hidden: bool| {
        let password = Secret(if security == Security::Open { String::new() } else { "skyward2024".into() });
        Saved { ssid: name.as_bytes().to_vec(), security, password, hidden }
    };
    let mut kept = SavedNetworks::default();
    // The last remembered is the first listed.
    kept.remember(k("Skyward-Cabin", Security::Open, false));
    kept.remember(k("Skyward-Studio", Security::Psk, true));
    kept.remember(k("Skyward-Family", Security::Sae, false));
    kept.remember(k("Skyward", Security::Psk, false));
    kept
}

/// What a home router gave the 13 Ultra.
fn router_link() -> Link {
    use std::net::Ipv4Addr;
    Link {
        address: Ipv4Addr::new(192, 168, 1, 23),
        mask: Ipv4Addr::new(255, 255, 255, 0),
        router: Some(Ipv4Addr::new(192, 168, 1, 1)),
        dns: vec![Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(114, 114, 114, 114)],
        signal: -31,
        frequency: 5805,
        speed: Some(866),
        generation: Some(5),
        mac: "02:00:00:00:00:04".into(),
        reach: Some(Reach::Online),
    }
}

/// A newer system than the 17 Ultra's own, as the update server tells of
/// one.
fn newest() -> Release {
    Release {
        version: "OS4.0.6.0.XPACNXM".into(),
        name: "nezha-ota_full-OS4.0.6.0.XPACNXM-user-17.0-3f2a9c81d4.zip".into(),
        urls: vec!["https://ultimateota.d.miui.com/OS4.0.6.0.XPACNXM/nezha-ota_full-OS4.0.6.0.XPACNXM-user-17.0-3f2a9c81d4.zip".into()],
        md5: "3f2a9c81d4e05b7a6c1e9d2f8b7a6c5d".into(),
        size: "7.1G".into(),
        length: Some(7_572_375_802),
    }
}

/// A phone whose update server is known, on a network joined.
fn online(app: &mut App) {
    app.state.update_server = true;
    app.state.wlan = Some(joined(Joining::Connected(router_link())));
}

/// A newer release of Skyward than the one running, as GitHub tells of it,
/// with its zip for the 17 Ultra.
fn skyward_newest() -> Newest {
    Newest {
        version: "0.1.4".into(),
        newer: true,
        build: Some(Build {
            name: "skyward-v0.1.4-nezha-OS4.0.4.0.XPACNXM.zip".into(),
            url: "https://api.github.com/repos/kirklin/skyward/releases/assets/719751747".into(),
            link: "https://github.com/kirklin/skyward/releases/download/v0.1.4/skyward-v0.1.4-nezha-OS4.0.4.0.XPACNXM.zip".into(),
            size: 43_145_196,
            sha256: "9f6165079529418d8f6635beddfdd9abf9a70c89d69eb467a9922b0db69bfaf1".into(),
        }),
    }
}

/// A phone that keeps its recovery in a partition of each slot, on a
/// network joined.
fn skyward_online(app: &mut App) {
    app.state.recovery_partitions = true;
    app.state.wlan = Some(joined(Joining::Connected(router_link())));
}

/// A page as most previews show it: on a phone whose data partition is
/// open, its owner's own files with it.
fn opened(screen: Screen, w: u32, h: u32, ppd: f32) -> App {
    let mut app = App::new(screen, w, h, ppd);
    app.state.lang = lang();
    app.state.data = Data::Open;
    app.set_now(LISTED);
    app
}

/// The full length of a page with the status bar over its top, the way a
/// long screenshot shows it: a long list's rows and a pinned strip in the
/// places an unscrolled page gives them.
fn whole_page(app: &mut App, f: &Fonts, info: &DeviceInfo) -> Canvas {
    let t = app.theme();
    let (screen, state) = (app.screen(), app.state.clone());
    let frame = app.whole_frame(f, info);
    let mut c = Canvas::new(frame.canvas.w, frame.height(&t) as u32);
    c.clear(frame.bg);
    c.put(&frame.canvas, 0);
    if let Some(fold) = &frame.fold {
        fold.draw(&mut c, &t, &widgets::search_words(&t, f, fold.bar, fold.hint), 0.0);
    }
    if let Some(rows) = &frame.rows {
        let cx = Ctx { t: &t, f, info, state: &state, term: None, band: None };
        for k in 0..rows.count() {
            let mut row = Canvas::new(c.w, (rows.edges[k + 1] - rows.edges[k]) as u32);
            pages::row(screen, &cx, k, &mut row);
            c.put(&row, rows.edges[k] as i32);
        }
    }
    if let Some(p) = &frame.pinned {
        c.put(&p.canvas, p.top.round() as i32);
    }
    if let Some(d) = &frame.dock {
        c.put(&d.canvas, (c.h - d.canvas.h) as i32);
    }
    widgets::status_bar(&mut c, &t, f, &app.bar(CLOCK, info), t.pal.status);
    c
}

/// Xiaomi 17 Ultra by Leica as `skyward info` read it on 2026-10-18 (the
/// config supplies the SoC name, panel and screen size).
fn nezha(cfg: &DeviceConfig) -> DeviceInfo {
    DeviceInfo {
        model: "Xiaomi 17 Ultra by Leica".into(),
        codename: cfg.device.codename.clone(),
        soc: cfg.device.soc.clone(),
        cpu: Some(Cpu { cores: 8, max_khz: Some(4_608_000) }),
        ram_kib: Some(15_472_464),
        panel: Some((cfg.display.width, cfg.display.height)),
        screen: cfg.display.diagonal,
        os_version: Some("OS4.0.4.0.XPACNXM".into()),
        android: Some("17".into()),
        locale: Some("zh-CN".into()),
        time_zone: Some("Asia/Shanghai".into()),
        security_patch: Some(PatchLevel { year: 2026, month: 10, day: 1 }),
        kernel: Some("6.12.69-android16-6-g43b5ab7e247d-abogki561813157-4k".into()),
        storage: Some(Storage { total: 1_039_535_157_248, free: Some(620_652_802_048) }),
        battery: Some(Battery {
            level: 95,
            charge: Charge::Charging,
            temp: Some(350),
            health: Some("Good".into()),
            cycles: Some(300),
            design: Some(6_800_000),
            full: Some(6_543_000),
            voltage: Some(4_442_000),
            // The recovery has no fast charging handshake with the charger.
            quick: false,
            plugged: true,
        }),
        slot: Some(Slot::B),
        snapshot: SnapshotState::None,
        boot: Boot { unlocked: Some(true), verified: Some("orange".into()) },
    }
}

/// Weight ladders for matching stroke widths against device screenshots: the
/// settings strings at their sizes, and a capital H at the wordmark size.
fn calibrate(fonts: &Fonts, t: &Theme) -> Result<Canvas> {
    let m = &t.m;
    let weights = [330.0, 380.0, 420.0, 450.0, 480.0, 520.0, 560.0, 600.0, 620.0, 650.0, 700.0];
    let mut c = Canvas::new(m.w, 200 * weights.len() as u32);
    c.clear(t.pal.bg);
    let ink = t.pal.text;
    for (i, w) in weights.iter().enumerate() {
        let face = fonts.face(*w)?;
        let top = 10.0 + 200.0 * i as f32;
        c.text_top(&face, "设置", 10.0, top, m.title_px, ink, None);
        c.text_top(&face, "蓝牙", 210.0, top, m.row_title_px, ink, None);
        c.text_top(&face, "亮度", 340.0, top, m.sub_px, ink, None);
        c.text_top(&face, "登录小米账号", 440.0, top, m.account_title_px, ink, None);
        let b = top + 110.0;
        c.text_top(&face, "享受更多小米服务", 10.0, b, m.sub_px, ink, None);
        c.text_top(&face, "已开启", 340.0, b, m.sub_px, ink, None);
        c.text_top(&face, "搜索系统设置项", 480.0, b, m.row_title_px, ink, None);
        c.text(&face, "15:29", 840.0, b + m.status_px * 0.72, m.status_px, ink, None);
        c.text_top(&face, "新版本", 1010.0, b, m.badge_px, ink, None);
        // The stock wordmark is set at a 136.5 px em on the 3.5 px/dp
        // reference panel.
        c.text(&face, "H", 1100.0, top + 105.0, 136.5, ink, None);
    }
    Ok(c)
}

fn font_path() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("SKYWARD_FONT") {
        return Ok(PathBuf::from(p));
    }
    let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/fonts/MiSansVF.ttf");
    if bundled.exists() {
        return Ok(bundled);
    }
    for p in ["/System/Library/Fonts/STHeiti Medium.ttc", "/System/Library/Fonts/Hiragino Sans GB.ttc"] {
        if Path::new(p).exists() {
            return Ok(PathBuf::from(p));
        }
    }
    Err(anyhow!("no font found; set SKYWARD_FONT to a .ttf/.ttc path"))
}

/// Write `canvas` as a PNG, and say which of the texts drawn since the last
/// one was written did not fit its place: among the names the samples make
/// long on purpose, a text the language writes too long. A text is cut
/// short where it has a room to end in; where it has none, it runs past
/// the screen's edge or into the text beside it.
fn write_png(path: &Path, canvas: &Canvas) -> Result<()> {
    let file = File::create(path)?;
    let w = BufWriter::new(file);
    let mut enc = png::Encoder::new(w, canvas.w, canvas.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&canvas.data)?;
    let shot = path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let watched = skyward_ui::canvas::take_watched();
    for text in &watched.cut {
        println!("cut short in {shot}: {text}");
    }
    for (text, part) in &watched.smaller {
        println!("set at {:.0}% in {shot}: {text}", part * 100.0);
    }
    // Of what was drawn for this picture, only what was drawn on a canvas
    // of its size lies where the picture shows it; a text drawn again in
    // the same place, as a page drawn twice draws it, is one text; so is
    // one the terminal strikes twice, a hair apart, to set it bold.
    let mut runs: Vec<&Drawn> = watched.drawn.iter().filter(|run| run.canvas == (canvas.w, canvas.h) && !run.text.trim().is_empty()).collect();
    runs.dedup_by(|again, run| again.text == run.text && again.top == run.top && (again.left - run.left).abs() < STRUCK);
    let mut said = BTreeSet::new();
    for (k, run) in runs.iter().enumerate() {
        if (run.left < -EDGE || run.right > canvas.w as f32 + EDGE) && said.insert(run.text.clone()) {
            println!("past the edge in {shot}: {}", run.text);
        }
        for other in &runs[k + 1..] {
            let same = run.text == other.text && run.left == other.left && run.top == other.top;
            let across = run.left.max(other.left) + EDGE < run.right.min(other.right);
            let down = run.top.max(other.top) + EDGE < run.bottom.min(other.bottom);
            if !same && across && down && said.insert(format!("{}\n{}", run.text, other.text)) {
                println!("overlap in {shot}: {} | {}", run.text, other.text);
            }
        }
    }
    Ok(())
}

/// How far apart, in pixels, the two strokes of a bold text lie at most.
const STRUCK: f32 = 2.0;

/// How far, in pixels, a text's box may reach past the screen's edge or
/// into another's before the preview says so.
const EDGE: f32 = 1.0;

/// A tablet's screen: its size in pixels as the recovery draws on it, and
/// its density in dots per inch.
struct Panel {
    w: u32,
    h: u32,
    density: u32,
}

impl Panel {
    /// The screen `--tablet` draws for where it is given none: a 12.1 inch
    /// tablet held on its side.
    const DEFAULT: Panel = Panel { w: 2800, h: 1980, density: 360 };

    /// The screen `arg` names as `2800x1980@360`.
    fn named(arg: &str) -> Result<Panel> {
        let whole = || anyhow!("--tablet takes a screen as 2800x1980@360, not {arg:?}");
        let (size, density) = arg.split_once('@').ok_or_else(whole)?;
        let (w, h) = size.split_once('x').ok_or_else(whole)?;
        Ok(Panel { w: w.parse().map_err(|_| whole())?, h: h.parse().map_err(|_| whole())?, density: density.parse().map_err(|_| whole())? })
    }
}

/// The pages a tablet's screen shows, composed as the recovery composes
/// them, into `out`: side by side where the screen is wide enough for the
/// two panes, and one page at a time where it is not.
fn render_tablet(out: &Path, cfg: &DeviceConfig, fonts: &Fonts, lang: Lang, panel: Panel) -> Result<()> {
    let Panel { w: tw, h: th, density } = panel;
    let ppd = density as f32 / 160.0;
    let corner_radius = 25.0 * ppd;

    let mut info = nezha(cfg);
    info.panel = Some((tw, th));

    if !skyward_ui::theme::is_split(tw, th, ppd) {
        let locked = Data::Locked { user: 0, keys: Keys::Pattern, checking: false };
        for (name, screen, dark, data) in [
            ("01-tablet-home-light", Screen::Home, false, Data::Open),
            ("02-tablet-home-dark", Screen::Home, true, Data::Open),
            ("03-tablet-about-light", Screen::About, false, Data::Open),
            ("04-tablet-settings-light", Screen::Settings, false, Data::Open),
            ("05-tablet-wipe-light", Screen::Wipe, false, Data::Open),
            ("06-tablet-search-light", Screen::Search, false, Data::Open),
            ("07-tablet-language-light", Screen::Language, false, Data::Open),
            ("08-tablet-decrypt-pattern-dark", Screen::Decrypt, true, locked),
            ("09-tablet-fastboot-dark", Screen::Fastboot, true, Data::Open),
        ] {
            let mut app = App::new(screen, tw, th, ppd);
            app.state.lang = lang;
            app.state.dark = dark;
            if screen == Screen::Decrypt {
                app.state.pattern = vec![0, 3, 4, 5, 8];
            }
            app.state.data = data;
            app.set_screen_corners(corner_radius);
            let mut canvas = Canvas::new(tw, th);
            for now in [0, 2000] {
                let _ = app.tick(now);
                app.compose(&mut canvas, fonts, &info, "19:50", now);
            }
            let path = out.join(format!("{name}.png"));
            write_png(&path, &canvas)?;
            println!("wrote {}", path.display());
        }
        return Ok(());
    }
    let sidebar_w = skyward_ui::theme::sidebar_width(tw, ppd);

    let settle = |app: &mut App, canvas: &mut Canvas, now: &mut u64| {
        let _ = app.tick(*now);
        app.compose(canvas, fonts, &info, "19:50", *now);
        *now += 2000;
        let _ = app.tick(*now);
        app.compose(canvas, fonts, &info, "19:50", *now);
    };

    let open_sidebar = |app: &mut App, target: Screen, dark: bool, now: &mut u64| -> Result<Canvas> {
        let mut canvas = Canvas::new(tw, th);
        let side_t = if dark { Theme::dark(sidebar_w, th, ppd) } else { Theme::light(sidebar_w, th, ppd) };
        let cx = Ctx { t: &side_t, f: fonts, info: &info, state: &app.state, term: None, band: None };
        let side_frame = pages::render(Screen::Home, &cx);
        let hit = side_frame
            .hits
            .iter()
            .find(|h| h.action == Action::Open(target))
            .ok_or_else(|| anyhow!("missing sidebar hit for {target:?}"))?;
        let (hx, mut hy) = hit.rect.centre();
        let max_scroll = (side_frame.height(&side_t) - th as f32).max(0.0);
        if hy > th as f32 - 120.0 && max_scroll > 0.0 {
            let drag = (hy - th as f32 * 0.55).clamp(240.0f32.min(max_scroll), max_scroll);
            let y0 = th as f32 * 0.75;
            app.touch(Touch::Down(0, hx, y0), fonts, *now);
            app.touch(Touch::Move(0, hx, y0 - drag), fonts, *now + 60);
            *now += 500;
            app.touch(Touch::Up(0), fonts, *now);
            hy -= drag;
            settle(app, &mut canvas, now);
        } else {
            app.compose(&mut canvas, fonts, &info, "19:50", *now);
        }
        app.touch(Touch::Down(0, hx, hy), fonts, *now);
        *now += 20;
        app.touch(Touch::Up(0), fonts, *now);
        settle(app, &mut canvas, now);
        if app.screen() != target {
            return Err(anyhow!("expected sidebar tap to open {target:?}, got {:?}", app.screen()));
        }
        Ok(canvas)
    };

    let make_tablet_app = |dark: bool| -> App {
        let mut app = App::new(Screen::Home, tw, th, ppd);
        app.state.lang = lang;
        app.state.dark = dark;
        app.state.data = Data::Open;
        app.set_screen_corners(corner_radius);
        app
    };

    // 1 & 2: Default split view (Home + About), light & dark.
    for (name, dark) in [("01-tablet-home-about-light", false), ("02-tablet-home-about-dark", true)] {
        let mut app = make_tablet_app(dark);
        let mut canvas = Canvas::new(tw, th);
        let mut now = 0;
        settle(&mut app, &mut canvas, &mut now);
        let path = out.join(format!("{name}.png"));
        write_png(&path, &canvas)?;
        println!("wrote {}", path.display());
    }

    // 3..6: Sidebar-selected detail pages (Settings light/dark, Wipe, Search).
    for (name, target, dark) in [
        ("03-tablet-settings-light", Screen::Settings, false),
        ("04-tablet-settings-dark", Screen::Settings, true),
        ("05-tablet-wipe-light", Screen::Wipe, false),
        ("06-tablet-search-light", Screen::Search, false),
    ] {
        let mut app = make_tablet_app(dark);
        let mut now = 0;
        let mut canvas = Canvas::new(tw, th);
        app.compose(&mut canvas, fonts, &info, "19:50", now);
        let canvas = open_sidebar(&mut app, target, dark, &mut now)?;
        let path = out.join(format!("{name}.png"));
        write_png(&path, &canvas)?;
        println!("wrote {}", path.display());
    }

    // 7: Nested sub-page inside detail pane (Settings -> Language, showing `<` back button).
    {
        let mut app = make_tablet_app(false);
        let mut now = 0;
        let mut canvas = Canvas::new(tw, th);
        app.compose(&mut canvas, fonts, &info, "19:50", now);
        let _ = open_sidebar(&mut app, Screen::Settings, false, &mut now)?;
        let (dx, dy) = app
            .frame(fonts, &info)
            .hits
            .iter()
            .find(|h| h.action == Action::Open(Screen::Language))
            .ok_or_else(|| anyhow!("missing Language row in Settings"))?
            .rect
            .centre();
        app.touch(Touch::Down(0, sidebar_w as f32 + dx, dy), fonts, now);
        now += 20;
        app.touch(Touch::Up(0), fonts, now);
        settle(&mut app, &mut canvas, &mut now);
        if app.screen() != Screen::Language {
            return Err(anyhow!("expected detail tap to open Language, got {:?}", app.screen()));
        }
        let path = out.join("07-tablet-subpage-language-light.png");
        write_png(&path, &canvas)?;
        println!("wrote {}", path.display());
    }

    // 10 to 12: The file manager in the detail pane, its bar's two buttons
    // showing, then with its entries being ticked, and with the list its
    // second button opens.
    for (name, dark, names, menu) in [
        ("10-tablet-files-light", false, None, false),
        ("11-tablet-files-ticking-dark", true, Some(SEVERAL), false),
        ("12-tablet-files-menu-light", false, None, true),
    ] {
        let mut app = make_tablet_app(dark);
        let mut now = 0;
        let mut canvas = Canvas::new(tw, th);
        app.compose(&mut canvas, fonts, &info, "19:50", now);
        let _ = open_sidebar(&mut app, Screen::Advanced, dark, &mut now)?;
        let (dx, dy) = app
            .frame(fonts, &info)
            .hits
            .iter()
            .find(|h| h.action == Action::Open(Screen::Files))
            .ok_or_else(|| anyhow!("missing Files row in Advanced"))?
            .rect
            .centre();
        app.touch(Touch::Down(0, sidebar_w as f32 + dx, dy), fonts, now);
        now += 20;
        app.touch(Touch::Up(0), fonts, now);
        if app.screen() != Screen::Files {
            return Err(anyhow!("expected detail tap to open Files, got {:?}", app.screen()));
        }
        // The folder is listed, and listed again with its entries ticked
        // or its list open, which draws the page anew.
        app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
        app.state.ticked = names.map(|names| names.map(String::from).into_iter().collect());
        app.state.folder_menu = menu;
        app.set_files("/sdcard/Download".into(), Ok(sample_download()), LISTED);
        settle(&mut app, &mut canvas, &mut now);
        let path = out.join(format!("{name}.png"));
        write_png(&path, &canvas)?;
        println!("wrote {}", path.display());
    }

    // 13: A text file with changes in the detail pane, every round button of
    // the bar beside the `<`.
    {
        let mut app = make_tablet_app(false);
        let mut now = 0;
        let mut canvas = Canvas::new(tw, th);
        app.compose(&mut canvas, fonts, &info, "19:50", now);
        let _ = open_sidebar(&mut app, Screen::Advanced, false, &mut now)?;
        app.text_opened(fonts, "/data/adb/service.d/tune.sh".into(), Ok(Some(EDITOR_SAMPLE.into())), now);
        app.state.editor.as_mut().expect("the file is open").insert('#');
        app.refresh();
        settle(&mut app, &mut canvas, &mut now);
        let path = out.join("13-tablet-editor-light.png");
        write_png(&path, &canvas)?;
        println!("wrote {}", path.display());
    }

    // 8 & 9: Fullscreen tablet-adapted standalone flows (Decrypt Pattern & Fastboot), dark.
    for (name, screen, data, pattern) in [
        (
            "08-tablet-decrypt-pattern-dark",
            Screen::Decrypt,
            Data::Locked { user: 0, keys: Keys::Pattern, checking: false },
            &[0, 3, 4, 5, 8][..],
        ),
        ("09-tablet-fastboot-dark", Screen::Fastboot, Data::Open, &[][..]),
    ] {
        let mut app = App::new(screen, tw, th, ppd);
        app.state.lang = lang;
        app.state.dark = true;
        app.state.data = data;
        app.state.pattern = pattern.to_vec();
        app.set_screen_corners(corner_radius);
        let mut canvas = Canvas::new(tw, th);
        let mut now = 0;
        settle(&mut app, &mut canvas, &mut now);
        let path = out.join(format!("{name}.png"));
        write_png(&path, &canvas)?;
        println!("wrote {}", path.display());
    }

    Ok(())
}
