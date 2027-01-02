//! DT_RUNPATH / DT_RPATH resolution at exec time.
//!
//! glibc resolves `DT_RUNPATH` inside the loader with its own open, so the
//! absolute directories guest binaries declare never pass through the path
//! shim: the loader opens `/usr/lib/aarch64-linux-gnu/libproxy/libpxbackend.so`
//! on the *host* and misses. Evidence 141 worked around that by pre-scanning
//! every guest ELF with `husk-ldconfig --library-path-file` and handing the
//! resulting list to the loader; the list goes stale the moment a package
//! installs a private directory (`gnome-software` -> `libgnomesoftware.so.20`
//! in `/usr/lib/aarch64-linux-gnu/gnome-software`, 2027-01-02).
//!
//! Every exec goes through this file's caller, so derive the answer from the
//! ELF that is about to run instead: read its `DT_RUNPATH` (or legacy
//! `DT_RPATH`) and its `DT_NEEDED` closure, prefix each guest directory with
//! the root, and append the host paths to the loader's `--library-path`.
//!
//! No dependency on `/etc/ld.so.husk-path`, no whole-tree scan, no stale
//! cache: a package installed one second ago is visible to the next exec.
//!
//! This runs inside `execve()` (before the child exists) against raw syscalls;
//! it is part of the no_std shim, so everything here is fixed-size buffers.

type CInt = i32;

const PATH_MAX: usize = 4096;
const AT_FDCWD: CInt = -100;
const SYS_OPENAT: usize = 56;
const SYS_CLOSE: usize = 57;
const SYS_PREAD64: usize = 67;
const O_RDONLY: usize = 0;
const O_CLOEXEC: usize = 0o2000000;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const DT_NULL: i64 = 0;
const DT_NEEDED: i64 = 1;
const DT_STRTAB: i64 = 5;
const DT_STRSZ: i64 = 10;
const DT_RPATH: i64 = 15;
const DT_RUNPATH: i64 = 29;

const MAX_OBJECTS: usize = 96;
const MAX_NEEDED: usize = 48;
const MAX_DIRS: usize = 48;
const MAX_LOAD: usize = 8;
const NAME_MAX: usize = 96;
const DIR_STORE: usize = 1792;
const RP_STR_MAX: usize = 1024;

/// Guest-absolute directories glibc itself searches without a declaration.
const GUEST_LIB_DIRS: &[&[u8]] = &[
    b"/lib/aarch64-linux-gnu",
    b"/usr/lib/aarch64-linux-gnu",
    b"/usr/lib",
    b"/lib",
];

struct DirSet {
    buf: [u8; DIR_STORE],
    len: usize,
    spans: [(u16, u16); MAX_DIRS],
    count: usize,
}

impl DirSet {
    fn new() -> Self {
        Self {
            buf: [0u8; DIR_STORE],
            len: 0,
            spans: [(0u16, 0u16); MAX_DIRS],
            count: 0,
        }
    }

    /// Record one guest-absolute directory. Returns false for relative paths,
    /// `$ORIGIN`-style tokens (the loader already expands those against the
    /// object's real path), duplicates, or when the fixed budget is full.
    fn add(&mut self, raw: &[u8]) -> bool {
        let mut d = raw;
        while d.len() > 1 && d[d.len() - 1] == b'/' {
            d = &d[..d.len() - 1];
        }
        if d.is_empty() || d[0] != b'/' || d.len() > 512 {
            return false;
        }
        if d.iter().any(|c| *c == b'$') {
            return false;
        }
        for i in 0..self.count {
            let (o, l) = self.spans[i];
            if &self.buf[o as usize..o as usize + l as usize] == d {
                return false;
            }
        }
        if self.count >= MAX_DIRS || self.len + d.len() + 1 > DIR_STORE {
            return false;
        }
        let off = self.len;
        self.buf[off..off + d.len()].copy_from_slice(d);
        self.len += d.len();
        self.spans[self.count] = (off as u16, d.len() as u16);
        self.count += 1;
        true
    }

    fn get(&self, i: usize) -> &[u8] {
        let (o, l) = self.spans[i];
        &self.buf[o as usize..o as usize + l as usize]
    }
}

