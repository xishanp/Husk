# 实测结果

设备：天玑 RMX3357 / MT6893 / Mali-G77 MC9 / Android 13 / kernel 4.19.191 / 4 KiB 页；
高通 OPPO PLE110 / SM8735 / Adreno 825 / Android 16 / kernel 6.6.118 / 4 KiB 页。
两台都在 `untrusted_app` 下跑。历史型号只是参考环境，不是产品绑定。

本文只列设备上实际跑出来的结果。未验证的写在末尾，不把编译成功或旧证据当成本轮通过。

## 0. 0.0.38 真机验收（2026-11-29，高通 OPPO PLE110）

门禁矩阵仍是 `0.0.37` 那一轮（见 §0.1），本版新增的是桌面与输入的真机结论：

| 项 | 结果 |
|---|---|
| WD 桌面 | 2362×1080 完整上屏，无闪屏，无左边缘脏柱；动效走 GPU，应用秒开 |
| 输入 | 鼠标全套、键盘、直接触摸、双指三指上滑、剪贴板双向、软键盘文字，全部真机验收 |
| Xwayland | `X0`/`X1` socket 建出，`X Wayland crashed` 计数 0，xterm 正常显示并可交互 |
| 长稳 | 会话连续跑 30 分钟以上无崩、无闪屏、输入正常（观察口径，未做脚本化采样） |
| 未跑 | 门禁 A 在 0.0.38 树上未重跑；20 次循环只跑到 10 次；相机预览与 VA-API 1080p 仍 FAIL |

## 0.1. 0.0.37 门禁矩阵（2026-11-27 夜）

树：发行包 `--upgrade` 装出的 `files/linux/distributions/ubuntu-24.04/rootfs`，
运行身份 `version=0.0.37 / loader 67f543b9… / PanVK f73600da…`。

| 门禁 | 结果 |
|---|---|
| `make check` / `make test` | EXIT=0 / EXIT=0 |
| `20-tree-integrity.sh` | `PASS=14 FAIL=0` |
| `14-gate-a-acceptance.sh` | `PASS=38 FAIL=0 SKIP=0` |
| `15-gpu-global-audit.sh` | `PASS=3 FAIL=0 SKIP=0` |
| `18-gpu-loader-defaults.sh` | `PASS=9 FAIL=0 SKIP=0` |
| `19-readback-suite.sh` | `PASS=19 FAIL=0`；`READBACK_AUDIT PASS=6 FAIL=0` |
| `24-icd-canonical.sh` | `PASS=15 FAIL=0` |
| `21-gpu-soak-audit.sh`（4×300 s） | `PASS=19 FAIL=0`；四路 582 fps、errors=0、RSS 有界 |
| `run-camera-fixture.sh` | `PASS`（raw + GStreamer，640×480 与 1280×720） |
| `17-gate-a-hw.sh` | `PASS=4 FAIL=11` —— **外部阻塞**（未授权 + 宿主无 socket） |
| `make audio-audit` | `PASS=1 FAIL=3` —— 同一外部阻塞 |
| `--upgrade` 安装（最终产物 `e6d4e2c3…`） | `RC=0`，identity 六项逐项复核 |
| `make test-device` | `UNIT_TESTS: PASS`（gpu_env 6、nr_tools 7、runtime_core 0） |
| `01-functional-matrix.sh`（无会话态） | `#checks=31 fail=0` |
| `16-umount-legacy.sh` | `PASS=12 FAIL=0` |
| 干净装（stock `ubuntu-base-24.04.3` 28 MB） | `RC=0`、`bash -l` 正常；`TREE_INTEGRITY 10/4`、`Gate A 31/2/2`，4+2 条全部是精简基础包缺 `locales`/`gdk-pixbuf`/`shared-mime-info`（安装器已逐条打印原因） |
| Overview 黑色三角（10 次开关） | **未复现**：缩略图右上角近黑像素占比 0.0000，与桌面亮度均值 61.5 vs 58.4（evidence 359） |
| 应用盘缩略图黑楔子（用户指的现场） | **已修（源码级，驱动通用）**：根因是 PanVK `vkCmdBlitImage` 缩放路径的第二个三角形在 Mali v9 上被画歪；`vk_meta` 改单三角形 + 精确 scissor 后重建驱动（`.so` `5e063247…`）。现场近黑 **0.1490 → 0.0000**，`gl-probe scale-wedge` 各尺寸 `dark_cells` 全 0（evidence 365 / H57） |
| 硬件 vs llvmpipe 对照 | **外部阻塞**：宿主每次起桌面重写 `/etc/profile.d/doro-gpu.sh` 并按 `/etc/doro-gpu-mode` 钉 `frist370_execva`，树里的 gpu-env 对桌面无效（evidence 361 §8 / H50） |
| 桌面点击（`adb input tap`） | **外部阻塞**：事件不进宿主窗口；guest 内 `xdotool` 的键盘/指针路径正常（evidence 359） |
| `--fresh` 空目录安装（33 MB 精简 tarball） | `RC=0`、`bash -l` 正常；`TREE_INTEGRITY 12/2`（精简树无 gdk-pixbuf/mime 工具） |
| 完整 Ubuntu 基础包干净装 | **UNVERIFIED** —— 设备上没有 4.3 GB 基础包 |

