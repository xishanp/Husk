# 后续工作备忘

记录方向、结论与剩余边界，供后续排期时直接取用。**本文保留早期规划，也记录后来已经落地的能力；当前状态以 STATUS.md / RESULTS.md 为准。**

---

## 1. GPU / 显示桥（主线已落地；保留架构与后续边界）

### 1.1 三层可达性

| 层 | 内容 | 可达 | 说明 |
|---|---|---|---|
| 调厂商驱动 | Vulkan / GLES，由厂商 ICD 执行 | 是 | 与普通 App 渲染路径完全相同，硬件加速 |
| 共享显存 | `AHardwareBuffer` + dma-buf fd 跨进程 | 是 | NDK 正式接口，零拷贝 |
| 直连设备 | `/dev/kgsl-3d0`、`/dev/mali0`、`/dev/dri/renderD*` | **是（2026-11-22 修正）** | 原先写"否"是错的：`untrusted_app` 能打开 `/dev/mali0`（0666），ioctl 也能用（evidence 31/35/36）。`/dev/dri/*` 仍打不开 |

### 1.2 为什么以前在容器里只能软件渲染（四道墙）

1. **权限墙**：域按进程判定，PRoot/namespace 都不改变"这是普通 App"这一事实；
2. **ABI 墙**：Android 的 EGL 与厂商驱动链到 bionic，guest 是 glibc，同进程两套 libc 符号冲突；
3. **窗口墙**：EGL 需要 `ANativeWindow`（Surface），容器里的进程没有；
4. **视图墙**：guest 的 `/dev` 里没有 `dri/`，手工建节点回到第 1 条。

Husk 天然没有第 3 道（UI 与 Surface 在手上）；第 1、2、4 道依然存在。

> **2026-11-22 更新（重要）**：下面这张"bionic 侧中转"的架构已被 evidence 35/36 取代。
> MT6893 上 guest 进程能直接和 `/dev/mali0` 说话，所以路线改成：**guest 内的 Rust DRM 语义层**
> （拦 `open("/dev/dri/renderD128")` + `ioctl` + `mmap`，翻译成 kbase 命令字），发行版 Mesa 的
> panfrost/panvk 不改不重编。中转进程、virgl、SIG 传递全部不需要。以下内容保留作对照。

### 1.3 目标架构（已被上条取代，保留作对照）

```
guest 桌面（Wayland 合成器，多窗口）
   │ 窗口渲染到 dmabuf（Vulkan，零拷贝）
   ▼
guest 内合成器 → 一帧
   │ SCM_RIGHTS 传 fd + VK_KHR_external_fence_fd 同步
   ▼
bionic 侧进程 → EGL → Android Surface → 屏幕
```

### 1.4 难点排序

1. **合成器**：N 个窗口合成成 1 帧，是最大工作量；没有它"下载 Linux 桌面直接用"不成立；
2. **fence 同步**：跨进程 buffer 不带 fence 会撕裂；最容易出现难复现的缺陷；
3. **Surface 生命周期**：切后台、息屏、旋转、分辨率变化导致重建，整链要能重建；
4. per-SoC 格式 quirk：仅像素格式与 modifier 接受范围不同，运行时查询
   `VK_EXT_image_drm_format_modifier` 能力即可，不需要为高通/天玑分别写分支。

### 1.5 已实测的设备能力

| 探测 | 结果 |
|---|---|
| `/dev/ptmx` | **可打开** → PTY 可用，产品壳可以做真终端 |
| `/dev/kgsl-3d0` | **可打开**，`/sys/class/kgsl/kgsl-3d0/gpu_model` = Adreno825 |
| `/dev/dri/renderD128`、`/dev/dri/card0` | **拒绝** → 无显示控制通路 |
| guest 视图中的 `/vendor`、`/system`、`/apex` | **不存在** → guest 看不到厂商图形栈 |
| `/vendor/lib64/egl/*`、`vulkan.adreno.so` | 在 guest 中不可见 |

两条修正：

1. **"厂商内核节点对 untrusted_app 一律关闭"不成立**——本机 kgsl 是 `crw-rw-rw-` 且可打开。
   **2026-11-22 在 MT6893 上补测完成**：`/dev/mali0` 不仅能打开，kbase ioctl 也真的能用
   （`VERSION_CHECK` / `SET_FLAGS` / `mem_alloc` / `mmap` 全通，`JOB_SUBMIT` 命令可达），
   见 evidence 35 / 36。原"只当探测项"的保守假设可以撤销。
2. **桥必须放在 bionic 进程**——guest 连 `/vendor` 都看不见，无法自行加载厂商驱动。
   这不是推断，是实测。

