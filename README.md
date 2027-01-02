<!-- 首屏：标题、图标、居中简介、技术栈与站内导航。项目正文从「目录」开始。 -->
<h1 align="center">Husk</h1>

<p align="center">
  <img src="docs/assets/brand/husk-mark-hexagon-h-512.png" width="128" alt="Husk">
</p>

<p align="center">
  <strong>无 root，也能接近原生效率 —— 让真实的 glibc Linux 用户态作为普通 Android 应用直接运行。</strong><br>
  不是模拟器、不是虚拟机、不是 PRoot，也无 <code>ptrace</code> 跟踪；路径接管全部在进程内完成。<br>
  <strong>内置会话级服务监督器</strong>：依赖编排、就绪 / 健康探针、自动重启与退避、日志轮转、优雅停机。<br>
  现役 <strong>GNOME 46 / Ubuntu 24.04</strong>，KDE Plasma 6 灰度测试；天玑 Mali GPU 深度适配全网覆盖最广，驱动覆盖 arch v6–v14，v9–v14 已获实机/用户反馈确认；v6/v7 Helio 尚未实测。
</p>

<p align="center">
  <img alt="Version: 0.0.69" src="https://img.shields.io/badge/version-0.0.69-1D4ED8?style=flat-square">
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
  <a href="docs/ARCHITECTURE.md">技术架构</a> ·
  <a href="CHANGELOG.md">更新记录</a> ·
  <a href="CONTRIBUTING.md">参与贡献</a> ·
  <a href="SECURITY.md">安全策略</a>
</p>

---

## 目录

