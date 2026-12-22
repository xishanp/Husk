# IPC 表面：POSIX 消息队列与 SysV IPC

> 当前实现：`0.0.48`（2026-12-22）。目标是在无 root、无虚拟化、不扩大 seccomp 拦截面的前提下，
> 让 guest 的 glibc 程序使用 POSIX mqueue、SysV shared memory、semaphore 和 message queue。
> 这是用户态兼容实现，不是内核 IPC 的逐指令复制。

## 0. 先看前人（开工门禁）

| 仓库 | 固定 commit | 读到的可复用点 | 不采用的理由 |
|---|---|---|---|
| youki | `f330e830fd1dec9be749cde99a2e589ff6373dca` | `mq_*` 的语义矩阵和“一队列一目录、一消息一文件”的存储形状 | 依赖真实 mqueue 文件系统的挂载，Husk 没有 `CAP_SYS_ADMIN` |
| bubblewrap | `1fb0aa26d3eb66254f7742e704add7f82f41a582` | 无 `CAP_SYS_ADMIN` 时的 IPC 命名空间边界 | 只隔离命名空间，不提供 IPC 服务 |
| ssfuisu/cortex | `351d8815e2c2247d2a3d46f79677d7cee8a752ee` | SysV shm/sem/msg 的 id/key 分层和 `SHM_RMID_GRACE` 语义 | C 代码、改的是 bionic；Husk 需要 glibc guest 内的 Rust 实现 |

参考代码不进入 Husk 仓库；这里只记录可复用的语义和取舍。

## 1. 平台事实（FACT）

- Android 设备上的 `/dev/mqueue` 不是可用的 mqueue 文件系统挂载点，arm64 glibc 2.39 的 `mq_*` 走 legacy syscall，内核返回 `ENOSYS`。
- `shmget` / `semget` / `msgget` 在参考内核上同样返回 `ENOSYS`，`/proc/sysvipc` 也不是内核原生文件。
- Husk 不能扩大 `untrusted_app` 的 seccomp 或 SELinux 权限，所以在 libc/loader 入口做用户态模拟：
  - `mq_*` 通过 `nr-tools libc-interpose` 改函数入口；
  - SysV IPC 通过已接管的 libc 入口进入 `path-shim`，不需要捕获 raw `svc #0`。
- 结论：这套能力不改变无 root 边界，也不支持绕过加载器的静态二进制或手写 raw syscall。

## 2. POSIX mqueue

### 存储与锁

```
/dev/mqueue/.q/<name>/                一个队列一个目录
/dev/mqueue/.q/<name>/p<prio>_...     一条消息一个文件，文件名按优先级/入队时间排序
/dev/mqueue/.q/<name>/.husk-state     mmap(MAP_SHARED) 共享状态
/dev/mqueue/.q/<name>/.husk-notify    一次性通知登记
```

- 队列目录自身 inode 是锁。每次操作打开一个独立的 `"."` fd 并 `flock(LOCK_EX)`；同一队列的线程/进程互斥，不同队列不共享锁。
- `.husk-state` 保存 `maxmsg`、`msgsize`、`curmsgs` 和 `dirty`。状态在队列 fd 上缓存，普通发送/接收只更新共享计数器，不重写文本属性文件，也不每调用扫描目录。
- 消息名以 3 位优先级、19 位单调纳秒和 pid/nonce 组成，目录字典序即 POSIX 要求的优先级顺序；同优先级保持入队顺序。
- `mq_open` 的 `O_CREAT` / `O_EXCL` / `O_NONBLOCK`、mode 校验和旧 `.husk-attr` 迁移都保留。未指定属性时默认 `maxmsg=10`、`msgsize=8192`；自定义值必须为正，`maxmsg <= 65536`、`msgsize <= 1 MiB`。
- `.husk-state` 与 `.husk-notify` 不是业务消息；目录修复只统计 `p` 前缀的消息文件。

### 语义

