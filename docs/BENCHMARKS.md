# 基准

> **口径（2026-12-31）**：本文当前对比数字来自同一次同机、同 rootfs、同脚本的轮转实测，
> 比较对象只有 **Husk 0.0.57** 与 **PRoot / proot-distro**（不拼接跨代 loader 或历史轮次的数据）。
> 原始日志在 `docs/design/evidence/bench-{husk57,proot,proot-distro}-20261231-1826-il.log`、
> `bench-*-20261231-1824-apt.log`、`bench-loader-path-20261231-1824-il.log` 与
> `bench-20261231-v57-exec-ab.log`，harness 在 `docs/design/evidence/bench-20261231-v57-harness/`。

## 测了什么

| 项 | 值 |
|---|---|
| 设备 | RMX3357（联发科 MT6893 / Mali-G77 MC9 / arm64），Android 13（SDK 33），kernel 4.19.191，4 KiB 页 |
| 用户态 | Ubuntu 24.04.4 LTS，glibc 2.39，测试 rootfs `/data/local/tmp/r2404` |
| 运行器 · Husk | 0.0.57 loader，sha256 `f39c4e848783099f47613871fdfa373414558727157e42638e24bb4ce0bfc76b`（1,529,344 B），`NR_PERF_CACHE=7` |
| 运行器 · PRoot | LinuxHub 2.0 原样发货的 `proot`（sha256 `03ec75690868832ad6317877d3da0f0238c283cdc50aad5911cf54e5315405b6`），参数 `--link2symlink -0 -r <rootfs> -b /dev -b <rootfs>/dev/shm:/dev/shm -b /proc -b /sys` |
| 运行器 · proot-distro | 同一个 PRoot 二进制，换成 proot-distro 的调用方式（`--kill-on-exit --link2symlink --sysvipc`，只绑定 `/dev` `/proc` `/sys`） |
| 沙箱 | adb shell（uid 2000），无 root / 无 Shizuku / 未解 Bootloader / 无虚拟化；三个运行器读同一个 rootfs 目录 |
| 时间 | 2026-12-31 18:26–18:34（CST）；主基准 3 轮轮转、块间 15 秒冷却；`apt-get update` 与 loader 微基准各另测 3 轮（18:24） |
| 电量 / 温度 | 电池 29–31%，电池温度 36.7–37.6 °C，USB 供电（非 AC） |
| 背景负载 | 设备上同时跑着 LinuxHub 桌面会话（`com.linuxhub.myth`，约 150% CPU），load average ≈ 27（8 核）；未停它，见下方边界 |

三个决定这张表算不算数的细节：

**三个运行器读的是同一个目录，不是三份拷贝。** rootfs 只有一棵树，Husk、proot、proot-distro
都把根指到 `/data/local/tmp/r2404`。没有可比的校验和，因为没有复制——两次取样之间变的文件，
三个运行器同时看得见。

**运行器是轮转的，不是跑完一个再跑下一个。** 每轮内三个运行器轮流跑同一份
`measure.sh`，块间冷却 15 秒；每项 3 轮取中位数。原始日志里逐轮记了每项的值和取样前后的
电量 / 电池温度，可以复核漂移。

**同一天跑了两轮，结果一致才写进正文。** 18:16（`bench-*-20261231-1816-il.log`）与
18:26（`bench-*-20261231-1826-il.log`）同脚本复跑，中位数彼此在噪声内：`stat` × 20,000
106 / 104 ms、`fork+exec` × 100 204 / 210 ms、`make -j4` 3,851 / 3,881 ms、`git clone`+`status`
495 / 459 ms、`apt-get -s install` 1,672 / 1,771 ms。正文用 18:26 那一轮。

**不跨轮拼接。** 同日 10:46 那轮（0.0.56）整机显著更慢：同一个 PRoot 二进制的 `stat` × 20,000
是 15,431 ms，本轮是 2,831 ms；Husk 0.56 那轮 `stat` 250 ms，本轮 104 ms。两边差距的成因没有
单独归因（设备热状态 / 后台负载 / 页缓存都未记录到能定责的程度），所以 0.0.56 那轮的
Husk : PRoot 比例作废，只保留同轮内比较；0.0.56→0.0.57 的 loader 级改进另用同机 A/B 证明
（见「单次调用成本」与「0.0.56 → 0.0.57 的 exec 收益」）。

复现：

```sh
# 设备侧 run.sh / prep.sh / measure.sh / aptbench.sh 见
# docs/design/evidence/bench-20261231-v57-harness/
python3 docs/design/evidence/bench-20261231-v57-harness/drive.py   # Husk 0.0.57 / PRoot / proot-distro × 3 轮
python3 docs/design/evidence/bench-20261231-v57-harness/extra.py   # loader 微基准 + apt-get update 热
```

