# Husk 运行时机制清单（当前在线状态）

> 最后更新：2026-12-31（0.0.58 之后）
> 用途：**换人或换 AI 接手时先读这一份**，再读 `PROJECT-MEMORY.md`（目标与硬约束）、
> `STATUS.md`（事实进度）和 `docs/RESULTS.md`（真机结果）。
> 这里只写**现在真的在跑的机制**：在哪、默认开不开、怎么验、哪里会坑。
> 数字、结论一律标 FACT / INFERENCE / UNKNOWN；没有真机验证的不写成"已完成"。

## 0. 先分清三层

| 层 | 是什么 | 位置 |
|---|---|---|
| **加载器 / 运行时**（本仓库） | `libld.so`：GOT 槽位 + syscall 入口拦截、路径翻译、exec 策略、GPU 环境注入 | `runtime/crates/path-shim/`（`lib.rs`、`procview.rs`、`boot.rs`、`execpolicy.rs`、`gpuenv.rs`、`plan.rs`、`rootcache.rs`），出厂物 `dist/husk-arm64.tar.gz` |
| **应用壳**（LinuxHub 2.0，另一个仓库） | 初始化、覆盖安装、会话启动、诊断通道、键盘/无障碍、桌面 UI | `Documents/Codex/2026-08-10/linuxhub/LinuxHub-2.0` |
| **应用仓库**（独立） | Electron 系（VSCode / Claude Desktop / Chromium）离线包与"更多应用" | 不在本仓库 |

本文件只描述第一层；应用到第二/三层的问题，先确认不是本层造成的。

## 1. 在线机制总表

