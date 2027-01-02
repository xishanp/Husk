//! D12：静态 ELF 的路径翻译（只对静态 ELF 进程子树走 ptrace）。
//!
//! 动态程序由内核先跑 PT_INTERP（也就是我们的 patched ld.so），shim 才能翻译
//! 路径。静态 ELF 没有 PT_INTERP，内核直接执行它，我们任何代码都没机会运行，
//! 于是它访问 `/usr/lib`、`/etc` 这类 guest 路径时全落到宿主根上（ENOENT）。
//!
//! 做法：shim 的 execve 钩子发现目标是静态 ELF 时 fork 一个 tracer，子进程
//! `PTRACE_TRACEME` 之后 exec 真实路径；tracer 用 `PTRACE_SYSCALL` 只跟进这一个
//! 静态 ELF 子树，在系统调用入口把路径参数翻译成宿主真实路径（翻译规则复用本
//! shim 的 rootfd / 挂载表 / passthrough），写回子进程内存与寄存器。
//! 动态程序（GNOME、浏览器、终端…）一个字节都不碰，零 ptrace、零开销。
//!
//! 全内核通吃的约束（做之前逐项过）：
//! - 只用 2.6 就有的 ptrace API：TRACEME / SYSCALL / GETREGSET(NT_PRSTATUS) /
//!   SETREGSET / SETOPTIONS / GETEVENTMSG / DETACH。不用 PTRACE_GET_SYSCALL_INFO
//!   （5.3+），不用 seccomp user-notify（5.0+，本机 4.19 直接 EINVAL）。
//! - tracer 自己只调一组保守 syscall（ptrace/wait4/process_vm_*/openat/readlinkat/
//!   mmap/pread64/read/close/exit_group/kill/rt_sigaction），不碰 clone3 / openat2 /
//!   io_uring 这些会被厂商 seccomp 杀的东西。
//! - 不假设页大小，只读写寄存器与指针；只 trace 自己 fork 的子进程，不 attach 别人。
//! - `process_vm_readv/writev` 不可用时退回 PTRACE_PEEKDATA/POKEDATA。
//! - 子进程 exec 到动态程序（或带动态解释器的 #! 脚本）时：按 shim 的 ld.so 形式
//!   改写 argv，exec 成功后立刻 detach，之后它走普通动态路径（零 ptrace）。
//! - 静态 glibc 不在覆盖范围：它启动时的 rseq / set_robust_list 被 Android 的
//!   seccomp 直接杀，和路径翻译无关。覆盖 Go / musl / Rust-static / busybox-static。
//!
//! 回退：`NR_STATIC_TRACE=0` 整层关掉；fork 失败或 TRACEME 被拒时调用方回落到
//! 旧的"只给真实路径 + 改 HOME/XDG env"行为，不会把程序弄起不来。

use core::mem::size_of;
use runtime_core as rc;

type CInt = i32;
type Ssize = isize;

const PATH_MAX: usize = 4096;
const AT_FDCWD: CInt = -100;
const AT_SYMLINK_NOFOLLOW: u32 = 0x100;
const AT_SYMLINK_FOLLOW: u32 = 0x400;
const O_RDONLY: usize = 0;
const O_CLOEXEC: usize = 0x80000;
const O_NOFOLLOW: u32 = 0x20000;

const SYS_GETCWD: usize = 17;
const SYS_INOTIFY_ADD_WATCH: usize = 27;
const SYS_MKNODAT: usize = 33;
const SYS_MKDIRAT: usize = 34;
const SYS_UNLINKAT: usize = 35;
const SYS_SYMLINKAT: usize = 36;
const SYS_LINKAT: usize = 37;
const SYS_RENAMEAT: usize = 38;
const SYS_STATFS: usize = 43;
const SYS_TRUNCATE: usize = 45;
const SYS_FACCESSAT: usize = 48;
const SYS_CHDIR: usize = 49;
const SYS_CHROOT: usize = 51;
const SYS_FCHMODAT: usize = 53;
const SYS_FCHOWNAT: usize = 54;
const SYS_OPENAT: usize = 56;
const SYS_CLOSE: usize = 57;
const SYS_READ: usize = 63;
const SYS_PREAD64: usize = 67;
const SYS_READLINKAT: usize = 78;
const SYS_NEWFSTATAT: usize = 79;
const SYS_UTIMENSAT: usize = 88;
const SYS_EXIT_GROUP: usize = 94;
const SYS_PTRACE: usize = 117;
const SYS_TGKILL: usize = 131;
const SYS_RT_SIGACTION: usize = 134;
const SYS_GETPID: usize = 172;
const SYS_GETTID: usize = 178;
const SYS_CLONE: usize = 220;
const SYS_EXECVE: usize = 221;
const SYS_MMAP: usize = 222;
const SYS_WAIT4: usize = 260;
const SYS_PROCESS_VM_READV: usize = 270;
const SYS_PROCESS_VM_WRITEV: usize = 271;
const SYS_RENAMEAT2: usize = 276;
const SYS_EXECVEAT: usize = 281;
const SYS_STATX: usize = 291;
const SYS_OPENAT2: usize = 437;
const SYS_FACCESSAT2: usize = 439;
const SYS_FCHMODAT2: usize = 452;

const NT_PRSTATUS: usize = 1;
const NT_ARM_SYSTEM_CALL: usize = 0x404;
const PTRACE_TRACEME: usize = 0;
const PTRACE_PEEKDATA: usize = 2;
const PTRACE_POKEDATA: usize = 5;
const PTRACE_DETACH: usize = 17;
const PTRACE_SYSCALL: usize = 24;
const PTRACE_SETOPTIONS: usize = 0x4200;
const PTRACE_GETEVENTMSG: usize = 0x4201;
const PTRACE_GETREGSET: usize = 0x4204;
const PTRACE_SETREGSET: usize = 0x4205;

const PTRACE_O_TRACESYSGOOD: usize = 0x1;
const PTRACE_O_TRACEFORK: usize = 0x2;
const PTRACE_O_TRACEVFORK: usize = 0x4;
const PTRACE_O_TRACECLONE: usize = 0x8;
const PTRACE_O_TRACEEXEC: usize = 0x10;

const PTRACE_EVENT_FORK: u32 = 1;
const PTRACE_EVENT_VFORK: u32 = 2;
const PTRACE_EVENT_CLONE: u32 = 3;
const PTRACE_EVENT_EXEC: u32 = 4;

const SIGCHLD: usize = 17;
const SIGTRAP: CInt = 5;
/// PTRACE_O_TRACESYSGOOD 之后 syscall-stop 的停止信号（SIGTRAP | 0x80）。
const SYSCALL_TRAP: CInt = 0x85;
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;
const WAIT_WALL: usize = 0x4000_0000;
const SCRATCH_CHUNK: u64 = 64 * 1024;
const MAX_TIDS: usize = 64;
const MAX_ARGV: usize = 512;

// ---------------------------------------------------------------- 数据结构 ---

#[repr(C)]
#[derive(Copy, Clone)]
struct UserRegs {
    regs: [u64; 31],
    sp: u64,
    pc: u64,
    pstate: u64,
}

impl UserRegs {
    const fn zeroed() -> UserRegs {
        UserRegs {
            regs: [0u64; 31],
            sp: 0,
            pc: 0,
            pstate: 0,
        }
    }
}

#[repr(C)]
struct IoVec {
    base: u64,
    len: u64,
}

#[repr(C)]
struct KSigaction {
    handler: u64,
    flags: u64,
    restorer: u64,
    mask: u64,
}

const EXIT_NONE: u8 = 0;
const EXIT_GETCWD: u8 = 1;
const EXIT_READLINK: u8 = 2;
const EXIT_EXEC: u8 = 3;