struct Visited {
    buf: [u8; MAX_OBJECTS * NAME_MAX],
    lens: [u16; MAX_OBJECTS],
    count: usize,
}

impl Visited {
    fn new() -> Self {
        Self {
            buf: [0u8; MAX_OBJECTS * NAME_MAX],
            lens: [0u16; MAX_OBJECTS],
            count: 0,
        }
    }

    fn contains(&self, name: &[u8]) -> bool {
        for i in 0..self.count {
            let l = self.lens[i] as usize;
            if l == name.len() && &self.buf[i * NAME_MAX..i * NAME_MAX + l] == name {
                return true;
            }
        }
        false
    }

    fn insert(&mut self, name: &[u8]) -> bool {
        if self.count >= MAX_OBJECTS || name.len() > NAME_MAX {
            return false;
        }
        let off = self.count * NAME_MAX;
        self.buf[off..off + name.len()].copy_from_slice(name);
        self.lens[self.count] = name.len() as u16;
        self.count += 1;
        true
    }
}

/// Scratch for one ELF read, shared across the walk: the parent copies its
/// `DT_NEEDED` names out before recursing so a single set of buffers suffices.
struct ElfBufs {
    ph: [u8; 64 * 56],
    dtab: [u8; 4096],
}

pub unsafe fn append_runpath_dirs(
    root: &[u8],
    target: &[u8],
    out: &mut [u8; PATH_MAX],
    mut n: usize,
) -> usize {
    if root.is_empty() || target.is_empty() || n >= PATH_MAX {
        return n;
    }
    let tlen = target.iter().position(|c| *c == 0).unwrap_or(target.len());
    if tlen == 0 || tlen >= PATH_MAX {
        return n;
    }
    let mut dirs = DirSet::new();
    let mut visited = Visited::new();
    let mut bufs = ElfBufs {
        ph: [0u8; 64 * 56],
        dtab: [0u8; 4096],
    };
    scan_object(&target[..tlen], root, &mut dirs, &mut visited, &mut bufs, 0);

    for i in 0..dirs.count {
        let d = dirs.get(i);
        if n + 1 + root.len() + d.len() + 1 >= PATH_MAX {
            break;
        }
        if out_has_dir(&out[..n], root, d) {
            continue;
        }
        out[n] = b':';
        n += 1;
        out[n..n + root.len()].copy_from_slice(root);
        n += root.len();
        out[n..n + d.len()].copy_from_slice(d);
        n += d.len();
    }
    if n < PATH_MAX {
        out[n] = 0;
    }
    n
}

/// Is `root + dir` already one of the colon-separated entries in `existing`?
pub(crate) unsafe fn out_has_dir(existing: &[u8], root: &[u8], d: &[u8]) -> bool {
    let need = root.len() + d.len();
    let mut start = 0usize;
    let mut i = 0usize;
    loop {
        if i == existing.len() || existing[i] == b':' {
            if i - start == need
                && &existing[start..start + root.len()] == root
                && &existing[start + root.len()..i] == d
            {
                return true;
            }
            if i >= existing.len() {
                return false;
            }
            start = i + 1;
        }
        i += 1;
    }
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([
        b[o],
        b[o + 1],
        b[o + 2],
        b[o + 3],
        b[o + 4],
        b[o + 5],
        b[o + 6],
        b[o + 7],
    ])
}

fn i64le(b: &[u8], o: usize) -> i64 {
    u64le(b, o) as i64
}

fn cstr_len(buf: &[u8]) -> usize {
    let mut end = 0usize;
    while end < buf.len() && buf[end] != 0 {
        end += 1;
    }
    end
}

unsafe fn close_(fd: CInt) {
    crate::syscall4(SYS_CLOSE, fd as usize, 0, 0, 0);
}

unsafe fn pread(fd: CInt, buf: &mut [u8], off: u64) -> isize {
    crate::syscall4(
        SYS_PREAD64,
        fd as usize,
        buf.as_mut_ptr() as usize,
        buf.len(),
        off as usize,
    ) as isize
}

