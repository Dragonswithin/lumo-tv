#!/bin/sh
# Read-only check on the M60-D1. Keep the same input for one minute.
set -eu
export PATH=/bin:/system/bin:/sbin LD_LIBRARY_PATH=/system/lib
pid=$(pidof manage)
case "$pid" in
    ''|*[!0-9]*) echo 'Expected exactly one SmartCast manager.'; exit 1 ;;
esac
p=/proc/$pid
test "$(readlink "$p/exe")" = /system/bin/scpl/bin/manage
sha1sum "$p/exe"

snapshot() {
    read -r up rest < /proc/uptime
    read -r cpu u nice kernel idle io irq sirq steal rest < /proc/stat
    read -r num name state parent a b c d e f g h i user sys j k l m n o born rest < "$p/stat"
    test "$name" = '(manage)' && test "$num" = "$pid" || exit 1
    # Uptime has two decimal places. Avoid treating 08 and 09 as octal.
    now=$((${up%.*} * 100 + 1${up#*.} - 100))
    active=$((user + sys))
    inactive=$((idle + io))
    ticks=$((u + nice + kernel + idle + io + irq + sirq + steal))
}

snapshot
start=$now
birth=$born
before=$active
notbusy=$inactive
total=$ticks
echo "Sampling manager PID $pid for 60 seconds."
sleep 60
snapshot
test "$birth" = "$born" && test "$active" -ge "$before" &&
    test "$now" -gt "$start" && test "$ticks" -gt "$total" || exit 1
used=$((active - before))
elapsed=$((now - start))
capacity=$((ticks - total))
# This release reports 100 process ticks per second. Round to 0.01 percent.
busy=$((capacity - inactive + notbusy))
test "$busy" -ge 0 && test "$busy" -le "$capacity" || exit 1
tv=$(((busy * 10000 + capacity / 2) / capacity))
printf 'Whole TV busy (idle and I/O wait excluded) = %d.%02d%%.\n' "$((tv / 100))" "$((tv % 100))"
one=$(((used * 10000 + elapsed / 2) / elapsed))
all=$(((used * 10000 + capacity / 2) / capacity))
printf 'SmartCast used %d.%02d%% of TV CPU, equivalent to %d.%02d%% of one core.\n' \
    "$((all / 100))" "$((all % 100))" "$((one / 100))" "$((one % 100))"