| # | 机制 | 默认 | 代码入口 | 一句话 |
|---|---|---|---|---|
| 1 | 路径翻译与拦截 | 开 | `lib.rs` `abs_guest()` / `boot.rs` | 不用 ptrace：改 GOT 槽位 + 覆盖 syscall 入口，把 guest 绝对路径映射到 `$NR_ROOTFS/...` |
| 2 | 路径身份统一（P0） | 开 | `lib.rs` `own_*`（7863+）、dirfd/chdir 失效 | 文件归属按路径前缀推，dirfd 相对路径不再落宿主树，fd 号复用即失效缓存 |
| 3 | exec 统一接口 | 开 | `execpolicy.rs` `ensure_args()` | 沙箱/Firefox/Electron 参数只在 `execve` 补一处，壳脚本时代结束 |
| 4 | 加载器参数跨 `env -i` 传播 | 开 | `lib.rs` 10931+ | 子进程被清空环境也不会掉 `NR_LD`/`NR_LIBRARY_PATH`，不再 SIGSYS(159) |
| 5 | `/sdcard` 词法折叠 | 开 | `lib.rs` `2087` | 树内 `..` 就地回退放行、折出界仍拒；`mkdir -p`/`cd ..`/`realpath` 恢复正常 |
| 6 | 路径缓存三层 + 挂载表按戳刷新 | 分阶段 | `lib.rs` 6565+、`mnt_stamp_stat()` | 位掩码 `NR_PERF_CACHE`：1=cwd、2=fd→路径、4=父目录；挂载表看 `statx` 的 mtime+size 戳，戳变才重读（次数节流只剩兜底与对照实验） |
| 7 | `stat` 父目录快路 | 开（`NR_PERF_CACHE` bit 4） | `lib.rs` 6757/6908 | `lstat` 直接返回；`stat` 先做 `AT_SYMLINK_NOFOLLOW` 探测，非软链直接命中，最终段是软链才回退完整解析 |
| 8 | GPU 环境注入 | 开 | `gpuenv.rs`、`plan.rs` | 按**节点**判 GPU 家族（Mali/Adreno/DRM/软件），注入 ICD/Zink/GLES；不按机型名硬编码 |
| 9 | `/proc` 统一视图 | 开 | `procview.rs`、`lib.rs` | 合成文件（version/uptime/status/mounts/net/*/sysctl/inotify 等）与 `<pid>/{exe,cwd,root}` magic link 统一判定；`access`/`stat`/`open`/`readlink`/`realpath`/xattr 一致 |
| 10 | `ld.so.cache` 重写 | 开 | `rootcache.rs` | 把 guest 的 `ld.so.cache` 交给 glibc，条目路径改写成宿主真实路径 |
| 11 | fork/exec 语义 | 开 | `lib.rs` `fork`/`dofork` 钩子 | `NR_FORK_DOFORK=0` 可整层回退（归因开关） |
| 12 | Chromium/Electron 兼容 | 开 | `execpolicy.rs` `chromium_like()` | 三条判定：名字表、同目录 `chrome-sandbox`、同目录 `chrome_100_percent.pak` 或 `resources/app.asar`；命中才注入 `--no-sandbox` / `--ozone-platform=wayland` / `--disable-gpu`，子进程按 `--type=` 幂等 |
| 13 | 静态 ELF 真实路径视图 | 开 | `execpolicy.rs` `static_elf()` + `ExecEnv::prepare` | 没有 `PT_INTERP` 的 ELF 不加载我们，就把它看到的 `HOME`/`XDG_*`/`TMPDIR`/`PWD` 换成 rootfs 真实路径 |

## 2. 逐条说明

### 2.1 路径翻译与拦截（FACT）

- 做法：加载器在 `boot.rs` 里按构建期外部符号表写 GOT 槽位（`boot.rs` 头注释：加 load bias、
  逐项写槽），所以是**进程内 interpose**，不是 ptrace/虚拟机。
- 另有内核入口兜底：直接 `syscall(SYS_newfstatat/...)` 的程序也走同一套（`lib.rs` 9158 附近的
  raw syscall 分派表），这是 Chromium 那类不经过 libc 的程序的必需项。
- **Bun 的真实路径视图（0.0.55）**：`execpolicy::bun_elf()` 按 ELF 头 512 KiB 内的 `BUN_1.` 符号版本串判定 Bun 运行时（含 `bun build --compile` 单文件）；boot 时置 `EXE_REAL_VIEW`，`getcwd`/`readlink(at)`/`realpath` 返回 rootfs 真实路径，`ExecEnv::prepare` 把 HOME/XDG_*/TMPDIR 换成真实路径，`bun_argv()` 把 argv 里 guest 存在的绝对路径换成真实路径；`/sdcard` 等共享存储与 `/proc`、`/dev`、`/sys` 原样。用于绕开 Bun raw syscall 与 libc 路径翻译视角不一致的问题（实测 `bun x.js` ENOENT、opencode 无法启动）。
- **QQ 的 XWayland 兼容路径（0.0.53）**：`execpolicy` 只对 `/opt/QQ/qq` 注入 `--ozone-platform=x11`，其余 Chromium/Electron 应用仍默认 Wayland。
- **WPS/CEF 的 XWayland 与 ICD 隔离（0.0.54）**：XWayland 本地 socket 存在时，只对 WPS 进程补 `GDK_BACKEND=x11`；仅 CEF 子进程（`wpsoffice Run .../libjsapibrowser.so`、`promecefpluginhost`）在 `ExecEnv::prepare` 中移除继承的 `VK_ICD_FILENAMES`/`VK_DRIVER_FILES`、跳过 `/etc/husk/gpu-env` 同名槽并写入 WPS 自带的 `addons/cef/vk_swiftshader_icd.json`；桌面、WPS 主进程与其他应用继续用设备级 PanVK。
- **统一 `/proc` 视图（0.0.52）**：`procview.rs` 集中判定合成文件与 `/proc/<who>/{exe,cwd,root}`
  magic link；`open` / `stat` / `statx` / `readlink` / `access` / `realpath` / `chdir` / xattr /
  `statfs` / `pathconf` 全部接入。`<pid>/{exe,cwd,root}` 支持 `self` / `thread-self` / 数字 pid /
  `task/<tid>`，非 guest 进程继续拒绝；`/proc/sys/fs/inotify/*` 三项补齐；`access()` 与 `open()`
  对合成文件给出一致读写判定，`lgetxattr`/`llistxattr` 不再因 rootfs 无 `proc` 目录而报错。