冷启动（点“打开桌面”→ `SurfaceView`）：**11.48 / 11.13 / 11.51 s**（中位 11.13），
同机 PRoot 9.79 s。`glxinfo -B`：**271–289 ms**（0.0.37 之前 4275 ms）。
全部原始输出见 evidence 358；PanVK 2 秒热身补丁本身见 evidence 357。

## 0.2. 0.0.39 真机验收（2026-12-01）

本版主线是把两处「一直静默失效」的运行时行为修掉，再让两端桌面各自跑完验收。
除特别标注外，下列结果都在天玑 RMX3357（Mali-G77 MC9 / Android 13）上跑出；高通行标注。

| 项 | 结果 | 证据 |
|---|---|---|
| 门禁 A（0.0.39 树） | `PASS=38 FAIL=0 SKIP=0` | `14-gate-a-acceptance.sh`，2026-12-01 |
| 重复启动 | 20/20，每轮 11–13 s 起到 `gnome-shell`，force-stop 后残留 0，无 safe 标记 | 同上 |
| 加载器读 guest 的 `ld.so.cache` | 只经缓存可见的 `libctest.so` 在 `/` 与 `/tmp` 都能 `dlopen`（`hello ct=7` / `dlopen ct=7`），缓存 1153 条 | `389-loader-ld-so-cache-20261201` |
| `realpath` / `dladdr` | 软链照解，`dladdr` 交出规范化 guest 路径；`interposed` 214→216 | `390-dladdr-realpath-libreoffice-20261201` |
| LibreOffice 24.2 | `soffice --version` 出 `24.2.7.2`，Writer 在 WD 会话开窗、GUI 正常 | 同上 |
| LibreOffice 画布 GPU | **未达成**：画布走 Skia raster，进程内无 `libvulkan`；`main.xcd` 的 Skia schema 没有 Vulkan 项，强行 `SAL_FORCESKIA`+`SV_APP_SKIA_VULKAN` 也不加载 libvulkan | `391-comm-and-lo-canvas-20261201` §2 |
| guest 进程 comm | `/proc/<pid>/comm` = `gnome-shell` / `dbus-daemon`，`pgrep -x gnome-shell` 命中；原「全是 libld.so」是探针错判 | `391-comm-and-lo-canvas-20261201` §1 |
| 天玑 WD 桌面上屏 | 2400×1080 完整上屏，60.69 fps，连续 30 分钟；Xwayland、鼠标点击、剪贴板双向 | HuskWD evidence 378–380 |
| 桌面音频双向 | guest 图里有 `Anland remote speaker`/`microphone`，`pw-top` R 2052 帧 quantum、ERR 0，麦克风回环 peak 413 | HuskWD evidence 385 |
| 音视频同步 | 端到端 ~107 ms（原 ~192 ms），全程无累积漂移；残留 90 ms 是 HAL 地板 | HuskWD evidence 386 |
| 浏览器内视频 | Firefox 161 上 H.264 与 VP9 都出画 | HuskWD 384 / Linuxhub 388 |
| 视频播放（软解） | 1080p60 连播三遍不黑屏、无残影 | HuskWD 381 / 383 |
| 相机桌面预览 | 720p 上限 + AE 30fps + 6 缓冲 + 只取最新帧，实测 28.93 fps；观感未复测 | 总账 H60（2026-11-30） |
| VA 资产入库 | `husk_drv_video.so` / `libva_node_shim.so` / `libgstvaapi.so` / `vainfo` 随包，安装幂等（`va installed=2`）；`vainfo` 仍 SIGSEGV | 总账 H62 |

