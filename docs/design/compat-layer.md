# 兼容层机制：拦在哪、漏了什么、代价多少

> 这份回答一个问题：**Husk 的路径兼容层现在有多完整，缺口在哪，代价是多少。**
> 数字全部可重跑，命令在每节末尾。缺口的实测明细见
> [evidence 218](evidence/218-unhooked-symbols-20261125.md)，`/proc/self/exe` 那条见
> [evidence 217](evidence/217-proc-self-exe-20261125.md)。

## 0 · 三条路，各拦一段

| 层 | 位置 | 拦得住 | 拦不住 | 每进程成本 |
|---|---|---|---|---|
| L1 符号改写 | `boot.rs` 第 2 步，改每个对象每个符号的 GOT/PLT 槽 | 程序与各 DSO 通过 PLT 的调用——绝大多数 | 静态 ELF、程序自己发的 raw syscall、libc 内部直接 `bl` | 启动时一次（当前 224 个介入名 × 对象数），之后为 0 |
| L2 libc 体内跳板 | 构建期在 libc 里挖槽位（[libc-interpose.md](libc-interpose.md)） | libc 内部直接调用：NSS、locale、`/etc/*`、apt/dpkg 状态文件 | 少数未导出/被拒绝的入口 | 构建期槽位已实施；运行时 `NR_BODY_PATCH` 仍关闭（见 §3） |
| L3 内核直通 | 无 | 其余全部系统调用原样到内核 | — | 0 |

`unshare --user` 在本机直接 `EINVAL`、`CapEff` 全 0（`CapBnd` 只有 `CAP_SETUID`/`CAP_SETGID` 两位），
所以「建 namespace 走内核」这条路从设备权限上就不通——我们只能做用户态语义，
这一点不是选择，是边界。**注意**：guest 里 `mount -t tmpfs` 返回 0 是 shim 模拟的，
不是内核真的挂上了。

## 1 · 覆盖账（可重跑）

```
$ sh tools/dev/hook-coverage.sh
need=105+9 hooks=229
```

需要路径翻译的符号共 **114**（`tools/dev/path-symbols.txt`，按 glibc 2.39 导出表整理），
path-shim 导出 **229** 个，其中直接覆盖 **105（92%）**。未直接 hook 的 9 个分类如下：

| 类别 | 个数 | 符号 | 结论 |
|---|---:|---|---|
| 经已接管的底层入口 | 4 | `remove` `truncate64` `shm_open` `sem_open` | glibc 内部转调已改写的 `unlink`/`rmdir`/`open` 等入口；运行时探针实测通 |
| 权限边界 | 3 | `chroot` `swapon` `swapoff` | Android `untrusted_app` 权限根本不给，钩路径也无法改变内核的 EPERM/EINVAL |
| 只有 syscall 号，不是 libc 符号 | 1 | `faccessat2` | glibc 通过 `faccessat` 回退，不走独立导出符号 |
| 未测 | 1 | `fanotify_mark` | 需要先 `fanotify_init`，而这需要 `CAP_SYS_ADMIN`；**UNKNOWN** |

已收口并纳入 2026-12-22 真机 `coverage-probe` 的路径入口：
`execl` / `execlp` / `execle` 用原生 C 变参导出（无固定参数窗口），
`freopen` / `freopen64` 解析 guest 路径后交回 glibc 原版，
`glob` / `glob64` / `nftw` 通过已接管的底层入口工作，
`dlmopen` 加载后对非 base 命名空间的整条 `link_map` 链执行 repatch。
2026-11-22 的旧版本还在这些位置留有已知缺口；那属于历史记录，不再是当前行为。

**0.0.11–0.0.13 期间补上的**：`inotify_add_watch`（GIO 文件监视原来静默失效）、`utime`、
`__openat_nocancel`/`__openat64_nocancel`、`scandirat`（自己实现扫描体）、
`__xstat` 家族 6 个（老二进制走的就是这些）、`dlmopen`（钩子会撞自己，原版地址从
link map 里跳过自身地址取）、`execveat`（折成一次 `execve`）。

这张表之外还有一类**不是符号**的翻译面，覆盖度不体现在 114 个符号里：
`/proc` 虚拟文件（`/proc/self/exe`、`/proc/mounts`、`/proc/sysvipc/*`）、`/dev/shm`、
`/run/husk/ipc`、进程视图、`getcwd`。这类只能靠用例覆盖，不能靠符号差集。

## 2 · 代价：和 ptrace 型（PRoot）差在哪

机制差别一句话：**PRoot 在系统调用边界上拦，我们在函数调用边界上拦。**
前者每个路径操作要两次上下文切换 + 一次字符串解析；后者是启动时改一个指针。

