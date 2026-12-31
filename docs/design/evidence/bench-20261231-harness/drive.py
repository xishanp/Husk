import subprocess, time, datetime, os, sys, json

DEV = "UKHMMB8PYTGECMNV"
RUNNERS = ["husk56", "proot", "proot-distro"]
REPS = 3
DATE = datetime.datetime.now().strftime("%Y%m%d-%H%M")
OUTDIR = "/Users/l/Documents/Codex/2026-08-10/husk/docs/design/evidence"
os.makedirs(OUTDIR, exist_ok=True)

def adb(args, timeout=900):
    return subprocess.run(["adb", "-s", DEV, "shell"] + args, capture_output=True, text=True, timeout=timeout)

def state(tag):
    r = adb(["sh -c 'cat /sys/class/thermal/thermal_zone*/temp 2>/dev/null | sort -n | tail -1; dumpsys battery | sed -n \"s/^  level: //p;s/^  temperature: //p\"'"] if False else
            ["cat /sys/class/thermal/thermal_zone*/temp 2>/dev/null | sort -n | tail -1; dumpsys battery | sed -n 's/^  level: //p;s/^  temperature: //p'"])
    out = " ".join(r.stdout.split())
    return f"# state {tag} {out}"

logs = {}
for r in RUNNERS:
    p = os.path.join(OUTDIR, f"bench-{r}-{DATE}-il.log")
    logs[r] = p
    with open(p, "w") as f:
        f.write(f"# bench runner={r} reps={REPS} interleaved date={DATE}\n")
        f.write("# device=UKHMMB8PYTGECMNV model=RMX3357 android=13 rootfs=/data/local/tmp/r2404\n")
        f.write("# husk56 loader sha256=10ae1f44f8aa9b63480d4731ec357b812eded1a495e9127adaea1e380e8873cc\n")
        f.write("# proot sha256=03ec75690868832ad6317877d3da0f0238c283cdc50aad5911cf54e5315405b6 (LinuxHub 2.0 legacy flags)\n")

t_start = time.time()
for rep in range(1, REPS + 1):
    for r in RUNNERS:
        p = logs[r]
        with open(p, "a") as f:
            f.write(f"#rep {rep}\n")
            f.write(state("before rep") + "\n")
        t0 = time.monotonic()
        cr = adb(["/data/local/tmp/bench56/run.sh", r, "/bin/true"], timeout=120)
        t1 = time.monotonic()
        cold = int(round((t1 - t0) * 1000))
        mr = adb(["/data/local/tmp/bench56/run.sh", r, "sh /tmp/measure.sh"], timeout=600)
        with open(p, "a") as f:
            f.write(f"cold_start_ms\t{cold}\n")
            if mr.returncode != 0:
                f.write(f"# measure rc={mr.returncode} stderr={mr.stderr.strip()[:200]}\n")
            f.write(mr.stdout)
            if mr.stderr.strip():
                f.write(f"# stderr: {mr.stderr.strip()[:500]}\n")
            f.write(state("after rep") + "\n")
        print(f"rep{rep} {r}: cold={cold}ms measure_rc={mr.returncode} elapsed={int(time.time()-t_start)}s", flush=True)
        time.sleep(15)
print("DONE in", int(time.time()-t_start), "s")