- 支持 `mq_open`、`mq_close`、`mq_unlink`、`mq_getattr`、`mq_setattr`、`mq_send`、`mq_receive`、`mq_timedsend`、`mq_timedreceive`、`mq_notify`。
- 满队列在 `O_NONBLOCK` 或 `mq_timedsend` 到期时返回 `EAGAIN` / `ETIMEDOUT`；阻塞路径 2 ms 轮询，不占全局 IPC 锁。
- `mq_receive` 以最高优先级取消息并返回优先级；`EMSGSIZE`、空队列 `EAGAIN` 和 EOF/错误路径都有回归覆盖。
- `mq_notify` 在当前实现支持 `SIGEV_SIGNAL`、`SIGEV_THREAD_ID` 和 `SIGEV_NONE`，注册是 one-shot：队列从空变为非空时消费通知并投递信号；`SIGEV_THREAD` 仍返回 `EOPNOTSUPP`。重复注册、解除注册、过期 owner 清理和 `pid + starttime` 校验均已覆盖。

### 一致性

- 写消息文件前先置 `dirty=1`，消息文件和计数都成功后清 `dirty`；中途崩溃或部分创建失败时保留 `dirty`。
- 下一次持队列锁的发送、接收或属性查询发现 `dirty`，会扫描一次目录并修复 `curmsgs`，之后回到共享状态热路径。
- `dup` / `dup2` / `dup3` / `fcntl(F_DUPFD*)` 会清理复用的 mqueue fd 缓存，避免新描述符继承旧队列映射。

## 3. SysV shared memory

```
/run/husk/ipc/shm/<id>       共享段本体（shmat = mmap(MAP_SHARED)）
/run/husk/ipc/shm/<id>.m     key / size / mode / owner / ctime / rmid
/run/husk/ipc/shm/<id>.a     挂接记录
```

- `shmat` 直接映射 guest 内的共享段文件，页一致性由内核处理；`IPC_RMID` 使用 `rmid` 延迟删除，最后一个挂接者退出后回收。
- key 生命周期和 id 回收继续使用 `/run/husk/ipc/keys` / `nextid`；`/proc/sysvipc/shm` 的直接读取由合成表提供。

## 4. SysV semaphore

```
/run/husk/ipc/sem/<id>       一组 int32 信号量值
/run/husk/ipc/sem/<id>.m     静态 metadata
/run/husk/ipc/sem/<id>.live  mmap(MAP_SHARED) 动态状态
/run/husk/ipc/undo/<id>/...  每个进程的 SEM_UNDO 记录
/run/husk/ipc/wait/<id>/...  阻塞等待记录
```

- `semop` 的值读取/写回对值文件做一次连续 I/O，并持有值 inode 的 `flock`；检查和更新作为一个临界区，保证跨进程 all-or-nothing。
- 普通 `semop` 不打开 undo 目录；`.husk-live` 缓存 `otime` / `ctime` / `last_pid` / `has_undo`，`has_undo=0` 时完全跳过 undo 扫描。
- `SEM_UNDO` 的正确常量是 `0x1000`。记录按 `pid + starttime` 归属，owner 退出后恢复净变化并清理目录，PID 复用不会误认旧 owner。
- 支持 `semop`、`semtimedop`、`IPC_NOWAIT`、跨进程阻塞唤醒、`GETVAL` / `SETVAL` / `GETPID` / `GETNCNT` / `GETZCNT` / `GETALL` / `SETALL`、`IPC_STAT`、`IPC_SET` 和 `IPC_RMID`。`SEMVMX` 以上赋值返回 `ERANGE`。
- `IPC_RMID` 只在该路径触碰全局 key 表；普通 P/V 不触碰全局 IPC 锁。阻塞等待仍使用 2 ms 有界轮询，这是用户态兼容层保留的必要成本。

## 5. SysV message queue

```
/run/husk/ipc/msg/<id>/                 一个队列一个目录
/run/husk/ipc/msg/<id>/.m               静态 key / mode 和旧 metadata
/run/husk/ipc/msg/<id>/.husk-state      mmap(MAP_SHARED) 动态计数与时间戳
/run/husk/ipc/msg/<id>/<mtype>_...      一条消息一个文件
```