## 0.3. 0.0.40 真机验收（2026-12-06）

本版主线是把进程间的约定从壳脚本搬进加载器。除特别标注外都跑在天玑 RMX3357（Mali-G77 MC9 /
Android 13）上，高通侧另标。

| 项 | 结果 | 证据 |
|---|---|---|
| 路径缓存三层（RMX3357，2026-12-06 复测） | 同机同法 3 轮取最小，出厂 loader `553be72a…`：`0`→**23.63 µs**、`7`→**13.39 µs（1.76×）**；单开任一层即到顶（28.84 / 15.76 / 15.63 / 16.46 / 15.99）。12-03 记的 19.13 → 3.77 µs（5.1×）**本轮未复现**，原因待查 | 真机，`docs/BENCHMARKS.md` 本机复测节 + 总账 §49 |
| 路径缓存三层（PLE110） | 全新容器只改位掩码：`0`→22.73、`1`→15.94、`2`→15.77、`4`→16.20、`7`→15.67 µs（**1.45×**）；浅路径 12.16、深路径 15.56、`getpid` 0.19 | 2026-12-06 复测，`docs/BENCHMARKS.md` |
| 冷启动 139 | 全新初始化后连续 3 次冷启动：**14 s / 13 s / 14 s**，`gnome-shell` 2/3/2 个，0 次 139；截屏正常（GNOME 46、中文、Dock、桌面图标）。会话内 `NR_PERF_CACHE=7` 且无调试覆盖文件，走预热路径 | 真机 RMX3357；总账 §49 |
| `/sdcard` 的 `..` 与 `mkdir -p` | 树内折叠后放行、折出界仍拒绝；`mkdir -p` 真的建出目录，`cd ..` 与 `realpath` 正常 | `fe26a42` + 真机 |
| `env -i` 清空环境 | 子进程不再被 Android seccomp 打死；`env -i NR_ROOTFS=… /bin/sh` 与整条 `env -i` 路径都活 | `17f1ba8` |
| exec 策略统一 | 命令未手写 `--no-sandbox`，真机 cmdline 自动出现 `--no-sandbox --ozone-platform=wayland --disable-gpu` | `396-chromium-locale-fd-race-20261206` |
| Chromium 150 | headless 5/5 `RC=0`，输出空 `<html>`；真窗口上屏；`file://` 页面 JS 改标题为 `Chromium JS OK 中文` | 同上 |
| VSCode 1.149 / Claude Desktop 18.35 | 编辑保存 + 集成终端通过；Claude Desktop 进 `Claude for Linux` / `Get started` | `395-electron-fork-forkpty-20261206` |
| 仍未验 | 真实网络网页、登录态、多标签、renderer/network 长稳、输入法/剪贴板/文件选择器 | — |

**不并入这张表的**：门禁 A 的 38/38 是 `0.0.39` 树的结果（§0.2），0.0.40 没有重跑整套门禁，
只跑了上表这几条线，不要把 38/38 记到 0.0.40 头上。

## 0.4. 0.0.41 验收（2026-12-13）

本版**没有重跑整套门禁 A**；下面这两条是在同一台机、同一个容器、同一个 loader 上做的定点测量。

| 项目 | 结果 | 证据 |
|---|---|---|
| 挂载表按表文件戳刷新（`NR_PERF_CACHE=7`） | `os.stat × 20000`：缓存开 `p50=6.8µs / p99=46.2µs / over1ms=0`；缓存关 `p50=35.7µs / p99=79.3µs / over1ms=2` | 总账 §117，真机 `UKHMMB8PYTGECMNV` |
| `openat2` 模拟（修 tar 嵌套解包 139） | 加载器补 `openat2` 入口，`resolve` 位未逐位实现；构建 1,398,336 B | 总账 §94 |