同一台设备、同一份 rootfs、只换运行器（2026-12-31 21:13，3 轮中位数；Husk 0.0.58 vs PRoot / proot-distro，
原始日志 [bench-*-20261231-2113-il.log](evidence/) 与总表 [BENCHMARKS.md](../BENCHMARKS.md)；
更早的 0.0.56 / 0.0.57 两轮按口径作废、不跨轮拼接）：

| 项 | Husk 0.0.58 | proot | proot-distro | Husk 相对 proot | 说明 |
|---|---:|---:|---:|---:|---|
| `stat` × 20 000 | 106 ms | 3,190 ms | 3,223 ms | **30.1×** | 每次路径调用都要过一次 ptrace |
| `open`+`close` × 20 000 | 391 ms | 8,499 ms | 8,667 ms | **21.7×** | 同上 |
| `find /usr` | 209 ms | 5,529 ms | 6,529 ms | **26.5×** | |
| `tar` 打包 `/usr/share/doc` | 174 ms | 2,777 ms | 2,958 ms | **16.0×** | |
| `git clone` + `status` | 409 ms | 4,134 ms | 3,489 ms | **10.1×** | |
| `make -j4`（200 个目标） | 3,829 ms | 14,973 ms | 13,946 ms | **3.9×** | 编译期路径调用密集，但进程/CPU 占比高 |
| fork+exec × 100 | 150 ms | 586 ms | 600 ms | **3.9×** | 0.0.57 把每次 exec 的固定开销压了一轮（4.36→2.98 ms/次），0.0.58 保留 |
| 顺序写 256 MB | 1,140 ms | 1,255 ms | 1,213 ms | **1.1×** | **带宽不差** |

读法（INFERENCE，与上表一致）：差距 ≈ **每次路径调用的固定成本 × 调用次数**，
不是吞吐。所以「文件大的活」基本一样快（顺序写 1.1×），「小文件多、路径调用密」的活
在本机本 rootfs 下差十几到二十几倍；`make -j4` 因为编译 CPU 占比高只剩 3.9×，
`apt-get update` 1.0×（6,332 对 6,527 ms，时间花在解压和校验，不花在路径上）。

## 3 · 边界与剩余项

1. **L2 体内槽位已实施；运行时改代码页仍关闭**。libc 自己读 `/etc/passwd`、`/usr/lib/locale`
   这类直接 `bl` 由构建期槽位页覆盖（`tools/loader/libc-nop.so.6`、`tools/loader/libc-interpose.txt`）；
   少数未导出/被拒绝的入口固定列在 `libc-interpose.expected`。本机 4.19 上 `mprotect` 回 `r-x`
   被拒（execmod），所以 `NR_BODY_PATCH=1` 保持关闭，不能把“运行时改文本”当作可行替代。
2. ~~两个真缺口：`dlmopen`、`execveat`~~ —— 0.0.13 已收（evidence 219），非 base
   命名空间的 repatch 也已补齐。现在没有已知的符号层真缺口：剩余 9 个中 4 个经底层
   入口实测通，3 个是权限边界，1 个不是 libc 符号，1 个受 `CAP_SYS_ADMIN` 限制未测。
3. **并发**：当前 `lib.rs` 静态扫描到 85 个 `static mut` 声明、84 个静态 `Atomic` 声明（`Atomic*::new` 构造 90 处）。`/proc/self/exe` 发布通道已有 seqlock（evidence 217），但其余共享状态还没有逐个完成并发审计，状态仍是 **UNKNOWN**，不能把计数当成已通过。
4. **普查负载偏窄**：`coverage-sweep` 现在跑的是 4 条命令行负载（`ls`/`find`/`python3`/`apt`），
   GUI 侧（Nautilus、Shell、浏览器）还没纳入。

## 4 · 故障形态：我们和 PRoot 的坏法不一样

| | Husk | PRoot |
|---|---|---|
| 漏网时 | **静默**：路径原样交给内核，要么 ENOENT，要么命中宿主 `/` | 一般不会错，只是慢 |
| 兜底手段 | 三道门禁：静态差集 + 运行时探针 + 真实负载普查 | 优化 ptrace 次数 |
| guest 里能不能跑 gdb/strace | **能**（ptrace 没被占） | 不能（ptrace 已被占） |
| 静态 ELF / 直接 `svc #0` | 绕过（libc `syscall(2)` 入口已拦） | 拦得住 |
| 需要 root | 不需要 | 不需要 |

结论（JUDGMENT）：**主路径是完整的，边角靠「可枚举」兜**。这个设计的风险不是慢，
是漏了没人知道——所以覆盖度审计得是常设门禁，不是一次性文档。
