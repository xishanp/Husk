//! 统一 `/proc` 视图。
//!
//! `/proc` 下每一条路径在这里只有一处判定：
//!   * **合成文件**（[`Kind`]）—— 内核在 app 域里拒绝或不该被看到的条目，
//!     由命名空间自己作答；
//!   * **magic link**（[`parse_magic`]）—— `/proc/<who>/{exe,cwd,root}`；
//!   * 其余路径交回正常解析（内核直通或 guest root）。
//!
//! 以前这些判断散在 `virt_synth`、`virt_open`、`proc_magic_link`、
//! `is_own_exe_link`、`passthrough`、`access_inner`、`stat_like_inner` 里，
//! 同一路径在不同入口答得不一样：`open("/proc/uptime")` 有内容而
//! `access("/proc/uptime", R_OK)` 报 EACCES；`/proc/<pid>/net/*` 与
//! `/proc/<pid>/{root,cwd}` 根本没有入口。现在所有入口都问这一个模块。

use crate::{
    synth_kernel_release, synth_net_dev, synth_net_if_inet6, synth_net_ipv6_route, synth_net_route,
    synth_proc_diskstats, synth_proc_stat,
    synth_proc_status, synth_proc_vmstat, synth_sysctl, synth_sysvipc, syscall4, sysinfo_read,
    virt_mount_text, vt_load, vt_num, vt_put, SYS_GETPID,
};

/// `/proc/<who>/{exe,cwd,root}` 三种 magic link。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Magic {
    Exe,
    Cwd,
    Root,
}

/// 一次 magic link 命中。`tail` 是名字之后的偏移：等于输入长度表示链接本身，
/// 否则 `p[tail]` 是 `/`，指向链接目标里的子路径。
pub struct Hit {
    pub kind: Magic,
    /// 是否指本进程（`self` / `thread-self` / 本进程 pid；含 `task/<tid>` 形式）。
    pub self_proc: bool,
    /// 目标进程 pid（`self` 形式下是本进程 pid）。
    pub pid: u32,
    pub tail: usize,
}

#[inline]
pub fn is_proc(p: &[u8]) -> bool {
    p.len() >= 5 && &p[..5] == b"/proc" && (p.len() == 5 || p[5] == b'/')
}

fn split_seg(b: &[u8]) -> (&[u8], &[u8]) {
    match b.iter().position(|&c| c == b'/') {
        Some(i) => (&b[..i], &b[i..]),
        None => (b, b""),
    }
}

fn dec(b: &[u8]) -> Option<u32> {
    if b.is_empty() {
        return None;
    }
    let mut v: u64 = 0;
    for &c in b {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as u64;
        if v > 0x3f_ffff {
            return None;
        }
    }
    Some(v as u32)
}

unsafe fn my_pid() -> u32 {
    syscall4(SYS_GETPID, 0, 0, 0, 0) as u32
}

/// 解析 `/proc/<who>/{exe,cwd,root}`，含 `task/<tid>` 与任意 `<who>` 形式。
///
/// 返回的 `Hit` 不判断目标是否真是 guest 进程 —— 那要读 `/proc/<pid>/environ`
/// 或 cmdline，由调用方（lib.rs 的 `proc_magic_target`）决定。
pub unsafe fn parse_magic(p: &[u8]) -> Option<Hit> {
    if p.len() < 7 || &p[..6] != b"/proc/" {
        return None;
    }
    let (who, after) = split_seg(&p[6..]);
    if who.is_empty() || after.len() < 2 || after[0] != b'/' {
        return None;
    }
    let (self_proc, pid) = if who == b"self" || who == b"thread-self" {
        (true, my_pid())
    } else {
        let n = dec(who)?;
        (n == my_pid(), n)
    };
    let mut r = &after[1..];
    let (seg, next) = split_seg(r);
    if seg == b"task" {
        if next.len() < 2 || next[0] != b'/' {
            return None;
        }
        let (tid, next2) = split_seg(&next[1..]);
        if tid.is_empty() || next2.len() < 2 || next2[0] != b'/' {
            return None;
        }
        // 自家进程下的任意线程仍属于本进程；外部进程不会走到这里。
        r = &next2[1..];
    }
    let (field, tail) = split_seg(r);
    let kind = match field {
        b"exe" => Magic::Exe,
        b"cwd" => Magic::Cwd,
        b"root" => Magic::Root,
        _ => return None,
    };
    Some(Hit {
        kind,
        self_proc,
        pid,
        tail: p.len() - tail.len(),
    })
}

