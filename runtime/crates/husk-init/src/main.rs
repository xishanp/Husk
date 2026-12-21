//! husk-init - the session service manager for the Husk guest.
//!
//! This is a freestanding static binary: no libc, no dynamic loader, only raw
//! syscalls. It is intentionally *not* PID 1: Android app domains cannot create
//! a PID namespace or get `CAP_SYS_ADMIN`. It is a child subreaper and the
//! single owner of its own session process tree.
//!
//! Config, `$NR_ROOTFS/etc/husk/services.conf`:
//!
//! ```text
//! # name   policy       [options...] program [args...]
//! dbus     always       ready=path:/run/dbus/system_bus_socket /usr/bin/dbus-daemon ...
//! shell    always       after=dbus,polkitd ready_timeout=20 /usr/bin/gnome-shell ...
//! oneshot  once         /usr/bin/true
//! ```
//!
//! policy: `always` (restart whatever the exit status), `on-failure` (restart
//! unless it exited 0), `once` (never restart).
//!
//! Options: `after=a,b` startup order, `ready=path:/guest/path`,
//! `ready_timeout=SEC`, `health=path:/guest/path`, `health_timeout=SEC`,
//! `stop_timeout=SEC`, `restart_limit=N`, `restart_window=SEC`, `log_max=BYTES`.
//!
//! The supervisor owns one process group per service, logs to
//! `$NR_ROOTFS/var/log/husk/<name>.log`, writes `$NR_ROOTFS/run/husk/init.status`,
//! and leaves `$NR_ROOTFS/run/husk/init.pid` as its singleton lock. It reaps every
//! orphan in its subtree, starts services only when `after=` dependencies are
//! ready, and stops them in reverse dependency order. SIGTERM/SIGINT/SIGQUIT stop
//! the session gracefully; SIGUSR1 refreshes the status snapshot.

#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    unsafe { sys_exit_group(101) }
}

// -------------------------------------------------------- freestanding mem*
// A static freestanding binary has no libc, so the compiler's implicit memcpy /
// memset calls have to be provided here. The volatile accesses keep LLVM from
// turning these loops back into calls to themselves.

#[no_mangle]
pub unsafe extern "C" fn memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    let mut i = 0usize;
    while i < n {
        core::ptr::write_volatile(dst.add(i), core::ptr::read_volatile(src.add(i)));
        i += 1;
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if (dst as usize) < (src as usize) {
        memcpy(dst, src, n)
    } else {
        let mut i = n;
        while i > 0 {
            i -= 1;
            core::ptr::write_volatile(dst.add(i), core::ptr::read_volatile(src.add(i)));
        }
        dst
    }
}