### 1.6 可行度与相对工作量

| 目标 | 可行度 | 相对工作量 |
|---|---|---|
| 单窗口渲染到 Android Surface | 高 | 1 |
| 多窗口桌面（合成器） | 中 | 4 |
| per-SoC 格式 quirk | 高（收益小） | 0.3，按需 |

**顺序**：单窗口桥 → 合成器 → 按需 quirk。

---

## 2. 音频桥（最小闭环、持续路径、10 分钟长稳与 AV 同步已通；低延迟仍待做）

- 设备节点 `/dev/snd/*` 标签 `audio_device`，`untrusted_app` 被拒，**不可能直驱 DAC**；
- 通路：guest 的 PulseAudio/PipeWire → PCM 经 fd 传递 → bionic 侧 AAudio → Android 混音 → 厂商 HAL；
- 2026-11-23 已实测：设备枚举、`STREAM_MUSIC` 音量、一次性 AAudio 写入（evidence 60），以及
  PulseAudio `module-pipe-sink` → 纯 Rust `audio-relay` → 持续 `OPEN/DATA/CLOSE` AAudio →
  标准 guest `paplay`（evidence 62）。10 秒 session 写入 87,035 frames / 348,140 bytes；
- 最终 loader 上的 610 秒连续会话也已通过（evidence 63）：28,818,432 frames /
  115,273,728 bytes，`PAPLAY_RC=0`、`RELAY_RC=0`，app/relay fd/RSS 稳定；最终统计仍有 1 次
  xrun，不能写成 xrun-free；
- 当前 48 kHz stereo、一个 burst（1026 frames）的 queue-depth latency 为 avg 104.680 ms /
  max 106.667 ms；厂商拒绝 low-latency 模式并返回 `perf=NONE`。目标 20–50 ms 仍未达到；
- AV 同步已通过：端到端约 107 ms、无累积漂移（HuskWD evidence 386）；GStreamer/桌面播放器的更多编解码器覆盖与 xrun-free 仍是后续项；Rust `audio-setup` 已完成两次幂等回归；
- **不需要 per-SoC 代码**，AAudio 已吸收差异；
- 相对工作量约为图形桥的三分之一；可与图形桥共用 fd 传递基础。

---

## 3. 发行形态（已定：独立 App）

只做独立 App 一种形态：自有界面、自有会话管理、自有图形与音频桥，可正常上架与更新。

不做 Termux 插件形态。原因：它把可执行性寄托在第三方的 targetSdk 政策上，
无法提供自己的界面与图形能力，也与"运行时是产品的地基"这一定位冲突。

---

## 4. 厂商"专门接口"可行度分层（结论已定，供产品决策）

| 类别 | 例子 | 可行度 |
|---|---|---|
| 厂商用户态驱动与扩展 | `EGL_QCOM_*`、`GL_QCOM_*`、Adreno/Mali Vulkan 扩展 | 高（本就用它们渲染） |
| 显存/缓冲接口 | gralloc、`AHardwareBuffer`、dma-buf | 高（NDK 正式接口） |
| 厂商内核设备节点 | `kgsl`、`mali0`、`dri`、`fastrpc-cdsp` | 接近零（域限制，非技术难度） |

结论：目标应写成"用厂商用户态驱动 + 标准扩展 + dmabuf 零拷贝"，而不是"绕过 Android 直连 SoC"。

---

## 5. 技术前提与验证状态

| 项 | 影响 | 状态 |
|---|---|---|
| `open("/dev/ptmx")` 在 `untrusted_app` 是否可用 | 决定产品壳是 PTY 终端还是管道协议（后者失去 `vim`/`htop`） | **已测：可用**（evidence 31） |
| `/dev/dri/renderD128` 能否打开 | 决定图形走 dmabuf 共享还是更绕的路 | **已测：拒绝**；`/dev/mali0` 可开（evidence 31） |
| `/dev/fastrpc-cdsp` 访问权 | 决定 NPU 是否只剩 NNAPI | 本机该节点不存在（高通平台） |
| 16K / 64K 页内核 | 未实测（不是不支持） | 见 design/page-size.md |
| 多设备一致性 | 决定能否宣称"任意 aarch64 设备" | 两条 GPU 链参考机和多个天玑用户实机已验证；不等于所有机型 |

---

## 6. 路径层缓存下一轮优化（已实现并随 0.0.56 发布；loader 级真机验证）

