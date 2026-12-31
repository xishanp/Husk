<!-- Landing page: title, icon, centered summary, stack badges, navigation. -->
<h1 align="center">Husk</h1>

<p align="center">
  <img src="docs/assets/brand/husk-mark-hexagon-h-512.png" width="128" alt="Husk">
</p>

<p align="center">
  <strong>Near-native speed without root — run a real glibc Linux userland directly as an ordinary Android app.</strong><br>
  Not an emulator, VM, PRoot, or <code>ptrace</code> tracer; path handling stays entirely in-process.<br>
  <strong>Built-in session service supervisor</strong>: dependency ordering, readiness / health probes, automatic restart with backoff, log rotation and graceful shutdown.<br>
  Shipping <strong>GNOME 46 / Ubuntu 24.04</strong>; KDE Plasma 6 is in canary testing. Broadest Dimensity Mali GPU support in the ecosystem: drivers cover arch v6–v14, with v9–v14 confirmed by real-device tests or user feedback; v6/v7 Helio remains untested.
</p>

<p align="center">
  <img alt="Version: 0.0.58" src="https://img.shields.io/badge/version-0.0.58-1D4ED8?style=flat-square">
  <img alt="Runtime: Husk" src="https://img.shields.io/badge/runtime-Husk-111827?style=flat-square">
  <img alt="Userland: glibc" src="https://img.shields.io/badge/userland-glibc-0F766E?style=flat-square">
  <img alt="Ubuntu 24.04" src="https://img.shields.io/badge/Ubuntu-24.04-E95420?style=flat-square&logo=ubuntu&logoColor=white">
  <img alt="GNOME 46" src="https://img.shields.io/badge/Desktop-GNOME%2046-4A86CF?style=flat-square&logo=gnome&logoColor=white">
  <img alt="PanVK + Turnip / Zink" src="https://img.shields.io/badge/GPU-PanVK%20%2B%20Turnip%20%2F%20Zink-7C3AED?style=flat-square">
  <img alt="Android ARM64" src="https://img.shields.io/badge/Platform-Android%20ARM64-3DDC84?style=flat-square&logo=android&logoColor=white">
  <img alt="Rust 1.75+" src="https://img.shields.io/badge/Rust-1.75%2B-DEA584?style=flat-square&logo=rust&logoColor=white">
  <img alt="License: Apache-2.0" src="https://img.shields.io/badge/License-Apache--2.0-2563EB?style=flat-square">
</p>

<p align="center">
  <a href="README.md">简体中文</a> ·
  <a href="README_EN.md">English</a> ·
  <a href="docs/ARCHITECTURE.md">Architecture</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="SECURITY.md">Security</a>
</p>

---

## Overview

Husk runs a real glibc Linux ARM64 userland as ordinary Android application processes. The guest libc is the distro's own build with an interposition table patched in at install time (105 of 111 entries on 2.39; the refusals are pinned in `tools/loader/libc-interpose.expected`).
Programs issue syscalls directly to the Android kernel. There is no root requirement, namespace,
virtual machine, or per-syscall `ptrace` interception.

Path rewriting happens at load time: the loader redirects path-related function entries to the
Husk path-shim, which maps guest absolute paths into the application-private rootfs and then calls
the real libc/kernel entry point. After startup, the program's own syscalls go straight to the
kernel.

PRoot rewrites every path-related syscall through a tracer. Husk rewrites the GOT once at load
time. The difference grows with path and syscall density and disappears for large sequential I/O.

The reference environment is Ubuntu 24.04, glibc 2.39, arm64 Android 13, and Mali-G77. Broadest Dimensity Mali GPU support in the ecosystem: built-in universal PanVK covers Mali arch v6–v14; Mali-G77 MC9 (v9), Mali-G610 (Dimensity 8200 / v10), Mali-G615 (Dimensity 8300 family / v11), Mali-G720 MC12 (v12 family: Dimensity 9300 / 9300+ / 9400E) and Mali-G925 MC12 (v13 family: Dimensity 9400 / 9500S) are confirmed entering the GNOME desktop on real devices. Mali-G710 (Dimensity 9000S / v10), Mali-G715 (Dimensity 9200 / v11) and Mali v14 (Dimensity 9500 / v14) have also passed according to short-video platform user feedback; raw six-stage logs are not archived. v6/v7 Helio remains untested. Exact device conditions, per-family status and evidence are recorded in [`docs/STATUS.md`](docs/STATUS.md), [`docs/RESULTS.md`](docs/RESULTS.md) and [`docs/gpu-compat-matrix.md`](docs/gpu-compat-matrix.md).