#[no_mangle]
pub unsafe extern "C" fn memset(dst: *mut u8, c: i32, n: usize) -> *mut u8 {
    let v = c as u8;
    let mut i = 0usize;
    while i < n {
        core::ptr::write_volatile(dst.add(i), v);
        i += 1;
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0usize;
    while i < n {
        let x = core::ptr::read_volatile(a.add(i));
        let y = core::ptr::read_volatile(b.add(i));
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    memcmp(a, b, n)
}

/// core still references the panic-unwind personality even with panic=abort;
/// an empty definition satisfies the linker and is never called.
#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

#[no_mangle]
pub unsafe extern "C" fn strlen(s: *const u8) -> usize {
    let mut i = 0usize;
    while core::ptr::read_volatile(s.add(i)) != 0 {
        i += 1;
    }
    i
}

// ------------------------------------------------------------------ syscalls

const NR_READ: usize = 63;
const NR_WRITE: usize = 64;
const NR_OPENAT: usize = 56;
const NR_CLOSE: usize = 57;
const NR_EXIT_GROUP: usize = 94;
const NR_PPOLL: usize = 73;
const NR_SIGNALFD4: usize = 74;
const NR_RT_SIGPROCMASK: usize = 135;
const NR_CLONE: usize = 220;
const NR_EXECVE: usize = 221;
const NR_WAIT4: usize = 260;
const NR_KILL: usize = 129;
const NR_CHDIR: usize = 49;
const NR_PRCTL: usize = 167;
const NR_DUP3: usize = 24;
const NR_MKDIRAT: usize = 34;
const NR_UNLINKAT: usize = 35;
const NR_RENAMEAT: usize = 38;
const NR_FACCESSAT: usize = 48;
const NR_NANOSLEEP: usize = 101;
const NR_CLOCK_GETTIME: usize = 113;
const NR_SETPGID: usize = 154;
const NR_GETPID: usize = 172;
const NR_GETPPID: usize = 173;
const NR_STATX: usize = 291;

const AT_FDCWD: isize = -100;
const O_RDONLY: usize = 0;
const O_WRONLY: usize = 1;
const O_CREAT: usize = 0o100;
const O_EXCL: usize = 0o200;
const O_TRUNC: usize = 0o1000;
const O_APPEND: usize = 0o2000;
const O_NONBLOCK: usize = 0o4000;
const O_CLOEXEC: usize = 0o2000000;
const F_OK: usize = 0;
const STATX_SIZE: usize = 0x200;

const SIGINT: usize = 2;
const SIGQUIT: usize = 3;
const SIGKILL: usize = 9;
const SIGUSR1: usize = 10;
const SIGTERM: usize = 15;
const SIGCHLD: usize = 17;
const SIG_BLOCK: usize = 0;
const SIG_SETMASK: usize = 2;
const WNOHANG: usize = 1;
const CLOCK_MONOTONIC: usize = 1;
const PR_SET_PDEATHSIG: usize = 1;
const PR_SET_CHILD_SUBREAPER: usize = 36;

unsafe fn sc4(n: usize, a: usize, b: usize, c: usize, d: usize) -> isize {
    let ret: isize;
    core::arch::asm!("svc 0", in("x8") n, in("x0") a, in("x1") b, in("x2") c, in("x3") d,
        lateout("x0") ret, options(nostack));
    ret
}

unsafe fn sc5(n: usize, a: usize, b: usize, c: usize, d: usize, e: usize) -> isize {
    let ret: isize;
    core::arch::asm!("svc 0", in("x8") n, in("x0") a, in("x1") b, in("x2") c, in("x3") d, in("x4") e,
        lateout("x0") ret, options(nostack));
    ret
}

unsafe fn sys_exit_group(code: usize) -> ! {
    let _: isize;
    core::arch::asm!("svc 0", in("x8") NR_EXIT_GROUP, in("x0") code, lateout("x0") _, options(nostack));
    loop {}
}

unsafe fn sys_write(fd: isize, buf: &[u8]) -> isize {
    sc4(NR_WRITE, fd as usize, buf.as_ptr() as usize, buf.len(), 0)
}

unsafe fn out(parts: &[&[u8]]) {
    for p in parts {
        sys_write(2, p);
    }
}

unsafe fn outn(prefix: &[u8], mut v: i64) {
    sys_write(2, prefix);
    let mut buf = [0u8; 24];
    let mut i = buf.len();
    let neg = v < 0;
    if neg {
        v = -v;
    }
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if neg {
        i -= 1;
        buf[i] = b'-';
    }
    sys_write(2, &buf[i..]);
}

// ------------------------------------------------------------------- limits

const MAX_SERVICES: usize = 16;
const MAX_ARGS: usize = 32;
const CFG_MAX: usize = 32 * 1024;
const ENV_MAX: usize = 16 * 1024;
const PATH_MAX: usize = 2048;
const LIBPATH_MAX: usize = 8192;
const ARGV_STR_MAX: usize = 16384;
const STATUS_MAX: usize = 4096;
const NAME_MAX: usize = 40;

#[derive(Clone, Copy, PartialEq)]
enum Policy {
    Always,
    OnFailure,
    Once,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Pending,
    Starting,
    Running,
    Backoff,
    Stopping,
    Done,
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
enum ProbeKind {
    None,
    Path,
}

struct Service {
    name: [u8; NAME_MAX],
    name_len: usize,
    policy: Policy,
    /// offsets into CFG: program (guest path) and its arguments
    prog: (usize, usize),
    args: [(usize, usize); MAX_ARGS],
    nargs: usize,
    after_spec: (usize, usize),
    after_mask: u32,
    ready_kind: ProbeKind,
    ready_path: (usize, usize),
    ready_timeout_ms: u64,
    health_kind: ProbeKind,
    health_path: (usize, usize),
    health_timeout_ms: u64,
    health_missing_since_ms: u64,
    stop_timeout_ms: u64,
    restart_limit: u32,
    restart_window_ms: u64,
    restarts_in_window: u32,
    window_started_ms: u64,
    log_max: u64,
    state: State,
    pid: isize,
    pgid: isize,
    next_ms: u64,
    started_ms: u64,
    ready_deadline_ms: u64,
    stop_deadline_ms: u64,
    backoff_s: u64,
    restarts: u32,
    exits: u32,
    last_status: i32,
    forced_failure: bool,
}

impl Service {
    const EMPTY: Service = Service {
        name: [0; NAME_MAX],
        name_len: 0,
        policy: Policy::Once,
        prog: (0, 0),
        args: [(0, 0); MAX_ARGS],
        nargs: 0,
        after_spec: (0, 0),
        after_mask: 0,
        ready_kind: ProbeKind::None,
        ready_path: (0, 0),
        ready_timeout_ms: 15_000,
        health_kind: ProbeKind::None,
        health_path: (0, 0),
        health_timeout_ms: 3_000,
        health_missing_since_ms: 0,
        stop_timeout_ms: 5_000,
        restart_limit: 0,
        restart_window_ms: 60_000,
        restarts_in_window: 0,
        window_started_ms: 0,
        log_max: 0,
        state: State::Pending,
        pid: 0,
        pgid: 0,
        next_ms: 0,
        started_ms: 0,
        ready_deadline_ms: 0,
        stop_deadline_ms: 0,
        backoff_s: 1,
        restarts: 0,
        exits: 0,
        last_status: -1,
        forced_failure: false,
    };
}

static mut CFG: [u8; CFG_MAX] = [0; CFG_MAX];
static mut CFG_LEN: usize = 0;
static mut CFG_ERROR: usize = 0;
static mut ENV: [u8; ENV_MAX] = [0; ENV_MAX];
static mut ENV_LEN: usize = 0;
static mut ARGV: [usize; 64] = [0; 64];
static mut ARGV_STR: [u8; ARGV_STR_MAX] = [0; ARGV_STR_MAX];
static mut SERVICES: [Service; MAX_SERVICES] = [Service::EMPTY; MAX_SERVICES];
static mut ORDER: [usize; MAX_SERVICES] = [0; MAX_SERVICES];
static mut NSVC: usize = 0;
static mut ROOT: [u8; PATH_MAX] = [0; PATH_MAX];
static mut ROOT_LEN: usize = 0;
static mut LD: [u8; PATH_MAX] = [0; PATH_MAX];
static mut LD_LEN: usize = 0;
static mut LIBPATH: [u8; LIBPATH_MAX] = [0; LIBPATH_MAX];
static mut LIBPATH_LEN: usize = 0;
static mut SUPERVISOR_PID: isize = 0;
static STOP: AtomicBool = AtomicBool::new(false);
static STATUS_DIRTY: AtomicBool = AtomicBool::new(true);
/// The supervisor inherits the app's environment, whose PATH is Android's. A
/// guest program started with that PATH cannot find `sleep`, let alone
/// anything in /usr/bin, so the container gets its own PATH and HOME.
static GUEST_PATH: &[u8] =
    b"PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games\0";
static GUEST_HOME: &[u8] = b"HOME=/root\0";

// -------------------------------------------------------------- small utils

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\r'
}

/// Copy `s` into a NUL-terminated static buffer at `dst`, returning the length
/// without the NUL.
unsafe fn put(dst: &mut [u8], s: &[u8]) -> usize {
    let n = if s.len() < dst.len() - 1 {
        s.len()
    } else {
        dst.len() - 1
    };
    dst[..n].copy_from_slice(&s[..n]);
    dst[n] = 0;
    n
}

unsafe fn read_file(path: &[u8], dst: &mut [u8]) -> usize {
    let fd = sc4(
        NR_OPENAT,
        AT_FDCWD as usize,
        path.as_ptr() as usize,
        O_RDONLY | O_CLOEXEC,
        0,
    );
    if fd < 0 {
        return 0;
    }
    let mut total = 0usize;
    loop {
        let r = sc4(
            NR_READ,
            fd as usize,
            dst[total..].as_mut_ptr() as usize,
            dst.len() - total,
            0,
        );
        if r <= 0 {
            break;
        }
        total += r as usize;
        if total >= dst.len() {
            break;
        }
    }
    sc4(NR_CLOSE, fd as usize, 0, 0, 0);
    total
}

unsafe fn env_value(key: &[u8], outb: &mut [u8]) -> usize {
    let env = &*core::ptr::addr_of!(ENV);
    let n = ENV_LEN;
    let mut i = 0usize;
    while i < n {
        let start = i;
        while i < n && env[i] != 0 {
            i += 1;
        }
        let ent = &env[start..i];
        i += 1;
        if ent.len() > key.len() && &ent[..key.len()] == key && ent[key.len()] == b'=' {
            return put(outb, &ent[key.len() + 1..]);
        }
    }
    0
}

// --------------------------------------------------------------- small syscalls

#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

unsafe fn monotonic_ms() -> u64 {
    let mut ts = Timespec { sec: 0, nsec: 0 };
    let r = sc4(
        NR_CLOCK_GETTIME,
        CLOCK_MONOTONIC,
        core::ptr::addr_of_mut!(ts) as usize,
        0,
        0,
    );
    if r < 0 || ts.sec < 0 {
        0
    } else {
        (ts.sec as u64) * 1000 + (ts.nsec as u64) / 1_000_000
    }
}

unsafe fn usleep(us: usize) {
    let ts = [us / 1_000_000, (us % 1_000_000) * 1000];
    sc4(NR_NANOSLEEP, ts.as_ptr() as usize, 0, 0, 0);
}

unsafe fn current_pid() -> isize {
    sc4(NR_GETPID, 0, 0, 0, 0)
}

unsafe fn parent_pid() -> isize {
    sc4(NR_GETPPID, 0, 0, 0, 0)
}

unsafe fn kill_pid(pid: isize, sig: usize) -> isize {
    if pid <= 1 {
        return -22;
    }
    sc4(NR_KILL, pid as usize, sig, 0, 0)
}

unsafe fn kill_group(pgid: isize, sig: usize) -> isize {
    if pgid <= 1 {
        return -22;
    }
    sc4(NR_KILL, (-pgid) as usize, sig, 0, 0)
}

unsafe fn group_alive(pgid: isize) -> bool {
    if pgid <= 1 {
        return false;
    }
    let r = sc4(NR_KILL, (-pgid) as usize, 0, 0, 0);
    r == 0 || r == -1
}

unsafe fn write_all(fd: isize, buf: &[u8]) -> bool {
    let mut off = 0usize;
    while off < buf.len() {
        let n = sc4(
            NR_WRITE,
            fd as usize,
            buf[off..].as_ptr() as usize,
            buf.len() - off,
            0,
        );
        if n <= 0 {
            return false;
        }
        off += n as usize;
    }
    true
}

fn parse_u64_token(s: &[u8]) -> Option<u64> {
    let mut i = 0usize;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    if i >= s.len() {
        return None;
    }
    let mut v = 0u64;
    let mut any = false;
    while i < s.len() && s[i] >= b'0' && s[i] <= b'9' {
        any = true;
        v = v.checked_mul(10)?;
        v = v.checked_add((s[i] - b'0') as u64)?;
        i += 1;
    }
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    if any && i == s.len() {
        Some(v)
    } else {
        None
    }
}

fn starts_with(s: &[u8], prefix: &[u8]) -> bool {
    s.len() >= prefix.len() && &s[..prefix.len()] == prefix
}

unsafe fn guest_host_path(guest: &[u8], out: &mut [u8]) -> bool {
    let root = &*core::ptr::addr_of!(ROOT);
    let rs = ROOT_LEN;
    if rs == 0 || guest.is_empty() || rs + guest.len() + 1 > out.len() {
        return false;
    }
    out[..rs].copy_from_slice(&root[..rs]);
    out[rs..rs + guest.len()].copy_from_slice(guest);
    out[rs + guest.len()] = 0;
    true
}

unsafe fn guest_path_exists(guest: &[u8]) -> bool {
    let mut path = [0u8; PATH_MAX];
    if !guest_host_path(guest, &mut path) {
        return false;
    }
    sc4(
        NR_FACCESSAT,
        AT_FDCWD as usize,
        path.as_ptr() as usize,
        F_OK,
        0,
    ) >= 0
}

unsafe fn append_bytes(dst: &mut [u8], pos: &mut usize, src: &[u8]) -> bool {
    if *pos + src.len() > dst.len() {
        return false;
    }
    dst[*pos..*pos + src.len()].copy_from_slice(src);
    *pos += src.len();
    true
}

unsafe fn append_rooted(dst: &mut [u8], pos: &mut usize, guest: &[u8]) -> bool {
    let root = &*core::ptr::addr_of!(ROOT);
    append_bytes(dst, pos, &root[..ROOT_LEN]) && append_bytes(dst, pos, guest)
}

/// Build the loader's `--library-path`. A caller-provided NR_LIBRARY_PATH (the
/// Android app already computes the complete installed list) wins. Otherwise
/// rebuild the same usual suspects plus `/etc/ld.so.husk-path`, so a service
/// started directly by husk-init does not silently lose mutter/GIO modules.
unsafe fn build_libpath() {
    let lp = &mut *core::ptr::addr_of_mut!(LIBPATH);
    let mut incoming = [0u8; LIBPATH_MAX];
    let n = env_value(b"NR_LIBRARY_PATH", &mut incoming);
    if n > 0 {
        lp[..n].copy_from_slice(&incoming[..n]);
        lp[n] = 0;
        LIBPATH_LEN = n;
        return;
    }
    let mut pos = 0usize;
    let add = |lp: &mut [u8], pos: &mut usize, guest: &[u8]| -> bool {
        if *pos > 0 && !append_bytes(lp, pos, b":") {
            return false;
        }
        append_rooted(lp, pos, guest)
    };
    let _ = add(lp, &mut pos, b"/usr/lib/aarch64-linux-gnu");
    let _ = add(lp, &mut pos, b"/lib/aarch64-linux-gnu");
    for d in [
        &b"/usr/lib/aarch64-linux-gnu/mutter-14"[..],
        &b"/usr/lib/gnome-shell"[..],
        &b"/usr/lib/aarch64-linux-gnu/gvfs"[..],
    ] {
        if guest_path_exists(d) {
            let _ = add(lp, &mut pos, d);
        }
    }
    let mut hp = [0u8; PATH_MAX];
    let tail = b"/etc/ld.so.husk-path\0";
    let ok = ROOT_LEN + tail.len() <= hp.len();
    if ok {
        hp[..ROOT_LEN].copy_from_slice(&(&*core::ptr::addr_of!(ROOT))[..ROOT_LEN]);
        hp[ROOT_LEN..ROOT_LEN + tail.len()].copy_from_slice(tail);
        let mut raw = [0u8; 4096];
        let rn = read_file(&hp, &mut raw);
        let mut i = 0usize;
        while i < rn && pos + 1 < lp.len() {
            let start = i;
            while i < rn && raw[i] != b'\n' {
                i += 1;
            }
            let mut a = start;
            let mut b = i;
            i += 1;
            while a < b && is_space(raw[a]) {
                a += 1;
            }
            while b > a && is_space(raw[b - 1]) {
                b -= 1;
            }
            if a < b && raw[a] == b'/' && raw[a] != b'#' {
                let _ = add(lp, &mut pos, &raw[a..b]);
            }
        }
    }
    lp[pos] = 0;
    LIBPATH_LEN = pos;
}

// ------------------------------------------------------------------- config

unsafe fn parse_policy(s: &[u8]) -> Option<Policy> {
    if s == b"always" {
        Some(Policy::Always)
    } else if s == b"on-failure" {
        Some(Policy::OnFailure)
    } else if s == b"once" {
        Some(Policy::Once)
    } else {
        None
    }
}

fn is_option_key(tok: &[u8]) -> bool {
    for key in [
        &b"after="[..],
        &b"ready="[..],
        &b"ready_timeout="[..],
        &b"health="[..],
        &b"health_timeout="[..],
        &b"stop_timeout="[..],
        &b"restart_limit="[..],
        &b"restart_window="[..],
        &b"log_max="[..],
    ] {
        if starts_with(tok, key) {
            return true;
        }
    }
    false
}

fn next_token(line: &[u8], pos: &mut usize) -> Option<(usize, usize)> {
    while *pos < line.len() && is_space(line[*pos]) {
        *pos += 1;
    }
    if *pos >= line.len() {
        return None;
    }
    let start = *pos;
    while *pos < line.len() && !is_space(line[*pos]) {
        *pos += 1;
    }
    Some((start, *pos - start))
}

fn parse_seconds(s: &[u8]) -> Option<u64> {
    let sec = parse_u64_token(s)?;
    if sec == 0 || sec > 86_400 {
        return None;
    }
    sec.checked_mul(1000)
}

unsafe fn set_service_field(
    svc: &mut Service,
    line_start: usize,
    line_a: usize,
    tok: &[u8],
    tok_start: usize,
) -> bool {
    let val = &tok[tok_start..];
    if starts_with(tok, b"after=") {
        if svc.after_spec.1 != 0 || val.is_empty() {
            return false;
        }
        svc.after_spec = (line_start + line_a + tok_start, val.len());
    } else if starts_with(tok, b"ready=") {
        if !starts_with(val, b"path:") || val.len() <= 5 {
            return false;
        }
        svc.ready_kind = ProbeKind::Path;
        svc.ready_path = (line_start + line_a + tok_start + 5, val.len() - 5);
    } else if starts_with(tok, b"ready_timeout=") {
        match parse_seconds(val) {
            Some(ms) if ms > 0 => svc.ready_timeout_ms = ms,
            _ => return false,
        }
    } else if starts_with(tok, b"health=") {
        if !starts_with(val, b"path:") || val.len() <= 5 {
            return false;
        }
        svc.health_kind = ProbeKind::Path;
        svc.health_path = (line_start + line_a + tok_start + 5, val.len() - 5);
    } else if starts_with(tok, b"health_timeout=") {
        match parse_seconds(val) {
            Some(ms) if ms > 0 => svc.health_timeout_ms = ms,
            _ => return false,
        }
    } else if starts_with(tok, b"stop_timeout=") {
        match parse_seconds(val) {
            Some(ms) if ms > 0 => svc.stop_timeout_ms = ms,
            _ => return false,
        }
    } else if starts_with(tok, b"restart_limit=") {
        match parse_u64_token(val) {
            Some(n) if n <= u32::MAX as u64 => svc.restart_limit = n as u32,
            _ => return false,
        }
    } else if starts_with(tok, b"restart_window=") {
        match parse_seconds(val) {
            Some(ms) if ms > 0 => svc.restart_window_ms = ms,
            _ => return false,
        }
    } else if starts_with(tok, b"log_max=") {
        match parse_u64_token(val) {
            Some(n) => svc.log_max = n,
            None => return false,
        }
    }
    true
}

/// Parse the config in place. Lines are `name policy [options...] program
/// [args...]`; `#` starts a comment, blank lines are skipped. No quoting:
/// arguments are split on whitespace, which is documented in the design doc.
unsafe fn parse_config() -> usize {
    let cfg = &*core::ptr::addr_of!(CFG);
    let n = CFG_LEN;
    let mut i = 0usize;
    let mut count = 0usize;
    while i < n {
        let line_start = i;
        while i < n && cfg[i] != b'\n' {
            i += 1;
        }
        let line_end = i;
        if i < n {
            i += 1;
        }
        let line = &cfg[line_start..line_end];
        let mut p = 0usize;
        while p < line.len() && is_space(line[p]) {
            p += 1;
        }
        if p >= line.len() || line[p] == b'#' {
            continue;
        }
        if count >= MAX_SERVICES {
            CFG_ERROR = 1; // too many services
            return count;
        }
        let mut svc = Service::EMPTY;

        // name
        let (ns, nl) = match next_token(line, &mut p) {
            Some(v) => v,
            None => continue,
        };
        if nl >= NAME_MAX {
            CFG_ERROR = 2; // service name too long
            return count;
        }
        svc.name_len = nl;
        svc.name[..nl].copy_from_slice(&line[ns..ns + nl]);

        // policy
        let (ps, pl) = match next_token(line, &mut p) {
            Some(v) => v,
            None => {
                CFG_ERROR = 3;
                return count;
            }
        };
        svc.policy = match parse_policy(&line[ps..ps + pl]) {
            Some(v) => v,
            None => {
                CFG_ERROR = 3;
                return count;
            }
        };

        // options until the first non-option token (the program)
        let mut prog = None;
        loop {
            let (ts, tl) = match next_token(line, &mut p) {
                Some(v) => v,
                None => break,
            };
            let tok = &line[ts..ts + tl];
            if is_option_key(tok) {
                let key_len = match tok.iter().position(|&c| c == b'=') {
                    Some(k) => k + 1,
                    None => 0,
                };
                if !set_service_field(&mut svc, line_start, 0, tok, key_len) {
                    CFG_ERROR = 4; // bad option value
                    return count;
                }
            } else {
                prog = Some((ts, tl));
                break;
            }
        }
        let (progs, progl) = match prog {
            Some(v) => v,
            None => {
                CFG_ERROR = 5; // missing program
                return count;
            }
        };
        svc.prog = (line_start + progs, progl);

        // program arguments
        p = progs + progl;
        svc.nargs = 0;
        while let Some((as_, al)) = next_token(line, &mut p) {
            if svc.nargs >= MAX_ARGS {
                CFG_ERROR = 6; // too many arguments
                return count;
            }
            svc.args[svc.nargs] = (line_start + as_, al);
            svc.nargs += 1;
        }
        SERVICES[count] = svc;
        count += 1;
    }
    count
}

fn same_name(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a == b
}

fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while !s.is_empty() && is_space(s[0]) {
        s = &s[1..];
    }
    while !s.is_empty() && is_space(s[s.len() - 1]) {
        s = &s[..s.len() - 1];
    }
    s
}

/// Resolve `after=` names into a bit mask and compute a startup order. `after`
/// is ordering only; a dependency must have reached Running/Done before the
/// dependent may start. Missing names and cycles are configuration errors.
unsafe fn resolve_dependencies() -> bool {
    let cfg = &*core::ptr::addr_of!(CFG);
    let n = NSVC;
    if n > 31 {
        CFG_ERROR = 7;
        return false;
    }
    // duplicate names
    let mut i = 0usize;
    while i < n {
        let mut j = i + 1;
        while j < n {
            let a = &SERVICES[i].name[..SERVICES[i].name_len];
            let b = &SERVICES[j].name[..SERVICES[j].name_len];
            if same_name(a, b) {
                CFG_ERROR = 8;
                return false;
            }
            j += 1;
        }
        i += 1;
    }

    i = 0;
    while i < n {
        SERVICES[i].after_mask = 0;
        let (off, len) = SERVICES[i].after_spec;
        if len > 0 {
            let spec = &cfg[off..off + len];
            let mut a = 0usize;
            while a <= spec.len() {
                let start = a;
                while a < spec.len() && spec[a] != b',' {
                    a += 1;
                }
                let name = trim_ascii(&spec[start..a]);
                if name.is_empty() {
                    CFG_ERROR = 9;
                    return false;
                }
                let mut found = None;
                let mut j = 0usize;
                while j < n {
                    if same_name(name, &SERVICES[j].name[..SERVICES[j].name_len]) {
                        found = Some(j);
                        break;
                    }
                    j += 1;
                }
                match found {
                    Some(j) => SERVICES[i].after_mask |= 1u32 << j,
                    None => {
                        CFG_ERROR = 10; // unknown dependency
                        return false;
                    }
                }
                if a == spec.len() {
                    break;
                }
                a += 1;
            }
        }
        i += 1;
    }

    // Kahn topological order.
    let mut remaining: u32 = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
    let mut out = 0usize;
    while remaining != 0 {
        let mut progressed = false;
        let mut k = 0usize;
        while k < n {
            let bit = 1u32 << k;
            if remaining & bit != 0 && SERVICES[k].after_mask & remaining == 0 {
                ORDER[out] = k;
                out += 1;
                remaining &= !bit;
                progressed = true;
            }
            k += 1;
        }
        if !progressed {
            CFG_ERROR = 11; // cycle in after=
            return false;
        }
    }
    true
}

// ------------------------------------------------------------------- spawn

#[repr(C, align(8))]
struct StatxBuf([u8; 256]);

unsafe fn file_size(path: &[u8]) -> Option<u64> {
    let mut b = StatxBuf([0u8; 256]);
    let r = sc5(
        NR_STATX,
        AT_FDCWD as usize,
        path.as_ptr() as usize,
        0,
        STATX_SIZE,
        b.0.as_mut_ptr() as usize,
    );
    if r < 0 {
        return None;
    }
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&b.0[40..48]);
    Some(u64::from_ne_bytes(raw))
}