#[derive(Copy, Clone)]
struct TidState {
    pid: CInt,
    used: bool,
    /// 下一个 syscall-stop 是 exit（true）还是 entry（false）。
    in_syscall: bool,
    /// 注入 mmap 之后，下一个 entry-stop 是被改写 syscall 的重复 entry，跳过处理。
    skip_entry: bool,
    /// 这个 tid 的第一次停止（TRACEME+exec 的 SIGTRAP，或 TRACEFORK 子的 SIGSTOP）。
    newborn: bool,
    /// 这次改写成了 ld.so 形式；PTRACE_EVENT_EXEC 之后 detach。
    detach_on_exec: bool,
    /// 子进程地址空间里的临时缓冲（放翻译后的路径 / 改写后的 argv）。
    scratch: u64,
    scratch_cap: u32,
    scratch_used: u32,
    exit_kind: u8,
    exit_buf: u64,
    exit_size: u32,
}

const EMPTY_TID: TidState = TidState {
    pid: 0,
    used: false,
    in_syscall: false,
    skip_entry: false,
    newborn: false,
    detach_on_exec: false,
    scratch: 0,
    scratch_cap: 0,
    scratch_used: 0,
    exit_kind: EXIT_NONE,
    exit_buf: 0,
    exit_size: 0,
};

static mut TIDS: [TidState; MAX_TIDS] = [EMPTY_TID; MAX_TIDS];

// ---------------------------------------------------------------- 入口 ---

/// 是否启用（`NR_STATIC_TRACE=0/off` 整层关掉，bisect 用）。
pub(crate) unsafe fn enabled() -> bool {
    match crate::env_lookup(b"NR_STATIC_TRACE") {
        Some(v) => !(v == b"0" || v == b"off"),
        None => true,
    }
}

/// 尝试用 ptrace tracer 启动静态 ELF。
///
/// 成功时本函数不返回：本进程变成 tracer（子进程退出后按同样状态退出）。
/// 失败（fork 失败 / TRACEME 被拒 / exec 立即失败）返回 false，调用方回落到
/// 旧行为（直接内核 exec + 真实路径 env）。
pub(crate) unsafe fn try_exec_traced(
    tgt: &[u8],
    argv: *const *const i8,
    envp: *const *const i8,
) -> bool {
    if tgt.is_empty() || tgt.len() >= PATH_MAX || tgt[tgt.len() - 1] != 0 {
        return false;
    }
    let pid = crate::syscall5(SYS_CLONE, SIGCHLD, 0, 0, 0, 0) as CInt;
    if pid < 0 {
        return false;
    }
    if pid == 0 {
        // 子进程：TRACEME 后 exec 真实路径。exec 成功会停在一个 SIGTRAP 上；
        // 失败就走不到这里，用退出码告诉父进程回退。
        if ptrace(PTRACE_TRACEME, 0, 0, 0) < 0 {
            crate::syscall4(SYS_EXIT_GROUP, 126, 0, 0, 0);
            loop {}
        }
        crate::syscall4(
            SYS_EXECVE,
            tgt.as_ptr() as usize,
            argv as usize,
            envp as usize,
            0,
        );
        crate::syscall4(SYS_EXIT_GROUP, 127, 0, 0, 0);
        loop {}
    }
    // 父进程 = tracer。先等子进程 exec 成功后的第一次停止。
    let mut status: CInt = 0;
    let r = crate::syscall4(
        SYS_WAIT4,
        pid as usize,
        &mut status as *mut CInt as usize,
        WAIT_WALL,
        0,
    ) as CInt;
    if r != pid || !w_if_stopped(status) {
        return false;
    }
    // tracer 自己先摆好信号：老进程（比如 bash）留给我们的 handler 不能在这里跑。
    reset_tracer_signals();
    let opts = PTRACE_O_TRACESYSGOOD
        | PTRACE_O_TRACEFORK
        | PTRACE_O_TRACEVFORK
        | PTRACE_O_TRACECLONE
        | PTRACE_O_TRACEEXEC;
    if ptrace(PTRACE_SETOPTIONS, pid, 0, opts) < 0 {
        ptrace(PTRACE_DETACH, pid, 0, 0);
        return false;
    }
    let base = core::ptr::addr_of_mut!(TIDS) as *mut TidState;
    for i in 0..MAX_TIDS {
        *base.add(i) = EMPTY_TID;
    }
    if ts_add(pid, false).is_null() {
        ptrace(PTRACE_DETACH, pid, 0, 0);
        return false;
    }
    ptrace(PTRACE_SYSCALL, pid, 0, 0);
    let final_status = trace_loop(pid);
    finish_process(final_status);
}

unsafe fn finish_process(status: CInt) -> ! {
    if w_if_exited(status) {
        crate::syscall4(SYS_EXIT_GROUP, w_exit_code(status), 0, 0, 0);
    } else {
        let sig = w_term_sig(status);
        // 自己按同样的信号死掉，父进程看到的 wait status 才一致。
        let act = KSigaction {
            handler: SIG_DFL as u64,
            flags: 0,
            restorer: 0,
            mask: 0,
        };
        crate::syscall4(
            SYS_RT_SIGACTION,
            sig,
            &act as *const KSigaction as usize,
            0,
            8,
        );
        let pid = crate::syscall4(SYS_GETPID, 0, 0, 0, 0);
        let tid = crate::syscall4(SYS_GETTID, 0, 0, 0, 0);
        crate::syscall4(SYS_TGKILL, pid as usize, tid as usize, sig, 0);
    }
    crate::syscall4(SYS_EXIT_GROUP, 128 + 9, 0, 0, 0);
    loop {}
}

/// 清掉从原进程继承来的信号处理：能杀的忽略（由被 trace 的子进程去处理），
/// 其余恢复默认（SIGCHLD 一定要是默认，否则 bash 的 SIGCHLD handler 会在
/// tracer 里跑）。
unsafe fn reset_tracer_signals() {
    let mut act = KSigaction {
        handler: SIG_DFL as u64,
        flags: 0,
        restorer: 0,
        mask: 0,
    };
    let mut sig = 1usize;
    while sig <= 31 {
        if sig != 9 && sig != 19 {
            act.handler = match sig {
                1 | 2 | 3 | 13 | 15 => SIG_IGN as u64,
                _ => SIG_DFL as u64,
            };
            crate::syscall4(
                SYS_RT_SIGACTION,
                sig,
                &act as *const KSigaction as usize,
                0,
                8,
            );
        }
        sig += 1;
    }
}

// ------------------------------------------------------------- 状态表 ---

unsafe fn ts_base() -> *mut TidState {
    core::ptr::addr_of_mut!(TIDS) as *mut TidState
}

unsafe fn ts_find(pid: CInt) -> *mut TidState {
    let base = ts_base();
    let mut i = 0usize;
    while i < MAX_TIDS {
        let s = base.add(i);
        if (*s).used && (*s).pid == pid {
            return s;
        }
        i += 1;
    }
    core::ptr::null_mut()
}

unsafe fn ts_add(pid: CInt, newborn: bool) -> *mut TidState {
    let base = ts_base();
    let mut i = 0usize;
    while i < MAX_TIDS {
        let s = base.add(i);
        if !(*s).used {
            *s = EMPTY_TID;
            (*s).pid = pid;
            (*s).used = true;
            (*s).newborn = newborn;
            return s;
        }
        i += 1;
    }
    core::ptr::null_mut()
}

// -------------------------------------------------------------- ptrace ---

unsafe fn ptrace(req: usize, pid: CInt, addr: usize, data: usize) -> Ssize {
    crate::syscall4(SYS_PTRACE, req, pid as usize, addr, data)
}

unsafe fn get_regs(tid: CInt, out: &mut UserRegs) -> bool {
    let mut iov = IoVec {
        base: out as *mut UserRegs as u64,
        len: size_of::<UserRegs>() as u64,
    };
    ptrace(
        PTRACE_GETREGSET,
        tid,
        NT_PRSTATUS,
        &mut iov as *mut IoVec as usize,
    ) == 0
}

