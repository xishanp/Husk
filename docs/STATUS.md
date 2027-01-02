# 当前状态

最后核验：2027-01-02（CST）· 对应 `0.0.69`（CEF 结构识别只认独有的 `libcef.so` 并排除 Electron 的 `chrome-sandbox` / `resources/app.asar` / Chromium 名字，修 0.0.67 用共用 `icudtl.dat` / `snapshot_blob.bin` / `v8_context_snapshot.bin` 误判星火商城、写作等 Electron 应用导致漏注 `--disable-gpu` 等参数、窗口空白；loader sha256 `37dff008…`；0.0.68 `ppoll` 第 5 参数 sigsetsize 传 0 → 内核 EINVAL，Chromium/CEF zygote 直接 FATAL 退出，WPS 新建文档卡「加载中」；已改为 sigmask 非空时传 8，loader sha256 `114e743f…`；0.0.67 exec 库搜索路径修正：先追加目标 ELF 的 DT_RUNPATH 目录、再合并并去重 `/etc/ld.so.husk-path`，`NR_LIBRARY_PATH` 接近 4 KiB 时 gnome-software 也能找到私有库，`libgnomesoftware.so.20` 不再缺失；loader sha256 `bce71d72…`；0.0.65 静态 ELF 的 ptrace 路径翻译：`path-shim/src/trace.rs` 只跟进静态 ELF 进程子树，动态程序零 ptrace；覆盖 openat/openat2/stat/readlink/getcwd/rename/unlink/mkdir 等路径类系统调用，`NR_STATIC_TRACE=0` 可关；loader sha256 `22f0645d…`；0.0.64 VA-API profile 改为按设备 `MediaCodecList` 能力枚举，`va-driver` 读 `/run/husk/media-codecs.txt`，不支持时 `vaCreateConfig` 返回 `UNSUPPORTED_PROFILE` 回退软解；`video_client` / `video-bridge` 改 `codec=auto`；loader 与 0.0.63 相同；0.0.63 的假 netlink 输出 IPv4+IPv6 地址/路由与 `/proc/net/if_inet6`、`/proc/net/ipv6_route`；poll/ppoll 检测 network.conf 变化并推送默认路由变化，GLib `GNetworkMonitorNetlink` 切网后自动刷新；`LINUXHUB_CHROMIUM_GPU=1` 可关闭 `--disable-gpu` 注入，默认不变；0.0.62 的 loader RUNPATH/RPATH 解析继续保留）
参考设备（两条 GPU 链各自的参考机）：

- MediaTek：RMX3357 / MT6893 / Mali-G77 MC9 / Android 13 / kernel 4.19.191 / arm64 / 4 KiB 页
- MediaTek 用户实机/反馈：天玑 8200 / Mali-G610 / arch v10、天玑 8300 系 / Mali-G615 / arch v11、天玑 9000S / Mali-G710 / arch v10、天玑 9200 / Mali-G715 / arch v11、天玑 9500 / Mali v14 / arch v14、天玑 9500S / Mali-G925 / arch v13
- Qualcomm：OPPO PLE110 / SM8735 / Adreno 825 / Android 16（SDK 36）/ kernel 6.6.118 / arm64 / 4 KiB 页
运行域：`untrusted_app`，无 Root、无 Shizuku、未解锁 Bootloader、无硬件虚拟化
宿主 App：LinuxHub 2.0 的 Husk 运行时 `com.linuxhub.myth.husk`

本文只记录**当前代码和当前设备上已经复验过的状态**。历史版本变化见
[`CHANGELOG.md`](../CHANGELOG.md)，原始设备输出见 [`design/evidence/`](design/evidence/)。

## 1. 交付边界

Husk 是 Linux ARM64 用户态运行时，不是桌面发行版，也不是恶意代码安全沙箱。