/// Build `$ROOT/var/log/husk/<name>.log` (and `.log.1`). Returns the byte
/// position where the extension starts so rotation can rename in place.
unsafe fn service_log_paths(svc: &Service, logp: &mut [u8], log1: &mut [u8]) -> bool {
    let root = &*core::ptr::addr_of!(ROOT);
    let rs = ROOT_LEN;
    let head = b"/var/log/husk/";
    let tail = b".log\0";
    let tail1 = b".log.1\0";
    let need = rs + head.len() + svc.name_len + tail1.len();
    if need > logp.len() || need > log1.len() {
        return false;
    }
    let mut k = 0usize;
    logp[k..k + rs].copy_from_slice(&root[..rs]);
    k += rs;
    logp[k..k + head.len()].copy_from_slice(head);
    k += head.len();
    logp[k..k + svc.name_len].copy_from_slice(&svc.name[..svc.name_len]);
    k += svc.name_len;
    logp[k..k + tail.len()].copy_from_slice(tail);
    log1[..k].copy_from_slice(&logp[..k]);
    log1[k..k + tail1.len()].copy_from_slice(tail1);
    true
}

unsafe fn rotate_log_if_needed(svc: &Service, logp: &[u8], log1: &[u8]) {
    if svc.log_max == 0 {
        return;
    }
    match file_size(logp) {
        Some(sz) if sz >= svc.log_max => {
            sc4(
                NR_RENAMEAT,
                AT_FDCWD as usize,
                logp.as_ptr() as usize,
                AT_FDCWD as usize,
                log1.as_ptr() as usize,
            );
        }
        _ => {}
    }
}