unsafe fn set_regs(tid: CInt, r: &UserRegs) -> bool {
    let mut iov = IoVec {
        base: r as *const UserRegs as u64,
        len: size_of::<UserRegs>() as u64,
    };
    ptrace(
        PTRACE_SETREGSET,
        tid,
        NT_PRSTATUS,
        &mut iov as *mut IoVec as usize,
    ) == 0
}

/// arm64 的 syscall 号不在 user_pt_regs 里（x8 只是入口时读一次），
/// 改号必须走 NT_ARM_SYSTEM_CALL 这个 regset（strace 在 arm64 上也是这么干的）。
unsafe fn set_syscallno(tid: CInt, nr: usize) -> bool {
    let v: i32 = nr as i32;
    let mut iov = IoVec {
        base: &v as *const i32 as u64,
        len: 4,
    };
    ptrace(
        PTRACE_SETREGSET,
        tid,
        NT_ARM_SYSTEM_CALL,
        &mut iov as *mut IoVec as usize,
    ) == 0
}

// -------------------------------------------------------- wait 状态解析 ---

fn w_if_exited(s: CInt) -> bool {
    (s & 0x7f) == 0
}
fn w_exit_code(s: CInt) -> usize {
    ((s >> 8) & 0xff) as usize
}
fn w_if_signaled(s: CInt) -> bool {
    let l = s & 0x7f;
    l != 0 && l != 0x7f
}
fn w_term_sig(s: CInt) -> usize {
    (s & 0x7f) as usize
}
fn w_if_stopped(s: CInt) -> bool {
    (s & 0xff) == 0x7f
}
fn w_stop_sig(s: CInt) -> CInt {
    (s >> 8) & 0xff
}
fn w_event(s: CInt) -> u32 {
    ((s >> 16) & 0xffff) as u32
}

// ------------------------------------------------------ 子进程内存读写 ---

/// 读子进程内存；返回实际读到的字节数（process_vm_readv 失败时退回 PEEKDATA）。
unsafe fn mem_read(tid: CInt, addr: u64, dst: *mut u8, len: usize) -> usize {
    if len == 0 || addr == 0 {
        return 0;
    }
    let local = IoVec {
        base: dst as u64,
        len: len as u64,
    };
    let remote = IoVec {
        base: addr,
        len: len as u64,
    };
    let r = crate::syscall6(
        SYS_PROCESS_VM_READV,
        tid as usize,
        &local as *const IoVec as usize,
        1,
        &remote as *const IoVec as usize,
        1,
        0,
    );
    if r > 0 {
        return core::cmp::min(r as usize, len);
    }
    if r == 0 {
        return 0;
    }
    if r != -1 {
        return 0;
    }
    // PEEKDATA 兜底：按对齐字读，再按字节拼。
    let mut off = 0usize;
    let mut word_addr = u64::MAX;
    let mut word: u64 = 0;
    while off < len {
        let a = addr + off as u64;
        let wa = a & !7u64;
        if wa != word_addr {
            *crate::__errno_location() = 0;
            let v = ptrace(PTRACE_PEEKDATA, tid, wa as usize, 0);
            if v == -1 && *crate::__errno_location() != 0 {
                return off;
            }
            word = v as u64;
            word_addr = wa;
        }
        let b = ((word >> ((a & 7) * 8)) & 0xff) as u8;
        *dst.add(off) = b;
        off += 1;
    }
    off
}

unsafe fn mem_write(tid: CInt, addr: u64, src: *const u8, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    let local = IoVec {
        base: src as u64,
        len: len as u64,
    };
    let remote = IoVec {
        base: addr,
        len: len as u64,
    };
    let r = crate::syscall6(
        SYS_PROCESS_VM_WRITEV,
        tid as usize,
        &local as *const IoVec as usize,
        1,
        &remote as *const IoVec as usize,
        1,
        0,
    );
    if r == len as isize {
        return true;
    }
    if r != -1 {
        return false;
    }
    let mut off = 0usize;
    while off < len {
        let a = addr + off as u64;
        let wa = a & !7u64;
        let bo = (a & 7) as usize;
        *crate::__errno_location() = 0;
        let mut word = ptrace(PTRACE_PEEKDATA, tid, wa as usize, 0) as u64;
        if word == u64::MAX && *crate::__errno_location() != 0 {
            return false;
        }
        let mut k = 0usize;
        let avail = 8 - bo;
        let want = core::cmp::min(avail, len - off);
        while k < want {
            let shift = (bo + k) * 8;
            let b = *src.add(off + k) as u64;
            word = (word & !(0xffu64 << shift)) | (b << shift);
            k += 1;
        }
        if ptrace(PTRACE_POKEDATA, tid, wa as usize, word as usize) < 0 {
            return false;
        }
        off += want;
    }
    true
}

/// 读一个 NUL 结尾的字符串，返回不含 NUL 的长度。
unsafe fn read_cstr(tid: CInt, ptr: u64, out: &mut [u8]) -> Option<usize> {
    if ptr == 0 {
        return None;
    }
    let mut off = 0usize;
    while off < out.len() {
        let chunk = core::cmp::min(256, out.len() - off);
        let got = mem_read(tid, ptr + off as u64, out.as_mut_ptr().add(off), chunk);
        if got == 0 {
            return None;
        }
        let mut i = 0usize;
        while i < got {
            if out[off + i] == 0 {
                return Some(off + i);
            }
            i += 1;
        }
        off += got;
    }
    None
}

unsafe fn read_argv(tid: CInt, argv: u64, out: &mut [u64; MAX_ARGV]) -> usize {
    if argv == 0 {
        return 0;
    }
    let mut n = 0usize;
    while n < MAX_ARGV {
        let mut w = [0u8; 8];
        let got = mem_read(tid, argv + (n as u64) * 8, w.as_mut_ptr(), 8);
        if got != 8 {
            break;
        }
        let p = u64::from_le_bytes(w);
        if p == 0 {
            break;
        }
        out[n] = p;
        n += 1;
    }
    n
}

// ------------------------------------------------------------ scratch ---

unsafe fn ensure_scratch(
    tid: CInt,
    st: *mut TidState,
    regs: &mut UserRegs,
    need: usize,
) -> Option<u64> {
    if need as u64 > SCRATCH_CHUNK {
        return None;
    }
    if (*st).scratch != 0 {
        let used = ((*st).scratch_used + 7) & !7u32;
        let need_u = need as u32;
        if used
            .checked_add(need_u)
            .map_or(false, |e| e <= (*st).scratch_cap)
        {
            (*st).scratch_used = used + need_u;
            return Some((*st).scratch + used as u64);
        }
    }
    let addr = inject_scratch_mmap(tid, st, regs)?;
    (*st).scratch = addr;
    (*st).scratch_cap = SCRATCH_CHUNK as u32;
    (*st).scratch_used = need as u32;
    Some(addr)
}

/// 在子进程里注入一次 mmap（匿名 RW），同步等它完成，然后把寄存器还原。
/// 返回映射地址；成功后 st.skip_entry 被置位（见模块头）。
unsafe fn inject_scratch_mmap(tid: CInt, st: *mut TidState, regs: &mut UserRegs) -> Option<u64> {
    let save = *regs;
    let mut mm = save;
    mm.regs[8] = SYS_MMAP as u64;
    mm.regs[0] = 0;
    mm.regs[1] = SCRATCH_CHUNK;
    mm.regs[2] = 3; // PROT_READ|PROT_WRITE
    mm.regs[3] = 0x22; // MAP_PRIVATE|MAP_ANONYMOUS
    mm.regs[4] = u64::MAX;
    mm.regs[5] = 0;
    if !set_regs(tid, &mm) {
        return None;
    }
    if !set_syscallno(tid, SYS_MMAP) {
        set_regs(tid, &save);
        return None;
    }
    ptrace(PTRACE_SYSCALL, tid, 0, 0);
    loop {
        let mut status: CInt = 0;
        let r = crate::syscall4(
            SYS_WAIT4,
            tid as usize,
            &mut status as *mut CInt as usize,
            WAIT_WALL,
            0,
        ) as CInt;
        if r != tid {
            return None;
        }
        if w_if_exited(status) || w_if_signaled(status) {
            return None;
        }
        if !w_if_stopped(status) {
            continue;
        }
        let sig = w_stop_sig(status);
        if sig == SYSCALL_TRAP {
            break;
        }
        // 期间来的信号先原样转发，再继续等 mmap 的 exit stop。
        ptrace(PTRACE_SYSCALL, tid, 0, sig as usize);
    }
    let mut after = UserRegs::zeroed();
    if !get_regs(tid, &mut after) {
        return None;
    }
    let addr = after.regs[0];
    *regs = save;
    if (addr as i64) < 0 {
        return None;
    }
    // 现在停在注入 syscall 的 exit-stop；把 pc 拨回 svc 指令，让子进程用
    // 恢复后的原始寄存器重新执行原 syscall（会再给一个 entry-stop，由 skip_entry 吃掉）。
    if (*regs).pc >= 4 {
        (*regs).pc -= 4;
    }
    (*st).in_syscall = false;
    (*st).skip_entry = true;
    Some(addr)
}