- 交付资产是 loader、path-shim、glibc 补丁、rootfs 安装器、设备接口与 GPU 默认值。
- 资产必须放进 Android 应用私有目录，和 PRoot 一样由宿主 App 解压、安装并启动。
- App 或桌面环境负责窗口系统、输入注入和显示合成；Husk 的运行资产不包含 X server。
- 静态 ELF、raw syscall、不经过 loader 的进程不受 GOT 改写控制，不能用来隔离不可信代码。

loader 构建从输入 ELF 推导布局；noble/resolute 两份输入的字节复现见
[evidence 381](design/evidence/381-loader-layout.md)。默认交付基线仍为 Ubuntu 24.04，
该构建回归不代表 26.04 桌面树或天玑端的验收。

## 2. 最终安装树

当前最终树由 `release-tree-v2.tar.gz` 在空目录安装产生，并接入 App 的正式入口：

```text
files/rootfs-full -> release-tree-final/root
```

关键结果：

| 项目 | 结果 | 证据 |
|---|---|---|
| 安装器退出码 | `INSTALL_RC=0`（`--upgrade`，0.0.37 发行包） | 358 |
| Tree Integrity | `PASS=14 FAIL=0` | 358 |
| Gate A | `PASS=38 FAIL=0 SKIP=0` | 358 |
| A-hw | 最新 `PASS=15 FAIL=0`（权限侧 debug 变体，2026-11-28）；同一组用例在未授权宿主上仍是 `PASS=4 FAIL=11` —— 相机/麦克风/定位未授权、宿主未建 `/run/husk/*.sock`，不是硬件问题 | 367、358 |
| GPU loader defaults | `PASS=9 FAIL=0 SKIP=0` | 358 |
| readback 19 项 | `PASS=19 FAIL=0`；`READBACK_AUDIT PASS=6 FAIL=0` | 358 |
| ICD canonical | `PASS=15 FAIL=0`（`24-icd-canonical.sh`） | 358 |
| `--upgrade` 安装 | `RC=0`（两次），identity 六项一致 | 358 |
| `--fresh` 空目录安装 | `RC=0`（stock `ubuntu-base-24.04.3`，28 MB）；`TREE_INTEGRITY 10/4`、`Gate A 31/2/2`，失败项全是精简基础包缺 `locales`/`gdk-pixbuf`/`shared-mime-info` | 358、359 |
| `make test-device` | `UNIT_TESTS: PASS`；`01-functional-matrix` 31/0；`16-umount-legacy` 12/0 | 359 |
| dpkg 记录 | 807 个 installed 包 / 807 个 `.list` | 308 |
| locale | `LANG=zh_CN.UTF-8`，413 个 zh_CN `.mo` | 308 |

0.0.37 这一轮的树是发行包 `--upgrade` 装出来的
`files/linux/distributions/ubuntu-24.04/rootfs`，运行身份写在 `etc/husk/runtime-identity`
（version 0.0.37 / loader `67f543b9…` / PanVK `f73600da…`），门禁 A 38/0/0 全过。
0.0.38 起 A-hw 以 367 的 `15/0` 为准（权限侧 debug 变体：宿主把相机、麦克风、定位
授权齐并建好 `/run/husk/*.sock`）。358 那轮的 11 条失败全部落在“没有人授权 + 宿主没有
socket”两件事上，不是硬件坏了：
`RECORD_AUDIO`/`CAMERA`/`ACCESS_COARSE_LOCATION` 都是 `<absent>`，`/run/husk/` 下一次只有
`ipc/` 和 `mounts`。相机 V4L2/GStreamer fixture（不需要权限）是 `camera-fixture: PASS`。

## 3. Linux 用户态

