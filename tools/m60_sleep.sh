#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
# Optional read-only M60-D1 observation. No service changes or files written.
set -eu
export PATH=/system/bin:/bin LD_LIBRARY_PATH=/system/lib
stop() { echo "Incomplete sample. $1" >&2; exit 1; }

seen=' '
distinct=0
present=0
for sample in 0 1 2 3 4 5; do
    case "$sample" in 0) ;; *) /system/bin/toybox sleep 3 ;; esac
    read -r up rest < /proc/uptime
    # This firmware reports two decimal places. Prefix the fraction to
    # keep values such as 08 and 09 out of shell octal parsing.
    now=$((${up%.*} * 100 + 1${up#*.} - 100))
    read -r label u n k idle io irq soft steal rest < /proc/stat
    case "$label" in cpu) ;; *) stop "Missing aggregate CPU counters." ;; esac
    total=$((u + n + k + idle + io + irq + soft + steal))
    parent=
    service=
    sleeps=
    for entry in /proc/[0-9]*/stat; do
        # Match only these three single-word comm fields. A disappearing PID
        # may be unrelated. Require the full launcher/daemon pair below.
        read -r pid comm state ppid a b c d e f g h i user sys child_user child_sys j k l m born rest \
            2>/dev/null < "$entry" || continue
        case "$comm" in
            '(storaged-launch)')
                case "$parent" in '') ;; *) stop "More than one launcher." ;; esac
                case "$state" in Z|X|x|T|t) stop "Launcher stopped.";; esac
                parent=$pid
                supervisor="$pid/$ppid/$born"
                own=$((user + sys))
                children=$((child_user + child_sys))
                ;;
            '(storaged)')
                case "$service" in '') ;; *) stop "More than one storage daemon." ;; esac
                case "$state" in Z|X|x|T|t) stop "Storage daemon stopped.";; esac
                owner=$ppid
                service="$pid/$ppid/$born"
                ;;
            '(sleep)') sleeps="$sleeps $ppid/$pid/$born" ;;
        esac
    done
    case "$parent:$service" in :*|*:) stop "Missing launcher or daemon." ;; esac
    case "$parent" in "$owner") ;; *) stop "Unexpected storage parent." ;; esac
    case "$sample" in
        0)
            initial="$supervisor $service"
            start=$now
            ticks=$total
            first_own=$own
            first_children=$children
            ;;
    esac
    case "$initial" in
        "$supervisor $service") ;;
        *) stop "A service changed during the sample." ;;
    esac
    case $((own < first_own || children < first_children)) in
        1) stop "CPU counters went backwards." ;;
    esac
    found=0
    for child in $sleeps; do
        case "${child%%/*}" in "$parent") ;; *) continue ;; esac
        found=1
        case "$seen" in
            *" $child "*) ;;
            *) seen="$seen$child "; distinct=$((distinct + 1)) ;;
        esac
    done
    present=$((present + found))
done
case $((total <= ticks || now <= start)) in
    1) stop "Time or CPU counters did not advance." ;;
esac
echo "One launcher with one stable storage daemon in all six readings."
echo "Elapsed hundredths of a second  $((now - start))"
echo "Readings with sleep processes    $present / 6"
echo "Distinct launcher sleep children $distinct"
echo "Launcher CPU ticks               $((own - first_own))"
echo "Exited child CPU ticks           $((children - first_children))"
echo "Total CPU ticks on four cores    $((total - ticks))"