unsafe fn write_child(
    tid: CInt,
    st: *mut TidState,
    regs: &mut UserRegs,
    bytes: &[u8],
) -> Option<u64> {
    let addr = ensure_scratch(tid, st, regs, bytes.len())?;
    if !mem_write(tid, addr, bytes.as_ptr(), bytes.len()) {
        return None;
    }
    Some(addr)
}

unsafe fn write_str(tid: CInt, st: *mut TidState, regs: &mut UserRegs, s: &[u8]) -> Option<u64> {
    let mut buf = [0u8; PATH_MAX];
    if s.len() + 1 > PATH_MAX {
        return None;
    }
    buf[..s.len()].copy_from_slice(s);
    // buf[s.len()] 已经是 0
    write_child(tid, st, regs, &buf[..s.len() + 1])
}

// --------------------------------------------------------- 路径翻译 ---

/// readlinkat /proc/self/fd/<fd>。不走 shim 的 fd→路径缓存：tracer 里关 fd 用的是
/// 裸 syscall，缓存不知道号已被复用，会返回上一条路径。
unsafe fn realpath_fd(fd: CInt, out: &mut [u8; PATH_MAX]) -> Option<usize> {
    if fd < 0 {
        return None;
    }
    let mut pb = [0u8; 32];
    let mut i = 0usize;
    for &c in b"/proc/self/fd/" {
        pb[i] = c;
        i += 1;
    }
    let mut v = fd as u32;
    let mut d = [0u8; 10];
    let mut dn = 0usize;
    if v == 0 {
        d[0] = b'0';
        dn = 1;
    }
    while v > 0 {
        d[dn] = b'0' + (v % 10) as u8;
        v /= 10;
        dn += 1;
    }
    while dn > 0 {
        dn -= 1;
        pb[i] = d[dn];
        i += 1;
    }
    pb[i] = 0;
    let rn = crate::syscall4(
        SYS_READLINKAT,
        AT_FDCWD as usize,
        pb.as_ptr() as usize,
        out.as_mut_ptr() as usize,
        PATH_MAX - 1,
    );
    if rn <= 0 {
        return None;
    }
    let mut rl = rn as usize;
    while rl > 0 && out[rl - 1] == 0 {
        rl -= 1;
    }
    if rl == 0 {
        return None;
    }
    Some(rl)
}

/// guest 绝对路径 → 宿主真实路径（rootfd 里走，符号链接按 chroot 语义解析）。
unsafe fn translate_guest_path(gp: &[u8], follow: bool, out: &mut [u8; PATH_MAX]) -> Option<usize> {
    if gp.is_empty() || gp[0] != b'/' || gp.len() >= PATH_MAX {
        return None;
    }
    let mut g = [0u8; PATH_MAX];
    g[..gp.len()].copy_from_slice(gp);
    let mut n = gp.len();
    let mut hop = 0;
    while hop < 4 {
        match crate::mnt_apply(&mut g, n) {
            Some(m) => {
                n = m;
                hop += 1;
            }
            None => break,
        }
    }
    let gp = &g[..n];
    // 已在真实 rootfs 内 / 伪文件系统（/dev /proc /sys）/ 共享存储 → 原样给内核。
    if crate::passthrough(gp) {
        out[..n].copy_from_slice(gp);
        return Some(n);
    }
    let rfd = crate::rootfd();
    if rfd < 0 {
        return None;
    }
    if let Ok(fd) = rc::resolve_final(rfd, gp, follow) {
        let r = realpath_fd(fd, out);
        rc::close(fd);
        if r.is_some() {
            return r;
        }
    }
    // 目标还不存在（创建/删除/改名等）：解析父目录 + 最后一段。
    let mut name = [0u8; 256];
    match rc::resolve_parent_follow(rfd, gp, &mut name) {
        Ok(parent) => {
            let nlen = name.iter().position(|c| *c == 0).unwrap_or(0);
            let r = if nlen == 1 && name[0] == b'.' {
                // 路径以 / 结尾（或就是根）：父目录本身即目标。
                realpath_fd(parent, out)
            } else if nlen == 0 {
                None
            } else {
                crate::real_path(parent, &name[..nlen], out)
            };
            rc::close(parent);
            r
        }
        Err(_) => None,
    }
}

/// `/proc/<tid>/cwd` 或 `/proc/<tid>/fd/<dirfd>` 的真实路径（宿主视角）。
unsafe fn child_base_real(tid: CInt, dirfd: CInt, out: &mut [u8; PATH_MAX]) -> Option<usize> {
    let mut pb = [0u8; 64];
    let mut i = 0usize;
    if dirfd == AT_FDCWD {
        for &c in b"/proc/" {
            pb[i] = c;
            i += 1;
        }
        let mut v = tid as u32;
        let mut d = [0u8; 10];
        let mut dn = 0usize;
        while v > 0 {
            d[dn] = b'0' + (v % 10) as u8;
            v /= 10;
            dn += 1;
        }
        while dn > 0 {
            dn -= 1;
            pb[i] = d[dn];
            i += 1;
        }
        for &c in b"/cwd\0" {
            pb[i] = c;
            i += 1;
        }
    } else {
        if dirfd < 0 {
            return None;
        }
        for &c in b"/proc/" {
            pb[i] = c;
            i += 1;
        }
        let mut v = tid as u32;
        let mut d = [0u8; 10];
        let mut dn = 0usize;
        while v > 0 {
            d[dn] = b'0' + (v % 10) as u8;
            v /= 10;
            dn += 1;
        }
        while dn > 0 {
            dn -= 1;
            pb[i] = d[dn];
            i += 1;
        }
        for &c in b"/fd/" {
            pb[i] = c;
            i += 1;
        }
        let mut fv = dirfd as u32;
        let mut fd_d = [0u8; 10];
        let mut fdn = 0usize;
        if fv == 0 {
            fd_d[0] = b'0';
            fdn = 1;
        }
        while fv > 0 {
            fd_d[fdn] = b'0' + (fv % 10) as u8;
            fv /= 10;
            fdn += 1;
        }
        while fdn > 0 {
            fdn -= 1;
            pb[i] = fd_d[fdn];
            i += 1;
        }
        pb[i] = 0;
        i += 1;
    }
    let rn = crate::syscall4(
        SYS_READLINKAT,
        AT_FDCWD as usize,
        pb.as_ptr() as usize,
        out.as_mut_ptr() as usize,
        PATH_MAX - 1,
    );
    if rn <= 0 {
        return None;
    }
    Some(rn as usize)
}