| 能力 | 状态 | 说明 |
|---|---|---|
| aarch64 glibc 用户态 | 已验证 | glibc 2.39 参考树可启动 bash、coreutils、Python、GCC、make |
| ELF 装载与嵌套 `exec` | 已验证 | 动态解释器、shebang 和嵌套 exec 回到同一 loader |
| 路径语义 | 已验证 | 绝对路径落到 guest root；绝对符号链接由安装器改为相对链接 |
| PTY、信号、进程视图 | 已验证 | 门禁 A 覆盖身份、管道、子 shell、进程可见性和 SIGSYS |
| POSIX / SysV IPC | 已验证（0.0.48） | mqueue 与 SysV message queue 使用每队列锁和 mmap 共享状态，semaphore 使用每组锁和 `.husk-live`；`mq_notify`、timed I/O、`SEM_UNDO`、满队列阻塞、`IPC_SET` 与 dirty 自愈真机通过；`ipc-probe` 为 `mq 23/0`、`shm 13/0`、`sem-msg 39/0` |
| apt / dpkg | 已验证 | dpkg 记录完整；离线树没有 apt index，在线安装需先 `apt-get update` |
| 用户与组管理 | 已验证 | `husk-usermgr` / `husk-su` 替代不可用的发行版工具 |
| 会话服务监督 | 主机门禁通过；真机矩阵待补 | `husk-init` 支持依赖/就绪/健康探针、进程组回收、重启配额、日志轮转、单实例锁和状态快照；当前 ADB 已恢复，但 `12-supervisor.sh` 的 21 项矩阵尚未在设备上执行（evidence 399） |
| 中文默认值 | 已验证 | 未显式设置 locale 时默认 `zh_CN.UTF-8`；显式英文值保留 |
| GPU 默认值 | 已验证 | loader 从 `/etc/husk/gpu-env` 注入 ICD、Zink 和 GLES 设置；天玑 universal 新驱动默认，只有权威 `arch <= 9` 才走旧驱动；按芯片补丁走 `CHIP_PATCHES` |
| 桌面会话（WD） | 两芯片已验证 | GNOME 46 + mutter 以 WD 后端在两条参考机上跑桌面：Adreno 825 2362×1080、动效在 GPU 上；Mali-G77 2400×1080、60.69 fps、连续 30 分钟、Xwayland 与输入/剪贴板正常（HuskWD evidence 378–380）。见 §5.2b |
| 路径层缓存 | 已验证（0.0.40） | 三层（cwd / fd→路径 / 父目录 fd）+ 挂载表节流，位掩码 `NR_PERF_CACHE`；`stat` × 20,000 本机复测 23.63 → 13.39 µs（1.76×，RMX3357 出厂 loader）、22.73 → 15.67 µs（PLE110）；12-03 记的 5.1× 同机未复现。默认 0，宿主预热后发 7 |
| 路径层缓存第二轮 | 已验证（0.0.56，loader 级） | 去每条路径 `gettid`、热路径不 fstat、挂载表戳每 32 次一查、非创建 `open` 父目录缓存/单组件快路；RMX3357 `r2404` 同机 A/B `stat` 12.52→2.38 µs、`lstat` 12.48→2.35 µs、`open`+`close` 17.45→3.53 µs；通用回归与 88,068 项 C 探针全过。App 内真实桌面 / WPS / bun 随 V3 回归 |
| exec 热路径与加载器启动 | 已验证（0.0.57，loader 级；0.0.58 保留） | 目标 ELF 一次打开/一次探测复用给静态 ELF / 解释器 / Bun / Chromium；`nr_boot` 单次 `PT_DYNAMIC`、互置名表哈希化、GOT 页缓存、`AT_EXECFN`、环境表快照、`getcwd(2)`；RMX3357 `r2404` 同机 A/B `/bin/true` 单次 exec 4.36→2.98 ms（−31%，原生 2.00 ms）；路径层单次成本持平（0.0.58 实测 `stat` 2.51 µs、`open`+`close` 3.69 µs）；回归 `01-no-guard` 31/31、`04-path-reliability` 14/14、`03-containment` 0 逃逸、`25-self-exe-exec` 4/4 |
| 0.0.60 GPU 芯片补丁、rtnetlink 修正与系统集成兼容层 | 已验证（0.0.60，App 内真实桌面 / 真机 RMX3357） | `gpu-env` 新增 `adreno740` + Android 15+ 的 `FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1`；path-shim 的 rtnetlink `RTM_GETLINK` 对非 `lo` 且 UP + RUNNING 的接口补 `IFF_LOWER_UP`，Electron/Chromium `net.isOnline()` 不再恒 false（星火商城自动 `aptss ssupdate` 重建 `/var/lib/aptss/lists` 索引）；LinuxHub 随包安装 `pkexec` / `systemctl` / `loginctl` / `who` / `systemd-detect-virt` / `policy-rc.d` 用户态兼容壳，桥接 `/run/user/<uid>` 的 D-Bus path / wayland-0 / pulse，并在 guest 内以 fake root 启动 `polkitd`、确认 `org.freedesktop.PolicyKit1` owner。 |
| 0.0.62 `DT_RUNPATH` / `DT_RPATH` 解析进加载器 | 已验证（0.0.62，真机 RMX3357，无 `/etc/ld.so.husk-path`） | path-shim 在 `execve` 里读目标 ELF 的 `PT_DYNAMIC`（`DT_RUNPATH` 优先、`DT_RPATH` 次之），沿 `DT_NEEDED` 闭包递归（深度 ≤ 6、最多 96 个对象/48 个目录）收集声明的 guest 绝对目录，加 root 前缀后追加到加载器 `--library-path`；删掉索引、只给 `lib/aarch64-linux-gnu` + `usr/lib/aarch64-linux-gnu` 时 `gnome-software --version` → `gnome-software 46.0`、rc=0。已知限制：dlopen 的动态模块仍靠索引兜底（索引缺失只影响该模块） |
| 0.0.61 Deepin 包名兼容垫片 | 已验证（0.0.61，真机 RMX3357 / 容器内 dpkg） | 随 APK 安装空的 dpkg 虚拟包 `linuxhub-compat-deepin`：`Provides: libqt5qml-graphicaleffects`、`Depends: qml-module-qtgraphicaleffects`。星火商店里有道词典（`youdao-dict_6.0.0-0~deepin_arm64.deb`）原本因 Ubuntu 24.04 没有 `libqt5qml-graphicaleffects` 而 dry-run 失败；装上垫片后依赖链全部由 apt 解析、`dpkg` 状态 `install ok installed`。不改星火仓库与第三方 .deb |
| 0.0.59 系统监视器观测面 | 已验证（0.0.59，App 内真实桌面） | 补齐 `/proc/stat`、`/proc/vmstat`、`/proc/diskstats`、`/proc/net/dev`、`/sys/class/net/*/statistics`、`/etc/mtab` 与 `/proc/<pid>` 属主视图；gnome-system-monitor 的进程、CPU、内存、交换、网络、磁盘、文件系统页可出数 |
| 0.0.58 `SIGSYS` 修复（撤回 `openat2` 快路） | 已验证（0.0.58，App 内真实桌面） | 撤回 `/etc/husk/gpu-env`、`/run/husk/mounts` 的 `openat2(RESOLVE_IN_ROOT)` 快路（Android app 域 seccomp 下 `SIGSYS`：屏蔽信号线程被内核直接杀，退出码 159；handler 无条件 `pc+4` 跳过一条指令把 ROOTFD 关掉 → 全盘 `EBADF`、`/bin/sh` 126）；handler 只在 `pc` 指向 `svc #0` 时才 +4；真机装机后 `gvfs-udisks2-volume-monitor` rc=0、`gvfsd-trash` 存活、GNOME 稳定、点回收站/任务管理器正常；轮转基准（0.0.58 vs proot，3 轮中位数）`stat` 30.1×、`find /usr` 26.5×、`open`+`close` 21.7×、`tar` 16.0×、`git clone` 10.1×、`make -j4` 3.9×、fork+exec 3.9×、顺序写 1.1× |
| exec 策略注入 | 已验证（0.0.40） | `execpolicy.rs` 在 `execve` 注入沙箱 / Firefox 参数，按 `--type=` 判幂等；`env -i` 清空环境后子进程不再被 seccomp 打死 |
| Chromium 系 | 已验证（0.0.40，三条） | Chromium 150 headless 5/5 `RC=0` 且真窗口上屏、本地 JS/中文正常；VSCode 1.149 编辑+终端；Claude Desktop 18.35 进登录页。GPU 仍 `--disable-gpu` |

