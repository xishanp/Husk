//! Syscall-surface semantics for the guest, one subcommand per family:
//!
//!   ipc-probe mq        POSIX message queues (mq_open/send/receive/getattr/…)
//!   ipc-probe shm       SysV shared memory (shmget/shmat/shmdt/shmctl)
//!   ipc-probe sem-msg   SysV semaphores and message queues
//!
//! These used to be three ctypes scripts (`06-posix-mqueue.py`,
//! `07-sysv-shm.py`, `08-sysv-sem-msg.py`). They call libc directly, no ctypes
//! and no python3 in the guest. Prints one `PASS `/`FAIL ` line per assertion and
//! a final `RESULT PASS|FAIL: …`, same text as before so the docs stay valid.
//!
//! The struct offsets are the ones the ctypes scripts used and that passed on
//! this kernel (aarch64 glibc 2.39, kernel 4.19): `shmid_ds.shm_segsz` at 48,
//! `.shm_nattch` at 88, `semid_ds.sem_nsems` at 64, `msqid_ds.msg_qnum` at 80.

#[cfg(target_os = "linux")]
mod linux {
    use std::os::raw::{c_char, c_int, c_long, c_short, c_uint, c_ulong, c_ushort, c_void};
    use std::sync::atomic::{AtomicBool, Ordering};

