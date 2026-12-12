<!--
Title: one line in English, in the conventional commit style, for example
`feat(devices): add Nothing Phone (1) (spacewar)` or `fix(backup): skip /data/extm`.
标题：一行英文，使用 conventional commit 格式，例如
`feat(devices): add Nothing Phone (1) (spacewar)` 或 `fix(backup): skip /data/extm`。
-->

## What it changes / 改了什么

<!--
What the change does and why. Link the issue it fixes, for example `Fixes #103`.
改动做了什么，为什么要改。如果修复了某个 issue，请写上，例如 `Fixes #103`。
-->

## Tested on / 测试的手机

<!--
The phone this change was tried on and what was done with it. A change that
needs no phone, such as a translation, says so here.
这次改动在哪台手机上试过，做了哪些操作。不需要手机就能检查的改动（例如翻译），在这里说明即可。
-->

- Phone / 手机:
- System version / 系统版本:
- What was tried / 试过的操作:

## Checks / 检查

<!--
The checks the CI runs. Tick each one that passed on your computer.
CI 会运行的检查。在你的电脑上通过的请勾选。
-->

- [ ] `cargo clippy --locked --workspace --all-targets -- -D warnings`
- [ ] `cargo test --locked --workspace`
- [ ] `cargo ndk -t arm64-v8a --platform 30 clippy --locked --workspace --all-targets -- -D warnings`