## Requirements

Three hard requirements:

| # | Requirement | Failure mode |
|---|---|---|
| 1 | **arm64 / aarch64** | `Exec format error` |
| 2 | **A writable, executable, sandbox-allowed directory** | The loader cannot execute or a `noexec` mount fails |
| 3 | **No extra seccomp/SELinux restriction for `untrusted_app`** | `Bad system call` or a killed process |

Reference setup: Android 13, kernel 4.19.191, 4 KiB pages, no root, no Shizuku, locked bootloader.
16/64 KiB page devices remain UNVERIFIED on real hardware.

## Install and start

Production deployment ships `dist/husk-arm64.tar.gz` in APK assets, extracts it into the app-private
directory, then runs the installer to prepare the rootfs. The installer installs the loader and
patched libc, normalizes absolute symlinks, replaces guest `ldconfig` and user/group tools, creates
runtime directories, and records `etc/husk/runtime-identity`.

```sh
tar xzf husk-arm64.tar.gz
cd husk
sh install-husk.sh \
  --rootfs /path/to/ubuntu-rootfs.tar \
  --dest /path/to/app-private/rootfs \
  --loader ./libld.so
```

See [`docs/RUNNING.md`](docs/RUNNING.md) for the full startup contract, upgrade flow, and recovery.

## Build

```sh
NDK=$ANDROID_HOME/ndk/<ver>/toolchains/llvm/prebuilt/<host>/bin \
  sh tools/loader/build-embedded-loader.sh

cargo build --release --manifest-path runtime/Cargo.toml
make check
cargo test -p gpu-env
make test-device
NDK=<ndk>/bin make dist
```

## Capabilities and limits

- A working aarch64 glibc userland: bash, coreutils, Python, GCC, make, apt and dpkg.
- Built-in session service supervisor (`husk-init`): up to 16 services, dependency ordering, `always` / `on-failure` / `once` policies, readiness and health probes, restart quotas with backoff, log rotation, stop timeouts, single-instance locking and atomic status snapshots.
- Nested exec, PTYs, signals and process views are covered by the device gates.
- POSIX message queues and SysV shared memory, semaphores and message queues are available inside the guest. Queue/set-scoped locks and shared state keep normal send/receive/semaphore operations off the global IPC lock; mqueue timed I/O and notifications, SysV blocking wakeups, `SEM_UNDO`, `IPC_SET` and dirty-state recovery are covered by device probes. Programs that do not use IPC pay no additional path cost outside the ordinary `path-shim` mapping.
- GPU direct access on two separate driver chains: Mali (kbase) through `/dev/mali0` with PanVK + Zink,
  and Adreno (KGSL) through `/dev/kgsl-3d0` with a source-built Turnip + Zink. The Mali vendor
  directory carries the verified FristOneRR v9 fallback and the universal v6–v14 driver; the App
  chooses the latter by default and falls back only on an authoritative `arch <= 9` result.
  Desktop composition is done in the guest: GNOME 46 + mutter with the WD backend renders straight
  into an Android `Surface` dmabuf (zero readback). Both reference devices run it end to end —
  Adreno 825 at 2362×1080 and Mali-G77 at 2400×1080 (60.69 fps, 30 min). The old X11 window path
  still hits the host DRI3 limit and is kept only as a transition.
- Camera, audio, video, sensors and location are mediated interfaces, not direct device passthrough.
- The compositor (the WD backend) lives in the separate HuskWD repository; the host application
  launches the session and owns input injection and Surface presentation. The X11 path is a
  transition, not the target.
- Static ELF binaries and direct raw syscalls are not path-rewritten; Husk is not a security sandbox.

The latest validated device results and known failures are in
[`docs/RESULTS.md`](docs/RESULTS.md) and [`docs/LIMITATIONS.md`](docs/LIMITATIONS.md).

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
