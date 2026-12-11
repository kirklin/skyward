#!/bin/sh
# The checks on the code that only the phone runs, on the computer: the same
# command README's build section names, `cargo ndk -t arm64-v8a --platform 30
# clippy --workspace --all-targets -- -D warnings`, run wherever the NDK can
# be found.
#
# An NDK unpacked for Linux, or one cargo-ndk can use, is driven by cargo ndk.
# An NDK that only carries the Windows toolchain — as the one on a Windows
# host, or its /mnt copy inside WSL, does — cannot have its clang run here, so
# clang from this host cross-compiles against that NDK's sysroot instead: the
# headers and libraries under it are built for the phone, not for the host.
#
# Set ANDROID_NDK_HOME to the NDK to use. Without it the usual places are
# looked in.

set -eu

PLATFORM=30
TARGET=aarch64-linux-android

say() {
	echo "clippy-android: $*" >&2
}

die() {
	say "$*"
	exit 1
}

# The NDK to use: $ANDROID_NDK_HOME, or the newest one under the usual places.
find_ndk() {
	for candidate in \
		"${ANDROID_NDK_HOME:-}" \
		"${ANDROID_NDK_ROOT:-}" \
		"$HOME/Android/Sdk/ndk/latest" \
		"${ANDROID_HOME:-$HOME/Android/Sdk}/ndk/latest"
	do
		[ -n "$candidate" ] || continue
		if [ -d "$candidate/toolchains/llvm/prebuilt" ]; then
			echo "$candidate"
			return 0
		fi
	done
	for sdk in "${ANDROID_HOME:-$HOME/Android/Sdk}" "$HOME/Android/Sdk" /opt/android-sdk
	do
		[ -d "$sdk/ndk" ] || continue
		newest=$(ls -1 "$sdk/ndk" 2>/dev/null | sort -V | tail -1)
		[ -n "$newest" ] || continue
		echo "$sdk/ndk/$newest"
		return 0
	done
	return 1
}

# The toolchain under an NDK's prebuilt folder that runs here, if there is one.
host_toolchain() {
	for prebuilt in "$1"/toolchains/llvm/prebuilt/*
	do
		[ -d "$prebuilt" ] || continue
		case "$prebuilt" in
			*windows*|*-darwin*) continue ;;
		esac
		[ -x "$prebuilt/bin/clang" ] && [ -d "$prebuilt/sysroot" ] && echo "$prebuilt"
	done
}

# The sysroot of an NDK whose toolchain cannot run here, whose headers and
# libraries are the phone's all the same.
foreign_sysroot() {
	for prebuilt in "$1"/toolchains/llvm/prebuilt/*
	do
		[ -d "$prebuilt/sysroot" ] && echo "$prebuilt/sysroot"
	done
}

cd "$(dirname "$0")/.."

ndk=$(find_ndk) || die "no NDK found: set ANDROID_NDK_HOME to one, as README's build section says"

# An assignment keeps the status of what it assigned, so an empty one does
# not say the toolchain was not found: it is told apart by being empty.
toolchain=$(host_toolchain "$ndk")
if [ -n "$toolchain" ] && command -v cargo-ndk >/dev/null 2>&1; then
	say "an NDK of this host's own, driving cargo ndk"
	exec cargo ndk -t arm64-v8a --platform "$PLATFORM" clippy --workspace --all-targets -- -D warnings
fi

if [ -n "$toolchain" ]; then
	say "an NDK of this host's own, without cargo ndk"
	cc="$toolchain/bin/aarch64-linux-android$PLATFORM-clang"
	[ -x "$cc" ] || die "the NDK has no $cc"
	cxx="$toolchain/bin/aarch64-linux-android$PLATFORM-clang++"
else
	sysroot=$(foreign_sysroot "$ndk") || die "the NDK under $ndk has no sysroot"
	command -v clang >/dev/null 2>&1 || die "the NDK under $ndk only carries another system's clang, and this host has none"
	say "another system's NDK, with this host's clang and its sysroot"
	cc="clang --target=$TARGET$PLATFORM --sysroot=$sysroot"
	cxx="clang++ --target=$TARGET$PLATFORM --sysroot=$sysroot"
	# cc reads the NDK named in these itself, and would then look for the
	# clang of this host's own under it, which another system's NDK has not:
	# the compilers set below are what it is to use.
	unset ANDROID_NDK_HOME ANDROID_NDK_ROOT ANDROID_NDK
fi

# What builds the C parts of the dependencies for the phone: the compiler, and
# the archiver for the libraries it leaves.
export CC_aarch64_linux_android="$cc"
export CXX_aarch64_linux_android="$cxx"
if command -v llvm-ar >/dev/null 2>&1; then
	export AR_aarch64_linux_android=llvm-ar
	export RANLIB_aarch64_linux_android=llvm-ranlib
else
	export AR_aarch64_linux_android=ar
	export RANLIB_aarch64_linux_android=ranlib
fi

exec cargo clippy --workspace --all-targets --target "$TARGET" -- -D warnings