## 4. 硬件接口

分类口径只有四种：直连、中转、不需要、权限或厂商限制。逐项原始错误与理由见
[`design/hardware-interface-map.md`](design/hardware-interface-map.md)。

| 设备类 | 分类 | guest 接口 | 当前实测 |
|---|---|---|---|
| GPU | 直连 | Mali：`/dev/mali0` + PanVK；Adreno：`/dev/kgsl-3d0` + Turnip（源码构建） | Mali-G77 MC9 枚举、compute、离屏 graphics、EGL/GL 全过。Adreno 825：`zink Vulkan 1.4(Adreno (TM) 825 (MESA_TURNIP))`、GL 4.6 / GLES 3.2、glxgears 607–997 FPS、壁纸块状错色消失（evidence 371）；**客户窗口上屏已通**（WD 链路：合成器在 guest 内，直接画进 Android 侧 dmabuf，无回读，见 §5.2b）。X11 路径仍受宿主 DRI3 限制，但 X11 不是终态，只作过渡；天玑 9000S / G710 / v10、天玑 9200 / G715 / v11、天玑 9500 / Mali v14 / v14 已获短视频平台用户反馈确认可进 GNOME；天玑 9500S / G925 / v13 已通过 universal PanVK 用户实机确认进入 GNOME |
| 相机 | 中转 | V4L2 `/dev/videoN` facade | 2026-11-27 复验：A-hw 14/0；前后摄各 3 帧 1280×720 NV12；V4L2/GStreamer fixture 两档通过；crop/selection 与 monotonic PTS 已验；DMABUF、通用 controls、非整帧裁剪未支持 |
| 音频 | 中转 | PulseAudio → Rust relay → AAudio | 输出与采集真实 PCM；采集探针 196,608 bytes、`peak=285` |
| 视频解码 | 中转 | VA-API → bridge → MediaCodec | 标准 VA-API 路径（gst-vaapi/`vaapih264dec`）720p 全片 PASS，1080p 与 High profile 在 12–25 帧后停摆 **FAIL**（evidence `367-video-va-ab-20261128`） |
| 传感器 | 中转 | IIO sysfs 影子树 ← `ASensorManager_*` | 加速度、磁力、陀螺仪、环境光、距离五类可读；`iio-sensor-proxy` 已发布 `net.hadess.SensorProxy`，三项 Claim 与 `monitor-sensor` 真机通过（evidence 322） |
| 定位 | 中转（仅 last-known） | gpsd JSON → `/run/husk/gps.sock` ← `LocationManager.getLastKnownLocation()` | `VERSION` / `DEVICES` / `WATCH` / `POLL` / `TPV` 真机通过；撤权后缓存 FIX 清空且只回 `mode=1`；持续定位、后台定位、GNSS 原始测量 UNVERIFIED（evidence 323） |
| 显示 | 应用侧中转 | AHB → dma-buf → SurfaceControl | 3-buffer ring 与真实 `SYNC_FD` 跑到 10,000 帧；只覆盖应用侧接管段 |
| 输入 | 窗口层 | Android MotionEvent/KeyEvent → `input.sock` evdev 流 → mutter `RemoteDesktop` | bridge 已实现；WD 桌面输入/剪贴板已实机通过（evidence 98、HuskWD 378–380） |
| USB / 蓝牙 | 权限或厂商限制 | 宿主侧权限与回调 | 当前只支持明确的功能子集，完整链路未验收 |
| NFC / 指纹 | 不需要 | 无标准 POSIX 等价接口 | 不应为 Linux 用户态伪造 |