- **本进程 `/proc/<pid>/exe` 与 `/proc/self/exe` 同语义（0.0.51）**：`path-shim` 的
  `is_own_exe_link()` 识别 `self` / `thread-self` / `getpid()` 与 `task/<gettid()>` 形式，
  `readlinkat`、跟随式 `stat`/`statx`、`openat`、`access` 与 `execve` 统一读 `EXE_GUEST`
  seqlock 快照。WPS 等按数字 pid 读取 exe 的程序因此拿到 `/opt/...` 的 guest 路径，而不是
  宿主 `libld.so`；`lstat` 与 `O_NOFOLLOW` 保持内核的 `S_IFLNK` 语义。
- **`dlopen` 后补改写 + `dlclose` 后失效缓存（0.0.50）**：`boot.rs` 的 `nr_repatch()` /
  `nr_repatch_handle()` 会重扫 link_map 给新对象补 GOT。glibc 卸载对象后会复用同一
  `l_addr`，所以成功的 `dlclose()` 通过 `nr_repatch_invalidate()` 递增 generation，下一次
  repatch 清空按地址记忆的表，避免把复用地址上的新映射误判成“已改写”。这修复了
  `libvulkan.so.1` 重载后 ICC/ICD 路径回退到宿主、`ZINK: vkCreateInstance failed` 与
  WebKitGTK `failed to create dri2 screen` 的根因。
- 已知边界：**没有 userns**（本机内核 `unshare --user` → EINVAL），所以内核层没有拦截点，
  任何"真沙箱"都不成立（见 §5）。

### 2.2 路径身份统一 P0（FACT，真机验过）

- 归属：`own_lookup()`/`own_set_locked()`（`lib.rs` 7863+）按路径前缀给默认 uid/gid，
  新文件不再落成 `root:root`。`NR_OWNERS=0` 可整层回退（归因用）。
- dirfd 相对路径：不再把相对路径拼到宿主树；`chdir` 变更、结构改动（rename/unlink/mkdir/mount）
  一律整表失效；`close`/`dup2`/`dup3`/`fcntl(F_DUPFD)`/`close_range` 清对应 fd 项（提交 `20e0321`）。
- 真机证据：`/tmp` 1000:1000、`/tmp/runtime-husk` 700 属主正确、`~/p0probe.txt` 1000:1000，
  而 `/usr` `/etc` `/opt` 仍 0:0（LEDGER §44）。
- 副作用（已修）：App 侧曾经的 `chown/chmod` 补丁不再需要；`~/.config` 应回到 755、
  `mimeapps.list` 644（2026-12-06 复测确认为 `qwer:qwer 644`）。

### 2.3 exec 统一接口（FACT，覆盖矩阵见文件头）

`execpolicy.rs` 头注释写的覆盖范围，**照抄，不要扩大**：

- 覆盖：`execv` / `execvp` / `execvpe` / `posix_spawn` / `system`（最终折到 `execve` 钩子）；
  `execveat` → 折成一次 `execve`；`execveat(AT_EMPTY_PATH)` / `fexecve` → 返回 `ENOSYS`，
  靠 glibc 回退 `/proc/self/fd/N` 再到 `execve`。
- **不覆盖**：直接 `syscall(SYS_execveat, …)`（内核层没有拦截点）。所以"统一接口 = 谁也绕不过"
  这句话是**错的**，正确说法是"libc 层与 execveat 路径全覆盖，裸 syscall 不覆盖"。
- fail-open 保底：分配失败/规则所需文件缺失/目标不是 ELF → **原样放行**并写 `skip|…` 日志；
  调用方已给的参数永不覆盖；`NR_EXEC_POLICY_OFF=1` 整层关。

具体规则：

