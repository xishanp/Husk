# 路线图

这份文件是**对外承诺**的范围。内部口径在 [`docs/GOALS.md`](docs/GOALS.md)；两份冲突时以
GOALS 为准，并改这份文件。

## 已交付（0.0.1，2026-11-24）

- **loader + path shim**：glibc 用户态作为普通应用进程直接在 Android 内核上跑，零 `ptrace`、
  零 namespace、零虚拟化。
- **guest 基础与容器打平**：`bash`、locale、用户管理、`dpkg`、`apt`（装包与配置）、`getent`、
  `sudo`（走 guest 自己的替身），实测清单见 [`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md)。
- **会话稳定**：参考设备上 30 分钟空载，RSS 不涨、线程数与 fd 数不变、零僵尸（evidence 153）。
- **可重跑的对比**：一条命令把同一份 rootfs 交给三个运行器，数字与日志都在仓库里
  （[`docs/BENCHMARKS.md`](docs/BENCHMARKS.md)）。

## 0.0.38 追加（已发布 2026-11-29）

- **高通端 WD 桌面跑通**（2026-11-29）：合成器留在 guest、输出直接进 Android Surface 的 dmabuf，
  Adreno 825 上桌面完整上屏，动效运行在 GPU 上。真机验收结论：动效流畅、应用秒开。
  实现与缺陷记账在 HuskWD（`HuskWD-0.1.7-qcom`），本仓库保留 GPU 驱动侧（Turnip 源码构建 + H67）。
- **天玑侧随后**（2026-12-01 完成）：只换 GPU profile（PanVK + kbase），呈现链不动。

## 0.0.39（已发布 2026-12-01）

- **天玑端 WD 桌面跑通**：同一套 HuskWD 后端在 Mali-G77 上跑 2400×1080 桌面，首帧上屏、
  Xwayland 与鼠标点击、剪贴板双向、连续 30 分钟 60.69 fps（HuskWD evidence 378–380）。
  到这里两条 GPU 链都走同一条呈现链，差别只在 GPU profile 与设备节点。
- **加载器开始读 guest 自己的 `/etc/ld.so.cache`**，`realpath`/`dladdr` 交出规范化 guest 路径，
  私有库的应用（LibreOffice、Firefox）不再需要往默认目录塞软链。
- **音频双向、音视频同步、浏览器内视频、VA 资产入库**在真机收口。
- 门禁 A 在 0.0.39 树上 38/38，重复启动 20/20。

## 0.0.40（已发布 2026-12-06）

- **路径层三层缓存转正**：cwd / fd→路径 / 父目录 fd，加挂载表节流。`stat` × 20,000 在
  RMX3357 上 23.63 → 13.39 µs（1.76×，出厂 loader 复测；12-03 记的 5.1× 未复现），PLE110 上
  22.73 → 15.67 µs（1.45×）。默认 0，
  宿主 App 预热后每轮发 `7`。
- **沙箱策略与 Firefox 参数统一到 `execve`**：策略在加载器层注入，不再依赖应用壳脚本；
  `env -i` 清空环境后子进程也不再被 Android seccomp 打死。
- **Chromium 系落地**：Chromium 150 / VSCode / Claude Desktop 能在本运行时下启动、出窗口、
  跑本地 JS。GPU 仍是 `--disable-gpu` 保底。
- **共享存储修好**：`/sdcard` 上的 `..` 词法折叠、`mkdir -p`、子进程 cwd。

0.0.40 没有重跑整套门禁 A（0.0.39 树的 38/38 仍是最新一次完整结果），验收口径见
[`docs/RESULTS.md`](docs/RESULTS.md) §0.3。

## 0.0.48（2026-12-22）

- **IPC 热路径优化**：POSIX mqueue 与 SysV message queue 改用每队列 `flock` + `.husk-state` 共享 mmap，SysV semaphore 改用每组值 inode 锁 + `.husk-live` 共享状态；普通收发和信号量操作不再触碰全局 IPC 锁、重复写文本元数据或扫描目录。
- **语义补齐**：mqueue 支持自定义限制、timed I/O、`mq_notify` 与满队列等待；SysV semaphore 支持 `SEM_UNDO`、退出回收和跨进程阻塞唤醒；SysV message queue 支持 `IPC_SET`、满队列阻塞和 dirty 自愈。
- **真机验证**：RMX3357 上 `ipc-probe` 三组通过：`mq 23/0`、`shm 13/0`、`sem-msg 39/0`。未使用 IPC 的路径保持零额外开销；使用 IPC 的必要用户态成本保留，不声称内核级零损耗。

## 0.0.47（2026-12-22）

- **路径兼容层剩余入口收口**：`execl` / `execlp` / `execle` 改为 Rust 原生 C 变参，取消固定参数窗口；`freopen` / `freopen64` 保留 glibc `FILE` 语义；`glob` / `glob64` / `nftw` 补齐通配符与递归遍历回归；`dlmopen` 对非 base 命名空间的整条 `link_map` 链重新打补丁。
- **真机验证**：RMX3357 上 `coverage-probe` 整轮 PASS，包含 34 参数 `execlp`、`execle`、`freopen*`、`glob*`、`nftw` 与 `DLMOPEN_NS`。

## 0.0.46（2026-12-21）

- **身份查询缓存补上 PID 复用校验**：`PEER_CACHE` 从只按 PID 改为按 `pid + starttime` 命中；无法校验 `starttime` 不进入缓存，环境变量回退路径写缓存前再次复核。它不涉及 `NR_PERF_CACHE` 的三层路径加速。

## 0.0.45（已发布 2026-12-21）

- **会话级服务监督器完整化**：`husk-init` 支持 16 个服务、32 个参数、依赖排序与就绪/健康路径探针，按策略重启并带退避、窗口配额和日志轮转；每个服务独立进程组，停机按依赖逆序回收，单实例 pidfile 与 `init.status` 快照可观察。
- **官方入口与升级**：新增 `husk-session-init.sh`；`install-husk.sh` 同步安装 `husk-init`、入口和模板配置，升级保留已有 `services.conf`，并在覆盖前识别运行中的 rootfs 进程。
- 仍不是 PID 1：只管理会话自己的进程子树，不绕过 Android app 域能力边界。

## 0.0.44（已发布 2026-12-21）

- **身份登记 `pid + starttime` 校验**：`/tmp/.nr-ident/<pid>` 写入 `/proc/<pid>/stat` 第 22 字段；清理与读取时拒绝 PID 复用后的过期条目，`/proc/<pid>/stat` 不可读时保持保守行为。
- **反馈口径收口**：UDS `bind()` EACCES 确认是 Android shell 域限制（不是 Husk）；`/proc/net` socket 表为空列为已知限制。

## 0.0.43（已发布 2026-12-21）

- **加载器符号解析修复**：`find_sym()` 跳过 `SHN_UNDEF`，继续沿 GNU hash 链查找；修掉 Node/libuv 在 `node -e` 场景下挂住、CPU 100% 的问题。
- **身份登记清理**：`/tmp/.nr-ident/<pid>` 周期清理已退出 PID，只删除 `kill(pid, 0)` 返回 `-ESRCH` 的条目。
- **独立 ldconfig 脚本补 diversion**：`install-ldconfig.sh` 也记录 `dpkg-divert --local --no-rename`，避免 `libc-bin` 升级覆盖 wrapper。

## 0.0.42（已发布 2026-12-20）

- **安装器两处修复（LinuxHub issue #21）**：VA 资产 `husk_drv_video.so` 的 SHA-256 与实际文件对齐，不再触发 `exit 74`；`ldconfig` 与 `ldconfig.real` 同时替换为 `husk-ldconfig`，保留发行版原文件并用 `dpkg-divert` 防止 `libc-bin` 升级覆盖。
- 本版同时包含 0.0.41 之后已入库的天玑 universal PanVK 适配。

## 0.0.41（已发布 2026-12-13）

- **`openat2` 由加载器模拟**：Android app 域 seccomp 直接拦 `openat2(437)`，GNU tar 的目录 fd
  缓存拿不到，嵌套解包必 139；加载器补入口，`resolve` 位尚未逐位实现（总账 §94）。
- **空路径 `realpath` 返回 `ENOENT`**（`6bf6f4a`）；**根内真实路径 + 软链在根内重解析**（`a11c9dd`）。
- **挂载表按「表文件戳」刷新**：`NR_PERF_CACHE=7` 时不再每 32 次解析重读整份 `/run/husk/mounts`；
  真机 `os.stat × 20000` 缓存开 `p50=6.8µs / over1ms=0`，缓存关 `p50=35.7µs / over1ms=2`（§117）。
  缓存仍默认关。
- **KDE 线进灰度测试**：26.04 + Plasma 6 出完整桌面（§102–§114）；软触摸下的输入法文本未回归。

口径注意：本版的 loader 改动**不是每个壳都带** —— `Myth-Hades` 203 带 `5818d8c1…`（`openat2`
之前那版），`verse` 203 带 `f029a47b…`（含 `openat2`）。逐条对照见 `README.md` 的「当前状态」。
（当前现役 `Myth-Apollo` 207 / Husk 0.0.49 的随包 loader 已统一为 `20c8601684db…`，1,529,344 B。）

## 下一步（按挡不挡用户排，不按好玩程度排）

> 原列的两项已经交付：CI 已接入 `.github/workflows/ci.yml`（11 项检查在 `main` 全绿）；独立安装
> 已用 tarball + `install-husk.sh` + `./husk run` 跑通 `bash` 与 `apt`（evidence 130、172）。
> 以下只列仍未收口项。

1. ~~**两条 SoC 线路都改走 Wayland(WD) 呈现**~~ **已交付**：Anland 式 dmabuf 链（消费者在
   Android 侧拥有 buffer，合成器直接往里画，daemon 只搬 fd）在高通 Adreno 825 与天玑 Mali-G77
   两台参考机上都跑通，合成器在 HuskWD，X11 只作过渡。
2. **静态二进制**：不加载我们的 loader；0.0.40 起只看得到有限的环境路径视图，不能获得完整路径隔离，需要链接层答案或显式白名单。
3. **第二个发行版**：loader 是版本断言的，换树要重新验证，不是加分支。
4. **编解码零拷贝**：H.264 走平台解码器已验证；HEVC / VP9 / AV1 与相机缓冲还在拷贝。

## 不做

`root`、解 Bootloader、硬件虚拟化、`ptrace`、Termux 作为交付形态、跨机型适配，以及任何把
软件渲染说成硬件加速的说法。
