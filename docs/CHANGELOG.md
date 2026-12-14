# 版本记录

对外版本从 `V1` 起，git tag 与镜像文件名都用这个号；Cargo 里 `V1` 记作 `1.0.0`。
2026-12-12 整理过仓库：此前 `V2` … `V36` 的历史连同多机型合一的构建一起清掉了，
这一版起只做小米 17 Pro Max（`popsicle`）一台机、只出一份镜像。

## V1 · 整理后的第一版（2026-12-12）

仓库重做：只留这一台机的源码、配置、HAL 层与底座，构建与发布各一条路。

**仓库**

- 设备配置只留 `devices/popsicle.toml`；其它机型的配置、HAL 补丁层、原厂底座全部移出。
- 构建只出这一台：`scripts/local_build.py` 不再拼多机型配置，镜像里只有 `popsicle.toml`。
- CI 去掉两版品牌、两套产物的分支：一次构建一个 `skyward-V<N>-XiaoMi17ProMax.img`。
- 品牌三串（首页大字、wordmark、署名）固定为 `Skyward`，本机与 CI 出的字一致。
- 文档按「一台机一条线」重写：README、`docs/BUILD.md`、`docs/使用.md`、`AGENTS.md`。

**镜像**

- 底座：官方 `OS4.0.10.0.XPBCNXM` 的 recovery 分区（`stock/popsicle.img`）。
- 功能与 `V36` 一致：双系统、安装系统（自写 applier）、备份恢复、分区 / 模块 / 应用管理、
  解密 data、双面板触控、震动、录屏、文件管理与局域网页传、ADB 开关、控制中心、
  首页编排与布局导入导出、26 键拼音、检查更新。
- 滑杆两端不再有黑直角，拖亮度不闪（`V35` / `V36` 的两处修法一并进来）。

**版本号从此重新开始**：`Cargo.toml` `1.0.0`、tag `V1`、产物 `skyward-V1-XiaoMi17ProMax.img`。