/// Build argv for one service: loader, --library-path, paths, program, args.
/// Strings live in ARGV_STR, pointers in ARGV; both are static because the child
/// execs immediately and the parent only rebuilds them for the next spawn.
unsafe fn spawn(idx: usize) -> isize {
    let svc = &*core::ptr::addr_of!(SERVICES).cast::<Service>().add(idx);
    let cfg = &*core::ptr::addr_of!(CFG);
    let root = &*core::ptr::addr_of!(ROOT);
    let ld = &*core::ptr::addr_of!(LD);
    let libp = &*core::ptr::addr_of!(LIBPATH);
    let rs = ROOT_LEN;
    let ls = LD_LEN;
    let mut off = 0usize;
    let mut argc = 0usize;

    // Reject an overlarge argv before touching the static copy buffer. The
    // config is bounded, but NR_LIBRARY_PATH is inherited and can be long.
    let opt = b"--library-path\0";
    let mut need = ls + 1 + opt.len() + LIBPATH_LEN + 1 + rs;
    let (pstart, pl) = svc.prog;
    need += pl + 1;
    let mut ai = 0usize;
    while ai < svc.nargs {
        need += svc.args[ai].1 + 1;
        ai += 1;
    }
    if need > ARGV_STR_MAX || 4 + svc.nargs + 1 > ARGV.len() {
        return -7; // -E2BIG
    }

    // argv[0]: loader
    ARGV_STR[off..off + ls].copy_from_slice(&ld[..ls]);
    ARGV_STR[off + ls] = 0;
    ARGV[argc] = ARGV_STR.as_ptr().add(off) as usize;
    argc += 1;
    off += ls + 1;

    // --library-path
    ARGV_STR[off..off + opt.len()].copy_from_slice(opt);
    ARGV[argc] = ARGV_STR.as_ptr().add(off) as usize;
    argc += 1;
    off += opt.len();

    let lp = LIBPATH_LEN;
    ARGV_STR[off..off + lp].copy_from_slice(&libp[..lp]);
    ARGV_STR[off + lp] = 0;
    ARGV[argc] = ARGV_STR.as_ptr().add(off) as usize;
    argc += 1;
    off += lp + 1;

    // program: rootfs + guest path, one NUL terminated string
    let prog_at = off;
    ARGV_STR[off..off + rs].copy_from_slice(&root[..rs]);
    off += rs;
    ARGV_STR[off..off + pl].copy_from_slice(&cfg[pstart..pstart + pl]);
    ARGV_STR[off + pl] = 0;
    ARGV[argc] = ARGV_STR.as_ptr().add(prog_at) as usize;
    argc += 1;
    off += pl + 1;

    let mut a = 0usize;
    while a < svc.nargs && argc < ARGV.len() - 1 {
        let (s, l) = svc.args[a];
        ARGV_STR[off..off + l].copy_from_slice(&cfg[s..s + l]);
        ARGV_STR[off + l] = 0;
        ARGV[argc] = ARGV_STR.as_ptr().add(off) as usize;
        argc += 1;
        off += l + 1;
        a += 1;
    }
    ARGV[argc] = 0;

    let mut logp = [0u8; PATH_MAX];
    let mut log1 = [0u8; PATH_MAX];
    let log_ok = service_log_paths(svc, &mut logp, &mut log1);
    if log_ok {
        rotate_log_if_needed(svc, &logp, &log1);
    }

    let parent = current_pid();
    let pid = sc5(NR_CLONE, SIGCHLD, 0, 0, 0, 0);
    if pid == 0 {
        // ---- child
        // Put each service in its own process group so a stop or health failure
        // reaches the whole tree, not just the supervisor's direct child.
        sc4(NR_SETPGID, 0, 0, 0, 0);
        // If the supervisor is killed without a chance to stop the group, do
        // not leave the direct service running behind. Descendants that double
        // fork are handled by the subreaper/stop path above.
        sc5(NR_PRCTL, PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0);
        if parent_pid() != parent {
            sys_exit_group(127);
        }
        if log_ok {
            let fd = sc4(
                NR_OPENAT,
                AT_FDCWD as usize,
                logp.as_ptr() as usize,
                O_WRONLY | O_CREAT | O_APPEND,
                0o644,
            );
            if fd >= 0 {
                sc4(NR_DUP3, fd as usize, 1, 0, 0);
                sc4(NR_DUP3, fd as usize, 2, 0, 0);
                sc4(NR_CLOSE, fd as usize, 0, 0, 0);
            }
        }
        sc4(NR_CHDIR, root.as_ptr() as usize, 0, 0, 0);
        // The supervisor blocks SIGTERM/SIGINT/SIGQUIT/SIGCHLD to read them from
        // its signalfd, and a blocked mask is inherited across exec - so without
        // this the services would ignore the SIGTERM we send them on stop.
        let empty: u64 = 0;
        sc4(
            NR_RT_SIGPROCMASK,
            SIG_SETMASK,
            core::ptr::addr_of!(empty) as usize,
            0,
            8,
        );
        let env = &*core::ptr::addr_of!(ENV);
        // ENV is NUL separated; rebuild pointer list in place is not safe, so
        // hand the raw environment through a static pointer array built here.
        let mut envp = [0usize; 129];
        {
            let mut i = 0usize;
            let n = ENV_LEN;
            let mut c = 0usize;
            while i < n && c < envp.len() - 3 {
                let start = i;
                while i < n && env[i] != 0 {
                    i += 1;
                }
                let ent = &env[start..i];
                i += 1;
                let shadowed = (ent.len() >= 5 && &ent[..5] == b"PATH=")
                    || (ent.len() >= 5 && &ent[..5] == b"HOME=");
                if shadowed {
                    continue;
                }
                envp[c] = env.as_ptr().add(start) as usize;
                c += 1;
            }
            envp[c] = GUEST_PATH.as_ptr() as usize;
            c += 1;
            envp[c] = GUEST_HOME.as_ptr() as usize;
            c += 1;
            envp[c] = 0;
            // NR_INIT_DEBUG=1 prints the exact exec argv, which is the only
            // thing that can be wrong when the loader refuses the program.
            {
                let mut dbg = [0u8; 8];
                if env_value(b"NR_INIT_DEBUG", &mut dbg) > 0 {
                    out(&[b"husk-init: exec argv:"]);
                    let mut q = 0usize;
                    while q < ARGV.len() && ARGV[q] != 0 {
                        let p = ARGV[q] as *const u8;
                        let l = strlen(p);
                        sys_write(2, core::slice::from_raw_parts(p, l));
                        out(&[b" |"]);
                        q += 1;
                    }
                    out(&[b"\n"]);
                }
            }
            let ec = sc4(
                NR_EXECVE,
                ARGV[0],
                ARGV.as_ptr() as usize,
                envp.as_ptr() as usize,
                0,
            );
            out(&[
                b"husk-init: exec failed for ",
                &svc.name[..svc.name_len],
                b" errno=",
            ]);
            outn(b"", ec as i64);
            out(&[b"\n"]);
        }
        sys_exit_group(127);
    }
    if pid > 0 {
        // Best-effort parent-side join; the child also calls setpgid before
        // exec, so one of the two always wins the fork/exec race.
        sc4(NR_SETPGID, pid as usize, pid as usize, 0, 0);
    }
    pid
}

