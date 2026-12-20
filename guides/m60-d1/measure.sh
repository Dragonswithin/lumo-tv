#!/bin/sh
# Read-only, one minute on the active input. Exact M60-D1 build reports 100 ticks/sec.
set -eu
PATH=/bin:/system/bin:/sbin
export PATH LD_LIBRARY_PATH=/system/lib
p=
for entry in /proc/[0-9]*/comm; do
    read name 2>/dev/null < "$entry" || continue
    test "$name" = storaged || continue
    candidate=${entry%/comm}
    test "$(readlink "$candidate/exe")" = /system/bin/vizios/storaged || continue
    test -z "$p" || { echo 'Multiple storage processes. Close apps and retry on HDMI.'; exit 1; }
    p=$candidate
done
test -n "$p" || { echo 'No running storage service at the expected path.'; exit 1; }
sha1sum "$p/exe"
snapshot(){
    read up rest < /proc/uptime
    read pid name state ppid a b c d e f g h i user sys j k l m n o born rest < "$p/stat"
    read cpu u nice kernel idle io irq sirq steal rest < /proc/stat
    secs=${up%.*}
    since=$((secs*100 + 1${up#*.} - 100))
    process=$((user+sys))
    ticks=$((u+nice+kernel+idle+io+irq+sirq+steal))
    unused=$((idle+io))
}
snapshot
start=$since
birth=$born
before=$process
total=$ticks
quiet=$unused
echo 'Sampling for 60 seconds. Leave the TV on the same input.'
sleep 60
snapshot
test "$birth" = "$born" && test "$since" -gt "$start" && test "$ticks" -gt "$total" || exit 1
# Keep the products within the 32-bit signed range for this 60-second check.
one=$((((process-before)*100000+(since-start)/2)/(since-start)))
all=$((((ticks-total-unused+quiet)*10000+(ticks-total)/2)/(ticks-total)))
printf 'Storage %d.%03d%% of one core. Whole TV %d.%02d%% of all four cores.\n' "$((one/1000))" "$((one%1000))" "$((all/100))" "$((all%100))"