“直连”只用于 GPU。相机、音频、视频、传感器和定位都是明确的中转；不能写成“全部直连”。

## 5. GPU

### 5.1 Mali / kbase（MediaTek）

参考机上的 Mali/kbase 路径已经可用：

```text
plain renderer: zink Vulkan 1.3(Mali-G77 MC9 (MESA_PANVK))
NR_GPU_DEFAULT_OFF=1 -> llvmpipe
HUSK_GPU=llvmpipe -> llvmpipe
GPU_LOADER_DEFAULTS PASS=9 FAIL=0 SKIP=0
```

`glxinfo -B` 走 zink→PanVK 现在 **271–289 ms**（0.0.37 之前恒定 4275 ms）。差别来自随包 PanVK 的
kbase「2 秒热身」补丁：上游快照每建一次 context 就 `nanosleep(2s)`，一个进程建两次就白等 4 秒
（evidence 357）。补丁只清零 `.rodata` `0x53a570` 的 16 字节 timespec，渲染语义不变，
`HUSK_PANVK_KEEP_WARMUP=1` 可回退。

同一份 `gl-probe` 的重负载结果：

| 负载 | GPU | llvmpipe | 结果 |
|---|---:|---:|---|
| 2400×1080，每像素 48 次 `sin`，2 遍 | 23.8 ms/帧（41.9 fps） | 266.7 ms/帧（3.7 fps） | GPU 快 11.2× |
| 1280×720，同一负载 | 14.9 ms/帧（67.1 fps） | 101.9 ms/帧（9.8 fps） | GPU 快 6.8× |

