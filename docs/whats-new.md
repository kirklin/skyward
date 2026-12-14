# V1 · 小米 17 Pro Max 的 Skyward（2026-12-12）

- 仓库整理后的第一版：只做小米 17 Pro Max（`popsicle`）一台机，只出一份镜像。
- 仓库里只留这一台的源码、`devices/popsicle.toml`、HAL 补丁层与 `stock/popsicle.img` 底座。
- 底座是官方 `OS4.0.10.0.XPBCNXM` 的 recovery 分区；镜像 100 MiB，只写 `recovery_a` / `recovery_b`。
- 一次构建一个产物：`skyward-V1-XiaoMi17ProMax.img`，CI 打 tag 才出包发 Release。

## 这一版有什么

| 功能 | 说明 |
|---|---|
| 双系统 | 主系统之外再装一套，启动时选；第二系统的第一个程序静态链接 |
| 安装系统 | 自写 payload applier：多线程解 xz / bz2 直写目标槽、并行读回校验、同会话补 root |
| 备份与恢复 | 按分区备份到内部存储或 U 盘，恢复时校验 |
| 分区 / 模块 / 应用 | 挂载、擦写、格式化；模块按机型加载；系统应用停用与启用 |
| 解密 data | 原厂 ramdisk 缺的 HAL 由补丁层补进镜像，出厂密码 / 图案 / PIN 都能解 |
| 触控与震动 | 双面板按分辨率打分选屏；cs40l26 用 `FF_SINE` 发周期波，强度可调 |
| 录屏 | H.264 Baseline + MP4，分辨率 / 画质 / 帧率各几档，计时胶囊可拖动 |
| 文件与传输 | 文件管理（新建、多选、合并文件夹）、U 盘、局域网页传、ADB 开关 |
| 界面 | 首页 31 条入口可拖进自建分组；控制中心磁贴任选；布局可导出 / 导入 |
| 输入法 | 中文 26 键打拼音（候选条一页 3 条），英文 26 键小写直落 |

## 刷入

```sh
adb reboot bootloader
fastboot flash recovery_a skyward-V1-XiaoMi17ProMax.img
fastboot flash recovery_b skyward-V1-XiaoMi17ProMax.img
fastboot reboot recovery
```

需要已解锁 BL；只动 `recovery_<slot>`。出问题刷回原厂 recovery 即可恢复。
版本从这一版重新计数：`Cargo.toml` `1.0.0`，tag `V1`。
