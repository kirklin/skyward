# The pieces of KernelSU's patch

Skyward makes KernelSU's patch itself, in `crates/skyward-ksu`, from two
kinds of file, kept here once for each implementation of it:

    kernelsu/        KernelSU
    kernelsu-next/   KernelSU Next

A folder is an implementation, and what it holds is:

- `ksuinit`, the program the patch puts where `init` was. It loads the
  module and then starts what was there, which the patch leaves as
  `init.real`.
- `lkm-aarch64-<interface>.ko`, a module for each kernel module interface
  (KMI) the image can patch a phone of. The interface is the version of
  Android a kernel is built for and its major and minor version: a kernel
  calling itself `6.6.118-android15-8-gf72a02f47f4b-...` is of
  `android15-6.6`, and the module built for that interface loads on every
  kernel of it.

## Why two

KernelSU Next is a fork of KernelSU, and the patch the two make is the same
three things: `init` becomes `init.real`, `ksuinit` takes its place, and
`kernelsu.ko` goes beside them. What is not the same is the module. A
manager reads the version its own module reports — a number each project
counts up from its own commits — and knows nothing of the other's, so a
phone carrying KernelSU's module under KernelSU Next's manager shows no
root, though the module loads and the modules the phone has go on working.
Each manager needs its own.

The recovery carries both and puts in the one the phone's manager is,
reading the package the manager ships as off the list of packages the phone
has. Either can be taken out again by the same three entries: what the patch
leaves behind, `init.real`, is the same whichever one put it there.

## Where they come from

`kernelsu/` is KernelSU's release `v3.3.1`, whose `ksuinit` comes with it:

    https://github.com/tiann/KernelSU/releases/tag/v3.3.1

`kernelsu-next/` is KernelSU Next's release `v3.4.2`, whose modules are its
assets, named `aarch64_<interface>_kernelsu.ko` there and here
`lkm-aarch64-<interface>.ko`.

    https://github.com/KernelSU-Next/KernelSU-Next/releases/tag/v3.4.2

Its `ksuinit` is published as no file of its own: it is inside `ksud`, which
the same release publishes. Take it out of there, on any machine, rather
than off a phone:

    # the stock init_boot of any phone of the release's own version
    ksud-x86_64-unknown-linux-musl boot-restore -b init_boot.img -o out
    ksud-x86_64-unknown-linux-musl boot-patch -b out/init_boot.img \
        --kmi android15-6.6 -o out
    # out/init_boot.img now holds ksuinit as `init`, and `kernelsu.ko`

The `init` it writes is `kernelsu-next/ksuinit`, 603,072 bytes,
`bd7dbc13500819eca90356d6af03647a5ddf11d5a0d6d14c5818066cde0698b3`. It is
the same file a phone patched by the release's own manager holds, byte for
byte, and it does not depend on the phone: it loads `../kernelsu.ko` and
then starts `init.real`, which is all it does.

What the patch writes beside them is `ksu_config`, nine bytes, `bundled=1`:
the module came with the ramdisk and is not to be looked for in the data
partition. `crates/skyward-ksu` writes it too, so an image patched here
holds the same entries as one patched by `ksud boot-patch` — the same
twenty-seven of them, entry for entry.

They are their authors' work, under GPL-3.0, as Skyward is under
GPL-3.0-or-later.

## Adding an interface

Drop `lkm-aarch64-<interface>.ko` into the implementation's folder, named as
the others are. The packer carries every module it finds, and the recovery
picks the one for the kernel it runs. Nothing else changes.

A module's `vermagic` names the kernel it was built against, not its
interface, so it need not match the phone's kernel string: the kernel
compares only what follows the version there when modules carry versions, as
a generic kernel's do. Do not check it.

## Adding an implementation

Make a folder here named as the implementation is, put its `ksuinit` and its
modules in it, and the packer carries it. The recovery offers it on the
KernelSU page beside the others and puts in the one the phone's manager is,
which needs the package that manager ships as in `MANAGERS`, in
`crates/skyward/src/ui.rs`.
