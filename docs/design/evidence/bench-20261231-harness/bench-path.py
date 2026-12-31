import os, time, sys, statistics
os.chdir("/etc")
N = 20000
def run(fn, n=N):
    t = time.perf_counter()
    for _ in range(n):
        fn()
    return (time.perf_counter() - t) / n * 1e6
def missing(p):
    try:
        os.stat(p)
    except OSError:
        pass
cands = [
    ("stat_abs", lambda: os.stat("/etc/hostname")),
    ("stat_rel", lambda: os.stat("hostname")),
    ("lstat_abs", lambda: os.lstat("/etc/hostname")),
    ("stat_missing", lambda: missing("/etc/nope-does-not-exist")),
    ("open_close", lambda: os.close(os.open("/etc/hostname", os.O_RDONLY))),
    ("stat_dir", lambda: os.stat("/usr/bin")),
    ("getpid", os.getpid),
]
# warm up: 2000 iterations of everything so cpu freq / caches settle
for _, fn in cands:
    run(fn, 2000)
res = {}
for name, fn in cands:
    vals = [run(fn) for _ in range(5)]
    res[name] = min(vals)
print("loader_bench " + " ".join("%s=%.2fus" % (k, v) for k, v in res.items()))