/// 把「子进程视角的 dirfd + path」解析成真实宿主路径。
/// 返回 None 表示不翻译（原样放行）。
unsafe fn resolve_child_path(
    tid: CInt,
    dirfd: CInt,
    path: &[u8],
    follow: bool,
    out: &mut [u8; PATH_MAX],
) -> Option<usize> {
    if path.is_empty() || path.len() >= PATH_MAX {
        return None;
    }
    let mut guest = [0u8; PATH_MAX];
    let glen: usize;
    if path[0] == b'/' {
        guest[..path.len()].copy_from_slice(path);
        glen = path.len();
    } else {
        let mut base = [0u8; PATH_MAX];
        let blen = child_base_real(tid, dirfd, &mut base)?;
        let root = crate::guest_root();
        if blen >= root.len()
            && &base[..root.len()] == root
            && (blen == root.len() || base[root.len()] == b'/')
        {
            // base 在 guest root 里 → 拼成 guest 绝对路径再走 rootfd 解析。
            let gb: &[u8] = if blen == root.len() {
                b"/"
            } else {
                &base[root.len()..blen]
            };
            let gbl = gb.len();
            if gbl + 1 + path.len() >= PATH_MAX {
                return None;
            }
            guest[..gbl].copy_from_slice(gb);
            let mut n = gbl;
            if n == 0 || guest[n - 1] != b'/' {
                guest[n] = b'/';
                n += 1;
            }
            guest[n..n + path.len()].copy_from_slice(path);
            glen = n + path.len();
        } else {
            // base 是宿主透传路径（/sdcard、/dev、/proc…）→ 内核自己拼。
            if blen + 1 + path.len() >= PATH_MAX {
                return None;
            }
            out[..blen].copy_from_slice(&base[..blen]);
            let mut n = blen;
            if out[n - 1] != b'/' {
                out[n] = b'/';
                n += 1;
            }
            out[n..n + path.len()].copy_from_slice(path);
            return Some(n + path.len());
        }
    }
    translate_guest_path(&guest[..glen], follow, out)
}

/// 翻译某个寄存器里的路径参数，并把结果写回子进程内存。返回是否改写了参数。
unsafe fn translate_path_arg(
    tid: CInt,
    st: *mut TidState,
    regs: &mut UserRegs,
    dirfd_idx: Option<usize>,
    path_idx: usize,
    follow: bool,
) -> bool {
    let pptr = regs.regs[path_idx];
    if pptr == 0 {
        return false;
    }
    let mut orig = [0u8; PATH_MAX];
    let n = match read_cstr(tid, pptr, &mut orig) {
        Some(n) if n > 0 => n,
        _ => return false,
    };
    let dirfd: CInt = match dirfd_idx {
        Some(i) => regs.regs[i] as u32 as CInt,
        None => AT_FDCWD,
    };
    let mut real = [0u8; PATH_MAX];
    let rlen = match resolve_child_path(tid, dirfd, &orig[..n], follow, &mut real) {
        Some(l) if l > 0 && l < PATH_MAX => l,
        _ => return false,
    };
    if rlen == n && real[..rlen] == orig[..n] {
        return false;
    }
    let mut cstr = [0u8; PATH_MAX];
    cstr[..rlen].copy_from_slice(&real[..rlen]);
    cstr[rlen] = 0;
    let addr = match write_child(tid, st, regs, &cstr[..rlen + 1]) {
        Some(a) => a,
        None => return false,
    };
    regs.regs[path_idx] = addr;
    true
}

/// 把 `/proc/self/...` 之类的真路径结果（宿主 root 前缀）折回 guest 路径。
/// 返回改写后的长度；没变返回 None。
unsafe fn strip_root_in_child(tid: CInt, buf: u64, maxlen: usize) -> Option<usize> {
    if buf == 0 || maxlen == 0 || maxlen > PATH_MAX {
        return None;
    }
    let mut data = [0u8; PATH_MAX];
    let got = mem_read(tid, buf, data.as_mut_ptr(), maxlen);
    if got == 0 {
        return None;
    }
    let root = crate::guest_root();
    if root.len() <= 1 || got < root.len() || &data[..root.len()] != root {
        return None;
    }
    if got > root.len() && data[root.len()] != b'/' {
        return None;
    }
    let rest = &data[root.len()..got];
    let mut outbuf = [0u8; PATH_MAX];
    let outlen;
    if rest.is_empty() {
        outbuf[0] = b'/';
        outbuf[1] = 0;
        outlen = 1;
    } else {
        let mut n = rest.len();
        // 去掉 NUL 与尾巴垃圾
        while n > 0 && rest[n - 1] == 0 {
            n -= 1;
        }
        let src = &rest[..n];
        if src[0] == b'/' {
            outbuf[..n].copy_from_slice(src);
        } else {
            outbuf[0] = b'/';
            outbuf[1..1 + n].copy_from_slice(src);
            n += 1;
        }
        if n >= PATH_MAX {
            return None;
        }
        outbuf[n] = 0;
        outlen = n;
    }
    if !mem_write(tid, buf, outbuf.as_ptr(), outlen + 1) {
        return None;
    }
    Some(outlen)
}

// ------------------------------------------------------ 系统调用入口 ---

unsafe fn handle_entry(tid: CInt, st: *mut TidState, regs: &mut UserRegs) {
    let nr = regs.regs[8] as usize;
    match nr {
        SYS_EXECVE => {
            handle_exec(tid, st, regs, false);
        }
        SYS_EXECVEAT => {
            handle_exec(tid, st, regs, true);
        }
        SYS_GETCWD => {
            (*st).exit_kind = EXIT_GETCWD;
            (*st).exit_buf = regs.regs[0];
            (*st).exit_size = regs.regs[1] as u32;
        }
        SYS_READLINKAT => {
            // 不管路径有没有改写（/proc/self/exe 是 passthrough），读回来的
            // 结果都可能是带 root 前缀的真实路径，都要折回 guest 路径。
            translate_path_arg(tid, st, regs, Some(0), 1, false);
            (*st).exit_kind = EXIT_READLINK;
            (*st).exit_buf = regs.regs[2];
            (*st).exit_size = regs.regs[3] as u32;
        }
        SYS_OPENAT => {
            let flags = regs.regs[2] as u32;
            translate_path_arg(tid, st, regs, Some(0), 1, (flags & O_NOFOLLOW) == 0);
        }
        SYS_OPENAT2 => {
            handle_openat2(tid, st, regs);
        }
        SYS_NEWFSTATAT => {
            let flags = regs.regs[3] as u32;
            translate_path_arg(
                tid,
                st,
                regs,
                Some(0),
                1,
                (flags & AT_SYMLINK_NOFOLLOW) == 0,
            );
        }
        SYS_STATX => {
            let flags = regs.regs[2] as u32;
            translate_path_arg(
                tid,
                st,
                regs,
                Some(0),
                1,
                (flags & AT_SYMLINK_NOFOLLOW) == 0,
            );
        }
        SYS_FACCESSAT => {
            translate_path_arg(tid, st, regs, Some(0), 1, true);
        }
        SYS_FACCESSAT2 => {
            let flags = regs.regs[3] as u32;
            translate_path_arg(
                tid,
                st,
                regs,
                Some(0),
                1,
                (flags & AT_SYMLINK_NOFOLLOW) == 0,
            );
        }
        SYS_MKDIRAT | SYS_MKNODAT | SYS_UNLINKAT => {
            translate_path_arg(tid, st, regs, Some(0), 1, false);
        }
        SYS_SYMLINKAT => {
            // x0 是链接内容（guest 语义，原样存），x2 才是要翻译的路径。
            translate_path_arg(tid, st, regs, Some(1), 2, false);
        }
        SYS_LINKAT => {
            let flags = regs.regs[4] as u32;
            translate_path_arg(tid, st, regs, Some(0), 1, (flags & AT_SYMLINK_FOLLOW) != 0);
            translate_path_arg(tid, st, regs, Some(2), 3, false);
        }
        SYS_RENAMEAT | SYS_RENAMEAT2 => {
            translate_path_arg(tid, st, regs, Some(0), 1, false);
            translate_path_arg(tid, st, regs, Some(2), 3, false);
        }
        SYS_FCHMODAT => {
            translate_path_arg(tid, st, regs, Some(0), 1, true);
        }
        SYS_FCHMODAT2 => {
            let flags = regs.regs[3] as u32;
            translate_path_arg(
                tid,
                st,
                regs,
                Some(0),
                1,
                (flags & AT_SYMLINK_NOFOLLOW) == 0,
            );
        }
        SYS_FCHOWNAT => {
            let flags = regs.regs[4] as u32;
            translate_path_arg(
                tid,
                st,
                regs,
                Some(0),
                1,
                (flags & AT_SYMLINK_NOFOLLOW) == 0,
            );
        }
        SYS_UTIMENSAT => {
            let flags = regs.regs[3] as u32;
            translate_path_arg(
                tid,
                st,
                regs,
                Some(0),
                1,
                (flags & AT_SYMLINK_NOFOLLOW) == 0,
            );
        }
        SYS_STATFS | SYS_TRUNCATE | SYS_CHDIR | SYS_CHROOT => {
            translate_path_arg(tid, st, regs, None, 0, true);
        }
        SYS_INOTIFY_ADD_WATCH => {
            translate_path_arg(tid, st, regs, None, 1, true);
        }
        _ => {}
    }
}