unsafe fn open_ro(path: *const u8) -> CInt {
    crate::syscall4(
        SYS_OPENAT,
        AT_FDCWD as usize,
        path as usize,
        O_RDONLY | O_CLOEXEC,
        0,
    ) as CInt
}

/// Read one NUL-terminated string out of the object's dynamic string table.
/// `str_off` is the table's file offset (already mapped through PT_LOAD) and
/// `rel` the `d_val` offset from the dynamic entry.
unsafe fn read_dynstr(fd: CInt, str_off: u64, rel: u64, buf: &mut [u8]) -> usize {
    let got = pread(fd, buf, str_off.saturating_add(rel));
    if got <= 0 {
        return 0;
    }
    cstr_len(&buf[..(got as usize).min(buf.len())])
}

unsafe fn scan_object(
    host_path: &[u8],
    root: &[u8],
    dirs: &mut DirSet,
    visited: &mut Visited,
    bufs: &mut ElfBufs,
    depth: u32,
) {
    if depth > 6 || visited.count >= MAX_OBJECTS {
        return;
    }
    let mut cpath = [0u8; PATH_MAX];
    if host_path.len() + 1 >= PATH_MAX {
        return;
    }
    cpath[..host_path.len()].copy_from_slice(host_path);
    let fd = open_ro(cpath.as_ptr());
    if fd < 0 {
        return;
    }

    let mut eh = [0u8; 64];
    if pread(fd, &mut eh, 0) < 64
        || eh[0..4] != *b"\x7fELF"
        || eh[4] != 2 // ELFCLASS64
        || eh[5] != 1 // ELFDATA2LSB
        || u16le(&eh, 18) != 183
    // EM_AARCH64
    {
        close_(fd);
        return;
    }
    let phoff = u64le(&eh, 32);
    let phentsize = u16le(&eh, 54) as usize;
    let phnum = u16le(&eh, 56) as usize;
    if phentsize != 56 || phnum == 0 || phnum > 64 {
        close_(fd);
        return;
    }
    let phbytes = phnum * 56;
    if pread(fd, &mut bufs.ph[..phbytes], phoff) < phbytes as isize {
        close_(fd);
        return;
    }
    let mut loads: [(u64, u64, u64); MAX_LOAD] = [(0u64, 0u64, 0u64); MAX_LOAD];
    let mut nload = 0usize;
    let mut dyn_off = 0u64;
    let mut dyn_size = 0u64;
    for i in 0..phnum {
        let p = i * 56;
        let ptype = u32le(&bufs.ph, p);
        let offset = u64le(&bufs.ph, p + 8);
        let vaddr = u64le(&bufs.ph, p + 16);
        let filesz = u64le(&bufs.ph, p + 32);
        if ptype == PT_LOAD && nload < MAX_LOAD {
            loads[nload] = (vaddr, offset, filesz);
            nload += 1;
        } else if ptype == PT_DYNAMIC {
            dyn_off = offset;
            dyn_size = filesz;
        }
    }
    if dyn_size == 0 || nload == 0 {
        close_(fd);
        return;
    }
    let dlen = core::cmp::min(dyn_size as usize, bufs.dtab.len()) & !15usize;
    if dlen < 16 || pread(fd, &mut bufs.dtab[..dlen], dyn_off) < dlen as isize {
        close_(fd);
        return;
    }

    let mut needed_offs = [0u64; MAX_NEEDED];
    let mut nneeded = 0usize;
    let mut strtab = 0u64;
    let mut rpath_off = u64::MAX;
    let mut runpath_off = u64::MAX;
    let mut i = 0usize;
    while i + 16 <= dlen {
        let tag = i64le(&bufs.dtab, i);
        let val = u64le(&bufs.dtab, i + 8);
        i += 16;
        match tag {
            DT_NULL => break,
            DT_NEEDED => {
                if nneeded < MAX_NEEDED {
                    needed_offs[nneeded] = val;
                    nneeded += 1;
                }
            }
            DT_STRTAB => strtab = val,
            DT_RPATH => rpath_off = val,
            DT_RUNPATH => runpath_off = val,
            _ => {}
        }
    }
    if strtab == 0 {
        close_(fd);
        return;
    }
    let mut str_file_off = u64::MAX;
    for k in 0..nload {
        let (va, off, fsz) = loads[k];
        if strtab >= va && strtab < va.saturating_add(fsz) {
            str_file_off = off + (strtab - va);
            break;
        }
    }
    if str_file_off == u64::MAX {
        close_(fd);
        return;
    }

    // DT_RUNPATH takes precedence over the legacy DT_RPATH, as in glibc.
    let start_dirs = dirs.count;
    let rp = if runpath_off != u64::MAX {
        runpath_off
    } else {
        rpath_off
    };
    if rp != u64::MAX {
        let mut sbuf = [0u8; RP_STR_MAX];
        let slen = read_dynstr(fd, str_file_off, rp, &mut sbuf);
        let s = &sbuf[..slen];
        let mut start = 0usize;
        loop {
            let mut end = start;
            while end < s.len() && s[end] != b':' {
                end += 1;
            }
            let _ = dirs.add(&s[start..end]);
            if end >= s.len() {
                break;
            }
            start = end + 1;
        }
    }
    let end_dirs = dirs.count;

    // Copy the names out: `bufs` is shared with the recursive calls below.
    let mut names = [[0u8; NAME_MAX]; MAX_NEEDED];
    let mut name_lens = [0usize; MAX_NEEDED];
    let mut count = 0usize;
    let mut nbuf = [0u8; NAME_MAX + 1];
    for k in 0..nneeded {
        let nlen = read_dynstr(fd, str_file_off, needed_offs[k], &mut nbuf);
        if nlen == 0 || nlen > NAME_MAX || nbuf[..nlen].iter().any(|c| *c == b'/') {
            continue;
        }
        names[count][..nlen].copy_from_slice(&nbuf[..nlen]);
        name_lens[count] = nlen;
        count += 1;
    }
    close_(fd);

    for k in 0..count {
        let name = &names[k][..name_lens[k]];
        if visited.contains(name) {
            continue;
        }
        let mut found = [0u8; PATH_MAX];
        let flen = match resolve_needed(root, name, dirs, start_dirs, end_dirs, &mut found) {
            Some(l) => l,
            None => continue,
        };
        if !visited.insert(name) {
            continue;
        }
        if visited.count >= MAX_OBJECTS {
            break;
        }
        scan_object(&found[..flen], root, dirs, visited, bufs, depth + 1);
    }
}

