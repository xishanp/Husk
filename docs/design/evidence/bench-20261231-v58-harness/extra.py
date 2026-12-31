import subprocess, time, datetime, os

DEV="UKHMMB8PYTGECMNV"
OUT="/Users/l/Documents/Codex/2026-08-10/husk/docs/design/evidence"
DATE=datetime.datetime.now().strftime("%Y%m%d-%H%M")

def adb(cmd, timeout=900):
    return subprocess.run(["adb","-s",DEV,"shell",cmd], capture_output=True, text=True, timeout=timeout)

# 1) loader-level microbench: Husk 0.0.58 x 3 reps
loaders=["husk58"]
path=os.path.join(OUT,f"bench-loader-path-{DATE}-il.log")
with open(path,"w") as f:
    f.write(f"# loader-level bench-path.py reps=3 interleaved date={DATE}\n")
    f.write("# device=UKHMMB8PYTGECMNV rootfs=/data/local/tmp/r2404 script=/tmp/bench-path.py\n")
for rep in range(1,4):
    for r in loaders:
        mr=adb(f"/data/local/tmp/bench58/run.sh {r} 'python3 /tmp/bench-path.py'")
        with open(path,"a") as f:
            f.write(f"#rep {rep} runner={r}\n{mr.stdout.strip()}\n")
        print("loader", rep, r, mr.stdout.strip()[:100], flush=True)
        time.sleep(2)

# 2) apt-get update hot: husk56 / proot / proot-distro x 3 reps interleaved
for r in ["husk58","proot","proot-distro"]:
    p=os.path.join(OUT,f"bench-{r}-{DATE}-apt.log")
    with open(p,"w") as f:
        f.write(f"# apt-get update hot, runner={r}, reps=3, interleaved date={DATE}\n")
runners=["husk58","proot","proot-distro"]
for rep in range(1,4):
    for r in runners:
        p=os.path.join(OUT,f"bench-{r}-{DATE}-apt.log")
        mr=adb(f"/data/local/tmp/bench58/run.sh {r} 'sh /tmp/aptbench.sh'")
        with open(p,"a") as f:
            f.write(f"#rep {rep}\n{mr.stdout.strip()}\n")
        print("apt", rep, r, mr.stdout.strip().replace("\n"," "), flush=True)
        time.sleep(5)
print("EXTRA DONE")
