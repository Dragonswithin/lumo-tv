#!/bin/sh
# Common TV-side checks for the eight targets and their dependencies.
# Exit explicitly on a bad record. On this ash, a failing return can interrupt the exit trap.
set -eu
export PATH=/bin:/system/bin:/sbin LD_LIBRARY_PATH=/system/lib
umask 077
S=/dev/block/platform/sigma-sdhci.0/by-name/system
R=/system/.m60-acr
ro(){ grep -q "^$S /system ext4 ro," /proc/mounts; }
rw(){ grep -q "^$S /system ext4 rw," /proc/mounts; }
absent(){ test ! -e "$1" && test ! -L "$1"; }
reg(){
 test -f "$1" && test ! -L "$1" &&
 test "$(stat -c '%a %u %g %h %s' "$1")" = "$3 0 0 1 $4" &&
 test "$(sha1sum "$1" | cut -d' ' -f1)" = "$2" || {
  echo "Unexpected file $1"; exit 1
 }
}
quiet(){
 if grep -hE '^(inscape_acr|start_monitor_a|acrctl)$' /proc/[0-9]*/comm 2>/dev/null; then
  echo "ACR is running."; exit 1
 fi
 if grep -qE '/system/bin/acr/(inscape_acr|acrctl)$' /proc/[0-9]*/maps 2>/dev/null; then
  echo "ACR executable in use."; exit 1
 fi
}
services(){
 for name in manage 'sysapp MainThre' amapp plfApp storaged vshk airplay amazonHawaiiSer; do
  path=$(grep -lx "$name" /proc/[0-9]*/comm 2>/dev/null || :)
  test -f "$path" || { echo "Check $name" >&2; exit 1; }
  # After the process name in parentheses, start time is the 20th field.
  born=$(cut -d')' -f2 "$(dirname "$path")/stat" | cut -d' ' -f21)
  case "$born" in ''|*[!0-9]*) exit 1;; esac
  echo "$path $born"
 done
}
verify_pair(){
 monitor=$(cat /var/run/monitoracr.pid)
 worker=$(cat /var/run/inscape_acr.pid)
 for id in "$monitor" "$worker"; do
  case "$id" in ''|*[!0-9]*) exit 1;; esac
  test "$id" -gt 1
 done
 test "$(cat "/proc/$monitor/comm")" = start_monitor_a
 test "$(cat "/proc/$worker/comm")" = inscape_acr
 test "$(readlink "/proc/$worker/exe")" = /system/bin/acr/inscape_acr
 tr '\000' '\n' < "/proc/$monitor/cmdline" | grep -qx /system/bin/start_monitor_acr.sh
}
stop_pair(){
 verify_pair
 old_worker=$worker
 old_start=$(cut -d' ' -f22 "/proc/$worker/stat")
 kill -15 "$monitor"
 for n in 1 2 3 4 5 6 7 8 9 10; do
  test -d "/proc/$monitor" || break
  sleep 1
 done
 test ! -d "/proc/$monitor"
 if test -d "/proc/$old_worker"; then
  test "$(cat "/proc/$old_worker/comm")" = inscape_acr
  test "$(readlink "/proc/$old_worker/exe")" = /system/bin/acr/inscape_acr
  test "$(cut -d' ' -f22 "/proc/$old_worker/stat")" = "$old_start"
  kill -15 "$old_worker"
 fi
 sleep 3
 quiet
}
ro
absent "$R" || exit 61
for path in /system /system/bin /system/bin/vzservices /system/bin/vzservices/bin /system/bin/acr /system/misc; do
 test ! -L "$path"
 test "$(stat -c '%F %a %u %g' "$path")" = 'directory 755 0 0'
done
if grep -q ' /system/bin/acr' /proc/mounts; then echo "ACR mounted."; exit 62; fi
for f in /tmp/retry_acr_times /tmp/start_acr /tmp/stop_acr /data/apps/acr /data/Demo/apps/acr.sx7.img /data/Demo/apps/acr.sx7.img.ver; do
 absent "$f" || { echo "Unexpected path $f"; exit 63; }
done
before=$(services)