// ---------------------------------------------------------------- main loop

fn state_name(s: State) -> &'static [u8] {
    match s {
        State::Pending => b"pending",
        State::Starting => b"starting",
        State::Running => b"running",
        State::Backoff => b"backoff",
        State::Stopping => b"stopping",
        State::Done => b"done",
        State::Failed => b"failed",
    }
}

unsafe fn append_u64(dst: &mut [u8], pos: &mut usize, mut v: u64) {
    let mut tmp = [0u8; 20];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let _ = append_bytes(dst, pos, &tmp[i..]);
}

unsafe fn init_path(leaf: &[u8], out: &mut [u8]) -> bool {
    let head = b"/run/husk/";
    let root = &*core::ptr::addr_of!(ROOT);
    if ROOT_LEN + head.len() + leaf.len() + 1 > out.len() {
        return false;
    }
    let mut p = 0usize;
    if !append_bytes(out, &mut p, &root[..ROOT_LEN]) || !append_bytes(out, &mut p, head) {
        return false;
    }
    if !append_bytes(out, &mut p, leaf) {
        return false;
    }
    out[p] = 0;
    true
}

unsafe fn ensure_dirs() {
    for guest in [
        &b"/run\0"[..],
        &b"/run/husk\0"[..],
        &b"/var\0"[..],
        &b"/var/log\0"[..],
        &b"/var/log/husk\0"[..],
        &b"/tmp\0"[..],
    ] {
        let mut path = [0u8; PATH_MAX];
        let len = guest.len() - 1;
        if guest_host_path(&guest[..len], &mut path) {
            sc4(
                NR_MKDIRAT,
                AT_FDCWD as usize,
                path.as_ptr() as usize,
                0o755,
                0,
            );
        }
    }
}