| 程序 | 补什么 | 为什么 |
|---|---|---|
| Chromium 系（`chromium_like()`，ELF + 同目录特征） | `--no-sandbox`、`--ozone-platform=wayland`、`--disable-gpu`（GPU 走软件光栅） | 无 userns；Mesa 只导 GLES 3.2，Chromium 只认 ANGLE |
| Chromium 子进程（含 `--type=`） | 不重复补，按 `chrome-sandbox`/`crashpad` 特征跳过 helper | 幂等；`crashpad` 补参数会把它弄挂 |
| Firefox（`firefox()`） | 只给**主进程**补 `-profile /opt/firefox/doro-profile` | 每个入口各建 profile 会撞锁 → 死窗口 |
| Firefox 子进程 | **不补**（`6af8f20`） | 子进程吃到 `-profile` 是标签页空白 / 139 的直接原因 |
| Electron | 放行 Node、跳过 crashpad（`9f4e33b`） | 否则 Node 主进程被当沙箱子进程处理 |

### 2.4 加载器参数跨 `env -i`（FACT）

- 现象（修前）：`env -i /bin/sh -c 'echo alive'` → `Bad system call`，rc=159（128+31 SIGSYS）。
- 修法（`17f1ba8`）：在 exec 钩子里按**本进程** `environ` 记住加载器级变量，子进程 envp 缺失时补回去；
  用户显式给的值优先。取值来源不能只用 `environ`/`boot::envp()`（实测两者在钩子里都可能拿不到）。
- 验证：`env -i NR_ROOTFS=… NR_LD=… NR_LIBRARY_PATH=… /bin/sh -c 'echo ok'` → rc=0（2026-12-06 真机）。

### 2.5 `/sdcard` 词法折叠（FACT）

- 规则：`/sdcard` 下的 `.`/`..` 先做词法折叠，仍在树内就放行；折出界（`/sdcard/../../system/x`）
  仍然拒绝（EACCES）。实现在 `lib.rs` 2087 `fold`。
- 已知取舍（代码注释原文）：`/sdcard/a/link/..`（链接指向别处）与内核语义不同，现在按词法；
  这类路径目前 ENOENT。
- 验证（2026-12-06 真机）：`mkdir -p …/fold2/sub` 真建出；`cd ..` 两级；`stat …/sub/..` 成功；
  `realpath` 正常；`mkdir -p /sdcard/../../system/hack2` → 权限不够（安全性质未破）。

### 2.6 路径缓存三层（FACT）

- 位掩码（`lib.rs` 6565–6567）：`1`=cwd、`2`=fd→路径、`4`=父目录 fd；`7` 全开。
  `NR_NOCACHE=1` 优先级最高，一律清零。
- 分阶段启用：全新容器第一轮宿主发 `NR_PERF_CACHE=0`，预热标记落地后每轮发 `7`。
- 失效纪律：结构改动（rename/unlink/mkdir/mount）与 `chdir` → 整表失效；fd 号复用 → 清对应项；
  `rootfd()` 存活校验**不能**节流（节流过，`/usr/bin/bash` 直接 ENOENT）。
- 挂载表：`/run/husk/mounts` + 进程内缓存。**正常路径是比戳**：对表文件做一次
  `statx(STATX_MTIME|STATX_SIZE)`，戳没变就直接用内存里的表；先取戳后读文件（取戳失败才退回
  次数节流，`NR_MNT_EVERY` 默认 **0**）。0.0.56 起戳检查默认每 32 次 `mnt_ensure` 做一次
  （`NR_MNT_STAMP_EVERY=1` 恢复每次查；本进程 mount/umount 仍即时失效；跨进程 mount 可见性
  窗口最多 32 次路径解析）。为什么当时不再按次数**重读整份表**：`NR_PERF_CACHE=7` 时「每 32
  次解析重读一次整份表」在合成器里每帧都撞上，真机实测开缓存 p50 20.8 µs / max 1.47 ms、关缓存
  p50 28.0 µs / max 0.85 ms——开缓存反而出现周期性尖峰（总账 §117）。
