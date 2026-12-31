#!/bin/sh
t0=$(date +%s%N)
apt-get update >/dev/null 2>&1
rc=$?
t1=$(date +%s%N)
echo "apt_update_hot	$(( (t1 - t0) / 1000000 ))"
echo "apt_update_rc	$rc"