unsafe fn acquire_pidfile() -> bool {
    let mut path = [0u8; PATH_MAX];
    if !init_path(b"init.pid", &mut path) {
        return false;
    }
    let pid = current_pid();
    let mut buf = [0u8; 32];
    let mut n = 0usize;
    append_u64(&mut buf, &mut n, pid as u64);
    buf[n] = b'\n';
    n += 1;
    let mut attempt = 0usize;
    while attempt < 2 {
        let fd = sc4(
            NR_OPENAT,
            AT_FDCWD as usize,
            path.as_ptr() as usize,
            O_WRONLY | O_CREAT | O_EXCL,
            0o644,
        );
        if fd >= 0 {
            let _ = write_all(fd, &buf[..n]);
            sc4(NR_CLOSE, fd as usize, 0, 0, 0);
            return true;
        }
        let mut old = [0u8; 32];
        let rn = read_file(&path, &mut old);
        let running = if rn > 0 {
            match parse_u64_token(&old[..rn]) {
                Some(op) if op > 1 => {
                    let r = kill_pid(op as isize, 0);
                    r == 0 || r == -1
                }
                _ => false,
            }
        } else {
            false
        };
        if running {
            out(&[b"husk-init: already running\n"]);
            return false;
        }
        sc4(NR_UNLINKAT, AT_FDCWD as usize, path.as_ptr() as usize, 0, 0);
        attempt += 1;
    }
    false
}

unsafe fn release_pidfile() {
    let mut path = [0u8; PATH_MAX];
    if init_path(b"init.pid", &mut path) {
        sc4(NR_UNLINKAT, AT_FDCWD as usize, path.as_ptr() as usize, 0, 0);
    }
}

unsafe fn status_write() {
    let mut buf = [0u8; STATUS_MAX];
    let mut p = 0usize;
    let _ = append_bytes(&mut buf, &mut p, b"pid=");
    append_u64(&mut buf, &mut p, SUPERVISOR_PID as u64);
    let _ = append_bytes(&mut buf, &mut p, b"\nservices=");
    append_u64(&mut buf, &mut p, NSVC as u64);
    let _ = append_bytes(&mut buf, &mut p, b"\n");
    let mut i = 0usize;
    while i < NSVC {
        let svc = &SERVICES[i];
        let _ = append_bytes(&mut buf, &mut p, &svc.name[..svc.name_len]);
        let _ = append_bytes(&mut buf, &mut p, b" state=");
        let _ = append_bytes(&mut buf, &mut p, state_name(svc.state));
        let _ = append_bytes(&mut buf, &mut p, b" pid=");
        if svc.pid > 0 {
            append_u64(&mut buf, &mut p, svc.pid as u64);
        } else {
            let _ = append_bytes(&mut buf, &mut p, b"0");
        }
        let _ = append_bytes(&mut buf, &mut p, b" restarts=");
        append_u64(&mut buf, &mut p, svc.restarts as u64);
        let _ = append_bytes(&mut buf, &mut p, b" exits=");
        append_u64(&mut buf, &mut p, svc.exits as u64);
        let _ = append_bytes(&mut buf, &mut p, b" last=");
        if svc.last_status < 0 {
            let _ = append_bytes(&mut buf, &mut p, b"none");
        } else {
            append_u64(&mut buf, &mut p, svc.last_status as u64);
        }
        let _ = append_bytes(&mut buf, &mut p, b"\n");
        i += 1;
    }
    let mut path = [0u8; PATH_MAX];
    let mut tmp = [0u8; PATH_MAX];
    if init_path(b"init.status", &mut path) && init_path(b"init.status.tmp", &mut tmp) {
        let fd = sc4(
            NR_OPENAT,
            AT_FDCWD as usize,
            tmp.as_ptr() as usize,
            O_WRONLY | O_CREAT | O_TRUNC,
            0o644,
        );
        if fd >= 0 {
            let _ = write_all(fd, &buf[..p]);
            sc4(NR_CLOSE, fd as usize, 0, 0, 0);
            sc4(
                NR_RENAMEAT,
                AT_FDCWD as usize,
                tmp.as_ptr() as usize,
                AT_FDCWD as usize,
                path.as_ptr() as usize,
            );
        }
    }
    STATUS_DIRTY.store(false, Ordering::Relaxed);
}

unsafe fn dependencies_ready(idx: usize) -> bool {
    let mask = SERVICES[idx].after_mask;
    let mut j = 0usize;
    while j < NSVC {
        if mask & (1u32 << j) != 0 {
            match SERVICES[j].state {
                State::Running | State::Done | State::Failed => {}
                _ => return false,
            }
        }
        j += 1;
    }
    true
}

unsafe fn spawn_service(idx: usize, now: u64, restarting: bool) {
    {
        let svc = &mut SERVICES[idx];
        svc.started_ms = now;
        svc.forced_failure = false;
        svc.health_missing_since_ms = 0;
        svc.ready_deadline_ms = now + svc.ready_timeout_ms;
    }
    let pid = spawn(idx);
    if pid <= 0 {
        {
            let svc = &SERVICES[idx];
            out(&[b"husk-init: spawn failed for "]);
            out(&[&svc.name[..svc.name_len], b" errno="]);
            outn(b"", pid as i64);
            out(&[b"\n"]);
        }
        SERVICES[idx].pid = 0;
        SERVICES[idx].pgid = 0;
        record_exit(idx, 0, 127 << 8, true, now);
        return;
    }
    let svc = &mut SERVICES[idx];
    svc.pid = pid;
    svc.pgid = pid;
    if svc.ready_kind == ProbeKind::Path {
        svc.state = State::Starting;
    } else {
        svc.state = State::Running;
    }
    svc.next_ms = 0;
    out(&[if restarting {
        b"husk-init: restarted "
    } else {
        b"husk-init: started "
    }]);
    out(&[&svc.name[..svc.name_len], b" pid="]);
    outn(b"", pid as i64);
    out(&[b"\n"]);
    STATUS_DIRTY.store(true, Ordering::Relaxed);
}

