#!/bin/sh
# Run on the TV. Keep the private preference file and the reply on the TV.
set -eu
export PATH=/bin:/sbin:/system/bin LD_LIBRARY_PATH=/system/lib
test "$#" = 1 || exit 64
test "$(sha1sum /system/chrome/process.json | cut -d' ' -f1)" = 110591060312e6845facb14bffb9f7fa9a9d89a8
test "$(sha1sum /system/chrome/crash_uploader | cut -d' ' -f1)" = c7bf11654311007dd42c30f9853ce7e8661df0cc
cast_stats(){
    value=$(/bin/curl -q -fsS --noproxy '*' --max-time 5 'http://127.0.0.1:8008/setup/eureka_info?params=opt_in.stats')
    printf '%s\n' "$value" | grep -oE '"(stats|opt_in[.]stats)"[[:space:]]*:[[:space:]]*(true|false)' | cut -d: -f2 | tr -d ' '
}
current=$(cast_stats)
case "$current" in
    true|false) echo "Cast usage and crash reporting opt-in = $current";;
    *) echo "Could not verify the current value."; exit 1;;
esac
case "$1" in
    show) exit 0;;
    verify) expected=false;;
    off) expected=false;;
    restore-on)
        expected=true
        if test "$current" = true; then exit 0; fi
        queue=/data/chrome/minidumps/lockfile
        test -f "$queue" && test ! -L "$queue" && test ! -s "$queue" || {
            echo "Cannot verify an empty queue. No change."; exit 1
        }
        ;;
    *) exit 64;;
esac
if test "$1" != verify && test "$current" != "$expected"; then
    code=$(/bin/curl -q -sS --noproxy '*' --max-time 8 -o /dev/null -w '%{http_code}' \
        -H 'Content-Type: application/json' --data-binary "{\"opt_in\":{\"stats\":$expected}}" \
        'http://127.0.0.1:8008/setup/set_eureka_info')
    test "$code" = 200
    sleep 3
fi
test "$(cast_stats)" = "$expected"
grep -qE '"stats"[[:space:]]*:[[:space:]]*'"$expected" /data/chrome/.eureka.conf
echo "Active and saved opt-in verified as $expected."
