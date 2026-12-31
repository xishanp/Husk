# 基准

> **口径（2026-12-31）**：本文当前对比数字来自同一次同机、同 rootfs、同脚本的轮转实测，
> 比较对象只有 **Husk 0.0.56** 与 **PRoot / proot-distro**（不拼接跨代 loader 或历史轮次的数据）。
> 原始日志在 `docs/design/evidence/bench-{husk56,proot,proot-distro}-20261231-1046-il.log` 与
> `bench-*-20261231-1103-apt.log`，harness 在 `docs/design/evidence/bench-20261231-harness/`。

## 测了什么

| 项 | 值 |
|---|---|
| 设备 | RMX3357（联发科 MT6893 / Mali-G77 MC9 / arm64），Android 13（SDK 33），kernel 4.19.191，4 KiB 页 |
| 用户态 | Ubuntu 24.04.4 LTS，glibc 2.39，测试 rootfs `/data/local/tmp/r2404` |
| 运行器 · Husk | 0.0.56 loader，sha256 `10ae1f44f8aa9b63480d4731ec357b812eded1a495e9127adaea1e380e8873cc`（1,529,344 B），`NR_PERF_CACHE=7` |
| 运行器 · PRoot | LinuxHub 2.0 原样发货的 `proot`（sha256 `03ec75690868832ad6317877d3da0f0238c283cdc50aad5911cf54e5315405b6`），参数 `--link2symlink -0 -r <rootfs> -b /dev -b <rootfs>/dev/shm:/dev/shm -b /proc -b /sys` |
| 运行器 · proot-distro | 同一个 PRoot 二进制，换成 proot-distro 的调用方式（`--kill-on-exit --link2symlink --sysvipc`，只绑定 `/dev` `/proc` `/sys`） |
| 沙箱 | adb shell（uid 2000），无 root / 无 Shizuku / 未解 Bootloader / 无虚拟化；三个运行器读同一个 rootfs 目录 |
| 时间 | 2026-12-31 10:46–11:03（CST）；主基准 3 轮轮转、块间 15 秒冷却；`apt-get update` 与 loader 微基准各另测 3 轮 |
| 电量 | 60–61%；电池温度 27.5–28.4 °C；全程 USB 供电（不在电池上） |

两个决定这张表算不算数的细节：

**三个运行器读的是同一个目录，不是三份拷贝。** rootfs 只有一棵树，Husk、proot、proot-distro
都把根指到 `/data/local/tmp/r2404`。没有可比的校验和，因为没有复制——两次取样之间变的文件，
三个运行器同时看得见。

**运行器是轮转的，不是跑完一个再跑下一个。** 每轮内三个运行器轮流跑同一份
`measure.sh`，块间冷却 15 秒；每项 3 轮取中位数。原始日志里逐轮记了每项的值和取样前后的
电池温度，可以复核漂移。

复现：

```sh
# 设备侧 run.sh / prep.sh / measure.sh / aptbench.sh 见
# docs/design/evidence/bench-20261231-harness/
python3 docs/design/evidence/bench-20261231-harness/drive.py   # Husk 0.0.56 / PRoot / proot-distro × 3 轮
```

## 总表

| 维度 / 项 | Husk 0.0.56 | proot | proot-distro | Husk 相对 proot |
|---|---:|---:|---:|---:|
| **1 · 启动** | | | | |
| 冷启动到 `/bin/true`（含 adb） | 91 ms | 100 ms | 108 ms | 1.1× |
| `apt-get update` 热 | 4,719 ms | 8,449 ms | 8,619 ms | 1.8× |
| **2 · 进程与 syscall 密度** | | | | |
| fork+exec × 100 | 721 ms | 589 ms | 599 ms | 0.8× |
| `/bin/true` × 50 | 439 ms | 305 ms | 298 ms | 0.7× |
| shell 循环 1000 次 | 27 ms | 33 ms | 33 ms | 1.2× |
| `getpid` × 20 000 | 108 ms | 158 ms | 160 ms | 1.5× |
| `stat` × 20 000 | 250 ms | 15,431 ms | 9,824 ms | **61.7×** |
| `open`+`close` × 20 000 | 682 ms | 14,308 ms | 10,709 ms | **21.0×** |
| `make -j4`（200 目标链接） | 9,005 ms | 12,481 ms | 12,237 ms | 1.4× |
| **3 · 文件 I/O** | | | | |
| `find /usr` | 354 ms | 20,617 ms | 14,853 ms | **58.2×** |
| `tar` 打包 `/usr/share/doc` | 136 ms | 9,462 ms | 8,216 ms | **69.6×** |
| `grep -r` 头文件树 | 231 ms | 2,597 ms | 2,631 ms | **11.2×** |
| 顺序写 256 MB | 1,209 ms | 1,268 ms | 1,222 ms | 1.0× |
| 顺序读 256 MB（页缓存） | 87 ms | 229 ms | 255 ms | 2.6× |
| 1,000 小文件建删 | 227 ms | 916 ms | 943 ms | 4.0× |
| 本地 `git clone` + `status` | 849 ms | 6,854 ms | 7,244 ms | **8.1×** |
| **4 · 包管理与开发工作流** | | | | |
| `dpkg -l` | 62 ms | 119 ms | 130 ms | 1.9× |
| `apt-get -s install` 解析 | 1,801 ms | 7,161 ms | 7,588 ms | 4.0× |
| `gcc` 编译 hello | 193 ms | 553 ms | 848 ms | 2.9× |
| `python3` import json | 134 ms | 151 ms | 169 ms | 1.1× |
| **8 · 兼容性** | | | | |
| `bash` / `git` / `python3` / `gcc` / `make` / `node` / `nano` | 可用 | 可用 | 可用 | — |
| `vim` | 未装 | 未装 | 未装 | — |