unsafe fn record_exit(idx: usize, exited_pid: isize, status: i32, failure: bool, now: u64) {
    let svc = &mut SERVICES[idx];
    svc.exits += 1;
    svc.last_status = status;
    let sig = status & 0x7f;
    let code = (status >> 8) & 0xff;
    outn(b"husk-init: ", exited_pid as i64);
    out(&[b" exited (", if sig != 0 { b"signal " } else { b"code " }]);
    outn(b"", if sig != 0 { sig as i64 } else { code as i64 });
    out(&[b") svc=", &svc.name[..svc.name_len], b" uptime_ms="]);
    outn(b"", now.saturating_sub(svc.started_ms) as i64);
    svc.forced_failure = false;

    if STOP.load(Ordering::Relaxed) || svc.state == State::Stopping {
        svc.state = State::Stopping;
        out(&[b" -> stopping\n"]);
        STATUS_DIRTY.store(true, Ordering::Relaxed);
        return;
    }

    let should_restart = match svc.policy {
        Policy::Always => true,
        Policy::OnFailure => failure,
        Policy::Once => false,
    };
    if !should_restart {
        svc.state = if failure { State::Failed } else { State::Done };
        out(&[if failure {
            b" -> failed\n"
        } else {
            b" -> done\n"
        }]);
        STATUS_DIRTY.store(true, Ordering::Relaxed);
        return;
    }

    if svc.restart_limit > 0 {
        if svc.window_started_ms == 0
            || now.saturating_sub(svc.window_started_ms) >= svc.restart_window_ms
        {
            svc.window_started_ms = now;
            svc.restarts_in_window = 0;
        }
        if svc.restarts_in_window >= svc.restart_limit {
            svc.state = State::Failed;
            out(&[b" -> restart limit reached\n"]);
            STATUS_DIRTY.store(true, Ordering::Relaxed);
            return;
        }
        svc.restarts_in_window += 1;
    }

    let uptime = now.saturating_sub(svc.started_ms);
    if uptime >= 10_000 {
        svc.backoff_s = 1;
    }
    let delay = svc.backoff_s;
    svc.state = State::Backoff;
    svc.next_ms = now + delay * 1000;
    svc.restarts += 1;
    out(&[b" -> restart in "]);
    outn(b"", delay as i64);
    out(&[b"s\n"]);
    if svc.backoff_s < 30 {
        svc.backoff_s *= 2;
    }
    STATUS_DIRTY.store(true, Ordering::Relaxed);
}

/// Reap every exited child, including orphans reparented to us as subreaper.
/// Unknown children are simply reaped: they are not tied to a configured service.
unsafe fn reap(now: u64) {
    loop {
        let mut status: i32 = 0;
        let pid = sc4(
            NR_WAIT4,
            (-1isize) as usize,
            core::ptr::addr_of_mut!(status) as usize,
            WNOHANG,
            0,
        );
        if pid <= 0 {
            return;
        }
        let mut found = None;
        let mut i = 0usize;
        while i < NSVC {
            if SERVICES[i].pid == pid {
                found = Some(i);
                break;
            }
            i += 1;
        }
        let idx = match found {
            Some(v) => v,
            None => continue,
        };
        let old_state = SERVICES[idx].state;
        let forced = SERVICES[idx].forced_failure;
        let pgid = SERVICES[idx].pgid;
        let sig = status & 0x7f;
        let code = (status >> 8) & 0xff;
        let clean = sig == 0 && code == 0;
        let failure = !clean || forced || old_state == State::Starting;
        SERVICES[idx].pid = 0;
        if !STOP.load(Ordering::Relaxed) && old_state != State::Stopping {
            // A service must not leave children running after its main process
            // exits. The group is rebuilt for the restarted instance.
            if pgid > 0 {
                kill_group(pgid, SIGKILL);
            }
            SERVICES[idx].pgid = 0;
        }
        record_exit(idx, pid, status, failure, now);
    }
}