新一代 Mali 的资产与实机口径：

- `vendor/panvk/zenithblue-26.3.1-universal/`：Mesa 26.3.1 universal，覆盖 arch v6–v14，
  含 `G925-Immortalis`、SPIRV-Tools、Wayland 1.24、libxcb DRI3/Present 依赖闭包。
- `tools/husk-gpu-probe/`：通过 kbase `RAW_GPU_ID` 得到权威 arch；Vulkan `deviceName` 只作诊断。
- 天玑 Mali-G77 MC9（v9）、天玑 8200（G610 / v10）、天玑 8300 系（G615 / v11）、V12 整档（G720 MC12，含天玑 9300 / 9300+ / 9400E）
  与 V13 整档（G925 MC12，含天玑 9400 / 9500S）已由用户侧实机确认可用；天玑 9000S（G710 / v10）、天玑 9200（G715 / v11）与天玑 9500（Mali v14 / v14）已获短视频平台用户反馈确认可用。9500S PanProbe 为 `41 pass / 0 fail`。
- 上述支持结论均已由用户实机端到端验收确认；逐档矩阵见 [`gpu-compat-matrix.md`](gpu-compat-matrix.md)，证据见
  [`design/evidence/398`](design/evidence/398-dimensity-universal-panvk-20261214.md)。

### 5.2 Adreno / KGSL（Qualcomm，Turnip 源码构建）

驱动不再是发行版预编译 freedreno，而是我们自己的源码构建：

```text
源码      Mesa 27.0.0-devel（快照 d211037c），src/freedreno/vulkan
驱动      usr/lib/aarch64-linux-gnu/libvulkan_freedreno_husk.so
SHA-256   35577a1a08ddbad0fada23e2aae3a1ad7b6a0c6b1c45e470b7eb9dab89ad75f5（11487376 B）
ICD       /usr/share/vulkan/icd.d/husk_turnip_guest.json
配方      tools/build/build-turnip.sh；PROVENANCE 见 vendor/turnip/d211037c-adreno-825/
```

真机（OPPO PLE110 / Adreno 825 / Android 16）结果：

```text
glxinfo -B   direct rendering: Yes
             Device: zink Vulkan 1.4(Adreno (TM) 825 (MESA_TURNIP)) (0x44030000)
             Version: 27.0.0 | GL 4.6 | GLES 3.2
glxgears     328×366，vblank off：607 / 997 / 940 FPS
maps         gnome-shell 有 7 段 libvulkan_freedreno_husk.so
device test  tools/device-tests/29-turnip-kgsl.sh：PASS=11 FAIL=0
```

