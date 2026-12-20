#!/bin/sh
set -eu
umask 077
export PATH=/bin:/system/bin:/sbin
export LD_LIBRARY_PATH=/system/lib
S=/dev/block/platform/sigma-sdhci.0/by-name/system
F=/system/bin/scpl/bin/manage
B=/system/.m60-prior
T=/system/.m60-stage
base=0d2b0dc240ba2d1e8930ecc9f8be52bebbe63bfd
cloud=9d673a710f62f61d127719debd3bc08d58534ad9
both=10f8135ad2c10873f1f8a9b1da71db41a7da3ae8
test "$#" = 2 || exit 64
case "$1" in
 cloud) OLD=$base; NEW=$cloud;;
 websocket) OLD=$cloud; NEW=$both;;
 undo-websocket) OLD=$both; NEW=$cloud;;
 undo-cloud) OLD=$cloud; NEW=$base;;
 *) exit 64;;
esac
action=$2
ro(){ grep -q "^$S /system ext4 ro," /proc/mounts; }
rw(){ grep -q "^$S /system ext4 rw," /proc/mounts; }
absent(){ test ! -e "$1" && test ! -L "$1"; }
same(){ test "$(sha1sum "$1" | cut -d' ' -f1)" = "$2"; }
valid(){
 test -f "$1" && test ! -L "$1" &&
 test "$(stat -c '%a %u %g %h %s' "$1")" = "755 0 0 $3 18657992" &&
 same "$1" "$2"
}
host(){
 ro
 for p in /system /system/bin /system/bin/scpl /system/bin/scpl/bin; do
  test ! -L "$p"
  test "$(stat -c '%F %a %u %g' "$p")" = 'directory 755 0 0'
 done
 same /init 3bb944eec88a9627691d156cba1c27327afd921c
 same /init.rc 1ee218322fd99ee2dbfd1909a39c9ee87c8ea4de
 same /system/bin/toolbox aa8e52b761e1e9f55f8f4d2585b3252d542288c4
 same /system/bin/ash 202956c9e25bf83dc23860c6603f203fdb638346
 same /system/bin/scpl/init_scpl.sh 6c718c0ded82c7cef594068176e718b1b2d7f712
 same /system/bin/scpl/lighttpd/lighttpd.conf f52e34c93e2231f63178648d8595d468154a7f79
 test -x /bin/ln
 absent "$T" || exit 65
}
running(){
 p=$(pidof manage)
 case "$p" in ''|*[!0-9]*) exit 66;; esac
 same "/proc/$p/exe" "$1"
 inode=$(stat -c '%i' "$2")
 case "$inode" in ''|*[!0-9]*) exit 64;; esac
 grep -Eq " $inode  */system/(bin/scpl/bin/)?manage( [(]deleted[)])?$" "/proc/$p/maps"
 echo "Running manager PID $p"
}
room(){
 set -- $(df -k /system | tail -n1)
 test "$6" = /system
 test "$4" -gt 35000
}
host
case "$action" in
 check|install)
  absent "$B" || exit 67
  valid "$F" "$OLD" 1
  room
  running "$OLD" "$F"
  if test "$action" = check; then echo "Ready for $1."; exit 0; fi
  ;;
 pending|cancel|loaded|finish)
  valid "$F" "$NEW" 1
  valid "$B" "$OLD" 1
  case "$action" in
   pending|cancel) running "$OLD" "$B";;
   loaded|finish) running "$NEW" "$F";;
  esac
  case "$action" in
   pending) echo "Previous manager running. New file pending reboot."; exit 0;;
   loaded) echo "New manager running. Previous copy retained."; exit 0;;
  esac
  ;;
 verified)
  absent "$B" || exit 68
  valid "$F" "$NEW" 1
  running "$NEW" "$F"
  echo "New manager verified. System is read-only."
  exit 0
  ;;
 *) exit 64;;
esac
linked=0
staged=0
committing=0
finish(){
 rc=$?
 trap - 0 1 2 15
 set +e
 if rw; then
  if test "$committing" = 1; then
   if valid "$B" "$OLD" 1 && mv "$B" "$F" && valid "$F" "$OLD" 1; then
    echo "Restored previous file."
   elif ! valid "$F" "$OLD" 2; then
    echo "Retained prior file for recovery."
    linked=0
    rc=80
   fi
  fi
  if test "$linked" = 1 && ! absent "$B"; then
   if valid "$F" "$OLD" 2 && test "$(stat -c '%i' "$B")" = "$(stat -c '%i' "$F")"; then
    /bin/rm "$B" || rc=81
   else rc=82
   fi
  fi
  if test "$staged" = 1 && ! absent "$T"; then /bin/rm "$T" || rc=83; fi
  /bin/sync
  /bin/mount -o remount,ro -t ext4 "$S" /system || rc=84
 fi
 ro || exit 85
 echo "System is read-only."
 exit "$rc"
}
trap finish 0
trap 'exit 86' 1 2 15
/bin/mount -o remount,rw -t ext4 "$S" /system
rw
absent "$T" || exit 87
case "$action" in
 finish|cancel)
  valid "$F" "$NEW" 1
  valid "$B" "$OLD" 1
  if test "$action" = finish; then
   running "$NEW" "$F"
   /bin/rm "$B"
   echo "Released the inactive prior copy."
  else
   running "$OLD" "$B"
   mv "$B" "$F"
   valid "$F" "$OLD" 1
   running "$OLD" "$F"
   echo "Restored prior manager before reboot."
  fi
  absent "$B" || exit 89
  exit 0
  ;;
esac
absent "$B" || exit 88
staged=1
(set -C; cat > "$T")
chmod 755 "$T"
valid "$T" "$NEW" 1
valid "$F" "$OLD" 1
running "$OLD" "$F"
linked=1
/bin/ln "$F" "$B"
valid "$B" "$OLD" 2
valid "$F" "$OLD" 2
/bin/sync
committing=1
mv "$T" "$F"
valid "$F" "$NEW" 1
valid "$B" "$OLD" 1
/bin/sync
committing=0
linked=0
echo "Staged file verified and renamed. Prior executable retained until verification."