- **`stat` follow 快路已收口**：父目录缓存先用 `AT_SYMLINK_NOFOLLOW` 的 `newfstatat` 探测，非软链直接返回，
  最后一段是软链才回退完整解析；`lstat` 走同一条结果快路。`stat` × 20,000 在两条参考机上实测
  23.63→13.39 µs（RMX3357）和 22.73→15.67 µs（PLE110）；12-03 的 5.1× 在同一出厂 loader 上未复现，
  不能当作全局承诺。
- **第三轮：exec 热路径与加载器启动（2026-12-31，loader `f39c4e84…`，0.0.57 发布；0.0.58 保留，只撤回了 `openat2` 快路）**：
  - exec 策略探测一次打开目标 ELF、同时拿到 ELF 头 + 程序头 + `.dynamic`/`.dynstr`（静态 ELF / 动态解释器 / Bun / Chromium 判定共用），fail-open；Bun 只扫 `.dynstr` 的 `BUN_1.`；`main_is_bun` 直接读已映射的 `.dynstr`。
  - ~~`/etc/husk/gpu-env`、`/run/husk/mounts` 走 `open_guest_rooted()`（`openat2(RESOLVE_IN_ROOT)`）~~：**0.0.58 撤回**。Android app 域 seccomp 把 `openat2(437)` 变成 `SIGSYS`，直接杀进程 / handler 跳过指令关掉 ROOTFD；现在回到 0.0.56 的逐段解析。挂载表戳仍对已开 fd 做 `statx(AT_EMPTY_PATH)`。
  - `nr_boot`：每个对象单次 `PT_DYNAMIC` 扫描 + 几何校验缓存；互置名表开放定址哈希 + 预计算 FNV；relocation 去重复 `map.contains`；GOT 页 `mprotect` 按页缓存；`INTERP_HASH_SIZE` 8192→2048；进程名取 auxv `AT_EXECFN`（回退 `/proc/self/cmdline`）；初始 env 指针表快照（取代每次读 `/proc/self/environ`）。
  - `host_cwd_into()` 先 `getcwd(2)`，失败回退 `readlink(/proc/self/cwd)`。
  - 实测（RMX3357，r2404）：`/usr/bin/true` 单次 exec 4.36→2.98 ms（−31%，原生 2.00 ms）；路径层单次成本与 0.0.56 持平（0.0.58 实测 `stat` 2.51 µs、`open`+`close` 3.69 µs）。
- **0.0.58 `SIGSYS` 修复（2026-12-31，loader `67755371…`）**：撤回 `openat2(RESOLVE_IN_ROOT)` 快路（`open_guest_rooted()` 删除，`gpuenv.rs` 的 `open_guest()` 与 `mnt_open_table()` 恢复逐段解析）；`SIGSYS` handler 只在保存的 `pc` 确实指向 `svc #0`（`0xD4000001`）时才 +4，否则保持原 `pc`（kernel 4.19 进 handler 时 `pc` 已指向 `svc` 之后，无条件 +4 会跳掉保存返回值的 store，调用方拿回 ROOTFD 号并 `close()` 掉 → 全盘 EBADF、`/bin/sh` 126）。kill 家族分支（129/130/131）与 table 分支同一写法一并修正。App 内真机：`gvfs-udisks2-volume-monitor` rc=0、回收站/任务管理器正常、GNOME 稳定。
- **第二轮快路（2026-12-31，loader `10ae1f44…`，0.0.56 发布；loader 级验证）**：
  - `ident_sync()` 增加无锁快路（`IDENT_PUB == FAKE_ID` 直接返回，不再每条路径 `gettid`）；`fake_id_update()` 仍走慢路径发布。
  - `rootfd_ready()` 拆开“是否初始化”与“存活校验”：缓存命中的热路径不 fstat；真正把 ROOTFD 交给内核的慢路径前仍调 `rootfd()` 验活（不按次数节流）。`close()` 只在 fd 号撞上 ROOTFD 时才复核存活。`virt_open()` 对非 `/proc`、`/sys` 路径前缀短路；`owners_on()` 结果缓存。
  - `/run/husk/mounts` 的真实宿主路径只解析一次；戳检查默认每 32 次 `mnt_ensure` 做一次（`NR_MNT_STAMP_EVERY=1` 恢复每次查；自身 mount/umount 仍即时失效）。跨进程 mount 可见性窗口最多 N 次路径解析。
  - `open` 非创建快路：仅 `O_CREAT`/`O_TMPFILE`/`O_PATH` 之外的 open、且 PFD 缓存开启时，命中父目录 fd 缓存后 `openat(pfd, name, flags|O_NOFOLLOW)`，dirfd 单组件直接 `openat`；任何失败或最终段是软链均回落完整解析。缓存键 >=192 字节不入表（避免长路径漏 fd）。
  - 实测（RMX3357，r2404，mounts 非空，`NR_PERF_CACHE=7`）：`stat` 12.52→2.38 µs，`open`+`close` 17.45→3.53 µs；`strace -c` 核心循环 `stat` 1 条 `newfstatat`/op + 1 `statx`/32，`open` 为 `openat`+`close` + 1 `statx`/32。详见 `docs/BENCHMARKS.md`。