/// 命名空间自己作答的 `/proc` 文件。
#[derive(Clone, Copy)]
pub enum Kind {
    Version,
    Osrelease,
    Uptime,
    Loadavg,
    Stat,
    Vmstat,
    Diskstats,
    Filesystems,
    Locks,
    NetDev,
    NetRoute,
    NetIfInet6,
    NetIpv6Route,
    NetTcpHeader,
    NetUnixHeader,
    SysvipcShm,
    SysvipcSem,
    SysvipcMsg,
    Sysctl(&'static [u8]),
    Status,
    Mounts,
    Mountinfo,
}

fn net_kind(rest: &[u8]) -> Option<Kind> {
    match rest {
        b"/dev" => Some(Kind::NetDev),
        b"/route" => Some(Kind::NetRoute),
        b"/if_inet6" => Some(Kind::NetIfInet6),
        b"/ipv6_route" => Some(Kind::NetIpv6Route),
        b"/tcp" | b"/udp" | b"/tcp6" | b"/udp6" => Some(Kind::NetTcpHeader),
        b"/unix" => Some(Kind::NetUnixHeader),
        _ => None,
    }
}

/// 去掉 `/proc/<who>/` 之后可选的一层 `task/<tid>/`，返回余下的相对部分。
fn strip_task(after: &[u8]) -> Option<&[u8]> {
    let (seg, next) = split_seg(after);
    if seg != b"task" {
        return Some(after);
    }
    if next.len() < 2 || next[0] != b'/' {
        return None;
    }
    let (tid, next2) = split_seg(&next[1..]);
    if tid.is_empty() || next2.len() < 2 || next2[0] != b'/' {
        return None;
    }
    Some(&next2[1..])
}

/// 判定 `/proc` 路径是否属于命名空间的合成视图。
pub unsafe fn kind_of(p: &[u8]) -> Option<Kind> {
    match p {
        b"/proc/version" => return Some(Kind::Version),
        b"/proc/sys/kernel/osrelease" => return Some(Kind::Osrelease),
        b"/proc/uptime" => return Some(Kind::Uptime),
        b"/proc/loadavg" => return Some(Kind::Loadavg),
        b"/proc/stat" => return Some(Kind::Stat),
        b"/proc/vmstat" => return Some(Kind::Vmstat),
        b"/proc/diskstats" => return Some(Kind::Diskstats),
        b"/proc/filesystems" => return Some(Kind::Filesystems),
        b"/proc/locks" => return Some(Kind::Locks),
        b"/proc/mounts" => return Some(Kind::Mounts),
        b"/proc/mountinfo" => return Some(Kind::Mountinfo),
        b"/proc/sysvipc/shm" => return Some(Kind::SysvipcShm),
        b"/proc/sysvipc/sem" => return Some(Kind::SysvipcSem),
        b"/proc/sysvipc/msg" => return Some(Kind::SysvipcMsg),
        _ => {}
    }
    if let Some(v) = synth_sysctl(p) {
        return Some(Kind::Sysctl(v));
    }
    if p.len() < 7 || &p[..6] != b"/proc/" {
        return None;
    }
    let (who, after) = split_seg(&p[6..]);
    if who == b"net" {
        return net_kind(after);
    }
    if !(who == b"self" || who == b"thread-self" || dec(who).is_some()) {
        return None;
    }
    if after.len() < 2 || after[0] != b'/' {
        return None;
    }
    let r = strip_task(&after[1..])?;
    match r {
        b"status" => return Some(Kind::Status),
        b"mounts" => return Some(Kind::Mounts),
        b"mountinfo" => return Some(Kind::Mountinfo),
        _ => {}
    }
    let (seg, next) = split_seg(r);
    if seg == b"net" {
        return net_kind(next);
    }
    None
}

/// 把 [`Kind`] 的内容写进 `VTEXT`，长度写进 `at`。false = 这一项此刻答不了，
/// 调用方退回正常解析。
pub unsafe fn write(k: Kind, p: &[u8], at: &mut usize) -> bool {
    match k {
        Kind::Version => {
            vt_put(at, b"Linux version ");
            if !synth_kernel_release(at) {
                return false;
            }
            vt_put(at, b" (Android)\n");
            true
        }
        Kind::Osrelease => {
            if !synth_kernel_release(at) {
                return false;
            }
            vt_put(at, b"\n");
            true
        }
        Kind::Uptime => match sysinfo_read() {
            Some(s) => {
                vt_num(at, s.uptime);
                vt_put(at, b".00 0.00\n");
                true
            }
            None => false,
        },
        Kind::Loadavg => match sysinfo_read() {
            Some(s) => {
                vt_load(at, s.loads[0]);
                vt_put(at, b" ");
                vt_load(at, s.loads[1]);
                vt_put(at, b" ");
                vt_load(at, s.loads[2]);
                vt_put(at, b" 1/");
                vt_num(at, s.procs as u64);
                vt_put(at, b" 0\n");
                true
            }
            None => false,
        },
        Kind::Stat => synth_proc_stat(at),
        Kind::Vmstat => synth_proc_vmstat(at),
        Kind::Diskstats => synth_proc_diskstats(at),
        Kind::Filesystems => {
            // What this kernel will actually mount through us; the pseudo list is
            // the one the namespace presents, the disk ones are read from statfs.
            vt_put(
                at,
                b"nodev\tsysfs\nnodev\tproc\nnodev\ttmpfs\nnodev\tdevpts\nnodev\tcgroup\n\
nodev\tcgroup2\nnodev\tmqueue\nnodev\tdebugfs\nnodev\ttracefs\nnodev\tconfigfs\n\
nodev\tbpf\nnodev\tfusectl\nnodev\tramfs\n\text4\n\tf2fs\n",
            );
            true
        }
        Kind::Locks => true,
        Kind::NetDev => synth_net_dev(at),
        Kind::NetRoute => synth_net_route(at),
        Kind::NetIfInet6 => synth_net_if_inet6(at),
        Kind::NetIpv6Route => synth_net_ipv6_route(at),
        Kind::NetTcpHeader => {
            vt_put(
                at,
                b"  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n",
            );
            true
        }
        Kind::NetUnixHeader => {
            vt_put(
                at,
                b"Num       RefCount Protocol Flags    Type St Inode Path\n",
            );
            true
        }
        Kind::SysvipcShm | Kind::SysvipcSem | Kind::SysvipcMsg => {
            synth_sysvipc(p, at);
            true
        }
        Kind::Sysctl(v) => {
            vt_put(at, v);
            true
        }
        Kind::Status => synth_proc_status(p, at),
        Kind::Mounts => {
            *at = virt_mount_text(false);
            true
        }
        Kind::Mountinfo => {
            *at = virt_mount_text(true);
            true
        }
    }
}

/// `kind_of` + `write`：返回 true 表示 `VTEXT[..at]` 是该路径的内容。
pub unsafe fn synth(p: &[u8], at: &mut usize) -> bool {
    match kind_of(p) {
        Some(k) => write(k, p, at),
        None => false,
    }
}