    extern "C" {
        fn __errno_location() -> *mut c_int;
        fn mq_open(name: *const c_char, flags: c_int, mode: c_uint, attr: *const MqAttr) -> c_int;
        fn mq_send(mqdes: c_int, msg: *const c_char, len: usize, prio: c_uint) -> c_int;
        fn mq_timedsend(
            mqdes: c_int,
            msg: *const c_char,
            len: usize,
            prio: c_uint,
            abs: *const Timespec,
        ) -> c_int;
        fn mq_receive(mqdes: c_int, msg: *mut c_char, len: usize, prio: *mut c_uint) -> isize;
        fn mq_timedreceive(
            mqdes: c_int,
            msg: *mut c_char,
            len: usize,
            prio: *mut c_uint,
            abs: *const Timespec,
        ) -> isize;
        fn mq_getattr(mqdes: c_int, attr: *mut MqAttr) -> c_int;
        fn mq_setattr(mqdes: c_int, attr: *const MqAttr, old: *mut MqAttr) -> c_int;
        fn mq_notify(mqdes: c_int, sev: *const Sigevent) -> c_int;
        fn mq_close(mqdes: c_int) -> c_int;
        fn mq_unlink(name: *const c_char) -> c_int;

        fn shmget(key: c_int, size: usize, flags: c_int) -> c_int;
        fn shmat(shmid: c_int, addr: *const c_void, flags: c_int) -> *mut c_void;
        fn shmdt(addr: *const c_void) -> c_int;
        fn shmctl(shmid: c_int, cmd: c_int, buf: *mut c_void) -> c_int;

        fn semget(key: c_int, nsems: c_int, flags: c_int) -> c_int;
        fn semop(semid: c_int, ops: *const Sembuf, nops: usize) -> c_int;
        fn semctl(semid: c_int, semnum: c_int, cmd: c_int, ...) -> c_int;

        fn msgget(key: c_int, flags: c_int) -> c_int;
        fn msgsnd(msqid: c_int, msgp: *const MsgBuf, msgsz: usize, flags: c_int) -> c_int;
        fn msgrcv(
            msqid: c_int,
            msgp: *mut MsgBuf,
            msgsz: usize,
            msgtyp: c_long,
            flags: c_int,
        ) -> isize;
        fn msgctl(msqid: c_int, cmd: c_int, buf: *mut c_void) -> c_int;

        fn fork() -> c_int;
        fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
        fn signal(signum: c_int, handler: usize) -> usize;
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MqAttr {
        flags: c_long,
        maxmsg: c_long,
        msgsize: c_long,
        curmsgs: c_long,
        spare: [c_long; 4],
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Timespec {
        tv_sec: c_long,
        tv_nsec: c_long,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Sigevent {
        sigev_value: c_long,
        sigev_signo: c_int,
        sigev_notify: c_int,
        sigev_notify_thread_id: c_int,
        _pad: c_int,
    }

    #[repr(C, packed)]
    #[derive(Default, Clone, Copy)]
    struct Sembuf {
        num: c_ushort,
        op: c_short,
        flg: c_short,
    }

    #[repr(C)]
    struct MsgBuf {
        mtype: c_long,
        mtext: [u8; 256],
    }

    impl Default for MsgBuf {
        fn default() -> Self {
            MsgBuf {
                mtype: 0,
                mtext: [0; 256],
            }
        }
    }

    const IPC_PRIVATE: c_int = 0;
    const IPC_CREAT: c_int = 0o1000;
    const IPC_EXCL: c_int = 0o2000;
    const IPC_RMID: c_int = 0;
    const IPC_SET: c_int = 1;
    const IPC_STAT: c_int = 2;
    const IPC_NOWAIT: c_int = 0o4000;
    const SEM_UNDO: c_short = 0x1000;
    const SETVAL: c_int = 16;
    const GETVAL: c_int = 12;
    const MSG_NOERROR: c_int = 0o10000;

    const O_CREAT: c_int = 0o100;
    const O_RDWR: c_int = 2;
    const O_NONBLOCK: c_int = 0o4000;

    fn zero_errno() {
        unsafe { *__errno_location() = 0 };
    }

    fn errno() -> c_int {
        unsafe { *__errno_location() }
    }

    const EAGAIN: c_int = 11;
    const EEXIST: c_int = 17;
    const ENOENT: c_int = 2;
    const EINVAL: c_int = 22;
    const ENOMSG: c_int = 42;
    const E2BIG: c_int = 7;
    const EBUSY: c_int = 16;
    const ETIMEDOUT: c_int = 110;
    const EMSGSIZE: c_int = 90;
    const SIGEV_SIGNAL: c_int = 0;
    const SIGEV_NONE: c_int = 1;
    const SIGUSR1: c_int = 10;

    static GOT_SIGUSR1: AtomicBool = AtomicBool::new(false);

    extern "C" fn on_sigusr1(_sig: c_int) {
        GOT_SIGUSR1.store(true, Ordering::Release);
    }

    struct Report {
        fails: Vec<String>,
    }

    impl Report {
        fn new() -> Report {
            Report { fails: Vec::new() }
        }

        fn check(&mut self, label: &str, ok: bool, detail: &str) {
            if ok {
                print!("PASS {label}");
            } else {
                print!("FAIL {label}");
                self.fails.push(label.to_string());
            }
            if !detail.is_empty() {
                print!("  {detail}");
            }
            println!();
        }

        fn finish(self) -> i32 {
            if self.fails.is_empty() {
                println!("RESULT PASS");
                0
            } else {
                println!("RESULT FAIL: {}", self.fails.join(", "));
                1
            }
        }
    }

    fn cstr(s: &str) -> std::ffi::CString {
        std::ffi::CString::new(s).expect("no NUL in names")
    }

    /// Read a `c_ulong` out of a byte buffer at a fixed offset (the offsets the
    /// ctypes version used, verified on this kernel).
    fn ulong_at(buf: &[u8], offset: usize) -> c_ulong {
        let mut word = [0u8; std::mem::size_of::<c_ulong>()];
        word.copy_from_slice(&buf[offset..offset + std::mem::size_of::<c_ulong>()]);
        c_ulong::from_ne_bytes(word)
    }

    // ------------------------------------------------------------------ mqueue

    fn clean_queue_dir(dir: &str) {
        if std::path::Path::new(dir).is_dir() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
            let _ = std::fs::remove_dir(dir);
        }
    }

    fn run_mq() -> i32 {
        const NAME: &str = "/husk-mqtest";
        const QDIR: &str = "/dev/mqueue/.q/husk-mqtest";
        let mut r = Report::new();

        // Clean slate: the queue dir holds one file per message.
        if std::path::Path::new(QDIR).is_dir() {
            if let Ok(entries) = std::fs::read_dir(QDIR) {
                for entry in entries.flatten() {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
            let _ = std::fs::remove_dir(QDIR);
        }

        zero_errno();
        let name = cstr(NAME);
        let q = unsafe {
            mq_open(
                name.as_ptr(),
                O_CREAT | O_RDWR | O_NONBLOCK,
                0o666,
                std::ptr::null(),
            )
        };
        r.check(
            "mq_open creates the queue",
            q >= 0 && errno() == 0,
            &format!("fd={} errno={}", q, errno()),
        );
        r.check(
            "queue is a directory",
            std::path::Path::new(QDIR).is_dir(),
            "",
        );

        let mut all_ok = true;
        let mut detail = String::new();
        for (prio, msg) in [(3u32, "third"), (7, "seventh"), (1, "first")] {
            zero_errno();
            let rc = unsafe { mq_send(q, msg.as_ptr() as *const c_char, msg.len(), prio) };
            all_ok &= rc == 0 && errno() == 0;
            detail.push_str(&format!("p{prio}->{rc}/{} ", errno()));
        }
        r.check("mq_send queues three messages", all_ok, detail.trim_end());
        let count = std::fs::read_dir(QDIR)
            .map(|d| {
                d.flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with('p'))
                    .count()
            })
            .unwrap_or(0);
        r.check(
            "three message files on disk",
            count == 3,
            &count.to_string(),
        );

        let mut buf = [0u8; 8192];
        let mut order: Vec<(u32, Vec<u8>)> = Vec::new();
        for _ in 0..3 {
            zero_errno();
            let mut prio: c_uint = 0;
            let n = unsafe { mq_receive(q, buf.as_mut_ptr() as *mut c_char, buf.len(), &mut prio) };
            let payload = if n >= 0 {
                buf[..n as usize].to_vec()
            } else {
                Vec::new()
            };
            order.push((prio, payload));
        }
        let prios: Vec<u32> = order.iter().map(|o| o.0).collect();
        let payloads_ok =
            order
                .iter()
                .map(|o| o.1.as_slice())
                .eq([b"seventh".as_slice(), b"third", b"first"]);
        r.check(
            "receive order is priority order (7,3,1)",
            prios == vec![7, 3, 1] && payloads_ok,
            &format!("{prios:?}"),
        );
        zero_errno();
        let mut prio: c_uint = 0;
        let n = unsafe { mq_receive(q, buf.as_mut_ptr() as *mut c_char, buf.len(), &mut prio) };
        r.check(
            "empty queue returns EAGAIN",
            n == -1 && errno() == EAGAIN,
            &format!("n={n} errno={}", errno()),
        );

        let mut attr = MqAttr::default();
        zero_errno();
        let rc = unsafe { mq_getattr(q, &mut attr) };
        r.check(
            "mq_getattr reports curmsgs=0 after drain",
            rc == 0 && attr.curmsgs == 0,
            &format!(
                "flags={:#x} maxmsg={} msgsize={} cur={}",
                attr.flags, attr.maxmsg, attr.msgsize, attr.curmsgs
            ),
        );
        zero_errno();
        unsafe { mq_send(q, b"one".as_ptr() as *const c_char, 3, 5) };
        zero_errno();
        let rc = unsafe { mq_getattr(q, &mut attr) };
        r.check(
            "mq_getattr counts one queued message",
            rc == 0 && attr.curmsgs == 1,
            &format!("cur={}", attr.curmsgs),
        );

        zero_errno();
        let rc = unsafe { mq_close(q) };
        r.check(
            "mq_close",
            rc == 0 && errno() == 0,
            &format!("r={rc} errno={}", errno()),
        );
        zero_errno();
        let rc = unsafe { mq_unlink(name.as_ptr()) };
        r.check(
            "mq_unlink removes a queue that still holds a message",
            rc == 0 && errno() == 0,
            &format!("r={rc} errno={}", errno()),
        );
        r.check(
            "queue directory is gone",
            !std::path::Path::new(QDIR).exists(),
            "",
        );
        zero_errno();
        let rc = unsafe { mq_unlink(name.as_ptr()) };
        r.check(
            "mq_unlink of a missing queue is ENOENT",
            rc == -1 && errno() == ENOENT,
            &format!("r={rc} errno={}", errno()),
        );

        // Custom limits, timeout, and no-global-lock queue accounting.
        const ATTR_NAME: &str = "/husk-mq-attr";
        const ATTR_DIR: &str = "/dev/mqueue/.q/husk-mq-attr";
        clean_queue_dir(ATTR_DIR);
        let attr_name = cstr(ATTR_NAME);
        let attr = MqAttr {
            flags: 0,
            maxmsg: 2,
            msgsize: 8,
            curmsgs: 0,
            spare: [0; 4],
        };
        zero_errno();
        let qa = unsafe {
            mq_open(
                attr_name.as_ptr(),
                O_CREAT | O_RDWR | O_NONBLOCK,
                0o666,
                &attr,
            )
        };
        r.check(
            "custom mq_maxmsg/mq_msgsize opens",
            qa >= 0 && errno() == 0,
            &format!("fd={qa} errno={}", errno()),
        );
        let payload = b"12345678";
        zero_errno();
        let too_big = unsafe { mq_send(qa, payload.as_ptr() as *const c_char, 9, 0) };
        r.check(
            "mq_send longer than mq_msgsize returns EMSGSIZE",
            too_big == -1 && errno() == EMSGSIZE,
            &format!("r={too_big} errno={}", errno()),
        );
        let s1 = unsafe { mq_send(qa, payload.as_ptr() as *const c_char, 8, 0) };
        let s2 = unsafe { mq_send(qa, payload.as_ptr() as *const c_char, 8, 1) };
        zero_errno();
        let s3 = unsafe { mq_send(qa, payload.as_ptr() as *const c_char, 8, 2) };
        r.check(
            "full queue returns EAGAIN",
            s1 == 0 && s2 == 0 && s3 == -1 && errno() == EAGAIN,
            &format!("s1={s1} s2={s2} s3={s3} errno={}", errno()),
        );
        let mut gotattr = MqAttr::default();
        zero_errno();
        let ga = unsafe { mq_getattr(qa, &mut gotattr) };
        r.check(
            "mq_getattr preserves custom limits and counts both messages",
            ga == 0 && gotattr.maxmsg == 2 && gotattr.msgsize == 8 && gotattr.curmsgs == 2,
            &format!(
                "r={ga} max={} size={} cur={}",
                gotattr.maxmsg, gotattr.msgsize, gotattr.curmsgs
            ),
        );
        let block_attr = MqAttr { flags: 0, ..attr };
        zero_errno();
        let sb = unsafe { mq_setattr(qa, &block_attr, std::ptr::null_mut()) };
        let past = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        zero_errno();
        let tsrv = unsafe { mq_timedsend(qa, payload.as_ptr() as *const c_char, 8, 0, &past) };
        r.check(
            "mq_timedsend on a full queue times out",
            sb == 0 && tsrv == -1 && errno() == ETIMEDOUT,
            &format!("set={sb} r={tsrv} errno={}", errno()),
        );
        let mut rbuf = [0u8; 32];
        let mut rprio = 0u32;
        let r1 =
            unsafe { mq_receive(qa, rbuf.as_mut_ptr() as *mut c_char, rbuf.len(), &mut rprio) };
        let r2 =
            unsafe { mq_receive(qa, rbuf.as_mut_ptr() as *mut c_char, rbuf.len(), &mut rprio) };
        zero_errno();
        let trv = unsafe {
            mq_timedreceive(
                qa,
                rbuf.as_mut_ptr() as *mut c_char,
                rbuf.len(),
                &mut rprio,
                &past,
            )
        };
        r.check(
            "mq_timedreceive on an empty queue times out",
            r1 == 8 && r2 == 8 && trv == -1 && errno() == ETIMEDOUT,
            &format!("r1={r1} r2={r2} trv={trv} errno={}", errno()),
        );

        let none = Sigevent {
            sigev_value: 0,
            sigev_signo: 0,
            sigev_notify: SIGEV_NONE,
            sigev_notify_thread_id: 0,
            _pad: 0,
        };
        zero_errno();
        let n1 = unsafe { mq_notify(qa, &none) };
        zero_errno();
        let n2 = unsafe { mq_notify(qa, &none) };
        let n2err = errno();
        let n3 = unsafe { mq_send(qa, b"n".as_ptr() as *const c_char, 1, 0) };
        zero_errno();
        let n4 = unsafe { mq_notify(qa, &none) };
        let n5 = unsafe { mq_notify(qa, std::ptr::null()) };
        let mut nbuf = [0u8; 16];
        let nr =
            unsafe { mq_receive(qa, nbuf.as_mut_ptr() as *mut c_char, nbuf.len(), &mut rprio) };
        r.check(
            "mq_notify registers, rejects a second owner, and clears",
            n1 == 0 && n2 == -1 && n2err == EBUSY && n3 == 0 && n4 == 0 && n5 == 0 && nr == 1,
            &format!("n1={n1} n2={n2}/{n2err} n3={n3} n4={n4} n5={n5} nr={nr}"),
        );

        GOT_SIGUSR1.store(false, Ordering::Release);
        let prev = unsafe { signal(SIGUSR1, on_sigusr1 as *const () as usize) };
        let sig = Sigevent {
            sigev_value: 0x1234,
            sigev_signo: SIGUSR1,
            sigev_notify: SIGEV_SIGNAL,
            sigev_notify_thread_id: 0,
            _pad: 0,
        };
        zero_errno();
        let sn1 = unsafe { mq_notify(qa, &sig) };
        let sn2 = unsafe { mq_send(qa, b"s".as_ptr() as *const c_char, 1, 0) };
        let mut got_signal = false;
        for _ in 0..200 {
            if GOT_SIGUSR1.load(Ordering::Acquire) {
                got_signal = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let snr =
            unsafe { mq_receive(qa, nbuf.as_mut_ptr() as *mut c_char, nbuf.len(), &mut rprio) };
        let restored = unsafe { signal(SIGUSR1, if prev == usize::MAX { 0 } else { prev }) };
        r.check(
            "mq_notify SIGEV_SIGNAL delivers SIGUSR1",
            prev != usize::MAX && sn1 == 0 && sn2 == 0 && got_signal && snr == 1,
            &format!("prev={prev:#x} sn1={sn1} sn2={sn2} got={got_signal} snr={snr}"),
        );
        r.check(
            "signal handler restored",
            restored != usize::MAX,
            &format!("restored={restored:#x}"),
        );
        zero_errno();
        let cqa = unsafe { mq_close(qa) };
        let uqa = unsafe { mq_unlink(attr_name.as_ptr()) };
        r.check(
            "custom queue closes and unlinks",
            cqa == 0 && uqa == 0 && !std::path::Path::new(ATTR_DIR).exists(),
            &format!("close={cqa} unlink={uqa}"),
        );

        // Cross-process blocking send/receive: four slots, 64 ordered messages.
        const CONC_NAME: &str = "/husk-mq-conc";
        const CONC_DIR: &str = "/dev/mqueue/.q/husk-mq-conc";
        clean_queue_dir(CONC_DIR);
        let conc_name = cstr(CONC_NAME);
        let conc_attr = MqAttr {
            flags: 0,
            maxmsg: 4,
            msgsize: 4,
            curmsgs: 0,
            spare: [0; 4],
        };
        zero_errno();
        let qc = unsafe {
            mq_open(
                conc_name.as_ptr(),
                O_CREAT | O_RDWR | O_NONBLOCK,
                0o666,
                &conc_attr,
            )
        };
        let (conc_ok, conc_bad) = if qc >= 0 {
            let pid = unsafe { fork() };
            if pid == 0 {
                let mut fail = false;
                for i in 0..64u32 {
                    let bytes = i.to_le_bytes();
                    let mut tries = 0usize;
                    loop {
                        zero_errno();
                        let rc = unsafe { mq_send(qc, bytes.as_ptr() as *const c_char, 4, 0) };
                        if rc == 0 {
                            break;
                        }
                        if errno() == EAGAIN && tries < 3000 {
                            tries += 1;
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            continue;
                        }
                        fail = true;
                        break;
                    }
                    if fail {
                        break;
                    }
                }
                let _ = unsafe { mq_close(qc) };
                std::process::exit(if fail { 1 } else { 0 });
            }
            let mut got = 0usize;
            let mut idle = 0usize;
            let mut order_bad = false;
            while got < 64 && idle < 5000 {
                let mut data = [0u8; 4];
                let mut prio = 0u32;
                zero_errno();
                let n = unsafe { mq_receive(qc, data.as_mut_ptr() as *mut c_char, 4, &mut prio) };
                if n == 4 {
                    if u32::from_le_bytes(data) != got as u32 {
                        order_bad = true;
                    }
                    got += 1;
                    idle = 0;
                } else if n == -1 && errno() == EAGAIN {
                    idle += 1;
                    std::thread::sleep(std::time::Duration::from_millis(1));
                } else {
                    order_bad = true;
                    break;
                }
            }
            let mut status = 0;
            unsafe { waitpid(pid, &mut status, 0) };
            let ok = !order_bad && got == 64 && (status & 0x7f) == 0 && (status >> 8) == 0;
            let detail = format!("got={got} status={status} order_bad={order_bad}");
            let _ = unsafe { mq_close(qc) };
            let _ = unsafe { mq_unlink(conc_name.as_ptr()) };
            (ok, detail)
        } else {
            (false, format!("open rc={qc} errno={}", errno()))
        };
        r.check(
            "mq_send/mq_receive cross-process concurrency preserves 64 messages",
            conc_ok,
            &conc_bad,
        );

        r.finish()
    }

    // ------------------------------------------------------------------- SysV shm

    fn shmat_ok(addr: *mut c_void) -> bool {
        !addr.is_null() && addr as isize != -1
    }

    fn run_shm() -> i32 {
        let mut r = Report::new();

        zero_errno();
        let sid = unsafe { shmget(IPC_PRIVATE, 4096, 0o600 | IPC_CREAT) };
        r.check(
            "shmget(IPC_PRIVATE) returns an id",
            sid > 0,
            &format!("id={sid} errno={}", errno()),
        );
        let p = unsafe { shmat(sid, std::ptr::null(), 0) };
        r.check(
            "shmat maps the segment",
            shmat_ok(p),
            &format!("addr={:#x}", p as usize),
        );
        unsafe { std::ptr::copy_nonoverlapping(b"HELLO-SHM\0".as_ptr(), p as *mut u8, 10) };
        unsafe { shmdt(p) };
        let p2 = unsafe { shmat(sid, std::ptr::null(), 0) };
        let mut got = [0u8; 10];
        if shmat_ok(p2) {
            unsafe { std::ptr::copy_nonoverlapping(p2 as *const u8, got.as_mut_ptr(), 10) };
        }
        r.check(
            "data survives a detach/attach cycle",
            &got == b"HELLO-SHM\0",
            &format!("{:?}", String::from_utf8_lossy(&got)),
        );
        let mut buf = [0u8; 112];
        zero_errno();
        let rc = unsafe { shmctl(sid, IPC_STAT, buf.as_mut_ptr() as *mut c_void) };
        let segsz = ulong_at(&buf, 48);
        let nattch = ulong_at(&buf, 88);
        r.check(
            "shmctl(IPC_STAT) reports size and attachments",
            rc == 0 && segsz == 4096 && nattch == 1,
            &format!("r={rc} segsz={segsz} nattch={nattch}"),
        );
        unsafe { shmdt(p2) };

        // Key-based, then cross-process.
        const KEY: c_int = 0x484B5331;
        zero_errno();
        let kid = unsafe { shmget(KEY, 8192, 0o600 | IPC_CREAT) };
        r.check(
            "shmget(key) creates",
            kid > 0,
            &format!("id={kid} errno={}", errno()),
        );
        zero_errno();
        let same = unsafe { shmget(KEY, 0, 0o600) };
        r.check(
            "shmget(same key) returns the same segment",
            same == kid,
            &format!("{same} vs {kid} errno={}", errno()),
        );
        zero_errno();
        let rc = unsafe { shmget(KEY, 8192, 0o600 | IPC_CREAT | IPC_EXCL) };
        r.check(
            "IPC_CREAT|IPC_EXCL on an existing key is EEXIST",
            rc == -1 && errno() == EEXIST,
            &format!("r={rc} errno={}", errno()),
        );

        let pid = unsafe { fork() };
        if pid == 0 {
            let pp = unsafe { shmat(kid, std::ptr::null(), 0) };
            if !shmat_ok(pp) {
                std::process::exit(9);
            }
            unsafe {
                std::ptr::copy_nonoverlapping(b"FROM-CHILD\0".as_ptr(), pp as *mut u8, 11);
                shmdt(pp);
            }
            std::process::exit(0);
        }
        let mut status: c_int = 0;
        unsafe { waitpid(pid, &mut status, 0) };
        let exited = (status & 0x7f) == 0;
        r.check(
            "child process attached and exited cleanly",
            exited && (status >> 8) == 0,
            &format!("status={status}"),
        );
        let pp = unsafe { shmat(kid, std::ptr::null(), 0) };
        if !shmat_ok(pp) {
            r.check("parent attaches the child's segment", false, "shmat -> -1");
            println!("RESULT FAIL: parent could not attach");
            return 1;
        }
        let mut child = [0u8; 11];
        unsafe { std::ptr::copy_nonoverlapping(pp as *const u8, child.as_mut_ptr(), 11) };
        r.check(
            "parent sees what the child wrote (real sharing)",
            &child == b"FROM-CHILD\0",
            &format!("{:?}", String::from_utf8_lossy(&child)),
        );

        zero_errno();
        let rc = unsafe { shmctl(kid, IPC_RMID, std::ptr::null_mut()) };
        r.check(
            "shmctl(IPC_RMID) while attached returns 0",
            rc == 0,
            &format!("r={rc} errno={}", errno()),
        );
        let mut still = [0u8; 11];
        unsafe { std::ptr::copy_nonoverlapping(pp as *const u8, still.as_mut_ptr(), 11) };
        r.check(
            "segment stays readable while still attached",
            &still == b"FROM-CHILD\0",
            &format!("{:?}", String::from_utf8_lossy(&still)),
        );
        unsafe { shmdt(pp) };
        std::thread::sleep(std::time::Duration::from_millis(100));
        let node = format!("/run/husk/ipc/shm/{kid}");
        r.check(
            "segment file disappears with the last detach",
            !std::path::Path::new(&node).exists(),
            &format!("id={kid}"),
        );
        zero_errno();
        let rc = unsafe { shmget(KEY, 0, 0o600) };
        r.check(
            "key is gone after the last detach",
            rc == -1 && errno() == ENOENT,
            &format!("r={rc} errno={}", errno()),
        );

        unsafe { shmctl(sid, IPC_RMID, std::ptr::null_mut()) };
        r.finish()
    }

    // --------------------------------------------------------- SysV semaphores

    fn semop_nowait(semid: c_int, ops: &[(u16, i16)], nowait: bool) -> (c_int, c_int) {
        let packed: Vec<Sembuf> = ops
            .iter()
            .map(|(n, o)| Sembuf {
                num: *n,
                op: *o,
                flg: if nowait { IPC_NOWAIT as c_short } else { 0 },
            })
            .collect();
        zero_errno();
        let rc = unsafe { semop(semid, packed.as_ptr(), packed.len()) };
        (rc, errno())
    }

    fn sem_setval(semid: c_int, num: c_int, value: c_int) -> c_int {
        unsafe { semctl(semid, num, SETVAL, value) }
    }

    fn sem_getval(semid: c_int, num: c_int) -> c_int {
        unsafe { semctl(semid, num, GETVAL) }
    }

    fn put_u32_at(buf: &mut [u8], offset: usize, v: u32) {
        buf[offset..offset + 4].copy_from_slice(&v.to_ne_bytes());
    }

    fn put_u64_at(buf: &mut [u8], offset: usize, v: u64) {
        buf[offset..offset + 8].copy_from_slice(&v.to_ne_bytes());
    }

    fn msgsnd_buf(q: c_int, mtype: c_long, text: &[u8], flags: c_int) -> (c_int, c_int) {
        let mut msg = MsgBuf::default();
        msg.mtype = mtype;
        let n = text.len().min(msg.mtext.len());
        msg.mtext[..n].copy_from_slice(&text[..n]);
        zero_errno();
        let rc = unsafe { msgsnd(q, &msg, n, flags) };
        (rc, errno())
    }

    fn msgrcv_buf(q: c_int, cap: usize, mtype: c_long, flags: c_int) -> (isize, c_int, MsgBuf) {
        let mut msg = MsgBuf::default();
        let cap = cap.min(msg.mtext.len());
        zero_errno();
        let rc = unsafe { msgrcv(q, &mut msg, cap, mtype, flags) };
        (rc, errno(), msg)
    }

    fn run_sem_msg() -> i32 {
        let mut r = Report::new();

        println!("== semaphores ==");
        zero_errno();
        let sid = unsafe { semget(IPC_PRIVATE, 4, 0o600 | IPC_CREAT) };
        r.check(
            "semget(IPC_PRIVATE, 4)",
            sid > 0,
            &format!("id={sid} errno={}", errno()),
        );
        let rc = sem_setval(sid, 0, 2);
        r.check("semctl(SETVAL) sets 2", rc == 0, &format!("r={rc}"));
        let value = sem_getval(sid, 0);
        r.check(
            "semctl(GETVAL) reads back 2",
            value == 2,
            &format!("v={value}"),
        );

        let (rc, _) = semop_nowait(sid, &[(0, -1)], false);
        let value = sem_getval(sid, 0);
        r.check(
            "P() once decrements to 1",
            rc == 0 && value == 1,
            &format!("r={rc} v={value}"),
        );
        let (rc, _) = semop_nowait(sid, &[(0, -1)], false);
        let value = sem_getval(sid, 0);
        r.check(
            "P() twice empties it",
            rc == 0 && value == 0,
            &format!("r={rc} v={value}"),
        );
        let (rc, err) = semop_nowait(sid, &[(0, -1)], true);
        r.check(
            "P() with IPC_NOWAIT on an empty semaphore is EAGAIN",
            rc == -1 && err == EAGAIN,
            &format!("r={rc} errno={err}"),
        );
        let (rc, _) = semop_nowait(sid, &[(0, 1)], false);
        let value = sem_getval(sid, 0);
        r.check(
            "V() raises it again",
            rc == 0 && value == 1,
            &format!("r={rc} v={value}"),
        );

        // all-or-nothing: an op on an empty semaphore must not apply the other op
        sem_setval(sid, 0, 0);
        sem_setval(sid, 1, 5);
        let (rc, _) = semop_nowait(sid, &[(1, -1), (0, -1)], true);
        let v1 = sem_getval(sid, 1);
        r.check(
            "a blocked op leaves the whole semop unapplied",
            rc == -1 && v1 == 5,
            &format!("r={rc} sem1={v1}"),
        );

        // cross-process blocking wakeup
        sem_setval(sid, 0, 0);
        let pid = unsafe { fork() };
        if pid == 0 {
            let (rc, _) = semop_nowait(sid, &[(0, -1)], false);
            std::process::exit(if rc == 0 { 0 } else { 1 });
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        sem_setval(sid, 0, 1);
        let mut status: c_int = 0;
        unsafe { waitpid(pid, &mut status, 0) };
        r.check(
            "a blocked P() wakes up when another process posts",
            (status & 0x7f) == 0 && (status >> 8) == 0,
            &format!("status={status}"),
        );

        let undo_dir = format!("/run/husk/ipc/undo/{sid}");
        r.check(
            "ordinary semop leaves no per-set undo directory",
            !std::path::Path::new(&undo_dir).exists(),
            &undo_dir,
        );

        // A child's SEM_UNDO delta must apply when the owner dies.  The next
        // semctl in the parent detects the dead owner, restores the value, and
        // removes the now-empty undo directory so later semop calls skip it.
        sem_setval(sid, 0, 3);
        let pid = unsafe { fork() };
        if pid == 0 {
            let undo = [Sembuf {
                num: 0,
                op: -1,
                flg: SEM_UNDO,
            }];
            let rc = unsafe { semop(sid, undo.as_ptr(), 1) };
            let value = sem_getval(sid, 0);
            std::process::exit(if rc == 0 && value == 2 { 0 } else { 1 });
        }
        let mut undo_status: c_int = 0;
        unsafe { waitpid(pid, &mut undo_status, 0) };
        let undo_files: Vec<String> = std::fs::read_dir(&undo_dir)
            .map(|d| {
                d.flatten()
                    .map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        let body = std::fs::read_to_string(e.path()).unwrap_or_default();
                        format!("{name}:{}", body.trim())
                    })
                    .collect()
            })
            .unwrap_or_default();
        r.check(
            "SEM_UNDO leaves the dead owner's delta for the next semop",
            undo_files.len() == 1 && undo_files[0].ends_with(":-1 0 0 0"),
            &undo_files.join(","),
        );
        let restored = sem_getval(sid, 0);
        r.check(
            "SEM_UNDO restores the value after the owner exits",
            (undo_status & 0x7f) == 0 && (undo_status >> 8) == 0 && restored == 3,
            &format!("status={undo_status} value={restored}"),
        );
        r.check(
            "reaped undo directory is removed",
            !std::path::Path::new(&undo_dir).exists(),
            &undo_dir,
        );

        let mut ds = [0u8; 128];
        zero_errno();
        let rc = unsafe { semctl(sid, 0, IPC_STAT, ds.as_mut_ptr() as *mut c_void) };
        let nsems = ulong_at(&ds, 64);
        r.check(
            "semctl(IPC_STAT) reports nsems",
            rc == 0 && nsems == 4,
            &format!("r={rc} nsems={nsems}"),
        );
        let rc = unsafe { semctl(sid, 0, IPC_RMID) };
        r.check("semctl(IPC_RMID)", rc == 0, &format!("r={rc}"));
        zero_errno();
        let rc = sem_getval(sid, 0);
        r.check(
            "a removed set is gone",
            rc == -1 && errno() == EINVAL,
            &format!("r={rc} errno={}", errno()),
        );

        println!("== messages ==");
        zero_errno();
        let q = unsafe { msgget(IPC_PRIVATE, 0o600 | IPC_CREAT) };
        r.check(
            "msgget(IPC_PRIVATE)",
            q > 0,
            &format!("id={q} errno={}", errno()),
        );
        for (mtype, text) in [(2i64, "two"), (1, "one"), (3, "three")] {
            let mut msg = MsgBuf::default();
            msg.mtype = mtype as c_long;
            msg.mtext[..text.len()].copy_from_slice(text.as_bytes());
            zero_errno();
            let rc = unsafe { msgsnd(q, &msg, text.len(), 0) };
            r.check(
                &format!("msgsnd type {mtype}"),
                rc == 0 && errno() == 0,
                &format!("r={rc} errno={}", errno()),
            );
        }
        let mut order: Vec<(i64, Vec<u8>)> = Vec::new();
        for _ in 0..3 {
            let mut msg = MsgBuf::default();
            zero_errno();
            let n = unsafe { msgrcv(q, &mut msg, 256, 0, 0) };
            let text = if n > 0 {
                msg.mtext[..n as usize].to_vec()
            } else {
                Vec::new()
            };
            order.push((msg.mtype as i64, text));
        }
        let types: Vec<i64> = order.iter().map(|o| o.0).collect();
        let texts_ok =
            order
                .iter()
                .map(|o| o.1.as_slice())
                .eq([b"one".as_slice(), b"two", b"three"]);
        r.check(
            "msgrcv(typ=0) returns by type: 1,2,3",
            types == vec![1, 2, 3] && texts_ok,
            &format!("{types:?}"),
        );
        let mut msg = MsgBuf::default();
        zero_errno();
        let n = unsafe { msgrcv(q, &mut msg, 256, 0, IPC_NOWAIT) };
        r.check(
            "msgrcv on an empty queue with IPC_NOWAIT is ENOMSG",
            n == -1 && errno() == ENOMSG,
            &format!("r={n} errno={}", errno()),
        );

        for (mtype, text) in [(5i64, "five"), (9, "nine"), (1, "one-again")] {
            let mut msg = MsgBuf::default();
            msg.mtype = mtype as c_long;
            msg.mtext[..text.len()].copy_from_slice(text.as_bytes());
            unsafe { msgsnd(q, &msg, text.len(), 0) };
        }
        let mut msg = MsgBuf::default();
        zero_errno();
        let n = unsafe { msgrcv(q, &mut msg, 256, 9, 0) };
        r.check(
            "msgrcv(typ=9) picks that type only",
            n == 4 && msg.mtype == 9 && &msg.mtext[..4] == b"nine",
            &format!("r={n} type={}", msg.mtype),
        );
        let mut msg = MsgBuf::default();
        zero_errno();
        let n = unsafe { msgrcv(q, &mut msg, 256, -5, 0) };
        r.check(
            "msgrcv(typ=-5) picks the lowest type <= 5",
            n == 9 && msg.mtype == 1,
            &format!("r={n} type={}", msg.mtype),
        );
        let mut msg = MsgBuf::default();
        zero_errno();
        let n = unsafe { msgrcv(q, &mut msg, 256, -5, 0) };
        r.check(
            "then the next one <= 5 is type 5",
            n == 4 && msg.mtype == 5,
            &format!("r={n} type={}", msg.mtype),
        );

        let mut msg = MsgBuf::default();
        msg.mtype = 7;
        for byte in msg.mtext[..100].iter_mut() {
            *byte = b'x';
        }
        unsafe { msgsnd(q, &msg, 100, 0) };
        let mut msg = MsgBuf::default();
        zero_errno();
        let n = unsafe { msgrcv(q, &mut msg, 10, 7, 0) };
        r.check(
            "a message longer than the buffer is E2BIG and stays",
            n == -1 && errno() == E2BIG,
            &format!("r={n} errno={}", errno()),
        );
        let mut msg = MsgBuf::default();
        zero_errno();
        let n = unsafe { msgrcv(q, &mut msg, 10, 7, MSG_NOERROR) };
        r.check(
            "MSG_NOERROR truncates and delivers",
            n == 10 && &msg.mtext[..10] == b"xxxxxxxxxx",
            &format!("r={n}"),
        );

        let mut ds = [0u8; 120];
        zero_errno();
        let rc = unsafe { msgctl(q, IPC_STAT, ds.as_mut_ptr() as *mut c_void) };
        let qnum = ulong_at(&ds, 80);
        r.check(
            "msgctl(IPC_STAT) counts queued messages",
            rc == 0 && qnum == 0,
            &format!("r={rc} qnum={qnum}"),
        );
        let rc = unsafe { msgctl(q, IPC_RMID, std::ptr::null_mut()) };
        r.check("msgctl(IPC_RMID)", rc == 0, &format!("r={rc}"));
        let node = format!("/run/husk/ipc/msg/{q}");
        r.check(
            "queue directory is gone",
            !std::path::Path::new(&node).exists(),
            "",
        );

        // A low qbytes makes the per-queue shared accounting observable
        // without sending many kilobytes through a probe.
        let q2 = unsafe { msgget(IPC_PRIVATE, 0o600 | IPC_CREAT) };
        let mut setds = [0u8; 120];
        put_u32_at(&mut setds, 20, 0o600);
        put_u64_at(&mut setds, 88, 16);
        let setrc = unsafe { msgctl(q2, IPC_SET, setds.as_mut_ptr() as *mut c_void) };
        r.check(
            "msgctl(IPC_SET) lowers qbytes",
            q2 > 0 && setrc == 0,
            &format!("id={q2} r={setrc}"),
        );
        let (s1, e1) = msgsnd_buf(q2, 1, b"aaaaaaaa", 0);
        let (s2, e2) = msgsnd_buf(q2, 2, b"bbbbbbbb", 0);
        let (s3, e3) = msgsnd_buf(q2, 3, b"cccccccc", IPC_NOWAIT);
        r.check(
            "full SysV queue returns EAGAIN with IPC_NOWAIT",
            s1 == 0 && s2 == 0 && s3 == -1 && e3 == EAGAIN,
            &format!("s1={s1}/{e1} s2={s2}/{e2} s3={s3}/{e3}"),
        );
        let mut st = [0u8; 120];
        zero_errno();
        let strc = unsafe { msgctl(q2, IPC_STAT, st.as_mut_ptr() as *mut c_void) };
        let cbytes = ulong_at(&st, 72);
        let qnum = ulong_at(&st, 80);
        let qbytes = ulong_at(&st, 88);
        r.check(
            "msgctl(IPC_STAT) reports cbytes, qnum, and qbytes from shared state",
            strc == 0 && cbytes == 16 && qnum == 2 && qbytes == 16,
            &format!("r={strc} cbytes={cbytes} qnum={qnum} qbytes={qbytes}"),
        );

        let blocked_pid = unsafe { fork() };
        if blocked_pid == 0 {
            let (rc, _) = msgsnd_buf(q2, 3, b"cccccccc", 0);
            std::process::exit(if rc == 0 { 0 } else { 1 });
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (wake_n, wake_e, wake_msg) = msgrcv_buf(q2, 16, 0, IPC_NOWAIT);
        let mut wake_status: c_int = 0;
        unsafe { waitpid(blocked_pid, &mut wake_status, 0) };
        r.check(
            "blocked msgsnd wakes after a receive frees qbytes",
            wake_n == 8
                && wake_msg.mtype == 1
                && (wake_status & 0x7f) == 0
                && (wake_status >> 8) == 0,
            &format!(
                "n={wake_n}/{wake_e} type={} status={wake_status}",
                wake_msg.mtype
            ),
        );
        let (d1, _, _) = msgrcv_buf(q2, 16, 0, IPC_NOWAIT);
        let (d2, _, _) = msgrcv_buf(q2, 16, 0, IPC_NOWAIT);
        r.check(
            "the remaining two messages drain after wakeup",
            d1 == 8 && d2 == 8,
            &format!("d1={d1} d2={d2}"),
        );

        let _ = msgsnd_buf(q2, 9, b"nine", 0);
        let (miss_n, miss_e, _) = msgrcv_buf(q2, 16, 5, IPC_NOWAIT);
        r.check(
            "a nonmatching type on a nonempty queue is ENOMSG",
            miss_n == -1 && miss_e == ENOMSG,
            &format!("n={miss_n} errno={miss_e}"),
        );
        let (hit_n, _, hit_msg) = msgrcv_buf(q2, 16, 9, IPC_NOWAIT);
        r.check(
            "the nonmatching receive leaves the queued message intact",
            hit_n == 4 && hit_msg.mtype == 9,
            &format!("n={hit_n} type={}", hit_msg.mtype),
        );

        // Zero-length messages consume no qbytes; 64 back-to-back sends in the
        // same process exercise the 4-digit collision nonce and the exact count.
        let mut sent_zero = 0usize;
        for _ in 0..64 {
            let (rc, _) = msgsnd_buf(q2, 4, b"", 0);
            if rc != 0 {
                break;
            }
            sent_zero += 1;
        }
        let mut got_zero = 0usize;
        for _ in 0..64 {
            let (n, _, msg) = msgrcv_buf(q2, 0, 4, IPC_NOWAIT);
            if n == 0 && msg.mtype == 4 {
                got_zero += 1;
            } else {
                break;
            }
        }
        r.check(
            "same-nanosecond zero-byte sends remain unique and drain in order",
            sent_zero == 64 && got_zero == 64,
            &format!("sent={sent_zero} got={got_zero}"),
        );

        let rm2 = unsafe { msgctl(q2, IPC_RMID, std::ptr::null_mut()) };
        let node2 = format!("/run/husk/ipc/msg/{q2}");
        r.check(
            "second queue removes cleanly",
            rm2 == 0 && !std::path::Path::new(&node2).exists(),
            &format!("r={rm2} path={node2}"),
        );
        r.finish()
    }

    pub fn run() -> i32 {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.first().map(String::as_str) {
            Some("mq") => run_mq(),
            Some("shm") => run_shm(),
            Some("sem-msg") => run_sem_msg(),
            _ => {
                eprintln!("usage: ipc-probe <mq | shm | sem-msg>");
                2
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(linux::run());
}

/// The SysV IPC calls do not exist on macOS, so the binary is guest-only; the
/// host build still succeeds and says why it is not runnable there.
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("ipc-probe is a guest binary: build with --target aarch64-unknown-linux-gnu");
    std::process::exit(2);
}