### 2.7 GPU / DRM（FACT；VA-API 720p 已通，1080p/High 仍 FAIL）

- `plan.rs`：按**节点**（`/dev/kgsl-3d0`、`/dev/mali0`、DRM 节点）判家族，理由写进日志，
  没适配器的家族明确降级到软件，不按机型名硬编码。
- `gpuenv.rs`：注入 ICD / Zink / GLES 环境；`NR_GPU_DEFAULT_OFF` / `NR_SANDBOX_DEFAULT_OFF`
  是 bisect 开关；`NR_FORCE_SOFTWARE_GPU` 强制软渲。
- DRM 节点 shim：`is_drm_node()` + `drm_node_stat()` 让 `stat` 说"这是字符设备"（否则应用认为没 GPU）；
  `NR_DRM_SHIM_OFF` 可关。
- **视频边界**：`husk_drv_video.so`、`libgstvaapi.so`、`libva_node_shim.so` 已随包，`vaapih264dec` 720p Constrained Baseline 已真机通过；
  1080p 与 High profile 在 12–25 帧后停摆，仍是 FAIL，`vainfo` 仍可能 SIGSEGV；Chromium 仍按 `--disable-gpu` 走。不要把“720p 可解”扩写成“硬解全通”。

### 2.8 `/proc` 与合成文件（FACT）

- `virt_open()`：`/proc/version` 这类合成文件按 memfd 提供，`stat` 与 `open` 必须一致
  （否则 `oosplash` 认为"没挂载"直接退出）。
- `/proc/net/*`：`NR_NETIF` 注入接口表；netlink 默认走拦截，`NR_NL_OFF` 设了就跳过，
  因为宿主 netlink 与 guest 视图不一致。
- Chromium 的两处 `/proc` 事故已经修：`/proc/<pid>/status` 曾被错开成 O_RDWR memfd；
  `openat(proc_fd,"self/fd/")` 曾被 dirfd 逃逸防护误拒（LEDGER §47）。

### 2.9 静态 ELF：真实路径视图（FACT，已实现并回归）

静态程序不加载 `libld.so`，GOT 槽位和 libc 折返一条都碰不到，**路径原样进内核**。这不是某个应用
的毛病，`busybox-static`、部分 Go/Rust 单文件 CLI 都一样。

实测（PLE110 / Android 16，`/usr/lib/chatgpt/resources/codex`，287 MB 静态 Rust 二进制）：

```
mkdirat(AT_FDCWD, "/home/husk/.codex", 0777) = -1 ENOENT
mkdirat(AT_FDCWD, "/home",             0777) = -1 EROFS      ← Android 的 / 是只读挂载
```

