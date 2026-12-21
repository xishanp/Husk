#!/bin/sh
# Guest-side installer for husk-init, the session service supervisor.
#
# Run inside the guest after the static binary has been copied to
# /usr/bin/husk-init (build it with tools/guest-config/build-init.sh). It only
# creates the directories the supervisor needs and a commented template config;
# an existing /etc/husk/services.conf is never touched.
set -e
BIN=/usr/bin/husk-init
[ -x "$BIN" ] || { echo "install-init: $BIN missing or not executable"; exit 1; }
mkdir -p /etc/husk /var/log/husk /run/husk
chmod 755 /var/log/husk /run/husk
if [ ! -f /etc/husk/services.conf ]; then
    cat > /etc/husk/services.conf <<'CONF'
# Husk session services. One service per line:
#   NAME POLICY [OPTIONS...] /guest/program [args...]
#
# POLICY: always | on-failure | once
# OPTIONS:
#   after=a,b              start after those services are ready/terminal
#   ready=path:/run/...    become Running when this guest path exists
#   ready_timeout=15       seconds before an unready service is restarted
#   health=path:/run/...   mark unhealthy when this path disappears
#   health_timeout=3       seconds a missing health path is tolerated
#   stop_timeout=5         seconds after SIGTERM before SIGKILL
#   restart_limit=0        max restarts per window; 0 means unlimited
#   restart_window=60      restart-limit window in seconds
#   log_max=0              rotate <name>.log to .log.1 at spawn when >= bytes
#
# Arguments are split on whitespace; there is no shell quoting. Put complicated
# commands in a guest script and start that script instead.
#
# Example:
# sysbus  always  ready=path:/run/dbus/system_bus_socket /usr/bin/dbus-daemon --nofork
CONF
    echo "install-init: wrote a template /etc/husk/services.conf"
fi
echo "install-init: ok ($BIN, $(wc -c < "$BIN") bytes)"