> 状态：**已实现**（2026-12-31，RMX3357 / MT6893 / Android 13，Ubuntu 24.04 测试 rootfs `r2404`）。
> 产物：`runtime/target/loader/ubuntu-24.04/libld.so`（1,529,344 B，SHA-256 `10ae1f44f8aa9b63480d4731ec357b812eded1a495e9127adaea1e380e8873cc`）。
> 只替换 loader 资产，不重打 rootfs；已进入 Husk 0.0.56 与 LinuxHub Myth-Cronus V3 资产。原立项记录保留在下方。
> 来源：原 Husk 账本 §58.5「剩下的 3 条 syscall 还能再挖」，结合 §26（rootfd 校验不能节流）、§117（挂载表按表文件戳刷新）和当前 0.0.55 源码核对。

### 目标

把缓存命中的 `stat`/`lstat` 热路径压到 1 条内核必需调用（`newfstatat`），
不引入 root、内核特性或新挂载；只改用户态 path-shim (loader)。

### 可做项（按风险从低到高）

1. **去掉每条路径的 `gettid`（低风险）**
   - 现状：`fake_id()` → `ident_sync()`（`runtime/crates/path-shim/src/lib.rs`）每次都先发 `SYS_GETTID`，即使 `IDENT_PUB == FAKE_ID`。
   - 改法：函数入口加无锁快路径 `if IDENT_PUB.load(Acquire) == FAKE_ID.load(Acquire) { return; }`；
     `fake_id_update()` 在 `su`/setuid 改身份时已经同步调用 `ident_sync()` 发布，慢路径保持原样。
   - 验收：`su`/`sudo` 切换后 `/var/lib/husk/owners` 与身份查询仍一致。

2. **缓存命中时不做 rootfd 存活 `fstat`（中风险）**
   - 现状：`stat_like_inner()` 入口无条件 `rootfd()`，而 `rootfd()` 每次 `fstat(ROOTFD)` 校验 dev/ino；
     父目录缓存 / 单组件快路命中时实际并不使用 rootfd。
   - 改法：把 root 初始化与存活校验拆开，仅在真正使用 rootfd 的慢路径前校验。
   - **禁止**对使用中的 rootfd 校验做“每 N 次一次”的节流（§26 试过，`/usr/bin/bash` 直接 ENOENT）。
   - 验收：fork/exec、`close_range`、多线程并发路径解析后 `stat/open` 不 ENOENT、不越界。

3. **挂载表戳 `statx` 降频（中风险，可选）**
   - 现状：§117 后 `mnt_ensure()` 在每条路径上做一次 `statx` 比 `/run/husk/mounts` 的 mtime+size 戳。
   - 改法：每 N 次路径解析查一次戳，只有戳变才重读表；自身 `mount/umount` 继续走 `mnt_invalidate()` 立即生效。
   - 边界：跨进程 mount 的可见性窗口从 0 变成最多 N 次解析（需确认可接受，写入文档）。
   - 注意：原来的问题是“每 32 次解析同步重读整份表”造成 1.5 ms 尖峰，不是查戳本身；不要退回去重读。

4. **下一步更大头：`open` 的父目录缓存 / 单组件快路（较大）**
   - 现状：`open` 仍走 `pathop` 逐段解析（账本记载 ~8.9 µs），是路径层剩余最大开销。
   - 先只做非 `O_CREAT` 读取分支；创建/权限/归属（`O_CREAT`、mode widening、`fchmod`）单独一轮验证。

5. **纯 CPU 微优化（低风险，可选）**
   - `owners_on()` 每次 `env_lookup(b"NR_OWNERS")` 扫环境；`passthrough()` / `abs_guest()` 前缀比较可加“上次命中前缀”缓存。
   - 不减少 syscall，只减少路径解析的 CPU 开销。

### 明确不做

- 不缓存 inode 结果（等于放弃一致性，语义风险）。
- 不引入 root、namespace、ptrace、内核补丁或新挂载。
- 不为了“5×”复刻 2026-12-03 的历史构建；现网口径按同机 A/B 实测。

### 验收与 KPI

- 同机、同 rootfs、同脚本：`stat` × 20,000、`lstat`、`open+close`、`strace -c` 的 syscall 条数；
- 端到端 KPI：`git status` 10k 文件、`/bin/true` × 200 启动、`npm ci`；
- 安全回归：绝对/相对软链逃逸、`AT_SYMLINK_NOFOLLOW`、`/sdcard` 的 `..`、dirfd 复用、
  身份切换、rootfd close/reopen、冷启动 ×3 无 139；
- 产物：重编 loader（APK 资产）即可，不需要重打 rootfs 镜像。

### 落地结果（2026-12-31）

实现均在 `runtime/crates/path-shim/src/lib.rs`：