于是它的 sqlite 状态初始化失败，ChatGPT 桌面端直接 `bootstrap failed to start the main app`。
`--no-sandbox` 与这条无关（不带是 SIGTRAP，带了也救不了静态路径）。

规则（通用，不是任何应用的特判）：

- 判定 `static_elf()`：ELF64 小端、`e_phnum ≤ 512`、**遍历程序头没有 `PT_INTERP`**；读失败/格式
  不认识一律 false（fail-open，按动态处理）。
- 处理：`ExecEnv::prepare(envp, static_target)` 把 `HOME` / `CODEX_HOME` / `XDG_CONFIG_HOME` /
  `XDG_DATA_HOME` / `XDG_CACHE_HOME` / `XDG_STATE_HOME` / `TMPDIR` / `PWD` 这几个**绝对 guest 路径**
  加上 `$NR_ROOTFS` 前缀（已经是真实路径的不重复加）。动态程序的 envp 一个字节不动。
  0.0.40 起该路径已在 Chromium/Electron 真机回归（evidence 395/396）。
- 账：`static-elf|real-paths|<path>` 写进 `tmp/nr-execpolicy.log`；`NR_EXEC_POLICY_OFF=1` 整层可关。
- **边界**：静态程序硬编码 `/usr/lib/xxx` 这类绝对路径时这条救不了；Android 侧直接 exec、
  完全没经过加载器的进程也不在覆盖范围内。

## 3. 环境开关全表（改行为前先看这里）

| 变量 | 默认 | 作用 | 备注 |
|---|---|---|---|
| `NR_ROOTFS` / `NR_LD` / `NR_LIBRARY_PATH` | 必填 | 根、加载器、库路径 | 跨 `env -i` 传播 |
| `NR_PERF_CACHE` | 分阶段 `0`→`7` | 缓存位掩码 | 1=cwd 2=fd→路径 4=父目录 |
| `NR_NOCACHE` | — | 强制全关 | 优先级最高 |
| `NR_MNT_EVERY` / `NR_MNT_REFRESH` / `NR_MNT_DEBUG` | 0 / 开 / — | 挂载表按戳刷新；`NR_MNT_EVERY=N` 只用于手工对照实验 | `NR_MNT_REFRESH=0` 关掉重读 |
| `NR_OWNERS` | 开 | P0 默认归属 | `=0` 回退 |
| `NR_SHARED_STORAGE` | 开 | `/sdcard` 折叠 | `=0` 回退 |
| `NR_EXEC_POLICY_OFF` / `NR_EXEC_POLICY_LOG` | 关 / — | exec 策略整层开关与日志 | bisect 用 |
| `NR_SANDBOX_DEFAULT_OFF` / `NR_GPU_DEFAULT_OFF` | 关 / 关 | 不注入沙箱/GPU 默认值 | bisect 用 |
| `NR_FORCE_SOFTWARE_GPU` | — | 强制软件渲染 | — |
| `NR_FAKE_UID` / `NR_FAKE_GID` / `NR_FAKE_ROOT` | 1001/1001/— | 身份与"假 root" | `NR_FAKE_ROOT=0` 关掉 |
| `NR_FORK_DOFORK` | 开 | fork 语义 | `=0` 回退 |
| `NR_SIGSYS` / `NR_SIGSYS_LOG` | `table`（默认） / rootfs `tmp/` | seccomp TRAP 的应答与日志 | 文档化回退接口返回 `ENOSYS`，其余未知 TRAP 返回 `EPERM` 并跳过原 syscall（不执行被禁调用）；`log` 保留致命诊断，旧的 `enosys` 一刀切模式已退役 |
| `NR_NETIF` / `NR_NL_OFF` | — / — | `/proc/net/*` 接口表、关 netlink | — |
| `NR_DRM_SHIM_OFF` | — | 关 DRM 节点 shim | — |
| `NR_V4L2_AUDIT` | — | V4L2 审计日志 | — |
| `NR_DEBUG` / `NR_DEBUG2` | — | 分级调试输出 | — |