/// openat2(dirfd, path, how)：先把路径翻译了，再把 syscall 改写成 openat，
/// 避开 Android 13 app 域对 openat2 的 seccomp 击杀（4.19 上本来也没有它）。
unsafe fn handle_openat2(tid: CInt, st: *mut TidState, regs: &mut UserRegs) {
    let how = regs.regs[2];
    if how == 0 {
        return;
    }
    let mut hb = [0u8; 24];
    if mem_read(tid, how, hb.as_mut_ptr(), 24) != 24 {
        return;
    }
    let flags64 = u64::from_le_bytes([hb[0], hb[1], hb[2], hb[3], hb[4], hb[5], hb[6], hb[7]]);
    let mode64 = u64::from_le_bytes([hb[8], hb[9], hb[10], hb[11], hb[12], hb[13], hb[14], hb[15]]);
    let flags = flags64 as u32;
    let follow = (flags & O_NOFOLLOW) == 0;
    // 用 openat 的寄存器布局先翻译路径（x0=dirfd, x1=path）。
    let changed = translate_path_arg(tid, st, regs, Some(0), 1, follow);
    if changed {
        regs.regs[8] = SYS_OPENAT as u64;
        regs.regs[2] = flags as u64;
        regs.regs[3] = mode64 & 0o7777;
        set_syscallno(tid, SYS_OPENAT);
    }
}

// ------------------------------------------------------------ exec 处理 ---

unsafe fn handle_exec(tid: CInt, st: *mut TidState, regs: &mut UserRegs, is_execveat: bool) {
    (*st).exit_kind = EXIT_EXEC;
    let path_idx = if is_execveat { 1usize } else { 0usize };
    let argv_ptr: u64;
    let envp_ptr: u64;
    let dirfd: CInt;
    if is_execveat {
        dirfd = regs.regs[0] as u32 as CInt;
        argv_ptr = regs.regs[2];
        envp_ptr = regs.regs[3];
    } else {
        dirfd = AT_FDCWD;
        argv_ptr = regs.regs[1];
        envp_ptr = regs.regs[2];
    }
    let mut orig = [0u8; PATH_MAX];
    let n = read_cstr(tid, regs.regs[path_idx], &mut orig).unwrap_or(0);
    let mut real = [0u8; PATH_MAX];
    let rlen: usize;
    if is_execveat && n == 0 {
        // AT_EMPTY_PATH：fd 已指向可执行文件。
        let mut base = [0u8; PATH_MAX];
        match child_base_real(tid, dirfd, &mut base) {
            Some(l) if l > 0 && l < PATH_MAX => {
                real[..l].copy_from_slice(&base[..l]);
                rlen = l;
            }
            _ => return,
        }
    } else {
        if n == 0 {
            return;
        }
        match resolve_child_path(tid, dirfd, &orig[..n], true, &mut real) {
            Some(l) if l > 0 && l < PATH_MAX => rlen = l,
            _ => return,
        }
    }
    real[rlen] = 0;
    let fd = crate::syscall4(
        SYS_OPENAT,
        AT_FDCWD as usize,
        real.as_ptr() as usize,
        O_RDONLY | O_CLOEXEC,
        0,
    ) as CInt;
    if fd < 0 {
        return;
    }
    let facts = crate::execpolicy::probe_elf(fd);
    if facts.is_elf && !facts.has_interp {
        crate::syscall4(SYS_CLOSE, fd as usize, 0, 0, 0);
        rewrite_exec_path(tid, st, regs, is_execveat, &real[..rlen]);
        return;
    }
    if facts.is_elf && facts.has_interp {
        crate::syscall4(SYS_CLOSE, fd as usize, 0, 0, 0);
        if rewrite_exec_dynamic(
            tid,
            st,
            regs,
            is_execveat,
            &real[..rlen],
            argv_ptr,
            envp_ptr,
            None,
        ) {
            (*st).detach_on_exec = true;
        }
        return;
    }
    // 非 ELF：可能带 #! 的脚本。
    let mut hdr = [0u8; 256];
    let hn = crate::syscall4(
        SYS_PREAD64,
        fd as usize,
        hdr.as_mut_ptr() as usize,
        hdr.len(),
        0,
    );
    crate::syscall4(SYS_CLOSE, fd as usize, 0, 0, 0);
    if hn >= 2 && hdr[0] == b'#' && hdr[1] == b'!' {
        handle_script_exec(
            tid,
            st,
            regs,
            is_execveat,
            &orig[..n],
            &hdr[..hn as usize],
            argv_ptr,
            envp_ptr,
        );
        return;
    }
    // 其它（不是 ELF 也不是脚本）：翻译路径后交给内核，拿到正确的 ENOEXEC/EACCES。
    rewrite_exec_path(tid, st, regs, is_execveat, &real[..rlen]);
}

/// 静态 ELF（或兜底）：只把路径换成真实路径，进程保持被 trace。
unsafe fn rewrite_exec_path(
    tid: CInt,
    st: *mut TidState,
    regs: &mut UserRegs,
    is_execveat: bool,
    real: &[u8],
) {
    let addr = match write_str(tid, st, regs, real) {
        Some(a) => a,
        None => return,
    };
    if is_execveat {
        let argv = regs.regs[2];
        let envp = regs.regs[3];
        regs.regs[8] = SYS_EXECVE as u64;
        regs.regs[0] = addr;
        regs.regs[1] = argv;
        regs.regs[2] = envp;
        set_syscallno(tid, SYS_EXECVE);
    } else {
        regs.regs[0] = addr;
    }
}