- [跑起来的前提](#跑起来的前提)
- [概览](#概览)
- [安装与启动](#安装与启动)
- [运行方式](#运行方式)
- [工作原理](#工作原理)
- [从源码构建](#从源码构建)
- [运行能力](#运行能力)
- [硬件接口](#硬件接口)
- [交付内容](#交付内容)
- [仓库结构](#仓库结构)
- [性能基准](#性能基准)
- [当前状态](#当前状态)
- [已知限制](#已知限制)
- [常见问题](#常见问题)
- [文档](#文档)
- [参与贡献](#参与贡献)
- [许可](#许可)
- [致谢](#致谢)

## 跑起来的前提

> [!IMPORTANT]
> 下面三条是硬前提，缺一条就跑不起来。其它条件只影响功能完整度。

| # | 硬前提 | 不满足时的样子 | 怎么自查 |
|---|---|---|---|
| 1 | **arm64（aarch64）**：loader 的 GOT 改写和 syscall 直通只对这一 ABI 成立 | `Exec format error` | `uname -m` 输出 `aarch64` |
| 2 | **目录同时可写、可执行、被沙箱允许**：loader 和 guest 二进制都要能被 `exec` | 看起来像 loader 损坏，实际是 `noexec`/权限问题 | 直接执行 loader，应返回 `missing program name` |
| 3 | **厂商没有额外收紧 `untrusted_app` 的 seccomp / SELinux**：`execve`、`clone`、`open*` 必须能直达内核 | `Bad system call`，进程被杀 | 运行 `tools/device-tests/01-functional-matrix.sh`，或先跑 `/usr/bin/true` |

参考配置：arm64、Android 13、kernel 4.19.191、4 KiB 页、无 root、无 Shizuku、未解锁
Bootloader。16 KiB / 64 KiB 页只在 QEMU 上验证过，真机状态是 UNVERIFIED。

## 概览

Husk 让一棵真实的 Linux ARM64 用户态作为普通 Android 应用进程运行。glibc、包管理器、编译器、
shell 和服务直接向 Android 内核发系统调用，不需要 root、虚拟机、namespace，也不逐条
`ptrace` 拦截 syscall。

路径改写只发生在装载阶段：loader 把动态对象里的路径函数入口改到 Husk path-shim，shim 把
guest 绝对路径转换成应用私有目录里的真实路径，然后调用真正的 libc/内核入口。程序开始执行后，
自己的 syscall 原样进入内核。

PRoot 每次经过路径相关的 syscall 都要停下来改写；Husk 只在装载时改写一次 GOT。路径和 syscall
越密集，这个差别越明显；大块顺序 I/O 主要由存储和内核决定，差距会消失。

参考环境是 Ubuntu 24.04、glibc 2.39。两条 GPU 链各有参考机：天玑 Mali-G77 MC9 / Android 13，高通 Adreno 825 / Android 16。天玑 Mali GPU 深度适配全网覆盖最广：内置 universal PanVK，驱动覆盖 Mali arch v6–v14；Mali-G77 MC9（v9）、Mali-G610（天玑 8200 / v10）、Mali-G615（天玑 8300 系 / v11）、Mali-G720 MC12（v12 整档，含天玑 9300 / 9300+ / 9400E）与 Mali-G925 MC12（v13 整档，含天玑 9400 / 9500S）均已实机确认可正常进入 GNOME 桌面；Mali-G710（天玑 9000S / v10）、Mali-G715（天玑 9200 / v11）与 Mali v14（天玑 9500 / v14）已获短视频平台用户反馈确认跑通，原始六台阶日志未归档。当前尚未实测的是 v6/v7 Helio。LinuxHub App 在权威 `arch >= 10` 时启用宿主线性 AHB 呈现，分辨率与帧率仍跟随设置页；高通、旧 v9 和远程编码器路径不变。具体机型、内核、页大小、逐档状态与证据入口写在 [`docs/STATUS.md`](docs/STATUS.md)、[`docs/RESULTS.md`](docs/RESULTS.md) 和 [`docs/gpu-compat-matrix.md`](docs/gpu-compat-matrix.md)；这些是实测条件，不是产品绑定。

## 安装与启动

### App 资产部署

生产路径是把 `dist/husk-arm64.tar.gz` 打进 APK assets，首次启动时解压到应用私有目录，再执行
安装器准备 rootfs。安装器负责：

- 安装 `libld.so`、打过补丁的 `libc.so.6` 和运行时工具；
- 把绝对符号链接改成相对链接并逐项校验；
- 替换 `ldconfig`、用户与组管理、`su` 等不可直接工作的发行版入口；
- 创建 `run`、`tmp`、`dev/shm` 等 guest 目录；
- 写入 `etc/husk/runtime-identity`，记录 version、commit 与关键资产 SHA-256；
- 升级时重跑 guest 侧步骤，不重新解压整棵 rootfs。

### 手工安装

```sh
tar xzf husk-arm64.tar.gz
cd husk
sh install-husk.sh \
  --rootfs /path/to/ubuntu-rootfs.tar \
  --dest /path/to/app-private/rootfs \
  --loader ./libld.so
```

安装后的会话启动契约：

```sh
NR_ROOTFS=<rootfs> \
NR_LD=<loader> \
NR_LIBRARY_PATH=<aarch64-linux-gnu:usr/lib/aarch64-linux-gnu:lib:usr/lib> \
  <loader> --library-path "$NR_LIBRARY_PATH" usr/bin/env -i \
  PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
  HOME=/root /bin/sh
```

完整目录、升级、libc 恢复和故障排查见 [`docs/RUNNING.md`](docs/RUNNING.md)。

## 运行方式

Husk 以运行时资产交付，由 LinuxHub 2.0 放进应用私有目录并启动。LinuxHub 2.0 同时提供窗口
系统、输入注入和 Surface 呈现；`dist/husk-arm64.tar.gz` 不包含 X server，也不包含桌面合成器。

```text
LinuxHub 2.0
  ├─ 应用容器、权限与窗口呈现
  └─ Husk runtime
       ├─ loader + path-shim
       ├─ guest rootfs 安装与修补工具
       ├─ GPU 默认值与随包驱动（Mali→PanVK，Adreno→Turnip）
       └─ 相机、音频、视频、传感器、定位接口
```

终端、编译器、包管理和 GPU 计算可以脱离桌面单独验证；GNOME 桌面是否完整，还取决于宿主侧
窗口系统、输入和呈现链是否接通。

## 工作原理

```text
Android App
  │
  ▼
Husk loader
  ├─ 校验并装载 guest ELF
  ├─ 解析 PT_INTERP、shebang 和嵌套 exec
  ├─ 改写动态对象的路径函数 GOT
  └─ 注入 GPU / locale 等运行时默认值
        │
        ▼
Husk path-shim
  ├─ guest 绝对路径 → 应用私有 rootfs 路径
  ├─ 符号链接、`..` 边界与 rootfd 语义
  └─ 调用真正的 libc / syscall
        │
        ▼
Android Linux 内核
```

关键点：

- loader 内嵌 path-shim，不依赖外部预加载环境。
- `execve` 由 loader 自己解析，嵌套执行仍回到同一套装载流程。
- libc 只补 Android/glibc 边界必需的两类改动；发行版二进制不为 Husk 重写。
- 运行时不做 syscall 代理，不启动常驻翻译进程。
- 静态 ELF、直接 raw syscall、以及没有经过 loader 的进程拿不到 path-shim 的路径接管。静态 ELF 只在 `execve` 那一步得到有限的环境路径转换（`HOME` / `XDG_*` / `TMPDIR` / `PWD` 换成 rootfs 真实路径），文件路径本身不改写。

更完整的装载、GOT、路径解析与已知缺口见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)。

## 从源码构建

```sh
# loader，需要 Android NDK
NDK=$ANDROID_HOME/ndk/<ver>/toolchains/llvm/prebuilt/<host>/bin \
  sh tools/loader/build-embedded-loader.sh

# Rust 运行时与工具
cargo build --release --manifest-path runtime/Cargo.toml

# 本地检查
make check
cargo test -p gpu-env

# 设备门禁（连接设备后）
make test-device

# 只生成运行时发行包
NDK=<ndk>/bin make dist
```

CI 把格式检查、Rust 交叉检查、Clippy、shell 语法、文档链接、版本一致性和运行时包边界拆成
独立作业。编译通过不等于设备可用；最终结果以 [`docs/RESULTS.md`](docs/RESULTS.md) 和原始
evidence 为准。

## 运行能力

| 能力 | 现状 | 说明 |
|---|---|---|
| aarch64 glibc 用户态 | 可用 | bash、coreutils、Python、GCC、make 已在参考树中执行 |
| 动态解释器、shebang、嵌套 exec | 可用 | 子进程重新进入同一 loader |
| 路径与符号链接 | 可用 | guest 绝对路径落在 rootfs；绝对链接由安装器规范化 |
| PTY、信号、进程视图 | 可用 | 门禁 A 覆盖管道、子 shell、进程可见性和 SIGSYS |
| apt / dpkg | 可用 | 安装、配置、包记录和 libc 升级后的恢复链已实测 |
| 用户与组管理 | 可用 | `husk-usermgr` / `husk-su` 替代不可用的发行版工具 |
| 会话级服务监督 | 已实现 | `husk-init` 静态监督器：依赖排序、`always` / `on-failure` / `once`、就绪与健康探针、重启配额与退避、日志轮转、停机超时、单实例锁与原子状态快照 |
| 中文 locale | 可用 | 默认 `zh_CN.UTF-8`，显式英文设置不会被覆盖 |
| GPU 默认值 | 可用 | loader 从 `/etc/husk/gpu-env` 注入 ICD、Zink 和 GLES 配置；天玑 universal 新驱动默认，只有 kbase 权威 `arch <= 9` 才走旧驱动；按芯片补丁走 `CHIP_PATCHES`（H67：Adreno 825 → `TU_DEBUG=sysmem`；Adreno 740 + Android 15+ → `FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1`） |
| 桌面会话 | 两芯片可用 | GNOME 46 + mutter 以 WD 后端跑在两条参考机上，合成器在 guest、输出直送 Surface 的 dmabuf。高通 Adreno 825（2362×1080）：动效在 GPU 上、应用秒开；天玑 Mali-G77（2400×1080）：首帧上屏、Xwayland 与鼠标点击、剪贴板、连续 30 分钟 60.69 fps（HuskWD evidence 378–380） |
| 桌面呈现上屏 | 两芯片可用 | WD 链路零回读；权威 `arch >= 10` 的 Mali 使用宿主线性 AHB 环并保留设置页分辨率/帧率；旧 v9、高通与远程编码器保持原路径；X11 过渡路径仍受宿主 DRI3 限制（可查看[已知限制](#已知限制)） |
| GPU 直连 | 可用 | 两条独立链，互不覆盖：高通 Adreno（KGSL）经 `/dev/kgsl-3d0` 走源码构建 Turnip + Zink；天玑 Mali（kbase）经 `/dev/mali0` 走 PanVK + Zink，universal 驱动覆盖 v6–v14，按权威 arch 分流 |

## 硬件接口

分类只有四种：直连、中转、不需要、权限或厂商限制。

| 设备类 | 分类 | guest 接口 | 当前验收 |
|---|---|---|---|
| GPU | **直连** | 高通：`/dev/kgsl-3d0` + 源码构建 Turnip；天玑：`/dev/mali0` + PanVK | 高通 Adreno 825（在发的那条线）：`zink Vulkan 1.4(Adreno (TM) 825 (MESA_TURNIP))`、GL 4.6 / GLES 3.2、glxgears 607–997 FPS、壁纸块状错色消失，桌面经 WD 上屏，真机验收动效流畅、应用秒开。天玑 Mali-G77：枚举、compute、离屏 graphics、EGL/GL、2400×1080 读回、4×300 s 并发长稳全过，桌面经 WD 上屏（2400×1080，60.69 fps，连续 30 min） |
| 相机 | **中转** | V4L2 `/dev/videoN` facade | Camera2 前后摄、V4L2/GStreamer fixture、read/readv/mmap/拍照/录像数据链通过；桌面预览已收紧到 720p 上限、AE 30fps、6 缓冲、只取最新帧，实测 28.93 fps，观感未复测 |
| 音频 | **中转** | PulseAudio → Rust relay → AAudio | 输出和采集得到真实 PCM；`/dev/snd` 在应用域不能直开 |
| 视频解码 | **中转** | VA-API → bridge → MediaCodec | libav 软解 1080p60 连播三遍不黑屏、无残影（HuskWD 381）；标准 VA-API 720p Constrained Baseline 通过，1080p/High profile 12–25 帧后停摆仍是 FAIL，`vainfo` 可能 SIGSEGV；默认走已验证的软解路径 |
| 传感器 | **中转** | IIO sysfs 影子树 ← Android NDK sensor | 加速度、磁力、陀螺仪、环境光、距离五类可读，三套 IIO 视图一致 |
| 定位 | **中转（仅 last-known）** | gpsd JSON over Unix socket | `VERSION` / `DEVICES` / `WATCH` / `POLL` / `TPV` 已通，实测 `mode=3`；持续定位和 GNSS 原始测量未实现 |
| 显示 | **应用侧中转** | `AHardwareBuffer` → dma-buf → `SurfaceControl` | 应用侧接管段为零拷贝；WD 链路（HuskWD）把合成器输出直接送进 Surface 的 dmabuf，全程无回读；只有 X11 过渡路径还有回读与 SHM 拷贝 |
| USB / 蓝牙 | **权限或厂商限制** | 候选标准接口 | 当前未完成全链路验收 |
| NFC / 指纹 | **不需要** | — | 没有可复用的标准 Linux 设备语义 |

**只有 GPU 是直连。** 相机、音频、视频、传感器、定位和显示都是中转，不能宣传成“全部硬件
直连”。零拷贝也要按链路分开说：WD 呈现是零回读，X11 过渡路径有回读与 SHM 拷贝。逐项理由和原始错误见
[`docs/design/hardware-interface-map.md`](docs/design/hardware-interface-map.md)。

GPU 内部是**两条互不覆盖的驱动链**，不是「一份驱动适配两家」：

| | Mali（MediaTek，kbase） | Adreno（Qualcomm，KGSL） |
|---|---|---|
| 设备节点 | `/dev/mali0` | `/dev/kgsl-3d0` |
| Vulkan 驱动 | PanVK：`fristonerr-1.2.0-mali-g77/`（v9 后备）+ `zenithblue-26.3.1-universal/`（v6–v14） | Turnip，`vendor/turnip/`，Mesa `d211037c` 源码构建 |
| canonical ICD | `husk_panvk_guest.json` | `husk_turnip_guest.json` |
| `gpu-env` 家族标记 | `@GPU_FAMILY=mali-kbase` | `@GPU_FAMILY=adreno-kgsl` |
| GL 前端 | Zink | Zink（原生 freedreno 实测壁纸成块状错色，只作回退） |
| 桌面/上屏 | **已跑通**：WD 桌面 2400×1080 完整上屏，60.69 fps，Xwayland、输入与剪贴板正常 | **已跑通**：WD 桌面 2362×1080 完整上屏，动效在 GPU 上 |

安装器按宿主实际存在的节点判家族。天玑侧两代 PanVK 都归档在 `vendor/panvk/`：FristOneRR 只保留给权威 `arch <= 9`，universal 覆盖 v10+ 且是默认选择；实际安装与 arch 选路由 LinuxHub App 执行。两条链共用同一份 `vk_meta` 源码补丁（H57：blit 单三角形 + 精确 scissor），但驱动二进制各自独立。

## 交付内容

唯一运行时资产是 `dist/husk-arm64.tar.gz`。包内包含 loader、path-shim、glibc 补丁、安装器、
guest 工具、GPU 默认值和随包驱动（Mali→PanVK v9 后备 + universal v6–v14，Adreno→Turnip）；不包含 X server、
桌面合成器或整棵发行版 rootfs——合成器在 HuskWD 仓库，桌面 rootfs 主体作为单独资产发布。

```text
usr/bin/
  libld.so                 loader + path-shim
  libc.so.6                按 glibc 基线校验并修补
  husk-ldconfig            guest ldconfig
  husk-usermgr             用户与组管理替身
  husk-su                  su 替身
  husk-symlinks            绝对符号链接规范化
etc/husk/
  gpu-env                  GPU 默认环境
  runtime-identity         version / commit / 关键 SHA-256
usr/lib/aarch64-linux-gnu/
  libvulkan_panfrost_husk.so        Mali（kbase），随 vendor/panvk/
  libvulkan_freedreno_husk.so       Adreno（KGSL），随 vendor/turnip/
usr/share/vulkan/icd.d/
  husk_panvk_guest.json             Mali canonical ICD
  husk_turnip_guest.json            Adreno canonical ICD
```

设备上重算 `runtime-identity` 中的 SHA-256 并逐项比对，才能证明当前运行的是这份包，而不是
设备上残留的旧资产。

## 仓库结构

```text
runtime/crates/          loader 侧 path-shim、exec、PTY、信号（Rust，no_std）
runtime/crates/nr-tools/ ELF 扫描、修补、嵌入和 libc interpose
tools/loader/            loader 入口与 hook 汇编
tools/guest/             rootfs 安装器、会话脚本、发行打包
tools/guest-config/      libc 补丁、ldconfig、符号链接处理
tools/device-tests/      设备门禁 A、A-hw、GPU、readback、soak
tools/bench/             三运行器轮转基准
docs/design/evidence/    每个结论对应的设备原始输出
```

## 性能基准

2026-12-31 使用同一台手机（RMX3357 / Android 13）、同一份 Ubuntu 24.04 rootfs，**Husk 0.0.58**、
PRoot、proot-distro 三个运行器轮转执行 3 轮取中位数。唯一变量是路径层实现；完整总表、
单次调用成本、冷启动和不利数字见 [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md)。

| 工作量 | Husk 0.0.58 | PRoot | proot-distro | Husk 相对 PRoot |
|---|---:|---:|---:|---:|
| `stat` × 20,000 | 106 ms | 3,190 ms | 3,223 ms | **30.1×** |
| `open` + `close` × 20,000 | 391 ms | 8,499 ms | 8,667 ms | **21.7×** |
| `find /usr` | 209 ms | 5,529 ms | 6,529 ms | **26.5×** |
| `tar` 打包 `/usr/share/doc` | 174 ms | 2,777 ms | 2,958 ms | **16.0×** |
| `git clone` + `status` | 409 ms | 4,134 ms | 3,489 ms | **10.1×** |
| `make -j4`，200 目标链接 | 3,829 ms | 14,973 ms | 13,946 ms | **3.9×** |
| fork+exec × 100 | 150 ms | 586 ms | 600 ms | **3.9×** |
| 顺序写 256 MB | 1,140 ms | 1,255 ms | 1,213 ms | **1.1×** |

优势集中在路径和 syscall 密度高的任务；顺序大块 I/O 基本持平。纯 fork/exec 循环本轮 Husk
也快于 PRoot（3.9×，0.0.57 把每次 exec 的固定开销压了一轮：同机 A/B 4.36→2.98 ms/次）。
同日更早的 0.0.56 / 0.0.57 两轮因整机状态不同而作废，不跨轮拼接，详见 `docs/BENCHMARKS.md`。

## 当前状态

仓库当前版本为 `0.0.69`（2027-01-02）。这一版修 0.0.67 引入的 CEF/Electron 误判：CEF 结构识别只认 CEF 独有的 `libcef.so`，不再拿 Electron/Chromium 也有的 `icudtl.dat` / `snapshot_blob.bin` / `v8_context_snapshot.bin` 当特征，并显式排除 `chrome-sandbox` 与 `resources/app.asar`；星火商城、写作等 Electron 应用恢复完整 `chromium()` 参数注入（`--disable-gpu --in-process-gpu --ozone-platform=wayland`），不再 GPU 进程崩溃、窗口空白；WPS `promecefpluginhost` 与 QtWebEngine 仍走 CEF 分支；loader sha256 `37dff008…`。0.0.68 修 `ppoll` 的 `sigsetsize`：aarch64 的 ppoll 系统调用第 5 个参数必须等于内核 sigset_t 大小（8），之前传 0，带 sigmask 调 ppoll 的进程（Chromium/CEF 的 zygote）直接 EINVAL 退出，WPS「新建文档 / 云文档」因此永远停在「加载中」；loader sha256 `114e743f…`。0.0.67修 0.0.62 loader RUNPATH 修复在真实容器里被缓冲区耗尽抵消的问题：先追加目标 ELF 的 RUNPATH 目录、再合并并去重 `/etc/ld.so.husk-path`，`NR_LIBRARY_PATH` 接近 4 KiB 时 gnome-software 也能找到自己的私有库；loader sha256 `bce71d72…`。0.0.65 给静态链接的 ELF 补上 ptrace 路径翻译：只跟进静态 ELF 进程子树，动态程序完全不经过 ptrace（零额外开销）；`openat`/`openat2`/`stat`/`readlink`/`getcwd`/`rename`/`unlink`/`mkdir` 等路径类系统调用在入口翻成 rootfs 真实路径，`NR_STATIC_TRACE=0` 可关回旧行为；loader sha256 `22f0645d…`。0.0.64 把 VA-API 硬解的能力上报改成按设备真实解码能力枚举：`va-driver` 读 `/run/husk/media-codecs.txt`（由 `husk-bridges` 从 Android `MediaCodecList` 的 `getProfileLevels` 生成），只上报设备声明且本驱动能解的 H.264 profile，没有 `video/avc` 解码器时报空并让 `vaCreateConfig` 返回 `VA_STATUS_ERROR_UNSUPPORTED_PROFILE` 回退软解；`video_client` / `video-bridge` 的 `codec=c2.mtk.avc.decoder` 改为 `codec=auto`；loader 与 0.0.63 相同（sha256 `9cff32bd…`）。0.0.63 补全假 netlink 的 IPv4/IPv6 地址与路由视图、新增 `/proc/net/if_inet6` / `/proc/net/ipv6_route` 合成、在 `poll/ppoll` 里检测 `network.conf` 变化并向路由监视器推送默认路由变化（`RTM_NEWROUTE` / `RTM_DELROUTE`，修 GLib `GNetworkMonitorNetlink` 收不到切网通知），并给 Chromium/Electron 增加 `LINUXHUB_CHROMIUM_GPU=1` 的 GPU 开关（默认仍注入 `--disable-gpu`），loader sha256 `9cff32bd…`。0.0.62 把 `DT_RUNPATH` / `DT_RPATH` 解析搬进加载器：exec 时读目标 ELF 的声明、沿 `DT_NEEDED` 闭包把私有库目录追加到 `--library-path`，不再依赖会过期的 `/etc/ld.so.husk-path` 索引（装完 gnome-software 后找不到 `libgnomesoftware.so.20` 的根因），loader sha256 `86aadaaf…`。0.0.61 补上 Deepin 包名兼容垫片 `linuxhub-compat-deepin`（LinuxHub 2.0 侧随包安装：`Provides: libqt5qml-graphicaleffects` + `Depends: qml-module-qtgraphicaleffects`，修星火商店里有道词典这类按 Deepin 打包的 `.deb` 依赖解析失败）；loader 与 0.0.60 相同（sha256 `ef5a6d9a…`）。0.0.60 为 Adreno 740（骁龙 8 Gen 2）+ Android 15+ 增加按芯片补丁 `FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1`（只命中 `adreno740` 且 SDK ≥ 35），并与 LinuxHub 2.0 随包安装的通用系统集成兼容层（`pkexec` → `husk-su`、`systemctl` / `loginctl` 等用户态兼容壳、`/run/user/<uid>` 会话桥与 `polkitd` owner 启动）配套；同时修正 rtnetlink 接口 flags 漏报 `IFF_LOWER_UP`（Electron/Chromium 的 `net.isOnline()` 因此恒为 false、星火商城不自动刷新索引），loader sha256 `ef5a6d9a…`，路径层热路径未改。0.0.59 补齐 gnome-system-monitor 在容器里的 `/proc` 观测面（CPU、内存、进程、磁盘、网络、文件系统）。0.0.58 撤回 0.0.57 引入的故障：撤回给 `/etc/husk/gpu-env`、`/run/husk/mounts` 加的 `openat2(RESOLVE_IN_ROOT)` 快路（Android app 域 seccomp 把 `openat2` 变成 `SIGSYS`：屏蔽 `SIGSYS` 的线程会被内核直接杀，退出码 159；同时修 `SIGSYS` handler 无条件 `pc+4` 跳掉一条指令、把 ROOTFD 当挂载表 fd 关掉导致全盘 `EBADF`、`/bin/sh` 退出码 126 的问题）。0.0.57 的 exec 热路径与加载器启动优化全部保留：目标 ELF 只打开、探测一次（静态 ELF / 动态解释器 / Bun / Chromium 判定共用），`nr_boot` 每个对象只扫一遍 `PT_DYNAMIC`、互置符号名表改哈希查找、GOT 页 `mprotect` 按页缓存，进程名改取 `AT_EXECFN`、环境表在 boot 时抄一份，`getcwd(2)` 取代 `readlink(/proc/self/cwd)`；同机 A/B `/bin/true` 单次 exec 4.36→2.98 ms（−31%），与 PRoot / proot-distro 的轮转对照见下。纯用户态 loader 改动，全机型统一、无 root/新挂载、功能不缩水。此前 0.0.56 的第二轮路径缓存、0.0.55 的 Bun 真实路径视图、0.0.54 的 WPS/CEF XWayland 与 SwiftShader ICD 隔离、0.0.53 的 QQ XWayland 兼容、0.0.52 的统一 `/proc` 视图与 0.0.51 的 `/proc/<pid>/exe` 映射继续保留。

**主线（GNOME，现役）—— 加载器修正**

- **`openat2` 由加载器模拟。** Android app 域 seccomp 直接拦 `openat2(437)`，GNU tar 的目录 fd
  缓存拿不到，嵌套解包 139；加载器补 `openat2` 入口，读 `struct open_how` 后走既有
  `openat_inner()`，并把符号加进 `libc-interpose.txt`。`resolve` 位尚未逐位实现（总账 §94）。
- **空路径 `realpath` 返回 `ENOENT`**，不再悄悄落到 cwd（`6bf6f4a`）。
- **根内真实路径 + 软链在根内重新解析**：`..` 与相对软链不再越出容器根（`a11c9dd`，2026-12-08）。
- **挂载表按「表文件戳」刷新。** `NR_PERF_CACHE=7` 时不再每 32 次路径解析重读整份
  `/run/husk/mounts`；0.0.56 起默认每 32 次 `mnt_ensure` 查一次 `statx(STATX_MTIME|STATX_SIZE)`
  （`NR_MNT_STAMP_EVERY=1` 恢复每次查；本进程 mount/umount 仍即时失效），戳没变直接用内存表，
  先取戳后读文件，取不到戳退回按次数节流。跨进程 mount/umount 的可见性窗口最多 32 次路径解析。
- **第三轮：exec 热路径与加载器启动（0.0.57，0.0.58 保留）。** 一次 `open` + 一次探测复用给静态 ELF / 动态解释器 / Bun / Chromium；`nr_boot` 单次扫 `PT_DYNAMIC`、互置名表哈希化、GOT 页缓存、`AT_EXECFN` 取代 `/proc/self/cmdline`、环境表快照、`getcwd(2)` 取代 `readlink(/proc/self/cwd)`。同机 A/B：`/bin/true` 4.36→2.98 ms/次。路径层单次成本与 0.0.56 持平（`stat` 2.51 µs、`open`+`close` 3.69 µs，0.0.58 实测）。
- **0.0.58 撤回 `openat2(RESOLVE_IN_ROOT)` 快路并修 `SIGSYS` handler。** Android 13 app 域 seccomp 把 `openat2(437)` 变成 `SIGSYS`；0.0.57 的 handler 无条件 `pc+4` 会跳过一条真实指令（把 ROOTFD 当挂载表 fd `close()` 掉 → 全部 `EBADF` → `/bin/sh` 退出码 126），屏蔽 `SIGSYS` 的线程（glibc gmain 等）则直接被内核杀（退出码 159，点回收站即触发）。现在 `/etc/husk/gpu-env`、`/run/husk/mounts` 回到 0.0.56 的逐段解析，handler 只在 `pc` 确实指向 `svc #0` 时才 +4。
- **第二轮快路（0.0.56）。** `ident_sync()` 无锁快路、`rootfd_ready()` 热路径不 fstat、
  `virt_open()` 前缀短路、`owners_on()` 结果缓存；`open` 非创建分支命中父目录 fd 缓存或
  dirfd 单组件时直接 `openat`，失败或软链回落完整解析；缓存键 >= 192 B 不入表。真机 loader 级
  A/B（RMX3357，`r2404`，`NR_PERF_CACHE=7`）：`stat` 12.52→2.38 µs、`open`+`close`
  17.45→3.53 µs，`strace -c` 核心循环降到每次 `stat` 1 条 `newfstatat`（每 32 次 1 条 `statx`）。

**天玑 GPU 状态（2026-12-28）**

- 天玑 8200 / Mali-G610 / arch v10：用户实机确认“完美运行”。
- 天玑 8300 系 / Mali-G615 / arch v11：已实机跑通。
- V12 整档 / Mali-G720 MC12（天玑 9300 / 9300+ / 9400E）：用户侧确认整档可用；早期 139 / 白横线不再作为阻塞项。
- V13 整档 / Mali-G925 MC12（天玑 9400 / 9500S）：用户侧确认整档可用；9500S PanProbe `41 pass / 0 fail`。
- 天玑 9000S / Mali-G710 / arch v10：短视频平台用户反馈已跑通；原始六台阶日志未归档。
- 天玑 9200 / Mali-G715 / arch v11：短视频平台用户反馈已跑通；原始六台阶日志未归档。
- 天玑 9500 / Mali v14 / arch v14：短视频平台用户反馈已跑通；原始六台阶日志未归档。
- 当前尚未实测的是 v6/v7 Helio。
- LinuxHub App 的本地 WD 呈现只在权威 `arch >= 10` 时复用远程呈现的宿主线性 AHB 环：`AHardwareBuffer_lock` 同步 cache，GLES3 直接按 stride 上传并由 `eglSwapBuffers` 产生显示 fence；GLES2 保留逐行打包兜底。桌面尺寸与 `desktopFps` 继续取设置页。

**KDE 线（灰度测试）—— 26.04 + Plasma 6 推到「能出完整桌面」**

Anland 输出后端在真机出画、输出按消费者真实几何初始化（§102）；PanVK 缺 Wayland WSI 与 kbase
dma-buf 分配器的真机审计、Qt Vulkan swapchain 的 ENOMEM、全黑收敛到交付层的两层原因，
最后由 gralloc broker 进正式资产收口（§103–§107）；26.04 的中文 locale 与 XDG 实体路径
（§108–§109）；Plasma 壁纸与 Containment 自愈、真机验收（§110–§113）；媒体栈随会话起
（§114）。**软触摸下的真机输入法文本尚未回归**，这一条不算通过。

**加载器按壳分代（这一条别搞混）**

0.0.41 的 loader 改动**不是每个壳都带**：

| 壳 | 携带的 loader | `openat2` / 按戳刷新 |
|---|---|---|
| LinuxHub `Myth-Hades` 203（GNOME，**12-13 夜版**；当时现役） | `91711f0b…`，1,398,272 B | **带** `openat2` + `syscall(437)` 分发 + 按戳刷新；与发行包同一份（证据 397） |
| LinuxHub 2.0 `verse` 203（KDE 灰度） | `f029a47b…`，1,398,336 B | 带 `openat2`（大小与 §94 记录的 1,398,336 B 一致） |
| Husk 0.0.41 发行包（`husk-arm64.tar.gz` / loader 包） | `91711f0b…`，1,398,272 B | **带** `openat2` + `syscall(437)` 分发 + 挂载表按戳刷新；与 `6a062f0` 树可复现一致（同机连编两次同哈希） |

「运行时标号 0.0.41」描述的是**源码版本**。截至 2026-12-13 夜，当时的 GNOME 壳
（`Myth-Hades` 203）已经换上与发行包同一份 `91711f0b…`：12-13 21:59 重打的包，22:00 覆盖安装，
22:04 桌面出画（证据 397）。KDE 灰度壳（`verse` 203）继续走自己的 `f029a47b…`——
两条线本来就各自成代，不是同一个 loader。

当前宿主壳随包 loader 为 `9cff32bd…`，1,529,344 B，与 Husk 0.0.63 发行包同一份。

### 上一版（`0.0.40`，2026-12-06）

这一版的主线是**把进程间的约定从壳脚本搬进加载器**：

- **路径层三层缓存转正，并按层留开关。** `NR_PERF_CACHE` 改成位掩码（`1`=cwd、`2`=fd→路径、
  `4`=父目录 fd、`7`=全开、`0`=全关）；`close` / `dup2` / `dup3` / `fcntl(F_DUPFD)` /
  `close_range` 全部清对应项，因为 fd 号会被复用。宿主 App 采取**分阶段启用**：全新容器第一次
  桌面发 `0`，`cache-warm.marker` 落地后每次发 `7`。
- **沙箱策略与 Firefox 参数统一在 `execve` 注入。** 新增 `runtime/crates/path-shim/src/execpolicy.rs`，
  不再依赖每个程序的壳脚本，因此不存在「外壳被绕过 → 参数丢失」的入口；加载器自身参数跨
  `env -i` 传播。
- **Chromium 系能起窗。** Chromium 150 / VSCode 1.149 / Claude Desktop 18.35 在同一运行时下
  启动、出窗口、跑本地 JS；根因是 `access()` 的父目录检查二次反查了可能被并发复用的 fd
  （`0813937`），外加 Electron 的 Wayland / MAC 读取路径。
- **共享存储与空环境**：`/sdcard` 上的 `..` 改词法折叠（树内放行、折出界仍拒绝），`mkdir -p`
  与子进程 cwd 恢复正常；`env -i` 清空环境后子进程不再被 Android seccomp 打死。
- **上一版（`0.0.39`）的两条仍然有效**：加载器读 guest 自己的 `/etc/ld.so.cache`；
  `realpath()` / `dladdr()` 交出规范化后的 guest 路径（LibreOffice 就是被这条卡死的）。

「缓存会不会认错路径」单独收口了三条：`stat` 成功后残留的 `errno=ENOENT`、父目录快路吃掉
`AT_SYMLINK_NOFOLLOW`、fd 号复用命中旧项——每条都有真机证据，不是「看着没问题」。

门禁 A 最近一次完整跑在 `0.0.39` 树上：**38/38**（2026-12-01），重复启动 **20/20** 每次 11–13 s
起到合成器、force-stop 后无残留。`0.0.40` 的验收按「路径层 / Chromium 系 / 冷启动 139」三条线走，
结果见 [`docs/RESULTS.md`](docs/RESULTS.md)；相机预览与标准 VA-API 1080p 仍是 FAIL，见「已知限制」。

| 项目 | 结果 | 证据 |
|---|---|---|
| 安装器 `--upgrade` + 运行身份自证 | PASS=12，FAIL=0 | `367-runtime-upgrade-20261128` |
| canonical ICD / 旧 ICD 禁选 | PASS=15，FAIL=0 | `367-runtime-upgrade-20261128` |
| GPU 全局继承 | PASS=3，FAIL=0 | `367-gpu-audit-final-20261128` |
| 2400×1080 读回 | PASS=19，FAIL=0 | `367-gpu-audit-final-20261128` |
| GPU 4×300 s soak | PASS=19，FAIL=0；fd 7→7，RSS +244 kB，errors=0 | `367-gpu-soak-final-20261128` |
| 桌面 Snapshot / 139 | 20 s 无 139 | `367-snapshot-20s-20261128` |
| A-hw 相机 / 麦克风 / 传感器 / 定位 | PASS=15，FAIL=0 | `367-a-hw-final-20261128` |
| 相机桌面预览 | 已优化：720p 上限 + AE 30fps + 6 缓冲 + 只取最新帧，实测 28.93 fps；观感与高通端复测未做 | 总账 H60（2026-11-30） |
| 视频播放（软解） | 1080p60 连播三遍不黑屏、无残影，播放器关掉后画面逐张一致 | HuskWD 证据 381 / 383 |
| 运行时发行包审计 | PASS | `367-dist-0.0.37-20261128` |
| 高通 WD 桌面上屏（Adreno 825，2362×1080） | 通过：桌面完整上屏、动效在 GPU 上；真机验收「动效流畅、应用秒开」 | `376-wd-a825-gmem-sysmem-20261129` |
| 天玑 WD 桌面上屏（Mali-G77，2400×1080） | 通过：首帧上屏、Xwayland 与鼠标点击、剪贴板双向、连续 30 分钟 60.69 fps | HuskWD 证据 378–380 |
| 门禁 A（0.0.39 树） | PASS=38，FAIL=0，SKIP=0 | 2026-12-01 真机，`14-gate-a-acceptance.sh` |
| 重复启动 20 次 | 20/20，每次 11–13 s 起到 `gnome-shell`，force-stop 后残留 0 | 2026-12-01 真机 |
| 加载器读 guest 的 `ld.so.cache` | 只经缓存可见的 `libctest.so` 在 `/` 与 `/tmp` 都能 `dlopen` | `389-loader-ld-so-cache-20261201` |
| LibreOffice 24.2 | `soffice --version` 正常，Writer 在 WD 会话里开窗 | `390-dladdr-realpath-libreoffice-20261201` |
| 桌面音频双向（两芯片） | `pw-top` R 2052 帧 quantum、ERR 0，麦克风回环 peak 413 | HuskWD `385` |
| 音视频同步 | 端到端 ~107 ms，全程无累积漂移；残留 90 ms 是 HAL 地板 | HuskWD `386` |
| 浏览器内视频 | Firefox 161 上 H.264 / VP9 都出画 | HuskWD `384` + Linuxhub `388` |
| 路径缓存三层（0.0.40） | `stat` × 20,000：RMX3357 出厂 loader **23.63 → 13.39 µs（1.76×）**；PLE110 22.73 → **15.67 µs**（1.45×）。12-03 的 19.13 → 3.77 µs（5.1×）同机未复现，待查 | `docs/BENCHMARKS.md` 本机复测节 |
| 冷启动 139（0.0.40） | 全新初始化后连续 3 次冷启动未复现；`stat` 走预热路径（`NR_PERF_CACHE=7`） | Linuxhub `docs/performance/path-shim.md`、总账 2026-12-05 |
| Chromium / Electron（0.0.40） | Chromium 150 headless 5/5 `RC=0` 且真窗口上屏；VSCode 编辑+终端；Claude Desktop 进登录页 | `395-electron-fork-forkpty-20261206` / `396-chromium-locale-fd-race-20261206` |

未在设备上复跑的项目继续写 UNVERIFIED；编译成功、驱动加载、element 注册都不会被当成功能
通过。完整结果见 [`docs/RESULTS.md`](docs/RESULTS.md)。

## 已知限制

- **不是安全沙箱。** 静态 ELF、raw syscall 和不经过 loader 的进程不受路径替换控制（静态 ELF 只有
  上面那条有限的环境路径转换）；不要把 Husk 用来隔离恶意代码。
- **Chromium 系跑在 `--no-sandbox` + `--disable-gpu` 下。** 本机内核没有 userns，`--no-sandbox`
  是硬性要求（由 `execpolicy` 在 `execve` 注入）；GPU 走软件光栅保底，网页视频 / WebGL / DRM
  仍不正常。
- **零拷贝要按链路分开说，不能一概而论。** WD 链路（推荐路径）是零回读：合成器在 guest 内
  直接画进 Android 侧 dmabuf，SurfaceFlinger 合成上屏。X11 过渡路径不是零拷贝：应用侧
  `AHardwareBuffer → SurfaceControl` 为零拷贝，但窗口内容进入 X server 要回读与拷贝，
  且 DRI3 在应用域没有可用 render node。
- **相机预览观感未定。** 0.0.39 把预览钉到 720p、AE 30fps、6 缓冲、只取最新帧，实测 28.93 fps；观感与高通端复测还没做。
- **VA-API 是部分通过，完整硬解矩阵未通。** 标准 VA-API 的 720p Constrained Baseline 已通过；1080p 与 High profile 在 12–25 帧后停摆，`vainfo` 可能在真机 SIGSEGV（evidence 367）。1080p60 播放可用仍指 libav 软解链（HuskWD 381/383），不能写成 VA-API 全通。
- **Adreno 桌面只有 WD 这条路能上屏。** 驱动链（KGSL → Turnip → Zink）在 Adreno 825 真机跑通，
  GL 4.6 / GLES 3.2、glxgears 607–997 FPS；桌面本身走 WD（合成器在 guest 内、输出直送 Surface
  的 dmabuf）已跑起来，真机验收动效流畅、应用秒开。**X11 那条路仍不通**：宿主 X server 拿不到
  DRM 渲染节点，DRI3 报 `Could not get DRI3 device`，mutter 无法把窗口合成进场景——X11 只作过渡。
- **平台覆盖有限。** 16/64 KiB 页真机、其他 Android 版本和厂商 SELinux/seccomp 策略仍未验证。
- **桌面依赖应用侧集成。** 合成器（GNOME 46 + mutter 的 WD 后端）在独立仓库 **HuskWD**，由宿主 App
  启动；Husk 运行资产本身不含 X server，也不含合成器。
- **两条 GPU 链共用同一套 WD 后端。** HuskWD 同一份代码按设备节点选链：`/dev/mali0` 走
  PanVK、`/dev/kgsl-3d0` 走 Turnip。两条链都在真机上跑过完整桌面（2400×1080 / 2362×1080）；
  差别只在 GPU profile，不在呈现链。

更完整的不工作项和原因见 [`docs/LIMITATIONS.md`](docs/LIMITATIONS.md)。

## 常见问题

**需要 root 或解锁 Bootloader 吗？** 不需要。Husk 运行在普通 `untrusted_app` 权限内。

**这是容器还是虚拟机？** 都不是。没有 namespace、cgroup、虚拟机或 syscall 跟踪器；guest 和
普通 Android 应用使用同一个内核。

**为什么路径密集任务快很多？** PRoot 每次路径 syscall 都要 `ptrace` 往返；Husk 只在装载时
改写 GOT，运行时不再为每条 syscall 加一层。

**为什么 `apt-get update` 只快约 1.1×？** 它主要受镜像、网络和 dpkg 自身工作限制，不是纯路径
查找负载。基准照实写。

**为什么顺序 I/O 没有明显提升？** 大块顺序读写主要由存储和内核决定，路径拦截不是瓶颈。

**能跑 Debian / Fedora / Alpine 吗？** 当前只完整验证 Ubuntu 24.04 / glibc 2.39。Alpine 使用
musl，是另一套装载和符号问题；换 rootfs 必须重新验证。

**为什么 rootfs 还要打补丁？** Android 环境有两个额外边界：libc 内部存在不经过 GOT 的路径
调用；rootfs 里的绝对符号链接会按 Android 根解析。安装器负责补齐这些边界。

**能在 Termux 里跑吗？** 不能，也不支持。Termux 的目录、依赖和应用私有路径模型不满足 Husk
的运行契约。

**为什么 README 里还有没勾的项？** 因为标准 VA-API 的 1080p/High profile、相机预览观感、LibreOffice 画布 GPU 加速
这几项确实还没到位；标准 VA-API 的 720p Constrained Baseline 已通过，但不能扩写成完整硬解矩阵。把没做到的写成做到了，只会让发布结果失真。

## 文档

| 文档 | 内容 |
|---|---|
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | loader、GOT、shim、exec 与已知缺口 |
| [`docs/RUNNING.md`](docs/RUNNING.md) | 安装、升级、会话契约与排障 |
| [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) | PRoot 对比、完整表格、机制与代价 |
| [`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md) | shell、工具链、系统服务和浏览器边界 |
| [`docs/design/hardware-interface-map.md`](docs/design/hardware-interface-map.md) | GPU、相机、音频、视频、传感器、定位等接口分类 |
| [`docs/STATUS.md`](docs/STATUS.md) | 当前设备与安装树状态 |
| [`docs/ENVIRONMENT-FAQ.md`](docs/ENVIRONMENT-FAQ.md) | **日常 bug 手册**：遇到什么 → 怎么修（改哪个文件/加什么开关/怎么确认） |
| [`docs/RESULTS.md`](docs/RESULTS.md) | 门禁矩阵和实测结果 |
| [`docs/LIMITATIONS.md`](docs/LIMITATIONS.md) | 已知限制与不能宣称的内容 |
| [`CHANGELOG.md`](CHANGELOG.md) | 版本变更与延期账 |
| [`ROADMAP.md`](ROADMAP.md) | 已交付范围与下一步 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 构建、测试、发布与提交规范 |
| [`SECURITY.md`](SECURITY.md) | 漏洞范围与私密上报方式 |

## 参与贡献

欢迎 issue 和 pull request。提交前先读 [`CONTRIBUTING.md`](CONTRIBUTING.md)，并运行与改动对应
的本地检查和设备门禁。任何性能结论都必须带 `docs/design/evidence/` 下的原始输出；不利数字
不能删除或改成推测值。

安全问题不要公开贴利用细节，按 [`SECURITY.md`](SECURITY.md) 私密上报。

## 许可

Apache License 2.0，见 [LICENSE](LICENSE)。第三方组件、glibc 构件与商标声明见
[NOTICE](NOTICE)。

## 致谢

Husk 的 path-shim 思路与早期验证受 [PRoot](https://proot-me.github.io/) 启发。两者实现不同：
PRoot 在运行时用 `ptrace` 逐条拦路径 syscall，Husk 在装载时改写 GOT —— 拦截本身是进程内
调用，不产生上下文切换。真机拆开量过：同一台机、同一个 guest 二进制，`stat` 单次
36.0 µs（旧 loader）→ 5.78 µs（20 个裸 syscall 号 + 三层路径缓存），系统调用 9 条 → 2 条；
原生 bionic 在同一台机上是 0.53–0.77 µs。基准与限制以
[`docs/BENCHMARKS.md`](docs/BENCHMARKS.md)、[`docs/RESULTS.md`](docs/RESULTS.md) 和
`docs/design/evidence/` 为准。