## 4. 最近几天改了什么（12-04 → 12-06，28 个提交）

| 组 | 提交 | 内容 |
|---|---|---|
| 路径身份 | `f0b3e3b`、`20e0321` | P0 归属/dirfd/chdir/fd 复用；fd 记账收口 |
| exec 统一接口 | `90e40ce`、`6af8f20`、`9f4e33b`、`9fe2025`、`b34ef45`、`0813937`、`e87b337` | 策略搬进 `execve`；Firefox 子进程不再补 `-profile`；Electron Node/crashpad 例外；fork 映射；Wayland 默认与合成 MAC；父目录权限检查不再竞态反查 fd；`syscall()` 折返 errno（Chromium mojo 集体 SIGTRAP） |
| 共享存储 / 环境 | `fe26a42`、`17f1ba8`、`b836369` | `/sdcard` 折叠；`env -i` 传播；父目录快路不再吃掉 `NOFOLLOW` |
| 性能 | `5ee382c`、`41d570b` | 缓存分层位掩码；FDC 8→64、单槽父目录快路、挂载节流 128→32 |
| 发行 | `3c5161f`、`3884b73` | `v0.0.40` 与文档对齐 |
| 账本 | `145a18d`…`48ee9e4`、`2e027bd`、`12d09ad` | §42–§50：默认浏览器归因、远程首帧、P0、Electron/Chromium、缓存复测、`stat` 快路缺口 |

## 5. 未结案（别当结论用）

| 项 | 状态 | 账本 |
|---|---|---|
| 5× 缓存提速 | **未复现**：同机出厂 loader 23.63 → 13.39 µs（1.76×）；12-03 的 3.77 µs 来自 `59773c63`（1,328,640 B，未出厂） | §49 §50 |
| `stat` 父目录快路 | 已收口：`lstat` 直接命中；`stat` 先按 nofollow 探测，非软链直接命中，软链回退完整解析；两机 `stat × 20,000` 实测见 `BENCHMARKS.md` | §49 §50 |
| 门禁 A | 0.0.39 树 `PASS=38 FAIL=0 SKIP=0`；0.0.48 无树侧新变更，沿用该基线 | 358 |
| GPU 硬解 / VA-API | 标准 VA-API 720p Constrained Baseline 通过；1080p / High profile FAIL；`vainfo` 可能 SIGSEGV，Chromium 走 `--disable-gpu` | LIMITATIONS、367 |
| Chromium 长尾 | 真实网络网页、登录态、多标签、renderer 长稳、输入法/剪贴板/文件选择器 | §47 |
| 远程桌面 | 双鼠标、鼠标移出卡死、小窗花屏（LinuxHub/HuskWD 侧） | §43 §45 |
| 静态 ELF 规则 | 0.0.40 已在 Chromium/Electron 真机回归（evidence 395/396）；静态 ELF 仍不能获得完整路径隔离 | §51 |

## 6. 真机验证通道（RMX3357）

```bash
# 状态
adb shell 'content call --uri content://com.linuxhub.myth.diagnostics --method status' | grep -o 'initialized=[a-z]*'

# 在 guest 里执行一条命令（结果 base64 回传）
/tmp/gexec.sh 'python3 -c "import os;print(os.getuid())"'

# 桌面
adb shell "am start -n com.linuxhub.myth/com.java.myapplication.DiagnosticsActivity --ez start_desktop true"
```

注意：这个通道**没有** `DISPLAY`/`WAYLAND_DISPLAY`，GUI 程序要自己补 `DISPLAY=:0` 与
`XAUTHORITY`；容器内 `NR_PERF_CACHE=7` 表示走预热路径。

## 7. 一句话给接手的人

机制都收敛到两层：**加载器层只管"路径/身份/exec/GPU 环境"**，应用层只管"初始化/会话/UI"。
新问题先定位到层，再改；改完必须有真机数据，并把"没验的"写清楚。历史上吃亏最多的三件事：
壳脚本被绕过、缓存没失效、以及把一次测量当成产品承诺。