- **去掉每条路径的 `gettid`**：`ident_sync()` 增加无锁快路（`IDENT_PUB == FAKE_ID` 直接返回）；
  `fake_id_update()` 仍走慢路径发布。`owners_on()` 首次解析后缓存结果。
- **缓存命中不做 rootfd 存活 `fstat`**：新增 `rootfd_ready()` 只查初始化状态；真正把 ROOTFD
  交给内核的慢路径前仍调 `rootfd()` 做 fstat 验活（**未节流**）。`close()` 只在 fd 号等于
  ROOTFD 时才调 `rootfd()` 复核。`virt_open()` 对非 `/proc`、`/sys` 路径前缀直接返回 None。
- **挂载表戳降频**：`/run/husk/mounts` 的真实宿主路径只解析一次；戳检查默认每 32 次
  `mnt_ensure` 做一次（`NR_MNT_STAMP_EVERY=1` 恢复每次查；`NR_MNT_STAMP_EVERY` 可调）。
  自身 `mount/umount` 仍通过 `mnt_invalidate()` 即时失效；跨进程 mount 的可见性窗口最多 N 次路径解析。
- **`open` 父目录缓存 / 单组件快路**：仅当非 `O_CREAT`/`O_TMPFILE`/`O_PATH` 且 PFD 缓存开启时，
  命中父目录 fd 缓存后执行 `openat(pfd, name, flags | O_NOFOLLOW)`；dirfd 相对单组件直接
  `openat(dirfd, name, ...)`。任何失败（含最终段是软链返回 ELOOP）都回落完整解析，软链跟链与
  创建语义仍走原路。完整解析成功后 `open_cache_fill()` 填充父目录缓存。
- **额外修复**：缓存键长度 >= `PFDC_KEY_MAX`（192）时不再 `dup` 出无人接收的 fd；
  `open_cache_fill()` / `stat_via_parent_cache()` 均提前返回。

**同机 A/B（RMX3357，`r2404`，`/run/husk/mounts` 非空，`NR_PERF_CACHE=7`，Python `bench-path.py`，
warmup 2,000 + 5 轮取最小、每轮 20,000 次）**：

| 操作 | 旧 0.0.55 | 新 loader | 提升 |
|---|---:|---:|---:|
| `stat` 绝对路径 | 12.52 µs | **2.38 µs** | 5.3× |
| `stat` 相对路径 | 12.78 µs | **2.44 µs** | 5.2× |
| `lstat` 绝对路径 | 12.48 µs | **2.35 µs** | 5.3× |
| `stat` 目录 | 12.45 µs | **2.31 µs** | 5.4× |
| `stat` 不存在 | 17.46 µs | **8.05 µs** | 2.2× |
| `open` + `close` | 17.45 µs | **3.53 µs** | 4.9× |
| `getpid`（对照） | 0.20 µs | 0.20 µs | — |

`NR_PERF_CACHE=0`（全关缓存，纯记账优化）：`stat` 绝对路径 17.58→8.09 µs（2.2×），
`open`+`close` 17.30→7.64 µs（2.3×）。

**`strace -c`（C 程序各 2,000 次，mounts 非空，cache=7）**：

- `stat`：32,365 → **2,294** 条（约 16.2→1.15 条/op；核心循环 = 每次 1 条 `newfstatat` +
  每 32 次 1 条 `statx`）。
- `open`+`close`（普通文件 `/etc/hostname`）：48,185 → **4,258** 条（约 24.1→2.1 条/op；
  核心循环 = `openat`+`close` + 每 32 次 1 条 `statx`）。
- 最终段是软链的 `open`（如 `/etc/os-release`）按设计回落完整解析，不享受这条快路。

**端到端 KPI**（同 rootfs，3 次交替）：

- `git status`（10,000 个已修改文件）：旧 451–693 ms → 新 **150–187 ms**（约 3–3.5×）。
- `/bin/true` × 200：旧 1.95–2.09 s → 新 2.05–2.10 s（无显著变化；每次都是冷启动新 loader，启动开销主导）。
- `npm ci`：**未验证**（`r2404` 没装 npm）。

**回归（最终 loader）**：`01-functional-matrix` 31/31、`04-path-reliability` 41/41 + 15/15、
`03-containment` `#escapes=0`、`25-self-exe-exec` 4/4、`dirfd-probe` 41/41；C 并发/open/fork
探针 88,068/88,068（16 线程 `/proc` 合成文件、open 缓存软链/O_NOFOLLOW/dirfd/rename 失效、
20 次 fork + `close_range` + exec）；`identity-init-race` 100 个新鲜进程 fails=0；`rootfd-close-range`
0 失败；Python 冷启动 ×3 无 139；长路径（251 B）3,000 次 open+stat 后 fd 数 41→41 无泄漏。
**未验证**：App 内真实桌面 / WPS / bun（需替换 App 内 loader 资产后装机验收）、其他 SoC/内核。