- 每条消息名以 20 位零填充 `mtype` 开头，目录字典序即按类型、同类型先进先出。支持 `msgtyp=0`、正数、`MSG_EXCEPT` 和负数选择语义，以及 `E2BIG` / `MSG_NOERROR`。
- 队列目录 inode 本身作为每队列锁；`.husk-state` 维护 `qbytes`、`curmsgs`、`cbytes`、`lspid` / `lrpid` / `stime` / `rtime` / `ctime`、`dirty` 和 `removed`。
- 普通 `msgsnd` / `msgrcv` 只更新共享状态，不重写 `.m` 也不扫描全部消息。`IPC_SET` 可更新 `qbytes`（范围 `1..=16384`），`IPC_STAT` 读取最新共享快照。
- 满队列时 `IPC_NOWAIT` 返回 `EAGAIN`，阻塞发送/接收在有空间或新消息后继续；异常中断保留 `dirty`，下一次持锁调用扫描目录修复。

## 6. 性能与开销边界

- **未调用 IPC 的进程**：不经过这些锁、映射、目录或轮询路径，没有新增全局初始化或后台线程，保持原有路径层开销。
- **只调用普通 IPC 热路径**：每个 mqueue/msg queue 只竞争自己的队列锁，每个 semaphore set 只竞争自己的值 inode 锁；不再触碰全局 IPC 锁、不再每调用重写文本 metadata、也不需要每调用全量扫描目录。
- **仍存在的成本（FACT）**：Husk 无法借用内核队列实现，所有兼容语义都要由用户态文件、`flock`、`mmap`、原子状态和必要的 syscall 完成。阻塞/超时使用 2 ms 轮询，所以不能宣称“完全零损耗”或与内核 wait queue 等价。
- 这些优化不改变未使用 IPC 的程序，也不能消除文件系统和调度本身的开销；它只压缩 Husk 自己增加的重复锁、I/O 和扫描。

## 7. 验收与回归

`tools/device-tests/README.md` 中的 `ipc-probe` 当前矩阵：

| 模式 | 项数 | 覆盖内容 |
|---|---:|---|
| `mq` | 23 | 建队列/属性、优先级、`EMSGSIZE`、满队列、timed I/O、`mq_notify`、64 条跨进程并发收发、fd 复用 |
| `shm` | 13 | 真实共享、detach/attach、`IPC_RMID` 宽限期、key 生命周期 |
| `sem-msg` | 39 | P/V、all-or-nothing、阻塞/超时、`SEM_UNDO`、退出回收、自定义记录、`IPC_STAT` / `IPC_SET`、消息类型选择、满队列唤醒、同纳秒零字节唯一性 |

最终 loader 在 RMX3357 / `UKHMMB8PYTGECMNV` 上实测：

```text
mq      PASS=23 FAIL=0 RESULT PASS
shm     PASS=13 FAIL=0 RESULT PASS
sem-msg PASS=39 FAIL=0 RESULT PASS
```

同时保留主机侧 `cargo fmt` / `cargo check`、loader 可重复构建、脚本/运行时边界/安装器资产/package audit 门禁。

## 8. 明确边界

- `mq_notify(SIGEV_THREAD)` 返回 `EOPNOTSUPP`；通知队列是一次性消费，不等同于内核完整通知线程实现。
- 跨 guest 实例不共享队列；所有对象都位于同一个 rootfs 的 `/dev/mqueue` 与 `/run/husk/ipc` 私有目录。
- `/proc/sysvipc/*` 的直接文件读取已合成，目录枚举（`getdents`）仍不是内核式 `/proc` 行为。
- SysV shared memory 的 `mmap` 由内核提供页共享；其 key/metadata 管理仍是用户态文件，不能据此把整套 IPC 宣称为内核原语。
- 静态 ELF、绕过 libc 的 raw syscall 和没有加载器接管的进程不受这层兼容保护。
