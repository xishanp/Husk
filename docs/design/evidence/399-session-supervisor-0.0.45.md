# evidence 399 — 会话服务监督器 0.0.45

日期：2026-12-21（CST）
仓库：`xishanp/Husk`；版本：`0.0.45`
实现：`runtime/crates/husk-init/src/main.rs`
入口：`tools/guest/husk-session-init.sh`
安装器：`tools/guest/install-husk.sh`
设备回归脚本：`tools/device-tests/12-supervisor.sh`

## 1. 这一版是什么（FACT）

`husk-init` 从“同时拉起 8 个服务并在退出后重启”的小守护进程，扩展为会话级服务监督器：

- 最多 16 个服务、每个 32 个参数；
- `always` / `on-failure` / `once` 策略；
- `after=a,b` 依赖排序；重名、未知依赖和环在启动前拒绝；
- `ready=path:` + `ready_timeout=`、`health=path:` + `health_timeout=`；
- `stop_timeout=`、`restart_limit=` / `restart_window=`、`log_max=`；
- 每个服务独立进程组，`PR_SET_PDEATHSIG`，`PR_SET_CHILD_SUBREAPER` + `wait4(-1, WNOHANG)` 统一回收；
- `$NR_ROOTFS/run/husk/init.pid` 单实例锁，`$NR_ROOTFS/run/husk/init.status` 原子状态快照，`SIGUSR1` 强制刷新；
- 按依赖逆序停机，`SIGTERM -> stop_timeout -> SIGKILL`，清理整个进程组；
- 新增 `tools/guest/husk-session-init.sh` 官方入口；安装器同步安装 `husk-init`、入口和模板配置，已有 `services.conf` 不覆盖。

边界：`husk-init` 不是 PID 1，不申请 root / CAP_SYS_ADMIN，也不管理 Android 系统服务。

## 2. 主机验证（FACT）

2026-12-21 在本机执行并通过：

```text
$ cargo fmt --all --check --manifest-path runtime/Cargo.toml
（通过）

$ sh tools/guest-config/build-init.sh
Finished `release` profile [optimized] target(s) in 0.10s
-rwxr-xr-x  1 l  staff  64480 Dec 21 19:44 target/aarch64-unknown-linux-gnu/release/husk-init

$ cargo check --manifest-path runtime/Cargo.toml -p husk-init --target aarch64-unknown-linux-gnu
Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.01s
（只有既有的 suspicious memcpy / mutable-static warning）

$ sh tools/ci/check-shell.sh
shell syntax: 160 script(s) checked

$ sh tools/ci/test-runtime-boundary.sh
runtime boundary test: PASS (negative Xlorie rejected, valid bundle accepted, loader/ident contracts checked)

$ sh tools/ci/test-guest-installer-assets.sh
guest installer assets: PASS (VA hash + ldconfig diversion + supervisor upgrade path)

$ sh tools/ci/check-fork-safety.sh
fork safety: all child exec/exit paths have no allocations

$ sh tools/ci/audit-runtime-package.sh
runtime package audit: PASS (com.linuxhub.myth.husk)
```

## 3. 设备矩阵（UNVERIFIED，不能写成通过）

`tools/device-tests/12-supervisor.sh` 已于本轮扩展为三类场景，覆盖 21 个断言：

- A：服务运行、`once` 恰好一次、`on-failure` 失败记录、状态快照、单实例退出 75、`kill -9` 后重启、后台子进程随进程组清理、pidfile 删除、无残留进程、无僵尸。
- B：`after=` + `ready=path:` 的启动顺序、依赖服务 `running`、`log_max` 生成 `.log.1`。
- C：`ready_timeout`、`restart_limit`、`health=path:` 消失、失败状态落盘、pidfile 清理和零僵尸。

本轮尝试连接参考设备时：

```text
$ adb devices -l
List of devices attached
（空）

$ system_profiler SPUSBDataType
RMX3357 / Serial Number: UKHMMB8PYTGECMNV（USB 物理连接可见）
```

结论：设备物理连接可见，但 adb 没有列出设备（通常需要在手机上重新允许 USB 调试）。因此上述 21 项**尚未在真机执行**，不能记为通过；待设备恢复 `adb devices` 后先备份真实 rootfs 的 `/etc/husk/services.conf`，再运行 `12-supervisor.sh` 并把输出补进本目录。测试脚本会在结束时清理自己生成的服务配置和日志，但运行前仍应备份。

## 4. 升级/覆盖行为（FACT）

`install-husk.sh --upgrade --dest <rootfs>` 是覆盖升级路径：

- 保留 `/home`、dpkg 状态和已有 `/etc/husk/services.conf`；
- 替换 loader、libc、工具、`usr/bin/husk-init` 和 rootfs 父目录的 `husk-session-init.sh`；
- `--upgrade` 前扫描 `/proc/*/exe` 与 `/proc/*/cmdline`，发现仍有进程使用该 rootfs 时默认退出 75，要求先停会话；它不是热替换。
- `husk-init` 是独立的 freestanding 静态二进制，因此只要会话停止，文件本身可以直接覆盖；必须在重新启动会话后生效。

## 5. 未做 / 边界

- 不改 LinuxHub App，不把会话监督器接入 App 生命周期；由宿主调用 `husk-session-init.sh` 或等价入口。
- 不实现 PID namespace / cgroup 资源限制 / 真 PID 1。
- 真实设备 21 项监督器矩阵、`23-runtime-identity.sh` 和重新打包后的覆盖安装验证：待 ADB 可见后补。
