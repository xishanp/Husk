# 会话服务监督器（`husk-init`）

> 目标：让 guest 会话里的服务能按依赖启动、崩溃重启、健康检查、带配额退避地长驻，并在停机时按顺序回收整棵子进程树。
> 前提：不 root、不解 BL、不开虚拟化、零 ptrace。参考设备 RMX3357 / 4.19.191 / `untrusted_app`。
> 实现：`runtime/crates/husk-init`；构建：`tools/guest-config/build-init.sh`；入口：`tools/guest/husk-session-init.sh`。

## 0. 先看前人（开工门禁）

| 仓库 | 读到的可复用点 | 不采用的理由 |
|---|---|---|
| `containers/youki` | 生命周期分层、init 与 main 分家、“先 TERM、等、再 KILL”的停机顺序 | 依赖真正 PID namespace + cgroup；我们没有。源码级深读仍未做，本模块只借分层与停机顺序 |
| `ravindu644/Droidspaces-OSS` | 能力面清单：真 PID 1、容器开机自启、服务长期驻留、日志落地 | 需 root + 定制内核，实现不采用 |
| `containers/crun` | 无 cgroup 时回收责任必须落在运行时自己身上 | 作用在特权侧 |

参考代码不进 Husk 仓库，笔记在 `husk-notes/prior-art/`。

## 1. 为什么不是 PID 1

PID namespace 需要 `CAP_SYS_ADMIN` / `unshare(CLONE_NEWPID)`，app 域拿不到。`husk-init` 是普通 app 子进程：

- 调用 `prctl(PR_SET_CHILD_SUBREAPER, 1)`，成为它自己子树的 subreaper；
- 服务死亡留下的孤儿（例如 `bash` 退出后消失的 `sleep`）会被内核重新挂到它下面，由它 `wait4(-1, WNOHANG)` 回收；
- 每个服务是一个独立进程组，服务主进程退出、就绪/健康超时或整体停机时按组清理。

这保证的是**零僵尸、无遗留服务子进程**，不是 Android 系统级 init，也不管理系统进程。要求 `getpid()==1` 的 systemd 或 `--system` 服务不适用。

## 2. 为什么是 freestanding 静态二进制

- 停机时容器正在被拆，监督器不能依赖 loader / shim / glibc 的存活；
- 它按宿主路径工作（自己拼 `$NR_ROOTFS/...`），不需要路径改写；
- 没有 libc 就没有多余的动态依赖；只使用少量 raw syscall；
- 链接使用 `-z max-page-size=65536`，静态同余覆盖 4K / 16K / 64K 页设备（真机 16K/64K 运行仍是 UNKNOWN，见 `docs/STATUS.md`）。

## 3. 配置

配置路径固定为 `$NR_ROOTFS/etc/husk/services.conf`。一行一个服务：

```text
# name   policy       [options...] program [args...]
dbus     always       ready=path:/run/dbus/system_bus_socket /usr/bin/dbus-daemon --nofork
shell    always       after=dbus ready_timeout=20 /usr/bin/gnome-shell ...
oneshot  once         /usr/bin/true
```

- `name` 最长 39 字节；最多 16 个服务；每个服务最多 32 个参数。
- `policy`：`always` 无论退出状态都重启；`on-failure` 仅在非 0 退出或被杀时重启；`once` 不重启。
- `after=a,b`：只在列出的服务达到 `running` / `done` / `failed`（不是 pending/starting/backoff）后才启动。重名、未知依赖和环在启动前拒绝（退出码 6）。
- `ready=path:/guest/path` + `ready_timeout=SEC`：服务启动后保持 `starting`，路径存在才转 `running`；超过超时（默认 15 秒）杀进程组并计为失败。
- `health=path:/guest/path` + `health_timeout=SEC`：`running` 时路径消失超过超时（默认 3 秒）杀进程组并计为失败。
- `stop_timeout=SEC`（默认 5 秒）：停机时 `SIGTERM` 后等待的秒数，超时 `SIGKILL`。
- `restart_limit=N` + `restart_window=SEC`（默认窗口 60 秒）：窗口内最多重启 N 次；`0` 表示不限。重启退避从 1 秒翻倍到 30 秒，服务连续运行满 10 秒后退避复位。
- `log_max=BYTES`：每次拉起服务前，若 `<name>.log` 已达到该大小，轮转为 `<name>.log.1`（单个后备文件）。`0` 表示不轮转。
- 参数按空白切分，**不支持引号**；复杂命令请写进 guest 脚本再启动脚本。