**交付状态（2026-12-13 夜更新）**：

1. 上面那一行是**树里编出来的 KDE 线 loader**（`f029a47b…`，1,398,336 B），后来被
   `91711f0b…`（1,398,272 B，多了 `syscall(437)` 分发）取代；两个包都已重打重发。
2. GNOME 壳 `Myth-Hades` 203 的 12-13 夜版**已经换上 `91711f0b…`**（包内资产 +
   `LOADER_SHA256` 同步，覆盖安装自愈），22:04 桌面出画 —— 证据 397。当前现役 GNOME 壳已到
   当前宿主壳（Husk 0.0.58），随包 loader 为 `67755371…`，1,529,344 B。
3. 之前记的「壳里是 `5818d8c1…`、不算交付」已作废。仍然 UNVERIFIED 的是这两条修复的
   **功能复测**（tar 嵌套解包 139）与真机页大小（16K/64K）。

## 0.4c. 0.0.58 验收（2026-12-31）

本版只修 0.0.57 引入的 `SIGSYS` 故障（撤回 `openat2(RESOLVE_IN_ROOT)` 快路、修 `SIGSYS` handler
的 `pc+4` 假设），0.0.57 的 exec 热路径与加载器启动优化原样保留。同一台机
（`UKHMMB8PYTGECMNV`，RMX3357 / Android 13 / MT6893）、loader `libld-0.0.58.so`
（sha256 `67755371a14ec4cce41346f6b381debf16084a2cf3b5ee2efc2fd49500db8aaa`，1,529,344 B）。

| 项目 | 结果 | 证据 |
|---|---|---|
| 0.0.57 故障复现 | GNOME 退出码 159「撞到 app seccomp (SIGSYS, Bad system call)」；点回收站 → `gvfs-udisks2-volume-monitor` 被杀（`UDisks2VolumeMonitor received signal 31`） | 真机 logcat / 截图，2026-12-31 晚 |
| 0.0.58 装机后真实桌面 | `gvfs-udisks2-volume-monitor` rc=0；`gvfsd-trash` / `gvfs-udisks2-volume-monitor` 存活；GNOME 会话稳定；点回收站、任务管理器、桌面正常；`UDisks2VolumeMonitor received signal 31` 与 `Impossible to monitor trash` 不再出现 | 真机 adb 会话，2026-12-31 21:11 装机 |
| loader 级单次路径成本 | `stat` 2.51 µs、`lstat` 2.50 µs、`open`+`close` 3.69 µs、`stat` 不存在 8.53 µs、`getpid` 0.21 µs（与 0.0.56 / 0.0.57 持平） | `bench-loader-path-20261231-2121-il.log` |
| 轮转基准（3 运行器 × 3 轮，21:13–21:21，单轮） | `stat` × 20,000 30.1×、`open`+`close` 21.7×、`find /usr` 26.5×、`tar` 16.0×、`grep -r` 11.9×、`git clone` 10.1×、`make -j4` 3.9×、fork+exec 3.9×、顺序写 1.1× | `bench-{husk58,proot,proot-distro}-20261231-2113-il.log`，`docs/BENCHMARKS.md` |

口径：`apt-get update` 热 6,332 ms 对 proot 6,527 ms（1.0×，husk58 第 1 轮 22,985 ms 离群，
取 3 轮中位数）；husk58 第 1 轮 `find` / `tar` / `grep` / `git clone` 等也有一次尖峰，同样取中位数。
**App 内 WPS / bun 的端到端复测本轮未做**；App 内真实桌面（GNOME / gvfs / 回收站）已验证。

## 0.4b. 0.0.57 验收（2026-12-31）

本版**没有重跑整套门禁 A**；下面是同一台机（`UKHMMB8PYTGECMNV`，RMX3357 / Android 13 / MT6893）、
同一个测试 rootfs（`r2404`）、loader 级（`libld-0.0.57.so`，sha256
`f39c4e848783099f47613871fdfa373414558727157e42638e24bb4ce0bfc76b`，1,529,344 B）的实测。

