#!/bin/sh
set -eu
umask 077
PATH=/bin:/system/bin:/sbin
export PATH
export LD_LIBRARY_PATH=/system/lib
S=/dev/block/platform/sigma-sdhci.0/by-name/system
F=/system/bin/StartS3LoggingClient.sh
T=/system/bin/.m60-logger.tmp
B=/system/bin/.m60-logger.bak
ro(){ grep -q "^$S /system ext4 ro," /proc/mounts; }
rw(){ grep -q "^$S /system ext4 rw," /proc/mounts; }
absent(){ test ! -e "$1" && test ! -L "$1"; }
matches(){
 test -f "$1" && test ! -L "$1" &&
 test "$(stat -c '%a %u %g %h %s' "$1")" = "755 0 0 1 $2" && test "$(sha1sum "$1" | cut -d' ' -f1)" = "$3"
}
check(){
 ro
 for p in /system /system/bin /system/bin/logger; do
  test ! -L "$p"
  test "$(stat -c '%F %a %u %g' "$p")" = 'directory 755 0 0'
 done
 absent "$T" || exit 71
 absent "$B" || exit 72
 test "$(readlink /bin/stop)" = toolbox
 test "$(readlink /bin/start)" = toolbox
 test "$(sha1sum /init | cut -d' ' -f1)" = 3bb944eec88a9627691d156cba1c27327afd921c
 test "$(sha1sum /init.rc | cut -d' ' -f1)" = 1ee218322fd99ee2dbfd1909a39c9ee87c8ea4de
 test "$(sha1sum /system/bin/toolbox | cut -d' ' -f1)" = aa8e52b761e1e9f55f8f4d2585b3252d542288c4
 test "$(sha1sum /system/bin/ash | cut -d' ' -f1)" = 202956c9e25bf83dc23860c6603f203fdb638346
 test "$(sha1sum /system/bin/logger/S3LoggingClient | cut -d' ' -f1)" = 81858fc73cf94f66f6c09c6437221aa0dbf70444
 if grep -h -E '^(S3LoggingClient|StartS3LoggingC)$' /proc/[0-9]*/comm 2>/dev/null; then echo "Service active"; exit 73; fi
 grep -h -E '^logdwrapper$' /proc/[0-9]*/comm 2>/dev/null |grep -q '^logdwrapper$'
}
test "$#" = 1 || exit 64
case "$1" in
 check|install) prior="153 d49490d11f47a5fc167e184ab77788cb31fd9ede"; next="178 c04a25afa814161aa16f080107bcc45d41177d9a";;
 verify|restore) prior="178 c04a25afa814161aa16f080107bcc45d41177d9a"; next="153 d49490d11f47a5fc167e184ab77788cb31fd9ede";;
 *) exit 64;;
esac
check
# Each pinned pair is byte length followed by SHA-1.
matches "$F" $prior
case "$1" in
 check|verify)
  echo "Launcher verified, remote service absent, local log service active, system read-only."
  exit 0;;
esac
made=0
committing=0
finish(){
 rc=$?
 trap - 0 1 2 15
 set +e
 if rw; then
  if test "$committing" = 1; then
   if matches "$B" $prior && mv "$B" "$F" && matches "$F" $prior; then echo "Restored previous file."; else made=0; rc=79; fi
  fi
  if test "$made" = 1; then
   /bin/rm -f "$T" "$B" || rc=74
  fi
  /bin/sync
  /bin/mount -o remount,ro -t ext4 "$S" /system || rc=75
 fi
 ro || exit 76
 echo "System is read-only."
 exit "$rc"
}
trap finish 0
trap 'exit 77' 1 2 15
/bin/mount -o remount,rw -t ext4 "$S" /system
rw
absent "$T" || exit 81
absent "$B" || exit 82
made=1
(set -C; cat "$F" > "$B")
chmod 755 "$B"
matches "$B" $prior
(set -C; cat > "$T")
chmod 755 "$T"
matches "$T" $next
/bin/sh -n "$T"
matches "$F" $prior
/bin/sync
committing=1
mv "$T" "$F"
matches "$F" $next
/bin/sync
committing=0
echo "Launcher verified."