- 壁纸块状错色（evidence 370 的洋红竖列）**已消失**，GNOME 不再退出 139。
- 两个构建缺陷已修并写成门禁：漏 `-Dfreedreno-kmds=kgsl` 会 0 设备 → 139（H64），
  漏 `-Dplatforms=x11` 会表面创建 `pc=0` 段错误（H65）；`audit-turnip-bundle.sh` 直接断言这两个特征串。
- **X11 过渡链路的客户窗口内容上屏为历史 FAIL**（正式 WD 链路已通过，见 §5.2b）：窗口都 `Viewable`，但 `XGetImage(root)` 里没有它们的像素；
  `MESA-EGL: warning: DRI3 error: Could not get DRI3 device`。app 进程只有 `/dev/kgsl-3d0`，
  没有 `/dev/dri/*`；guest 的 `/dev/dri/renderD128` 是 shim 假节点且只实现 `DRM_IOCTL_VERSION`。
  这是**宿主侧阻塞**，已记 LEDGER §21。
- 长稳 soak 因用户中止设备测试未跑，状态 **NOT VERIFIED**。

### 5.3 边界

- `PANVK_DXVK_COMPAT=1` 的 geometry shader 崩溃是已知支持边界，默认值规避不等于修复。
- GLES 3.2 依赖 `MESA_GLES_VERSION_OVERRIDE`，真实应用未完整验证。
- 窗口内容进入宿主 X server 仍是回读 + SHM 拷贝；DRI3 在当前应用权限布局下不可达。
- Adreno 的原生 freedreno（不经 Zink）仍会出块状错色，所以高通链固定 `GALLIUM_DRIVER=zink`；
  原生路径只作回退，不作为默认。

### 5.2b 上屏（WD / Wayland，取代 X11）

X11 路径上 Adreno 卡在宿主 DRI3（合成器在宿主侧，拿不到 DRM 渲染节点）。终态改为 **WD**：
合成器留在 guest 内（mutter + 自研 WD 后端），把每帧直接画进 Android 侧 Surface 的 dmabuf，
SurfaceFlinger 合成上屏，中间没有回读、没有 SHM 拷贝。

| 项 | 结果 |
|---|---|
| 协议与后端 | 在 **HuskWD** 仓库（GPL-3.0）；同一份后端按设备节点选链（`/dev/mali0`→PanVK、`/dev/kgsl-3d0`→Turnip），本仓库只留 GPU 驱动侧 |
| 参考机 | 高通 OPPO PLE110 / SM8735 / Adreno 825 / Android 16 / 2362×1080；天玑 RMX3357 / MT6893 / Mali-G77 MC9 / Android 13 / 2400×1080 |
| 驱动链 | 源码构建 Turnip（evidence 371）+ zink；A825 按芯片补丁 `TU_DEBUG=sysmem`（evidence 376） |
| 上屏 | 2362×1080 桌面完整上屏，dock/顶栏正常，动效运行在 GPU 上，不回落软件渲染 |
| 验收 | **2026-11-29 真机验收：动效流畅、应用秒开**（用户结论，非本仓库仪表测量） |
| 天玑侧 | 首帧上屏、Xwayland 与鼠标点击、剪贴板双向、连续 30 分钟 60.69 fps（HuskWD evidence 378–380） |
| 未验 | Adreno 长稳 soak、其他 Adreno 型号、两条链的交叉机型 |

## 6. 与 PRoot 的现场对比

2026-11-27 在同一台设备、同一份测试负载上做了一次单次采样：

| 工作量 | Husk | PRoot | 结果 |
|---|---:|---:|---|
| `stat` × 20 000 | 741.2 ms | 2,338.7 ms | Husk 快 3.16× |
| `open` + `close` × 20 000 | 980.9 ms | 5,676.3 ms | Husk 快 5.79× |
| shell 循环 × 1,000 | 18.2 ms | 51.5 ms | Husk 快 2.84× |
| `/bin/true` × 50 | 708.5 ms | 323.6 ms | **Husk 慢 2.19×** |
| 桌面冷启动（点按钮 → `SurfaceView`） | 11.13 s（3 次中位） | 9.79 s（3 次中位） | **Husk 慢 1.14×** |

