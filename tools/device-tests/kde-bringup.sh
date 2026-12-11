#!/bin/bash
#
# kde-bringup.sh — push a 26.04 KDE tree to the device and run the first
# smoke tests under the Husk loader.
#
# Usage: kde-bringup.sh <tree.tar.gz> <libld.so> [serial]
#
# The tree must come from `nr-tools rootfs` (libc already patched). The loader
# must be the resolute build. Nothing here initialises the App container; this
# is the shell-domain bring-up used for the KDE acceptance gates.
#
set -u

TAR=${1:?usage: kde-bringup.sh <tree.tar.gz> <libld.so> [serial]}
LOADER=${2:?usage: kde-bringup.sh <tree.tar.gz> <libld.so> [serial]}
SERIAL=${3:-UKHMMB8PYTGECMNV}
ROOT=/data/local/tmp/tkde
ADB="adb -s $SERIAL"
HERE=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
HUSK_LDCONFIG=${HUSK_LDCONFIG:-$HERE/runtime/target/aarch64-unknown-linux-gnu/release/husk-ldconfig}

[ -f "$TAR" ] || { echo "no such tar: $TAR" >&2; exit 1; }
[ -f "$LOADER" ] || { echo "no such loader: $LOADER" >&2; exit 1; }
[ -x "$HUSK_LDCONFIG" ] || { echo "no such husk-ldconfig: $HUSK_LDCONFIG" >&2; exit 1; }

echo "== push =="
$ADB push "$TAR" /data/local/tmp/tkde.tar.gz || exit 1
$ADB push "$LOADER" /data/local/tmp/tkde-libld.so || exit 1
$ADB push "$HUSK_LDCONFIG" /data/local/tmp/tkde-husk-ldconfig || exit 1

echo "== extract =="
$ADB shell "rm -rf $ROOT && mkdir -p $ROOT && tar xzf /data/local/tmp/tkde.tar.gz -C $ROOT --no-same-owner && mkdir -p $ROOT/husk && cp /data/local/tmp/tkde-libld.so $ROOT/husk/libld.so && cp /data/local/tmp/tkde-husk-ldconfig $ROOT/usr/sbin/husk-ldconfig && chmod 755 $ROOT/husk/libld.so $ROOT/usr/sbin/husk-ldconfig" || exit 1

cat > /tmp/kde-smoke.sh <<SMOKE
cd $ROOT || exit 9
R=\$PWD
LIBS=\$R/lib/aarch64-linux-gnu:\$R/usr/lib/aarch64-linux-gnu
NR_ROOTFS=\$R NR_LD=\$R/husk/libld.so \\
  ./husk/libld.so --library-path "\$LIBS" usr/sbin/husk-ldconfig || exit 1
if [ -f "\$R/etc/ld.so.husk-path" ]; then
  while IFS= read -r d; do
    [ -n "\$d" ] || continue
    case "\$d" in
      /) LIBS="\$LIBS:\$R" ;;
      /*) LIBS="\$LIBS:\$R\$d" ;;
    esac
  done < "\$R/etc/ld.so.husk-path"
fi
export NR_ROOTFS=\$R NR_LD=\$R/husk/libld.so NR_LIBRARY_PATH=\$LIBS NR_SIGSYS=enosys NR_PERF_CACHE=0 GLIBC_TUNABLES=glibc.pthread.rseq=0
run() {
  ./husk/libld.so --library-path "\$NR_LIBRARY_PATH" \\
    usr/bin/env -i HOME=/root PATH=/usr/sbin:/usr/bin:/sbin:/bin TERM=dumb LANG=C.UTF-8 \\
    NR_ROOTFS=\$R NR_LD=\$R/husk/libld.so NR_LIBRARY_PATH=\$NR_LIBRARY_PATH NR_SIGSYS=enosys NR_PERF_CACHE=0 GLIBC_TUNABLES=glibc.pthread.rseq=0 \\
    /bin/sh -c "\$1"
}
echo "== version =="
run 'head -2 /etc/os-release; ldd --version | head -1'
echo "== KDE 二进制 =="
for b in kwin_wayland plasmashell; do
  run "command -v \$b; \$b --version 2>&1 | head -2"
done
run 'find /usr/lib -name xdg-desktop-portal-kde -type f -print | head -1'
echo "== kwin 动态依赖 =="
run 'ldd /usr/bin/kwin_wayland 2>&1 | grep -i "not found" | head; echo ldd-done'
echo "== kwin --virtual（预期因无 DRM 失败，取证据） =="
run 'timeout 15 kwin_wayland --virtual --no-lockscreen 2>&1 | head -20; echo rc=\$?'
SMOKE

$ADB push /tmp/kde-smoke.sh /data/local/tmp/kde-smoke.sh >/dev/null || exit 1
$ADB shell "chmod 755 /data/local/tmp/kde-smoke.sh && /data/local/tmp/kde-smoke.sh"