---

## 7. exec 热路径与加载器启动（已实现并随 0.0.57 发布；0.0.58 保留 exec 部分、撤回 `openat2` 快路）

> 状态：**已实现**（2026-12-31，RMX3357 / MT6893 / Android 13，Ubuntu 24.04 测试 rootfs `r2404`）。
> 产物：`runtime/target/loader/ubuntu-24.04/libld.so`（1,529,344 B，SHA-256 `f39c4e848783099f47613871fdfa373414558727157e42638e24bb4ce0bfc76b`）。
> 只替换 loader 资产，不重打 rootfs；已进入 Husk 0.0.57 发行包，0.0.58 沿用同一份 exec 热路径
> （loader `67755371a14ec4cce41346f6b381debf16084a2cf3b5ee2efc2fd49500db8aaa`）。
> 来源：0.0.56 之后 fork+exec 循环里 Husk 的每次 exec 固定开销比 proot 高（旧数字 0.7–0.8×，
> 见 `docs/BENCHMARKS.md` 的口径说明），拆开后落在「重复探测目标 ELF / 符号查找 / GOT 改写 /
> 读 /proc」四处。

### 落地结果（2026-12-31）

实现位于 `runtime/crates/path-shim/src/{boot,lib,execpolicy,gpuenv}.rs`：

- **目标 ELF 只打开、探测一次**：`execpolicy` 新增一次 `pread` 批量取程序头 + `.dynamic` /
  `.dynstr` 的探测结果，`static_elf` / 动态解释器 / `bun_elf` / Chromium 结构特征 / 正式 `open`
  共用（旧实现各走一遍 rootfd 路径解析并重复打开）。Bun 只在 `.dynstr` 找 `BUN_1.`；
  `main_is_bun` 直接扫已映射的 `.dynstr`；失败全部 fail-open。
- ~~**固定内部文件单次内核受限打开**：`open_guest_rooted()` 用 `openat2(RESOLVE_IN_ROOT)` 打开
  `/etc/husk/gpu-env`、`/run/husk/mounts`~~ —— **0.0.58 已撤回**：Android 13 app 域 seccomp 把
  `openat2(437)` 变成 `SIGSYS`（屏蔽 `SIGSYS` 的线程被内核直接杀，退出码 159；handler 无条件
  `pc+4` 又会跳掉一条指令、把 ROOTFD 当挂载表 fd 关掉 → 全盘 `EBADF`、`/bin/sh` 126）。
  现在恢复 0.0.56 的逐段解析；`mnt_stamp_stat_fd()` 对已开 fd 做 `statx(AT_EMPTY_PATH)` 保留。
  教训：新 syscall 快路要先在真机 App seccomp 下验，不能只看 `errno` 回落。
- **`nr_boot` 启动开销**：每个对象一次 `PT_DYNAMIC` 扫描（旧实现每个 tag 扫一遍，最多 8 遍）；
  互置符号名表（约 225 个名字）开放定址哈希 + 预计算 FNV；relocation 去逐条 `map.contains`；
  GOT 页 `mprotect` 按页缓存（旧实现每槽一次，每次 exec 约 80–100 次 syscall）；
  `INTERP_HASH_SIZE` 8192→2048；进程名优先取 auxv `AT_EXECFN`；初始环境指针表在 boot 时抄一份。
- **`getcwd(2)` 取代 `readlink(/proc/self/cwd)`**：`host_cwd_into()` 先试 `getcwd`，失败回退。

### 同机 A/B（RMX3357，`r2404`，`/usr/bin/true` × 50 × 6 轮取中位数）

| 运行方式 | 每次 exec |
|---|---:|
| 原生 `ld.so`（基线） | 2.00 ms |
| Husk 0.0.56 loader | 4.36 ms |
| Husk 0.0.57 loader | **2.98 ms**（−1.37 ms，−31%） |

路径层单次成本与 0.0.56 持平（未退化）：`stat` 2.56 µs、`lstat` 2.46 µs、`open`+`close` 3.79 µs、
`stat` 不存在 8.48 µs、`getpid` 0.20 µs。回归：`01-no-guard` 31/31、`04-path-reliability` 14/14
（2 SKIP，探针未装）、`03-containment` 0 逃逸、`25-self-exe-exec` 4/4，cwd 15 项与 0.0.56 一致。
原始输出：`docs/design/evidence/bench-20261231-v57-exec-ab.log`、`bench-20261231-v57-regression.log`。