短进程启动是 Husk 当前真实代价：每次都要重新装载并完成 GOT 改写。历史 5 轮轮转数据与完整
方法见 [`BENCHMARKS.md`](BENCHMARKS.md)，原始输出见 evidence 311。

## 7. 显示宿主边界

当前 Husk 运行资产没有 `Xorg`、`Xvfb` 或应用内 X server：

```text
ls: files/rootfs-full/usr/bin/Xvfb: No such file or directory
ls: files/rootfs-full/usr/bin/Xorg: No such file or directory
ls: files/rootfs-full/usr/lib/xorg/Xorg: No such file or directory
```

因此：

- Linux 用户态、设备桥和 GPU 默认值可以独立验收。
- 桌面由应用侧集成：合成器（GNOME 46 + mutter 的 WD 后端）**已作为独立仓库 HuskWD 发布**，
  由宿主 App 启动并把输出送进 Surface；Husk 运行资产本身不带 X server，也不带桌面合成器。
- 呈现链路已定为 Wayland(WD)：合成器在 guest 内，Android 侧只做 dmabuf 上屏。**两端都已真机
  跑通**（§5.2b）：高通 2362×1080、天玑 2400×1080，差别只在 GPU profile，不在呈现链。
  X11 只作过渡，其宿主 DRI3 限制不再阻塞终态。
- 不使用其他 App 或旧 PRoot 树的 X socket 冒充 Husk 的结果。

## 8. UNKNOWN / UNVERIFIED

- 16 KiB / 64 KiB 页真机；当前只有 QEMU 证据。
- 天玑 v6/v7 Helio 桌面链尚无成功实测样本；天玑 9000S（G710 / v10）、9200（G715 / v11）、9500（Mali v14 / v14）已有短视频平台用户反馈跑通，但原始六台阶日志未归档。
- Adreno 经 **X11** 上屏（宿主 DRI3 不可用；WD 路径已绕过，不再是终态问题）、Adreno 长稳 soak、
  其他 Android 版本、其他厂商 seccomp/SELinux 策略。
- 持续定位、后台定位、GNSS 原始测量；USB、蓝牙的完整链路。
- 相机 DMABUF、通用 V4L2 controls、非整帧裁剪、真实 Camera2 的 GStreamer PTS、跨进程假 fd。
- 窗口内容到 X server 的零拷贝（**仅 X11 过渡路径**；WD 链路无回读）。
- WD 的实现细节、验收与缺陷见 HuskWD 仓库（本仓库不重复记）；两端共用同一套协议与后端。
- 超过 300 秒的负载型 soak；现有 30 分钟为空载，GPU 有 300 秒四路并发探针。
- 0.0.58 loader 已在 App 内验真实桌面（GNOME 稳定、gvfs/udisks/回收站正常、任务管理器可开）；WPS / bun 的 App 内端到端复测还没做（loader 级 0.0.57 已验）。
- 「预热后全部打开三层缓存」的冷启动 139 只在两条参考机上验过（各 3 次）；其他机型的
  seccomp 策略不同，按 UNKNOWN 处理。

## 9. 发布门禁

发布前必须同时满足：

```sh
make check
DEV=<serial> sh tools/device-tests/20-tree-integrity.sh
DEV=<serial> sh tools/device-tests/14-gate-a-acceptance.sh
DEV=<serial> sh tools/device-tests/17-gate-a-hw.sh
DEV=<serial> sh tools/device-tests/18-gpu-loader-defaults.sh
```

并保证 `VERSION`、`CHANGELOG.md`、APK `versionName/versionCode`、annotated tag、Release 标题、
资产名、`SHA256SUMS` 与 release audit 全部一致。编译成功或单元测试通过不能替代上述真机门禁。
