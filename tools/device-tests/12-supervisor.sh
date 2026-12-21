#!/bin/sh
# Session supervisor regression: services, dependencies, readiness, health,
# process-group teardown, restart limits, log rotation, status and singleton.
#
# husk-init is a freestanding static binary, so it is NOT started through
# gexec.sh (ld.so cannot run a static binary). Run this directly as the app:
#   adb push runtime/target/aarch64-unknown-linux-gnu/release/husk-init /data/local/tmp/husk-init
#   adb push tools/device-tests/12-supervisor.sh /data/local/tmp/12.sh
#   adb shell 'run-as <pkg> sh /data/local/tmp/12.sh'
#
# Overridable so the same script covers any tree/package without editing it:
#   FILES  app-private files dir   (default /data/data/com.linuxhub.myth.husk/files)
#   ROOT   rootfs, relative to FILES (default rootfs-full)
#   LD     loader, relative to FILES (default libld39.so)
P=0; F=0
ok()  { P=$((P+1)); echo "  PASS  $1"; }
bad() { F=$((F+1)); echo "  FAIL  $1"; }

FILES=${FILES:-/data/data/com.linuxhub.myth.husk/files}
RS=${ROOT:-rootfs-full}
LDS=${LD:-libld39.so}
R=$FILES/$RS
cd "$R" || { echo "no rootfs"; exit 1; }
mkdir -p etc/husk var/log/husk tmp run/husk
if [ -f run/husk/init.pid ]; then
    _live=$(cat run/husk/init.pid 2>/dev/null || true)
    if [ -n "$_live" ] && kill -0 "$_live" 2>/dev/null; then
        echo "a husk-init is already running for $R (pid=$_live); stop it before running this test" >&2
        exit 75
    fi