## 总表

| 维度 / 项 | Husk 0.0.57 | proot | proot-distro | Husk 相对 proot |
|---|---:|---:|---:|---:|
| **1 · 启动** | | | | |
| 冷启动到 `/bin/true`（含 adb） | 65 ms | 89 ms | 82 ms | 1.4× |
| `apt-get update` 热 | 5,720 ms | 6,736 ms | 6,690 ms | 1.2× |
| **2 · 进程与 syscall 密度** | | | | |
| fork+exec × 100 | 210 ms | 656 ms | 705 ms | **3.1×** |
| `/bin/true` × 50 | 114 ms | 296 ms | 322 ms | **2.6×** |
| shell 循环 1000 次 | 9 ms | 18 ms | 28 ms | 2.0× |
| `getpid` × 20 000 | 50 ms | 100 ms | 100 ms | 2.0× |
| `stat` × 20 000 | 104 ms | 2,831 ms | 2,907 ms | **27.2×** |
| `open`+`close` × 20 000 | 433 ms | 7,625 ms | 7,746 ms | **17.6×** |
| `make -j4`（200 目标链接） | 3,881 ms | 14,047 ms | 14,762 ms | **3.6×** |
| **3 · 文件 I/O** | | | | |
| `find /usr` | 221 ms | 4,774 ms | 4,850 ms | **21.6×** |
| `tar` 打包 `/usr/share/doc` | 137 ms | 2,557 ms | 2,627 ms | **18.7×** |
| `grep -r` 头文件树 | 157 ms | 1,827 ms | 1,815 ms | **11.6×** |
| 顺序写 256 MB | 1,135 ms | 1,185 ms | 1,189 ms | 1.0× |
| 顺序读 256 MB（页缓存） | 59 ms | 173 ms | 214 ms | 2.9× |
| 1,000 小文件建删 | 149 ms | 661 ms | 1,479 ms | 4.4× |
| 本地 `git clone` + `status` | 459 ms | 4,305 ms | 3,684 ms | **9.4×** |
| **4 · 包管理与开发工作流** | | | | |
| `dpkg -l` | 20 ms | 52 ms | 67 ms | 2.6× |
| `apt-get -s install` 解析 | 1,771 ms | 6,332 ms | 3,099 ms | 3.6× |
| `gcc` 编译 hello | 123 ms | 337 ms | 362 ms | 2.7× |
| `python3` import json | 73 ms | 153 ms | 138 ms | 2.1× |
| **8 · 兼容性** | | | | |
| `bash` / `git` / `python3` / `gcc` / `make` / `node` / `nano` | 可用 | 可用 | 可用 | — |
| `vim` | 未装 | 未装 | 未装 | — |

`Husk 相对 proot` 是 proot ÷ Husk：27.2× 表示 Husk 在本条件下快 27.2 倍；小于 1 表示 PRoot 更快。
`proot-distro` 列用的是同一个 PRoot 二进制、不同调用参数，作为"其他容器运行器"的对照。
本轮 `proot-distro` 与 `proot` 的差距多在 ±20% 以内（例外：`apt-get -s install` 3,099 对 6,332 ms、
1,000 小文件 1,479 对 661 ms，单项噪声大），不改变结论。

读表时必须带上的边界：

- **`dpkg -l` 一行只表示读 status 的时间。** r2404 的 `/var/lib/dpkg/status` 里
  `gvfs-backends` 有重复条目，`dpkg -l` 解析到一半会告警退出；三个运行器同样受影响，
  计时仍然有效，但不能当成正常发行版的 `dpkg -l` 成绩。
- **未测**：`python3` import numpy（r2404 未安装，NA）；`apt-get update` 冷启动（删索引后重下，
  本轮未测）；桌面会话冷启动、GUI 首帧、交互延迟（需要 App 提供的桌面会话，不属于本次
  `/data/local/tmp` 纯命令行基准，见下方"独立证据"）。
- **`getpid` × 20,000 含 Python 进程启动固定成本**（对照项 `python3 import json` 73 ms 就包含
  启动），所以这一行 50 ms 不是 20,000 次 `getpid` 的纯 syscall 成本；单次成本见下一节。
- **`shell 循环 1000 次` 也含 `/bin/sh` 启动成本**，绝对值很小，别看倍数。
- **背景负载没有清场。** 采样期间设备上一直开着 LinuxHub 桌面会话（约 150% CPU），load average
  27；三个运行器同时承受这份噪声。噪声对 ptrace 型（每次 syscall 要两次上下文切换）更敏感，
  所以本表的比例是"桌面在跑"这个真实场景下的结果，不是净机成绩。