unsafe fn check_probes(now: u64) {
    let cfg = &*core::ptr::addr_of!(CFG);
    let mut i = 0usize;
    while i < NSVC {
        let probe = {
            let svc = &SERVICES[i];
            if svc.pid > 0 && !svc.forced_failure {
                if svc.state == State::Starting && svc.ready_kind == ProbeKind::Path {
                    let (off, len) = svc.ready_path;
                    Some((true, off, len, svc.ready_deadline_ms, svc.pgid, svc.pid))
                } else if svc.state == State::Running && svc.health_kind == ProbeKind::Path {
                    let (off, len) = svc.health_path;
                    Some((false, off, len, svc.health_timeout_ms, svc.pgid, svc.pid))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some((is_ready, off, len, limit, pgid, pid)) = probe {
            let exists = guest_path_exists(&cfg[off..off + len]);
            if is_ready {
                if exists {
                    SERVICES[i].state = State::Running;
                    out(&[b"husk-init: ready "]);
                    out(&[&SERVICES[i].name[..SERVICES[i].name_len]]);
                    out(&[b"\n"]);
                    STATUS_DIRTY.store(true, Ordering::Relaxed);
                } else if now >= limit {
                    out(&[b"husk-init: ready timeout for "]);
                    out(&[&SERVICES[i].name[..SERVICES[i].name_len]]);
                    out(&[b"\n"]);
                    SERVICES[i].forced_failure = true;
                    if pgid > 1 {
                        kill_group(pgid, SIGKILL);
                    }
                    kill_pid(pid, SIGKILL);
                    STATUS_DIRTY.store(true, Ordering::Relaxed);
                }
            } else {
                let svc = &mut SERVICES[i];
                if exists {
                    svc.health_missing_since_ms = 0;
                } else if svc.health_missing_since_ms == 0 {
                    svc.health_missing_since_ms = now;
                } else if now.saturating_sub(svc.health_missing_since_ms) >= limit {
                    out(&[b"husk-init: unhealthy "]);
                    out(&[&svc.name[..svc.name_len]]);
                    out(&[b"\n"]);
                    svc.forced_failure = true;
                    if pgid > 1 {
                        kill_group(pgid, SIGKILL);
                    }
                    kill_pid(pid, SIGKILL);
                    STATUS_DIRTY.store(true, Ordering::Relaxed);
                }
            }
        }
        i += 1;
    }
}

unsafe fn start_due(now: u64) {
    // Restart deadlines first, then initial starts in dependency order.
    let mut i = 0usize;
    while i < NSVC {
        if SERVICES[i].state == State::Backoff && now >= SERVICES[i].next_ms {
            spawn_service(i, now, true);
        }
        i += 1;
    }
    let mut o = 0usize;
    while o < NSVC {
        let idx = ORDER[o];
        if SERVICES[idx].state == State::Pending && dependencies_ready(idx) {
            spawn_service(idx, now, false);
        }
        o += 1;
    }
}

/// Stop services in reverse dependency order: wait for each dependent to exit
/// (and reap its whole group) before touching the next dependency. That keeps
/// buses and display helpers alive until the processes using them are gone.
unsafe fn stop_all() {
    out(&[b"husk-init: stopping services\n"]);
    let mut o = NSVC;
    while o > 0 {
        o -= 1;
        let idx = ORDER[o];
        let state = SERVICES[idx].state;
        if state == State::Pending || state == State::Backoff {
            SERVICES[idx].state = State::Done;
            STATUS_DIRTY.store(true, Ordering::Relaxed);
            continue;
        }
        if state != State::Starting && state != State::Running && state != State::Stopping {
            continue;
        }
        let pgid = SERVICES[idx].pgid;
        let pid = SERVICES[idx].pid;
        let timeout = SERVICES[idx].stop_timeout_ms;
        SERVICES[idx].state = State::Stopping;
        SERVICES[idx].stop_deadline_ms = monotonic_ms() + timeout;
        if pgid > 1 {
            let r = kill_group(pgid, SIGTERM);
            if r < 0 {
                kill_pid(pid, SIGTERM);
            }
        } else {
            kill_pid(pid, SIGTERM);
        }
        let mut killed = false;
        loop {
            reap(monotonic_ms());
            let svc = &mut SERVICES[idx];
            let live_pid = svc.pid > 0 || svc.state != State::Stopping;
            let live_group = group_alive(svc.pgid);
            if !live_pid && !live_group {
                svc.state = State::Done;
                svc.pgid = 0;
                STATUS_DIRTY.store(true, Ordering::Relaxed);
                break;
            }
            if monotonic_ms() >= svc.stop_deadline_ms && !killed {
                if svc.pgid > 1 {
                    kill_group(svc.pgid, SIGKILL);
                }
                kill_pid(svc.pid, SIGKILL);
                killed = true;
            }
            if killed && (!group_alive(svc.pgid) || monotonic_ms() >= svc.stop_deadline_ms + 2000) {
                if group_alive(svc.pgid) {
                    out(&[b"husk-init: warning: service group survived SIGKILL\n"]);
                }
                svc.state = State::Done;
                svc.pgid = 0;
                STATUS_DIRTY.store(true, Ordering::Relaxed);
                break;
            }
            usleep(50_000);
        }
    }
    // Drain any last reaped children and ensure no configured group survives.
    let mut i = 0usize;
    while i < NSVC {
        if SERVICES[i].pgid > 1 {
            kill_group(SERVICES[i].pgid, SIGKILL);
        }
        SERVICES[i].pid = 0;
        SERVICES[i].pgid = 0;
        if SERVICES[i].state == State::Stopping {
            SERVICES[i].state = State::Done;
        }
        i += 1;
    }
    let mut rounds = 0usize;
    while rounds < 20 {
        reap(monotonic_ms());
        usleep(10_000);
        rounds += 1;
    }
    STATUS_DIRTY.store(true, Ordering::Relaxed);
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    // environment (raw: we are before any libc)
    ENV_LEN = read_file(b"/proc/self/environ\0", &mut *core::ptr::addr_of_mut!(ENV));
    ROOT_LEN = env_value(b"NR_ROOTFS", &mut *core::ptr::addr_of_mut!(ROOT));
    LD_LEN = env_value(b"NR_LD", &mut *core::ptr::addr_of_mut!(LD));
    if ROOT_LEN == 0 || LD_LEN == 0 {
        out(&[b"husk-init: NR_ROOTFS and NR_LD must be set\n"]);
        sys_exit_group(2);
    }
    while ROOT_LEN > 1 && ROOT[ROOT_LEN - 1] == b'/' {
        ROOT_LEN -= 1;
        ROOT[ROOT_LEN] = 0;
    }
    build_libpath();

    // config
    {
        let root = &*core::ptr::addr_of!(ROOT);
        let mut cfgp = [0u8; PATH_MAX];
        let rs = ROOT_LEN;
        let tail = b"/etc/husk/services.conf\0";
        cfgp[..rs].copy_from_slice(&root[..rs]);
        cfgp[rs..rs + tail.len()].copy_from_slice(tail);
        CFG_LEN = read_file(&cfgp, &mut *core::ptr::addr_of_mut!(CFG));
    }
    if CFG_LEN == 0 {
        out(&[b"husk-init: no /etc/husk/services.conf inside the rootfs\n"]);
        sys_exit_group(3);
    }
    NSVC = parse_config();
    if CFG_ERROR != 0 {
        out(&[b"husk-init: invalid services.conf code="]);
        outn(b"", CFG_ERROR as i64);
        out(&[b"\n"]);
        sys_exit_group(6);
    }
    if NSVC == 0 {
        out(&[b"husk-init: no services in the config\n"]);
        sys_exit_group(4);
    }
    if !resolve_dependencies() {
        out(&[b"husk-init: invalid service dependencies code="]);
        outn(b"", CFG_ERROR as i64);
        out(&[b"\n"]);
        sys_exit_group(6);
    }
    ensure_dirs();
    if !acquire_pidfile() {
        sys_exit_group(75);
    }
    SUPERVISOR_PID = current_pid();
    outn(b"husk-init: services=", NSVC as i64);
    out(&[b" rootfs=", &ROOT[..ROOT_LEN], b"\n"]);

    // orphans must come back to us so nothing is ever left as a zombie
    let sub = sc5(NR_PRCTL, PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
    if sub < 0 {
        out(&[b"husk-init: warning: PR_SET_CHILD_SUBREAPER failed\n"]);
    }

    // SIGCHLD / SIGTERM / SIGINT / SIGQUIT / SIGUSR1 through a signalfd: no
    // handlers, no async-signal-safety questions, and the loop wakes on any of
    // them.
    let mut set: u64 = 0;
    set |= 1u64 << (SIGCHLD - 1);
    set |= 1u64 << (SIGTERM - 1);
    set |= 1u64 << (SIGINT - 1);
    set |= 1u64 << (SIGQUIT - 1);
    set |= 1u64 << (SIGUSR1 - 1);
    sc4(
        NR_RT_SIGPROCMASK,
        SIG_BLOCK,
        core::ptr::addr_of!(set) as usize,
        0,
        8,
    );
    let sfd = sc4(
        NR_SIGNALFD4,
        (-1isize) as usize,
        core::ptr::addr_of!(set) as usize,
        8,
        O_NONBLOCK | O_CLOEXEC,
    );
    if sfd < 0 {
        out(&[b"husk-init: signalfd4 failed\n"]);
        release_pidfile();
        sys_exit_group(5);
    }

    status_write();
    start_due(monotonic_ms());
    loop {
        let mut pfd = PollFd {
            fd: sfd as i32,
            events: 1, // POLLIN
            revents: 0,
        };
        let mut ts = [0i64, 200_000_000i64];
        let r = sc5(
            NR_PPOLL,
            core::ptr::addr_of_mut!(pfd) as usize,
            1,
            ts.as_mut_ptr() as usize,
            0,
            8,
        );
        let mut dump = false;
        if r > 0 {
            loop {
                let mut si = [0u8; 128];
                let n = sc4(NR_READ, sfd as usize, si.as_mut_ptr() as usize, si.len(), 0);
                if n < 4 {
                    break;
                }
                let signo = u32::from_ne_bytes([si[0], si[1], si[2], si[3]]) as usize;
                if signo == SIGTERM || signo == SIGINT || signo == SIGQUIT {
                    STOP.store(true, Ordering::Relaxed);
                } else if signo == SIGUSR1 {
                    dump = true;
                }
            }
        }
        let now = monotonic_ms();
        reap(now);
        if STOP.load(Ordering::Relaxed) {
            stop_all();
            status_write();
            release_pidfile();
            out(&[b"husk-init: done\n"]);
            sys_exit_group(0);
        }
        check_probes(now);
        start_due(now);
        if dump || STATUS_DIRTY.load(Ordering::Relaxed) {
            status_write();
        }
    }
}