`Husk 相对 proot` 是 proot ÷ Husk：61.7× 表示 Husk 在本条件下快 61.7 倍；小于 1 表示 PRoot 更快。
`proot-distro` 列用的是同一个 PRoot 二进制、不同调用参数，作为"其他容器运行器"的对照；
它和 PRoot 的差异多数在 20% 以内，不改变结论。

读表时必须带上的边界：

- **`dpkg -l` 一行只表示读 status 的时间。** r2404 的 `/var/lib/dpkg/status` 里
  `gvfs-backends` 有重复条目，`dpkg -l` 解析到一半会告警退出；三个运行器同样受影响，
  计时仍然有效，但不能当成正常发行版的 `dpkg -l` 成绩。
- **未测**：`python3` import numpy（r2404 未安装，NA）；`apt-get update` 冷启动（删索引后重下，
  本轮未测）；桌面会话冷启动、GUI 首帧、交互延迟（需要 App 提供的桌面会话，不属于本次
  `/data/local/tmp` 纯命令行基准，见下方"独立证据"）。
- **`getpid` × 20,000 含 Python 进程启动固定成本**（对照项 `python3 import json` 134 ms 就包含
  启动），所以这一行 108 ms 不是 20,000 次 `getpid` 的纯 syscall 成本；单次成本见下一节。
- **`shell 循环 1000 次` 也含 `/bin/sh` 启动成本**，绝对值很小，别看倍数。
- 温度与电量是实测值：3 轮内电池温度 27.5–28.4 °C、电量 60–61%，没有出现此前 2026-11-24
  那轮 1.5–1.8× 的热漂移；仍然做了轮转，避免把谁先跑记到谁头上。

## 单次调用成本（Husk 0.0.56，loader 级）

同一台 RMX3357、同一份 r2404 rootfs，`bench-path.py`：先 warmup 2,000 次，再 5 轮 × 20,000 次
取最小值，3 次重复取中位数。它直接执行 0.0.56 loader，不经过总表的 shell 计时包装，所以
绝对值与上表**不能互相换算**，只在本节内部比较：

| 操作 | Husk 0.0.56 |
|---|---:|
| `stat` 绝对路径 | 2.51 µs |
| `stat` 相对路径 | 2.57 µs |
| `lstat` 绝对路径 | 2.46 µs |
| `stat` 目录 | 2.40 µs |
| `stat` 不存在 | 8.13 µs |
| `open` + `close` | 3.66 µs |
| `getpid`（对照，不碰路径） | 0.21 µs |

`getpid` 是对照组：它不走路径解析，用来证明变快的是路径层而不是整机被虚标。
PRoot 没有在同一微基准里重跑；它在总表 `stat` × 20,000 里是 15,431 ms（≈772 µs/次，
含启动开销可忽略），与 Husk 微基准的 2.51 µs 相差两个数量级——两个数来自不同脚本，
只用于说明量级，不写成新的比例。

## 为什么

差距跟着 syscall 与路径密度走，这正是两种设计的区别：

- **Husk 不拦截 syscall。** 路径虚拟化在装载时做一次（改写每个对象的 GOT），之后程序自己的
  `svc` 直接进 Android 内核。所以纯 syscall 对照项没有数量级差距：`getpid` × 20,000 108 ms
  对 158 ms、shell 循环 27 对 33 ms。
- **PRoot 用 ptrace 拦截每条 syscall。** 每个 `stat`、`open`、`close`、`readlink` 都要停住
  被跟踪进程、解码、路径翻译、再放行。本机本 rootfs 下路径密集项差得最多：
  `stat` × 20,000 **61.7×**、`tar` 打包 **69.6×**、`find /usr` **58.2×**、
  `open`+`close` **21.0×**、`grep -r` **11.2×**、`git clone`+`status` **8.1×**、
  1,000 小文件建删 **4.0×**、`apt-get -s install` 解析 **4.0×**。
- **纯 fork/exec 循环 PRoot 反而更快**：fork+exec × 100 721 ms 对 589 ms（0.8×）、
  `/bin/true` × 50 439 对 305 ms（0.7×）。这类负载没有路径解析收益，Husk 的装载/路径准备
  在每次 exec 上要花钱；原因未进一步拆分，照实写。
- **大块 I/O 基本持平**：顺序写 256 MB 1,209 对 1,268 ms（1.0×）。顺序读 256 MB（页缓存）
  本轮是 87 对 229 ms（2.6×），与 2026-11-24 那轮 1.2× 不同；原因未单独归因，照实写。
- **构建与解释器在中间**：它们是进程、路径、CPU 的混合，`make -j4` 1.4×、`gcc` 2.9×、
  `python3 import json` 1.1×、`apt-get update` 1.8×。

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

## GPU 原生加速（2026-11-25，2400×1080 = 本机 X 屏幕）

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


## 历史记录

本文在 2026-12-31 重写：旧的 2026-11-24 五轮总表、2026-11-27 PRoot 采样、以及 0.0.40–0.0.55
各代 loader 级单次成本小节已从正文移除（旧正文见 git 历史）。原始记录仍在：

- `docs/design/evidence/bench-{husk,proot,proot-distro}-20261124-1640-il.log`
- `docs/design/evidence/349-proot-husk-device-comparison-20261127.md`
- `docs/design/evidence/bench-20261202-interception.md`
- 本轮：`docs/design/evidence/bench-{husk56,proot,proot-distro}-20261231-1046-il.log`、
  `bench-*-20261231-1103-apt.log`、`bench-loader-path-20261231-1103-il.log`

当前结论只以上面的 2026-12-31 总表为准。