模板在 `tools/guest-config/services.conf.example`。安装器只在 `$ROOTFS/etc/husk/services.conf` 不存在时复制它，已有配置永不覆盖。

## 4. 启动、状态和停机

- **启动顺序**：按 `after=` 做 Kahn 拓扑排序；没有依赖的服务按配置顺序启动。
- **进程环境**：子进程到 `$NR_ROOTFS` 下 `chdir`，stdout/stderr 追加到 `$NR_ROOTFS/var/log/husk/<name>.log`；`PATH` / `HOME` 被替换成 guest 值。`NR_ROOTFS`、`NR_LD`、`NR_LIBRARY_PATH` 和调用者环境保留（但 `PATH`、`HOME` 会被覆盖）。未提供 `NR_LIBRARY_PATH` 时监督器自行拼 guest 库路径并读取 `/etc/ld.so.husk-path`。
- **回收**：主循环每 200ms 轮询 signalfd，并用 `wait4(-1, WNOHANG)` 回收所有归到 subreaper 名下的子进程；未匹配到配置服务的子进程也会被回收。
- **单实例**：`$NR_ROOTFS/run/husk/init.pid` 使用 `O_CREAT|O_EXCL` 取得，并在退出时删除；已有存活 PID 时第二个实例退出 75。
- **状态快照**：`$NR_ROOTFS/run/husk/init.status` 以“写临时文件 + rename”原子更新，字段为 `pid`、`services` 和每个服务的 `state/pid/restarts/exits/last`。
- **信号**：SIGTERM / SIGINT / SIGQUIT 触发优雅停机；SIGUSR1 强制刷新状态快照；SIGCHLD 唤醒回收。
- **停机顺序**：按依赖逆序逐个停止服务：先 `SIGTERM` 整个进程组，等待 `stop_timeout`，再 `SIGKILL`，并等进程组消失；最后清掉 pidfile 并输出 `done`。

## 5. 入口与安装

`tools/guest/husk-session-init.sh <rootfs>` 是官方入口。它只做三件事：检查 `libld.so`、`usr/bin/husk-init` 和 `etc/husk/services.conf`；创建 `run/husk`、`var/log/husk`；导出 `NR_ROOTFS` / `NR_LD` 后 `exec "$ROOTFS/usr/bin/husk-init"`。它不会额外起一个不在服务表里的 `husk-logd`，需要 `/dev/log` 时把 logd 写进 `services.conf` 或由调用方管理。

`tools/guest/install-husk.sh` 在首次安装和 `--upgrade` 路径都会：

- 复制 `husk-init` 到 `$DEST/usr/bin/husk-init`（755）；
- 复制 `husk-session-init.sh` 到 rootfs 父目录（755）；
- 仅当 `$DEST/etc/husk/services.conf` 不存在时安装 `guest-config/services.conf.example`；
- 检测并拒绝（退出 75）覆盖正在使用这棵树的会话，`--upgrade` 成功时保留 `/home`、dpkg 状态和已有配置。

## 6. 验收

`tools/device-tests/12-supervisor.sh` 覆盖三类场景：

- A：服务运行、`once` 恰好一次、`on-failure` 失败记录、状态快照、单实例退出 75、`kill -9` 后重启、后台子进程随进程组清理、pidfile 删除、无残留进程、无僵尸。
- B：`after=` + `ready=path:` 的启动顺序、两个依赖服务进入 `running`、`log_max` 触发 `.log.1`。
- C：`ready_timeout` 杀未就绪服务、`restart_limit` 停止循环重启、失败状态落盘、`health=path:` 消失触发不健康、最终 pidfile 清理和零僵尸。

0.0.45 主机门禁（fmt、静态构建、脚本语法、边界/安装器/包审计）已通过；当前 ADB 已恢复，但 `12-supervisor.sh` 的 21 项真机矩阵尚未执行。执行结果应另写 `docs/design/evidence/` 记录；没有真机输出时，不得把它写成“真机通过”。