| 项目 | 结果 | 证据 |
|---|---|---|
| loader 级回归 | `01-no-guard` 31/31、`04-path-reliability` 14/14（2 SKIP：探针未装）、`03-containment` 0 逃逸、`25-self-exe-exec` 4/4；comm/sys.executable//proc/self/exe/shebang/bun 1.5.0/env -i 通过；cwd 15 项与 0.0.56 一致 | `bench-20261231-v57-regression.log` |
| exec A/B（`/usr/bin/true` ×50 ×6 轮） | 0.0.56 4.36 ms/次 → 0.0.57 2.98 ms/次（−31%）；原生 ld.so 2.00 ms/次 | `bench-20261231-v57-exec-ab.log` |
| loader 级单次路径成本 | `stat` 2.56 µs、`lstat` 2.46 µs、`open`+`close` 3.79 µs、`stat` 不存在 8.48 µs（与 0.0.56 持平） | `bench-loader-path-20261231-1824-il.log` |
| 轮转基准（3 运行器 × 3 轮，18:26，18:16 复跑一致） | `stat` × 20,000 27.2×、`open`+`close` 17.6×、`find /usr` 21.6×、`tar` 18.7×、`git clone` 9.4×、`make -j4` 3.6×、fork+exec 3.1×、顺序写 1.0× | `bench-{husk57,proot,proot-distro}-20261231-1826-il.log`，`docs/BENCHMARKS.md` |

口径：**App 内真实桌面 / WPS / bun 的端到端回归本轮未做**（设备上现役 App 的随包 loader 仍是
旧版，替换需随 LinuxHub 应用发布）；以上全部是 loader 级真机验证。

## 0.5. 天玑 universal PanVK 与用户实机（2026-12-14）

| 项目 | 结果 | 证据 |
|---|---|---|
| universal 驱动归档 | Mesa 26.3.1，覆盖 arch v6–v14；解压后 SHA-256 `063bcf0c…d0db6` | 398 |
| kbase 权威探针 | `RAW_GPU_ID → pan_arch()`；预编译 ELF SHA-256 `09582125…4086c9` | 398 |
| RMX3357 / Mali-G77 / v9 | `source=kbase authority=authoritative_arch`，旧驱动分支，GNOME 上屏 | 原有真机 + 397 |
| 天玑 8200 / Mali-G610 / v10 | USER_STATED：用户实机确认“完美运行” | 398 |
| 天玑 8300 系 / Mali-G615 / v11 | USER_STATED：已实机跑通 | 398 + 2026-12-14 用户反馈 |
| V12 整档 / Mali-G720 MC12 | USER_STATED：用户确认天玑 9300 / 9300+ / 9400E 整档可用；早期 139 / 白横线不再阻塞 | 398 + 2026-12-14 用户反馈 |
| V13 整档 / Mali-G925 MC12 | USER_STATED：用户确认天玑 9400 / 9500S 整档可用；9500S PanProbe `41 pass / 0 fail` | 398 + 2026-12-14 用户反馈 |

用户侧“整档可用”是端到端验收结论，支持状态已确认；原始六台阶日志作为工程取证单独记录，未归档不写成未通过。

## 1. 最终发行树

| 项目 | 结果 | 证据 |
|---|---|---|
| 空目录安装 | `INSTALL_RC=0` | 308 |
| Tree Integrity | `PASS=23 FAIL=0`（旧树）→ 0.0.37 树 `PASS=14 FAIL=0` | 308、310、358 |
| Gate A | `PASS=34 FAIL=0 SKIP=1`（旧树）→ 0.0.37 树 `PASS=38 FAIL=0 SKIP=0` | 310、358 |
| A-hw | `PASS=15 FAIL=0`（2026-11-28，权限侧 debug 变体，最新正式验收）→ `PASS=14 FAIL=0`（2026-11-27 白天，普通用户授权路径）→ `PASS=4 FAIL=11`（未授权宿主 + 无 socket，不是硬件问题） | 367、323、358 |
| GPU loader defaults | `PASS=9 FAIL=0 SKIP=0` | 310、358 |
| dpkg | 807 installed / 807 `.list` | 308 |
| 中文 locale | 6,222,864-byte locale archive，413 个 zh_CN `.mo` | 308 |

Gate A 的 SKIP 是离线树没有 apt package index。没有把它算成 PASS。