/// 把 exec 改写成 `ld.so --library-path <lib> --argv0 <a0> <real> <args...>`。
/// `shebang_extra` = Some((arg0_string, arg_ptr_bytes...)) 由脚本分支用。
unsafe fn rewrite_exec_dynamic(
    tid: CInt,
    st: *mut TidState,
    regs: &mut UserRegs,
    is_execveat: bool,
    real: &[u8],
    argv_ptr: u64,
    envp_ptr: u64,
    script: Option<&[u8]>,
) -> bool {
    let _ = script;
    let mut child_argv = [0u64; MAX_ARGV];
    let argc = read_argv(tid, argv_ptr, &mut child_argv);

    // ld2：我们的 patched ld.so（NR_LD）。
    let mut ld_buf = [0u8; PATH_MAX];
    let ld: &[u8] = match crate::env_lookup(b"NR_LD") {
        Some(v) if !v.is_empty() && v.len() < PATH_MAX => v,
        _ => {
            let root = crate::guest_root();
            let suf = b"/usr/lib/aarch64-linux-gnu/ld-linux-aarch64.so.1";
            if root.len() + suf.len() >= PATH_MAX {
                return false;
            }
            ld_buf[..root.len()].copy_from_slice(root);
            ld_buf[root.len()..root.len() + suf.len()].copy_from_slice(suf);
            &ld_buf[..root.len() + suf.len()]
        }
    };
    let mut lib = [0u8; PATH_MAX];
    let lib_len = match crate::exec_library_path(
        crate::guest_root(),
        crate::environ as *const *const i8,
        real,
        &mut lib,
    ) {
        Some(n) => n,
        None => return false,
    };
    let libb = &lib[..lib_len];

    let p_ld = match write_str(tid, st, regs, ld) {
        Some(a) => a,
        None => return false,
    };
    let p_dash = match write_str(tid, st, regs, b"--library-path") {
        Some(a) => a,
        None => return false,
    };
    let p_lib = match write_str(tid, st, regs, libb) {
        Some(a) => a,
        None => return false,
    };
    let p_arg0flag = match write_str(tid, st, regs, b"--argv0") {
        Some(a) => a,
        None => return false,
    };
    let p_real = match write_str(tid, st, regs, real) {
        Some(a) => a,
        None => return false,
    };

    let mut words = [0u64; MAX_ARGV + 16];
    let mut k = 0usize;
    words[k] = p_ld;
    k += 1;
    words[k] = p_dash;
    k += 1;
    words[k] = p_lib;
    k += 1;
    if argc > 0 {
        words[k] = p_arg0flag;
        k += 1;
        words[k] = child_argv[0];
        k += 1;
    }
    words[k] = p_real;
    k += 1;
    let mut i = 1usize;
    while i < argc && k < MAX_ARGV + 15 {
        words[k] = child_argv[i];
        k += 1;
        i += 1;
    }
    words[k] = 0;
    k += 1;
    let mut raw = [0u8; (MAX_ARGV + 16) * 8];
    let mut w = 0usize;
    while w < k {
        let b = words[w].to_le_bytes();
        raw[w * 8..w * 8 + 8].copy_from_slice(&b);
        w += 1;
    }
    let arr = match write_child(tid, st, regs, &raw[..k * 8]) {
        Some(a) => a,
        None => return false,
    };
    if is_execveat {
        regs.regs[8] = SYS_EXECVE as u64;
        regs.regs[0] = p_ld;
        regs.regs[1] = arr;
        regs.regs[2] = envp_ptr;
        set_syscallno(tid, SYS_EXECVE);
    } else {
        regs.regs[0] = p_ld;
        regs.regs[1] = arr;
        // x2 本来就是 envp_ptr，不动
        let _ = envp_ptr;
    }
    true
}

/// 被 trace 的静态进程 exec 一个 `#!` 脚本：照内核的 argv 形状重排后，
/// 按解释器是动态还是静态分别落到 ld.so 路径 / 继续被 trace。
unsafe fn handle_script_exec(
    tid: CInt,
    st: *mut TidState,
    regs: &mut UserRegs,
    is_execveat: bool,
    script_path: &[u8],
    hdr: &[u8],
    argv_ptr: u64,
    envp_ptr: u64,
) {
    // 解析 `#!interp [arg]`
    let mut i = 2usize;
    while i < hdr.len() && (hdr[i] == b' ' || hdr[i] == b'\t') {
        i += 1;
    }
    let istart = i;
    while i < hdr.len() && hdr[i] != b' ' && hdr[i] != b'\t' && hdr[i] != b'\n' && hdr[i] != b'\r' {
        i += 1;
    }
    let interp = &hdr[istart..i];
    if interp.is_empty() || interp[0] != b'/' {
        return;
    }
    let mut j = i;
    while j < hdr.len() && (hdr[j] == b' ' || hdr[j] == b'\t') {
        j += 1;
    }
    let astart = j;
    while j < hdr.len() && hdr[j] != b'\n' && hdr[j] != b'\r' {
        j += 1;
    }
    let sarg = &hdr[astart..j];

    // 解释器路径：先按原样，再按 usr-merged 补 /usr 前缀（与 shim 的脚本处理一致）。
    let mut interp_real = [0u8; PATH_MAX];
    let mut irlen = 0usize;
    let mut found = false;
    for variant in 0..2usize {
        let mut cand = [0u8; PATH_MAX];
        let mut cl = 0usize;
        if variant == 1 {
            for &c in b"/usr" {
                cand[cl] = c;
                cl += 1;
            }
        }
        if cl + interp.len() >= PATH_MAX {
            continue;
        }
        cand[cl..cl + interp.len()].copy_from_slice(interp);
        cl += interp.len();
        let mut rr = [0u8; PATH_MAX];
        if let Some(rl) = translate_guest_path(&cand[..cl], true, &mut rr) {
            let f = crate::syscall4(
                SYS_OPENAT,
                AT_FDCWD as usize,
                rr.as_ptr() as usize,
                O_RDONLY | O_CLOEXEC,
                0,
            ) as CInt;
            if f >= 0 {
                crate::syscall4(SYS_CLOSE, f as usize, 0, 0, 0);
                interp_real[..rl].copy_from_slice(&rr[..rl]);
                irlen = rl;
                found = true;
                break;
            }
        }
    }
    if !found {
        return;
    }
    // 解释器类型
    let ifd = crate::syscall4(
        SYS_OPENAT,
        AT_FDCWD as usize,
        interp_real.as_ptr() as usize,
        O_RDONLY | O_CLOEXEC,
        0,
    ) as CInt;
    if ifd < 0 {
        return;
    }
    let ifacts = crate::execpolicy::probe_elf(ifd);
    crate::syscall4(SYS_CLOSE, ifd as usize, 0, 0, 0);

    let mut child_argv = [0u64; MAX_ARGV];
    let argc = read_argv(tid, argv_ptr, &mut child_argv);

    // argv[0]（内核给解释器的）就是 shebang 里写的 interp 字符串。
    let p_interp_str = match write_str(tid, st, regs, interp) {
        Some(a) => a,
        None => return,
    };
    let p_sarg = if !sarg.is_empty() {
        match write_str(tid, st, regs, sarg) {
            Some(a) => a,
            None => return,
        }
    } else {
        0
    };
    // “脚本路径按调用方给的写法”= 调用方原来那个 path 字符串（还在子进程内存里）。
    let p_script = regs.regs[if is_execveat { 1 } else { 0 }];

    if ifacts.is_elf && ifacts.has_interp {
        // 动态解释器：ld.so 形式。
        let mut ld_buf = [0u8; PATH_MAX];
        let ld: &[u8] = match crate::env_lookup(b"NR_LD") {
            Some(v) if !v.is_empty() && v.len() < PATH_MAX => v,
            _ => {
                let root = crate::guest_root();
                let suf = b"/usr/lib/aarch64-linux-gnu/ld-linux-aarch64.so.1";
                if root.len() + suf.len() >= PATH_MAX {
                    return;
                }
                ld_buf[..root.len()].copy_from_slice(root);
                ld_buf[root.len()..root.len() + suf.len()].copy_from_slice(suf);
                &ld_buf[..root.len() + suf.len()]
            }
        };
        let mut lib = [0u8; PATH_MAX];
        let lib_len = match crate::exec_library_path(
            crate::guest_root(),
            crate::environ as *const *const i8,
            &interp_real[..irlen],
            &mut lib,
        ) {
            Some(n) => n,
            None => return,
        };
        let p_ld = match write_str(tid, st, regs, ld) {
            Some(a) => a,
            None => return,
        };
        let p_dash = match write_str(tid, st, regs, b"--library-path") {
            Some(a) => a,
            None => return,
        };
        let p_lib = match write_str(tid, st, regs, &lib[..lib_len]) {
            Some(a) => a,
            None => return,
        };
        let p_arg0flag = match write_str(tid, st, regs, b"--argv0") {
            Some(a) => a,
            None => return,
        };
        let p_real = match write_str(tid, st, regs, &interp_real[..irlen]) {
            Some(a) => a,
            None => return,
        };
        let mut words = [0u64; MAX_ARGV + 20];
        let mut k = 0usize;
        words[k] = p_ld;
        k += 1;
        words[k] = p_dash;
        k += 1;
        words[k] = p_lib;
        k += 1;
        words[k] = p_arg0flag;
        k += 1;
        words[k] = p_interp_str;
        k += 1;
        words[k] = p_real;
        k += 1;
        if p_sarg != 0 {
            words[k] = p_sarg;
            k += 1;
        }
        words[k] = p_script;
        k += 1;
        let mut i2 = 1usize;
        while i2 < argc && k < MAX_ARGV + 18 {
            words[k] = child_argv[i2];
            k += 1;
            i2 += 1;
        }
        words[k] = 0;
        k += 1;
        let mut raw = [0u8; (MAX_ARGV + 20) * 8];
        let mut w = 0usize;
        while w < k {
            let b = words[w].to_le_bytes();
            raw[w * 8..w * 8 + 8].copy_from_slice(&b);
            w += 1;
        }
        let arr = match write_child(tid, st, regs, &raw[..k * 8]) {
            Some(a) => a,
            None => return,
        };
        if is_execveat {
            regs.regs[8] = SYS_EXECVE as u64;
            regs.regs[0] = p_ld;
            regs.regs[1] = arr;
            regs.regs[2] = envp_ptr;
            set_syscallno(tid, SYS_EXECVE);
        } else {
            regs.regs[0] = p_ld;
            regs.regs[1] = arr;
        }
        (*st).detach_on_exec = true;
    } else if ifacts.is_elf && !ifacts.has_interp {
        // 静态解释器：继续被 trace。
        let p_real = match write_str(tid, st, regs, &interp_real[..irlen]) {
            Some(a) => a,
            None => return,
        };
        let mut words = [0u64; MAX_ARGV + 20];
        let mut k = 0usize;
        words[k] = p_interp_str;
        k += 1;
        if p_sarg != 0 {
            words[k] = p_sarg;
            k += 1;
        }
        words[k] = p_script;
        k += 1;
        let mut i2 = 1usize;
        while i2 < argc && k < MAX_ARGV + 18 {
            words[k] = child_argv[i2];
            k += 1;
            i2 += 1;
        }
        words[k] = 0;
        k += 1;
        let mut raw = [0u8; (MAX_ARGV + 20) * 8];
        let mut w = 0usize;
        while w < k {
            let b = words[w].to_le_bytes();
            raw[w * 8..w * 8 + 8].copy_from_slice(&b);
            w += 1;
        }
        let arr = match write_child(tid, st, regs, &raw[..k * 8]) {
            Some(a) => a,
            None => return,
        };
        if is_execveat {
            regs.regs[8] = SYS_EXECVE as u64;
            regs.regs[0] = p_real;
            regs.regs[1] = arr;
            regs.regs[2] = envp_ptr;
            set_syscallno(tid, SYS_EXECVE);
        } else {
            regs.regs[0] = p_real;
            regs.regs[1] = arr;
        }
    }
}