- **电量 / 温度是实测值**：电池 29–31%、电池温度 36.7–37.6 °C（USB 供电），没有出现
  2026-11-24 那轮 1.5–1.8× 的热漂移；仍然做了轮转，避免把谁先跑记到谁头上。

## 单次调用成本（Husk 0.0.57，loader 级）

同一台 RMX3357、同一份 r2404 rootfs，`bench-path.py`：先 warmup 2,000 次，再 5 轮 × 20,000 次
取最小值，3 次重复取中位数。它直接执行 0.0.57 loader，不经过总表的 shell 计时包装，所以
绝对值与上表**不能互相换算**，只在本节内部比较：

| 操作 | Husk 0.0.57 | Husk 0.0.56（对照） |
|---|---:|---:|
| `stat` 绝对路径 | 2.56 µs | 2.51 µs |
| `stat` 相对路径 | 2.62 µs | 2.57 µs |
| `lstat` 绝对路径 | 2.46 µs | 2.46 µs |
| `stat` 目录 | 2.45 µs | 2.40 µs |
| `stat` 不存在 | 8.48 µs | 8.13 µs |
| `open` + `close` | 3.79 µs | 3.66 µs |
| `getpid`（对照，不碰路径） | 0.20 µs | 0.21 µs |

0.0.57 改的是 exec / loader 启动路径，不碰路径解析热路：单次成本与 0.0.56 持平（差 0.05 µs 量级，
在噪声内）。`getpid` 是对照组：它不走路径解析，用来证明测到的是路径层。

## 0.0.56 → 0.0.57 的 exec 收益（同机 A/B）

`/usr/bin/true` 每次起一个进程，直接由各自 loader 带入（n=50，6 轮取中位数，同机同 rootfs）：

| 运行方式 | 每次 exec 墙钟 |
|---|---:|
| 原生 `ld.so`（rootfs 自带，无 husk shim，基线） | 2.00 ms |
| Husk 0.0.56 loader | 4.36 ms |
| Husk 0.0.57 loader | 2.98 ms |

0.0.57 每次 exec 比 0.0.56 少 1.37 ms（−31%）；相对原生基线的加载器额外开销从 2.36 ms 降到
0.98 ms。这条 A/B 只换 loader 二进制（`libld-0.0.56.so` / `libld-0.0.57.so`），
原始输出 `bench-20261231-v57-exec-ab.log` 与 `bench-20261231-v57-regression.log`。
同机端到端表现见总表 `fork+exec × 100` 210 ms（2.1 ms/次，含 shell fork 与计时开销）。

## 为什么

差距跟着 syscall 与路径密度走，这正是两种设计的区别：

- **Husk 不拦截 syscall。** 路径虚拟化在装载时做一次（改写每个对象的 GOT），之后程序自己的
  `svc` 直接进 Android 内核。所以纯 syscall 对照项没有数量级差距：`getpid` × 20,000 50 ms
  对 100 ms、shell 循环 9 对 18 ms；连 fork+exec 循环也只差 3.1×，而不是几十倍。
- **PRoot 用 ptrace 拦截每条 syscall。** 每个 `stat`、`open`、`close`、`readlink` 都要停住
  被跟踪进程、解码、路径翻译、再放行。本机本 rootfs 下路径密集项差得最多：
  `stat` × 20,000 **27.2×**、`find /usr` **21.6×**、`tar` 打包 **18.7×**、
  `open`+`close` **17.6×**、`grep -r` **11.6×**、`git clone`+`status` **9.4×**。
- **大块 I/O 基本持平**：顺序写 256 MB 1,135 对 1,185 ms（1.0×）。
  顺序读 256 MB（页缓存）本轮是 59 对 173 ms（2.9×），与 2026-11-24 那轮 1.2× 不同；
  原因未单独归因（读路径要过 `read` 系统调用翻译，但页缓存命中时差异主要来自噪声），照实写。
- **构建与解释器在中间**：它们是进程、路径、CPU 的混合，`make -j4` 3.6×、`gcc` 2.7×、
  `python3 import json` 2.1×、`apt-get update` 1.2×（时间花在解压和校验，不花在路径上）。
- **0.0.57 的证据链**：exec 固定开销（打开/探测 ELF、符号查找、GOT 改写、读 `/proc`）是
  Husk 自己的成本，PRoot 那边没有对应项；本轮 0.0.57 把它从 4.36 ms 压到 2.98 ms 后，
  总表的 fork+exec / `/bin/true` 循环相对 proot 是 3.1× / 2.6×。0.0.56 那轮的 0.8× / 0.7×
  是跨轮比较的产物（见上方"不跨轮拼接"），不再引用。