## 2. 运行时

| 项目 | 结果 | 证据 |
|---|---|---|
| loader 启动 glibc bash | 正常，路径落在 guest 根 | 27、310 |
| 动态解释器、shebang、嵌套 exec | 正常 | 34 |
| PTY、信号、进程视图 | 门禁 A 通过 | 310 |
| apt / dpkg 元数据 | 807 包记录完整；离线 apt index 缺失 | 308、310 |
| 用户与组管理 | `useradd` / `groupadd` / `chpasswd` / `id` 通过 | 310 |
| 默认中文 locale | `zh_CN.UTF-8`，显式英文不会被覆盖 | 310 |
| 最终树 App bridge | Camera2 与 AAudio 都能到达活动树 socket | 310 |

## 3. PRoot 同机对比

2026-11-27 单次现场采样：

| 工作量 | Husk | PRoot | 结果 |
|---|---:|---:|---|
| `stat` × 20,000 | 741.2 ms | 2,338.7 ms | Husk 快 3.16× |
| `open` + `close` × 20,000 | 980.9 ms | 5,676.3 ms | Husk 快 5.79× |
| shell 循环 × 1,000 | 18.2 ms | 51.5 ms | Husk 快 2.84× |
| `/bin/true` × 50 | 708.5 ms | 323.6 ms | **Husk 慢 2.19×** |

这不是 5 轮热漂移修正基准，不能替代 [`BENCHMARKS.md`](BENCHMARKS.md) 的轮转数据。短进程启动
成本是真实结果，照实记录。

## 4. GPU

| 项目 | 结果 | 证据 |
|---|---|---|
| Mali-G77 MC9 枚举 | 通过 | 156 |
| PanVK compute + 离屏 graphics | 通过 | 156 |
| Zink/EGL/GL 默认渲染器 | `zink Vulkan 1.3(Mali-G77 MC9 (MESA_PANVK))` | 310 |
| 软件负向控制 | `NR_GPU_DEFAULT_OFF=1` 与 `HUSK_GPU=llvmpipe` 都落到 llvmpipe | 310 |
| 4 路并发 × 300 秒（Rust 门禁） | 每路约 570–572 fps，fd 不变，RSS 变化 +244 kB，GL 错误 0 | 292、329 |
| 固定管线 | 320 fps | 292 |
| 2400×1080 着色器负载 | GPU 41.9 fps vs llvmpipe 3.7 fps | 174 |
| Adreno 825 KGSL 节点 | `/dev/kgsl-3d0` 在 app uid 下可 O_RDWR 打开 | 370、371 |
| Adreno 驱动来源 | Turnip 源码构建（Mesa `27.0.0-devel` / `d211037c`），SHA-256 `35577a1a…89ad75f5` | 371 |
| Adreno Zink/EGL/GL 默认渲染器 | `zink Vulkan 1.4(Adreno (TM) 825 (MESA_TURNIP))`，GL 4.6 / GLES 3.2，`direct rendering: Yes` | 371 |
| Adreno glxgears（328×366，vblank off） | 607 / 997 / 940 FPS | 371 |
| Adreno 壁纸块状错色 | 消失（370 的洋红竖列不再复现），GNOME 不再 139 | 371 |
| Adreno 客户窗口内容上屏（**WD 链路**） | **通过**：GNOME 46 桌面临 2362×1080 完整上屏，dock/顶栏正常，动效运行在 GPU 上；2026-11-29 真机验收「动效流畅、应用秒开」 | 376 + HuskWD `0.1.7-qcom` |
| Adreno 客户窗口内容上屏（**X11 过渡路径**） | FAIL（保留作历史结论，不再是终态）：窗口 `Viewable` 但 X 根图无其像素；`DRI3 error: Could not get DRI3 device`；宿主无 DRM 渲染节点 | 371 §4 |
| Adreno 825 GMEM 路径 | 横屏最左 ~65px 脏柱挡住 dock；`TU_DEBUG=sysmem` 后完全消失，撤掉即复现 → 已进 `CHIP_PATCHES`，仅 825 生效 | 376 |
| Adreno 长稳 soak | **NOT VERIFIED**：用户中止设备测试，无 ≥300 s 样本 | 371 §5 |
| 天玑 8200（v10）/ 8300 系（v11）/ V12 整档 / V13 整档（含 9500S） | USER_STATED 完美运行；用户实机端到端确认可用 | 398 + 2026-12-14 用户反馈 |
| 天玑 9000S（Mali-G710 / v10） | USER_STATED 短视频平台用户反馈已跑通；原始六台阶日志未归档 | 短视频平台用户反馈（2026-12-28） |
| 天玑 9200（Mali-G715 / v11） | USER_STATED 短视频平台用户反馈已跑通；原始六台阶日志未归档 | 短视频平台用户反馈（2026-12-28） |
| 天玑 9500（Mali v14 / v14） | USER_STATED 短视频平台用户反馈已跑通；原始六台阶日志未归档 | 短视频平台用户反馈（2026-12-28） |