fi
cp /data/local/tmp/husk-init usr/bin/husk-init || { echo "push husk-init first"; exit 1; }
chmod 755 usr/bin/husk-init
case "$LDS" in
    /*) export NR_LD=$LDS ;;
    *)  export NR_LD=$FILES/$LDS ;;
esac
export NR_ROOTFS=$R

# The test writes a throwaway services.conf, logs, pidfile and status snapshot.
# Keep any real tree state out of the blast radius, including on interruption.
TEST_BACKUP=run/husk/.husk-test-$$
mkdir -p "$TEST_BACKUP/logs"
HAD_CONF=0; HAD_PID=0; HAD_STATUS=0; RESTORED=0
if [ -f etc/husk/services.conf ]; then cp etc/husk/services.conf "$TEST_BACKUP/services.conf"; HAD_CONF=1; fi
if [ -f run/husk/init.pid ]; then cp run/husk/init.pid "$TEST_BACKUP/init.pid"; HAD_PID=1; fi
if [ -f run/husk/init.status ]; then cp run/husk/init.status "$TEST_BACKUP/init.status"; HAD_STATUS=1; fi
for _f in var/log/husk/*.log var/log/husk/*.log.1; do
    [ -f "$_f" ] || continue
    mv "$_f" "$TEST_BACKUP/logs/$(basename "$_f")"
done

wait_gone() {
    _p=$1; _i=0
    while [ $_i -lt 60 ]; do
        [ -r "/proc/$_p/stat" ] || return 0
        _st=$(awk '{print $3}' "/proc/$_p/stat" 2>/dev/null || echo Z)
        [ "$_st" = Z ] && return 0
        sleep 0.2; _i=$((_i+1))
    done
    return 1
}

INIT=
start_init() {
    : > tmp/init.out
    ./usr/bin/husk-init > tmp/init.out 2>&1 &
    INIT=$!
    sleep 1
}

stop_init() {
    [ -n "$INIT" ] || return 0
    kill -TERM "$INIT" 2>/dev/null || true
    _stopped=0
    wait_gone "$INIT" && _stopped=1
    if [ "$_stopped" -eq 0 ]; then
        kill -9 "$INIT" 2>/dev/null || true
    fi
    wait "$INIT" 2>/dev/null || true
    INIT=
    [ "$_stopped" -eq 1 ]
}

cleanup() {
    [ "${RESTORED:-0}" -eq 1 ] && return 0
    RESTORED=1
    if [ -n "${INIT:-}" ]; then
        kill -TERM "$INIT" 2>/dev/null || true
        wait_gone "$INIT" || kill -9 "$INIT" 2>/dev/null || true
        wait "$INIT" 2>/dev/null || true
        INIT=
    fi
    rm -f var/log/husk/*.log var/log/husk/*.log.1
    for _f in "$TEST_BACKUP"/logs/*; do
        [ -f "$_f" ] || continue
        mv "$_f" var/log/husk/
    done
    if [ "${HAD_CONF:-0}" -eq 1 ]; then
        cp "$TEST_BACKUP/services.conf" etc/husk/services.conf
    else
        rm -f etc/husk/services.conf
    fi
    if [ "${HAD_PID:-0}" -eq 1 ]; then
        cp "$TEST_BACKUP/init.pid" run/husk/init.pid
    else
        rm -f run/husk/init.pid
    fi
    if [ "${HAD_STATUS:-0}" -eq 1 ]; then
        cp "$TEST_BACKUP/init.status" run/husk/init.status
    else
        rm -f run/husk/init.status
    fi
    rm -rf "$TEST_BACKUP"
}
trap cleanup 0
trap 'cleanup; exit 1' 1 2 15

clean_state() {
    rm -f etc/husk/services.conf run/husk/init.pid run/husk/init.status \
          run/husk/dep.ready tmp/order.log tmp/never.ready tmp/health.alive \
          tmp/health.ready tmp/tree.pid tmp/stop.log tmp/init.out
    rm -f var/log/husk/*.log var/log/husk/*.log.1
    mkdir -p run/husk var/log/husk tmp
}

# ------------------------------------------------------------- scenario A
# Existing contract + status snapshot + singleton lock + process group stop.
clean_state
printf '%s\n' '#!/bin/sh' 'while :; do echo "tick $(date +%s)" >> /tmp/tick.log; sleep 1; done' > tmp/ticker.sh
printf '%s\n' '#!/bin/sh' 'echo ran-once' > tmp/quick.sh
printf '%s\n' '#!/bin/sh' 'echo boom' 'exit 3' > tmp/boom.sh
printf '%s\n' '#!/bin/sh' 'sleep 60 &' 'echo $! > /tmp/tree.pid' 'wait' > tmp/tree.sh
chmod 755 tmp/ticker.sh tmp/quick.sh tmp/boom.sh tmp/tree.sh
rm -f tmp/tick.log
echo 'ticker   always      /usr/bin/bash /tmp/ticker.sh' > etc/husk/services.conf
echo 'once     once        /usr/bin/bash /tmp/quick.sh'  >> etc/husk/services.conf
echo 'failure  on-failure  /usr/bin/bash /tmp/boom.sh'   >> etc/husk/services.conf
echo 'tree     always      /usr/bin/bash /tmp/tree.sh'   >> etc/husk/services.conf
start_init
sleep 3
n=$(wc -l < tmp/tick.log 2>/dev/null || echo 0)
[ "$n" -ge 2 ] && ok "a service really runs (tick.log=$n)" || bad "a service really runs (tick.log=$n)"
c=$(grep -c 'ran-once' var/log/husk/once.log 2>/dev/null || echo 0)
[ "$c" -eq 1 ] && ok "once service ran exactly once (count=$c)" || bad "once service ran exactly once (count=$c)"
grep -q 'boom' var/log/husk/failure.log 2>/dev/null \
  && ok "on-failure service logged its failure" || bad "on-failure service logged its failure"
grep -q '^ticker state=running ' run/husk/init.status 2>/dev/null \
  && ok "status snapshot reports ticker running" || bad "status snapshot reports ticker running"
grep -q '^tree state=running ' run/husk/init.status 2>/dev/null \
  && ok "status snapshot reports tree running" || bad "status snapshot reports tree running"

# A second supervisor for the same rootfs must fail on the singleton pidfile.
./usr/bin/husk-init >/dev/null 2>&1 &
SECOND=$!
wait "$SECOND"; rc=$?
[ "$rc" -eq 75 ] && ok "singleton pidfile rejects second supervisor (rc=$rc)" \
                || bad "singleton pidfile rejects second supervisor (rc=$rc)"

# Kill the shell service; always must restart it.
victim=""
for d in /proc/[0-9]*; do
    p=${d#/proc/}
    pp=$(cat "$d/stat" 2>/dev/null | awk '{print $4}')
    [ "$pp" = "$INIT" ] || continue
    _cmd=$(tr '\0' ' ' < "$d/cmdline" 2>/dev/null || true)
    case " $_cmd " in *" /tmp/ticker.sh "*) victim=$p ;; esac
done
if [ -n "$victim" ]; then
    before=$(wc -l < tmp/tick.log)
    kill -9 "$victim" 2>/dev/null
    sleep 3
    after=$(wc -l < tmp/tick.log)
    [ "$after" -gt "$before" ] && ok "a killed service is restarted (tick.log $before -> $after)" \
                               || bad "a killed service is restarted (tick.log $before -> $after)"
else
    bad "could not find the service child of the supervisor"
fi

grand=$(cat tmp/tree.pid 2>/dev/null || true)
[ -n "$grand" ] && kill -0 "$grand" 2>/dev/null \
  && ok "background child is running before stop" \
  || bad "background child is running before stop"
if stop_init; then
    ok "SIGTERM stops the supervisor"
else
    bad "SIGTERM stops the supervisor"
fi
if [ -z "$grand" ] || ! kill -0 "$grand" 2>/dev/null; then
    ok "process-group stop kills background child"
else
    bad "process-group stop kills background child"
fi
[ ! -f run/husk/init.pid ] && ok "pidfile is removed on clean stop" || bad "pidfile is removed on clean stop"
left=$(ps -A -o NAME | grep -c '^bash$' || true)
[ "$left" -eq 0 ] && ok "no service process survives the stop" || bad "$left service process(es) survived the stop"
z=$(ps -A -o STAT,NAME | awk '$1 ~ /^Z/ && $2 ~ /husk-init|bash/ {print}' | wc -l)
[ "$z" -eq 0 ] && ok "no zombies left behind" || bad "$z zombies left behind"

# ------------------------------------------------------------- scenario B
# Dependency ordering, readiness path, and spawn-time log rotation.
clean_state
printf '%s\n' '#!/bin/sh' 'echo dep-start >> /tmp/order.log' 'sleep 1' 'mkdir -p /run/husk' 'echo ready > /run/husk/dep.ready' 'while :; do sleep 1; done' > tmp/dep.sh
printf '%s\n' '#!/bin/sh' 'echo child-start >> /tmp/order.log' 'while :; do sleep 1; done' > tmp/after.sh
printf '%s\n' '#!/bin/sh' 'i=0' 'while [ $i -lt 200 ]; do printf x; i=$((i+1)); done' 'echo' 'sleep 1' > tmp/noisy.sh
chmod 755 tmp/dep.sh tmp/after.sh tmp/noisy.sh
echo 'dep   always ready=path:/run/husk/dep.ready /usr/bin/bash /tmp/dep.sh' > etc/husk/services.conf
echo 'after always after=dep /usr/bin/bash /tmp/after.sh' >> etc/husk/services.conf
echo 'noisy always log_max=100 /usr/bin/bash /tmp/noisy.sh' >> etc/husk/services.conf
start_init
sleep 4
[ -f tmp/order.log ] || : > tmp/order.log
first=$(sed -n '1p' tmp/order.log 2>/dev/null || true)
second=$(sed -n '2p' tmp/order.log 2>/dev/null || true)
[ "$first" = dep-start ] && [ "$second" = child-start ] \
  && ok "after= and ready=path enforce dependency order" \
  || bad "after= and ready=path enforce dependency order ($first,$second)"
grep -q '^dep state=running ' run/husk/init.status 2>/dev/null \
  && grep -q '^after state=running ' run/husk/init.status 2>/dev/null \
  && ok "both dependency services are running" || bad "both dependency services are running"
[ -s var/log/husk/noisy.log.1 ] && ok "log rotation creates .log.1 at the spawn limit" \
                                || bad "log rotation creates .log.1 at the spawn limit"
stop_init || bad "scenario B supervisor stops on SIGTERM"

# ------------------------------------------------------------- scenario C
# Readiness timeout, restart budget, and path health failure.
clean_state
printf '%s\n' '#!/bin/sh' 'while :; do sleep 1; done' > tmp/never.sh
printf '%s\n' '#!/bin/sh' 'echo ready > /tmp/health.ready' ': > /tmp/health.alive' 'sleep 2' 'rm -f /tmp/health.alive' 'while :; do sleep 1; done' > tmp/health.sh
chmod 755 tmp/never.sh tmp/health.sh
echo 'never  always ready=path:/tmp/never.ready ready_timeout=1 restart_limit=1 /usr/bin/bash /tmp/never.sh' > etc/husk/services.conf
echo 'health always ready=path:/tmp/health.ready health=path:/tmp/health.alive health_timeout=1 stop_timeout=2 /usr/bin/bash /tmp/health.sh' >> etc/husk/services.conf
start_init
sleep 8
grep -q 'ready timeout for never' tmp/init.out 2>/dev/null \
  && ok "ready_timeout kills a service that never becomes ready" \
  || bad "ready_timeout kills a service that never becomes ready"
grep -q 'restart limit reached' tmp/init.out 2>/dev/null \
  && ok "restart_limit stops a crash-looping service" \
  || bad "restart_limit stops a crash-looping service"
grep -q '^never state=failed ' run/husk/init.status 2>/dev/null \
  && ok "status snapshot marks exhausted service failed" \
  || bad "status snapshot marks exhausted service failed"
grep -q 'unhealthy health' tmp/init.out 2>/dev/null \
  && ok "health path disappearance triggers a service failure" \
  || bad "health path disappearance triggers a service failure"
stop_init || bad "scenario C supervisor stops on SIGTERM"
[ ! -f run/husk/init.pid ] && ok "second scenario pidfile removed" || bad "second scenario pidfile removed"
z=$(ps -A -o STAT,NAME | awk '$1 ~ /^Z/ && $2 ~ /husk-init|bash/ {print}' | wc -l)
[ "$z" -eq 0 ] && ok "no zombies after timeout/health scenarios" || bad "$z zombies after timeout/health scenarios"

echo "PASS=$P FAIL=$F"
[ "$F" -eq 0 ]