## 代价

- **成熟度。** proot 是十年积累下来的通用工具，各种发行版的坑都处理过。Husk 只跑它验证过
  的树：arm64、glibc 2.39、Ubuntu 24.04。loader 的补丁是版本断言的，换 glibc 会直接失败，
  而不是碰巧能用。
- **发行版覆盖。** 一个发行版、一个 ABI、一个设备族（arm64 Android 4 KiB 页已验证；
  16/64 KiB 只在 QEMU 上）。
- **rootfs 准备。** stock 的树要三步才能跑：libc 打补丁、绝对符号链接改相对、
  `husk-ldconfig` 替换静态 `ldconfig`（`docs/RUNNING.md`）。proot 一步都不要。
- **设备访问。** Husk 已给 guest 提供传感器 IIO 接口（中转，5 类默认传感器实测），proot 侧没有
  对等实现；USB、蓝牙仍受宿主侧权限和回调限制。本轮没有把"接口可用"当成速度对比数字。
- **图形。** 桌面与 GPU 不在本表。GPU 着色器负载的独立测量见下一节（X11 时代，2026-11-25），
  正式形态已改为 WD / dma-buf 直连，不能拿旧 X11 数字代表现在的呈现开销。

## GPU 原生加速（2026-11-25，2400×1080 = 本机 X 屏幕，X11 过渡路径）

同一份 `gl-probe` 二进制，只换 `GALLIUM_DRIVER`。`pbuf` 是离屏（无呈现），`xput` 是纯 X 传输，
`fill` 是每像素 48 次 `sin()` × 2 遍的着色器负载，每帧 `glFinish`。

| 负载 | GPU（zink→PanVK→Mali-G77） | 软件（llvmpipe） | 结论 |
|---|---:|---:|---|
| `fill` 着色器密集，2400×1080 | 23.84 ms/帧（41.9 fps） | 266.73 ms/帧（3.7 fps） | **GPU 快 11.2×** |
| `fill` 着色器密集，1280×720 | 14.90 ms/帧（67.1 fps） | 101.92 ms/帧（9.8 fps） | **GPU 快 6.8×** |
| `pbuf` 纯清屏，2400×1080 | 2.25 ms/帧 | 2.01 ms/帧 | 打平（清屏对 GPU 最不利） |
| `window` 清屏 + 呈现，2400×1080 | 50.18 ms/帧（19.9 fps） | 20.12 ms/帧（49.7 fps） | 软件快，见下 |

窗口那一格的拆法（2400×1080，ms/帧）：zink = 渲染 2.25 + X 传输 17.66 + **回读 30.27** = 50.18；
llvmpipe = 渲染 2.01 + X 传输 18.12 + 回读 0（像素本来就在内存里） = 20.12，残差 −0.01 就是噪声，
这一格同时是模型的自检。要消掉回读 + 传输只能走 dma-buf 直传，而这台机的 X server 是应用进程
里的 bionic Xorg，拿不到 `/dev/dri`/`/dev/dma_heap`，DRI3 停在 `Could not get DRI3 device`。
做法与原始输出：[evidence 174](design/evidence/174-present-cost-split-20261125.md)。

> 注意：这一节是 X11 过渡路径的旧测量（2026-11-25），正式形态已改为 WD / dma-buf 直连，
> 数字不能代表现在的呈现开销；保留作 GPU 着色器加速的参照。

## 历史记录

本文在 2026-12-31 18:40 重写：旧的 2026-11-24 五轮总表、2026-11-27 PRoot 采样、以及
0.0.40–0.0.57 各代 loader 级单次成本小节已从正文移除（旧正文见 git 历史）。原始记录仍在：

- `docs/design/evidence/bench-{husk,proot,proot-distro}-20261124-1640-il.log`
- `docs/design/evidence/349-proot-husk-device-comparison-20261127.md`
- `docs/design/evidence/bench-20261202-interception.md`
- 0.0.56 轮（已作废，仅存档）：`docs/design/evidence/bench-{husk56,proot,proot-distro}-20261231-1046-il.log`、
  `bench-*-20261231-1103-apt.log`、`bench-loader-path-20261231-1103-il.log`
- 本轮：`docs/design/evidence/bench-{husk57,proot,proot-distro}-20261231-1826-il.log`、
  `bench-*-20261231-1824-apt.log`、`bench-loader-path-20261231-1824-il.log`、
  `bench-20261231-v57-exec-ab.log`、`bench-20261231-v57-regression.log`；
  同轮复跑 `bench-*-20261231-1816-il.log`

当前结论只以上面的 2026-12-31 18:26 总表为准。