## 5. 硬件

| 项目 | 结果 | 证据 |
|---|---|---|
| 后摄 `/dev/video0` | 5 帧，6,912,000 bytes，11.89 fps | 309 |
| 前摄 `/dev/video1` | 5 帧，6,912,000 bytes，12.19 fps | 309 |
| Camera2 V4L2 `read` / `readv` | 前后摄通过 | 309 |
| GStreamer `v4l2src` | 前后摄各 3 帧 NV12 640×480，rc=0 | 309 |
| A-hw 普通用户授权路径 | `PASS=14 FAIL=0`；相机、录音、定位权限与真实数据链路 | 323 |
| V4L2 fixture + GStreamer | 640×480、1280×720 两档均 PASS | 320 |
| V4L2 crop/selection + monotonic PTS | 两档契约通过；GStreamer 无 `CROPCAP`/时间戳相关性警告 | 321 |
| AAudio 采集 | 196,608 PCM bytes，`peak=285` | 310 |
| 传感器 IIO | 5 类默认传感器 `READY`，guest 可读 | 302 |
| 传感器 D-Bus | `iio-sensor-proxy` 出现；Accelerometer/Light/Proximity 三项 Claim 成功；`monitor-sensor` 读到三类设备 | 322 |
| 定位 gpsd | last-known `network` 点转成 `TPV mode=2`；撤权后 `mode=1`、无 TPV；坐标在日志中脱敏 | 323 |
| MediaCodec 解码（标准 VA-API 路径，桌面播放器） | 720p 全片通过；1080p 与 High profile 12–25 帧后停摆，**FAIL** | 367-video-va-ab |
| AHB → SurfaceControl | 3-buffer ring / SYNC_FD，10,000 帧 | 59 |

## 6. 宿主显示边界

Husk 运行资产不包含 X server。最终树没有 `Xorg` / `Xvfb`，也没有自建 X11 socket；独立启动
GNOME/**X11** 桌面为 **UNVERIFIED**，且受宿主 DRI3 限制。

正式形态是 **WD**：合成器（GNOME 46 + mutter 的 WD 后端）随 HuskWD 仓库发布，由宿主 App 启动，
输出直接进 Surface 的 dmabuf。两台参考机都已真机跑通（见 §0.2 的双芯片验收与 §4 的 GPU 明细）。不得把其他 App 或
旧 PRoot 树的 X socket 作为 Husk 结果。

详情：[evidence 312](design/evidence/312-x11-host-boundary-20261127.md)。

## 7. UNKNOWN

- 16 KiB / 64 KiB 真机运行；
- 两条链的交叉机型（同一份 HuskWD 后端只在这两台参考机上验过）；
- 其他 Android 版本、厂商 seccomp/SELinux；
- 相机 DMABUF、通用 V4L2 controls、非整帧裁剪、真实 Camera2 的 GStreamer PTS、跨进程假 fd；
- 持续定位、后台定位、GNSS 原始测量；USB、蓝牙完整链路；
- 窗口内容到 X server 的零拷贝（WD 链路已绕过这一跳）；
- 超过 300 秒的负载型稳定性和更多 GUI 应用；
- 天玑 v6/v7 Helio 桌面链尚无成功实测样本；天玑 9000S（G710 / v10）、9200（G715 / v11）、9500（Mali v14 / v14）已有短视频平台用户反馈跑通，但原始六台阶日志未归档。