// ------------------------------------------------------------ 系统调用出口 ---

unsafe fn handle_exit(tid: CInt, st: *mut TidState, regs: &mut UserRegs) {
    let kind = (*st).exit_kind;
    (*st).exit_kind = EXIT_NONE;
    match kind {
        EXIT_GETCWD => {
            let ret = regs.regs[0] as i64;
            if ret > 0 {
                let buf = (*st).exit_buf;
                let size = (*st).exit_size as usize;
                if let Some(newlen) = strip_root_in_child(tid, buf, size) {
                    // getcwd 返回含 NUL 的长度
                    regs.regs[0] = (newlen + 1) as u64;
                }
            }
        }
        EXIT_READLINK => {
            let ret = regs.regs[0] as i64;
            if ret > 0 {
                let buf = (*st).exit_buf;
                let size = core::cmp::min(ret as usize, (*st).exit_size as usize);
                if let Some(newlen) = strip_root_in_child(tid, buf, size) {
                    // readlink 返回不含 NUL 的长度
                    regs.regs[0] = newlen as u64;
                }
            }
        }
        EXIT_EXEC => {
            // exec 失败（没等到 PTRACE_EVENT_EXEC）：清掉 detach 标记。
            (*st).detach_on_exec = false;
        }
        _ => {}
    }
}

// ------------------------------------------------------------- 主循环 ---

unsafe fn trace_loop(root: CInt) -> CInt {
    let mut root_status: CInt = 0;
    loop {
        let mut status: CInt = 0;
        let pid = crate::syscall4(
            SYS_WAIT4,
            (-1isize) as usize,
            &mut status as *mut CInt as usize,
            WAIT_WALL,
            0,
        ) as CInt;
        if pid <= 0 {
            if pid == 0 {
                continue;
            }
            let e = *crate::__errno_location();
            if e == 4 {
                continue; // EINTR
            }
            break;
        }
        if w_if_exited(status) || w_if_signaled(status) {
            let st = ts_find(pid);
            if !st.is_null() {
                (*st).used = false;
            }
            if pid == root {
                root_status = status;
                break;
            }
            continue;
        }
        if !w_if_stopped(status) {
            continue;
        }
        let sig = w_stop_sig(status);
        let event = w_event(status);
        let mut st = ts_find(pid);
        if st.is_null() {
            st = ts_add(pid, true);
            if st.is_null() {
                ptrace(PTRACE_DETACH, pid, 0, 0);
                continue;
            }
        }
        if sig == SYSCALL_TRAP {
            if (*st).skip_entry {
                (*st).skip_entry = false;
                (*st).in_syscall = true;
                ptrace(PTRACE_SYSCALL, pid, 0, 0);
                continue;
            }
            if !(*st).in_syscall {
                (*st).in_syscall = true;
                let mut regs = UserRegs::zeroed();
                if get_regs(pid, &mut regs) {
                    handle_entry(pid, st, &mut regs);
                    set_regs(pid, &regs);
                }
                ptrace(PTRACE_SYSCALL, pid, 0, 0);
            } else {
                (*st).in_syscall = false;
                let mut regs = UserRegs::zeroed();
                if get_regs(pid, &mut regs) {
                    handle_exit(pid, st, &mut regs);
                    set_regs(pid, &regs);
                }
                ptrace(PTRACE_SYSCALL, pid, 0, 0);
            }
            continue;
        }
        if sig == SIGTRAP && event != 0 {
            match event {
                PTRACE_EVENT_FORK | PTRACE_EVENT_VFORK | PTRACE_EVENT_CLONE => {
                    let mut msg: u64 = 0;
                    ptrace(PTRACE_GETEVENTMSG, pid, 0, &mut msg as *mut u64 as usize);
                    let newtid = msg as CInt;
                    if newtid > 0 {
                        ts_add(newtid, true);
                    }
                    ptrace(PTRACE_SYSCALL, pid, 0, 0);
                }
                PTRACE_EVENT_EXEC => {
                    if (*st).detach_on_exec {
                        (*st).detach_on_exec = false;
                        ptrace(PTRACE_DETACH, pid, 0, 0);
                        (*st).used = false;
                    } else {
                        // 成功 exec 后是全新地址空间：旧的 scratch 已经不存在了。
                        // 注意：本内核（4.19 arm64）在 PTRACE_EVENT_EXEC 之后
                        // 还有 execve 的 syscall-exit 停止，所以 in_syscall 保持 true。
                        (*st).scratch = 0;
                        (*st).scratch_cap = 0;
                        (*st).scratch_used = 0;
                        ptrace(PTRACE_SYSCALL, pid, 0, 0);
                    }
                }
                _ => {
                    ptrace(PTRACE_SYSCALL, pid, 0, 0);
                }
            }
            continue;
        }
        if (*st).newborn {
            (*st).newborn = false;
            // 新被 trace 的子进程第一次 SIGSTOP / exec 后的 SIGTRAP：吞掉。
            ptrace(PTRACE_SYSCALL, pid, 0, 0);
            continue;
        }
        // 普通信号投递停止：原样转发。
        ptrace(PTRACE_SYSCALL, pid, 0, sig as usize);
    }
    root_status
}