/// Find `name` in the object's own RUNPATH dirs, then the guest's default
/// directories, then every private directory discovered so far — the union
/// the loader gets in `--library-path` (it searches that before RUNPATH).
unsafe fn resolve_needed(
    root: &[u8],
    name: &[u8],
    dirs: &DirSet,
    own_start: usize,
    own_end: usize,
    out: &mut [u8; PATH_MAX],
) -> Option<usize> {
    for i in own_start..own_end {
        if let Some(l) = try_join(root, dirs.get(i), name, out) {
            return Some(l);
        }
    }
    for d in GUEST_LIB_DIRS {
        if let Some(l) = try_join(root, d, name, out) {
            return Some(l);
        }
    }
    for i in 0..dirs.count {
        if i >= own_start && i < own_end {
            continue;
        }
        if let Some(l) = try_join(root, dirs.get(i), name, out) {
            return Some(l);
        }
    }
    None
}

unsafe fn try_join(
    root: &[u8],
    dir: &[u8],
    name: &[u8],
    out: &mut [u8; PATH_MAX],
) -> Option<usize> {
    let total = root.len() + dir.len() + 1 + name.len();
    if total + 1 >= PATH_MAX {
        return None;
    }
    out[..root.len()].copy_from_slice(root);
    out[root.len()..root.len() + dir.len()].copy_from_slice(dir);
    out[root.len() + dir.len()] = b'/';
    out[root.len() + dir.len() + 1..total].copy_from_slice(name);
    out[total] = 0;
    let fd = open_ro(out.as_ptr());
    if fd < 0 {
        None
    } else {
        close_(fd);
        Some(total)
    }
}
