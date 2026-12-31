#!/system/bin/sh
# usage: run.sh <runner> <command...>
R=/data/local/tmp/r2404
RUNNER=$1; shift
CMD="$*"
case "$RUNNER" in
  husk57)     LD=/data/local/tmp/libld-0.0.57.so; PC=7 ;;
  husk56)     LD=/data/local/tmp/libld-0.0.56.so; PC=7 ;;
  *)          LD=; PC= ;;
esac
if [ -n "$LD" ]; then
  LP="$R/lib/aarch64-linux-gnu:$R/usr/lib/aarch64-linux-gnu:$R/usr/lib:$R/lib"
  cd "$R" || exit 1
  exec "$LD" --library-path "$LP" usr/bin/env -i \
    HOME=/root USER=root LOGNAME=root SHELL=/bin/bash \
    PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    LANG=C.UTF-8 TERM=xterm-256color \
    NR_ROOTFS="$R" NR_LD="$LD" NR_LIBRARY_PATH="$LP" \
    NR_PERF_CACHE="$PC" NR_SIGSYS=enosys GLIBC_TUNABLES=glibc.pthread.rseq=0 \
    /bin/sh -c "cd /root 2>/dev/null || cd /; $CMD"
fi
export LD_LIBRARY_PATH=/data/local/tmp/proot
export PROOT_LOADER=/data/local/tmp/proot/loader
export PROOT_TMP_DIR="$R/tmp"
case "$RUNNER" in
  proot)
    exec /data/local/tmp/proot/proot --link2symlink -0 -r "$R" \
      -b /dev -b "$R/dev/shm:/dev/shm" -b /proc -b /sys -w /root \
      /usr/bin/env -i HOME=/root USER=root \
      PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games \
      LANG=C.UTF-8 TERM=xterm-256color COLORTERM=truecolor \
      /bin/sh -c "cd /root 2>/dev/null || cd /; $CMD" ;;
  proot-distro)
    exec /data/local/tmp/proot/proot --kill-on-exit --link2symlink --sysvipc -0 -r "$R" \
      -b /dev -b /proc -b /sys -w /root \
      /usr/bin/env -i HOME=/root USER=root PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
      LANG=C.UTF-8 TERM=xterm-256color \
      /bin/sh -c "cd /root 2>/dev/null || cd /; $CMD" ;;
  *)
    echo "unknown runner: $RUNNER" >&2; exit 2 ;;
esac
