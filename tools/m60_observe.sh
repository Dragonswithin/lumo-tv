#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
# Aggregate a short, read-only sample on the existing group 215 shell.
# No key injection, process control, files, logs or network operations.
set -eu
export PATH=/system/bin:/bin LD_LIBRARY_PATH=/system/lib
fail() { echo "Incomplete sample. $1" >&2; exit 1; }

# Remove the whole parenthesized name before indexing Linux proc stat.
# The process name itself has a space and another task might contain ')'.
task_stat() {
    IFS= read -r line 2>/dev/null < "$1" || return 1
    pid=${line%% *}
    comm=${line#*(}
    comm=${comm%)*}
    numbers=${line##*) }
    set -f
    set -- $numbers
    set +f
    case $(($# >= 20)) in 0) return 1 ;; esac
    case "$pid$2${12}${13}${20}" in ''|*[!0-9]*) return 1 ;; esac
    parent=$2
    key="$pid/${20}"
    cpu=$((${12} + ${13}))
    state=$1
}

find_app() {
    app=
    for f in /proc/[0-9]*/stat; do
        task_stat "$f" || continue
        case "$comm" in
            'sysapp MainThre')
                case "$app" in '') ;; *) fail "Duplicate interface." ;; esac
                app=$pid
                app_id=$key
                ;;
        esac
    done
    case "$app" in '') fail "Missing interface." ;; esac
}

thread() {
    task_stat "$1/stat" || fail "Thread disappeared."
    case "$comm" in "$2") ;; *) fail "Thread changed." ;; esac
    case "$state" in X|x|Z|T|t) fail "Thread stopped." ;; esac
    id=$key
    ticks=$cpu
    # ARM ash exits the shell on a missing loop redirection. A simple
    # read can report a missing thread before the loop.
    read -r header 2>/dev/null < "$1/status" || fail "Thread status unavailable."
    switches=
    while read -r name value rest; do
        case "$name" in voluntary_ctxt_switches:) switches=$value; break ;; esac
    done 2>/dev/null < "$1/status" || fail "Thread status unavailable."
    case "$switches" in ''|*[!0-9]*) fail "Missing switch count." ;; esac
    task_stat "$1/stat" || fail "Thread left during sample."
    case "$comm/$key" in "$2/$id") ;; *) fail "Thread changed during sample." ;; esac
}

snapshot() {
    find_app
    bg=
    ui=
    for f in /proc/"$app"/task/[0-9]*/stat; do
        task_stat "$f" || continue
        case "$comm" in
            APPBGThread)
                case "$bg" in '') ;; *) fail "Duplicate background thread." ;; esac
                bg=${f%/stat} ;;
            UIUpdateThread)
                case "$ui" in '') ;; *) fail "Duplicate UI thread." ;; esac
                ui=${f%/stat} ;;
        esac
    done
    case "$bg:$ui" in :*|*:) fail "Missing interface thread." ;; esac
    read -r up rest < /proc/uptime
    case "$up" in *.[0-9][0-9]) ;; *) fail "Unexpected uptime." ;; esac
    stamp=$((${up%.*} * 100 + 1${up#*.} - 100))
    read -r label u n k idle io irq soft steal rest < /proc/stat
    case "$label" in cpu) ;; *) fail "Missing system CPU totals." ;; esac
    total=$((u + n + k + idle + io + irq + soft + steal))
    thread "$bg" APPBGThread
    identity="$app_id/$id"
    bgt=$ticks
    bgv=$switches
    thread "$ui" UIUpdateThread
    identity="$identity/$id"
    uit=$ticks
    uiv=$switches
    task_stat "/proc/$app/stat" || fail "Interface disappeared."
    case "$key" in "$app_id") ;; *) fail "Interface restarted." ;; esac
}

ancestor() {
    expected=$parent
    task_stat "/proc/$expected/stat" || fail "Parent unavailable."
    case "$pid" in "$expected") ;; *) fail "Unexpected parent." ;; esac
    case "$state" in X|x|Z|T|t) fail "Parent stopped." ;; esac
}

services() {
    managers=0 servers=0 init_records=0 wrapper_records=0
    diagnostics=0 provisioning=0 helper=0 serial=0
    storage=0 launchers=0 browser=0 cast=0
    core=
    optional=
    optional_ticks=0
    for f in /proc/[0-9]*/stat; do
        task_stat "$f" || continue
        case "$state:$comm" in
            Z:init_scpl.sh)
                ancestor
                case "$comm" in logwrapper) init_records=$((init_records+1)) ;; esac
                continue ;;
            Z:logwrapper)
                ancestor
                case "$comm" in amapp) wrapper_records=$((wrapper_records+1)) ;; esac
                continue ;;
            Z:*|X:*|x:*|T:*|t:*) continue ;;
        esac
        case "$comm" in
            manage)
                managers=$((managers+1))
                core="$core $key"
                ancestor
                case "$comm" in logwrapper) ;; *) fail "Manager wrapper missing." ;; esac
                core="$core $key"
                ancestor
                case "$comm" in lighttpd) ;; *) fail "Manager server missing." ;; esac
                core="$core $key"
                ancestor
                case "$comm" in init|logwrapper) owner=$comm ;; *) fail "Unknown supervisor." ;; esac
                core="$core $key" ;;
            lighttpd) servers=$((servers+1)); core="$core $key" ;;
            storaged-launch) launchers=$((launchers+1)); launcher=$pid; core="$core $key" ;;
            storaged) storage=$((storage+1)); service_owner=$parent; core="$core $key" ;;
            conjure) browser=$((browser+1)) ;;
            cast_shell) cast=$((cast+1)) ;;
            iperf|StartCirrent.sh|amazonHawaiiSer|RS232Server)
                case "$comm" in
                    iperf) diagnostics=$((diagnostics+1)) ;;
                    StartCirrent.sh) provisioning=$((provisioning+1)) ;;
                    amazonHawaiiSer) helper=$((helper+1)) ;;
                    RS232Server) serial=$((serial+1)) ;;
                esac
                optional="$optional $comm/$key"
                optional_ticks=$((optional_ticks+cpu)) ;;
        esac
    done
    case "$managers/$servers/$storage/$launchers" in
        1/2/1/1) ;; *) fail "Expected one manager, two servers and one storage pair." ;;
    esac
    case "$service_owner" in "$launcher") ;; *) fail "Storage parent mismatch." ;; esac
}

service_check() {
    services
    start_core=$core
    start_optional=$optional
    first_ticks=$optional_ticks
    first_exits="$init_records/$wrapper_records"
    /system/bin/toybox sleep 5
    services
    case "$core" in "$start_core") ;; *) fail "Core service identity changed." ;; esac
    case "$optional" in "$start_optional") ;; *) fail "Optional service identity changed." ;; esac
    case "$init_records/$wrapper_records" in "$first_exits") ;; *) fail "Exit records changed." ;; esac
    case $((optional_ticks < first_ticks)) in 1) fail "Optional counters decreased." ;; esac
    echo "Stable manager and two servers. Manager server parent $owner."
    echo "Exited startup shell $init_records. Exited wrapper under app manager $wrapper_records."
    echo "One stable storage pair. Browser processes $browser. Cast shell processes $cast."
    echo "Diagnostics $diagnostics. Provisioning launcher $provisioning. Amazon helper $helper. Serial $serial."
    echo "Combined CPU ticks of those optional processes $((optional_ticks-first_ticks))."
}

case "$#/${1-}" in
    1/services) service_check; exit 0 ;;
    1/ui) ;;
    *) fail "Choose ui or services." ;;
esac
echo 'window,centiseconds,total_ticks,background_ticks,background_switches,ui_ticks,ui_switches'
for i in 0 1 2 3; do
    case "$i" in 0) ;; *) /system/bin/toybox sleep 5 ;; esac
    snapshot
    case "$i" in
        0) original=$identity ;;
        *)
            case "$identity" in "$original") ;; *) fail "Task identity changed." ;; esac
            case $((total <= first || stamp <= t || bgt < b0 || bgv < b1 || uit < u0 || uiv < u1)) in
                1) fail "Invalid counters." ;;
            esac
            echo "$i,$((stamp - t)),$((total - first)),$((bgt - b0)),$((bgv - b1)),$((uit - u0)),$((uiv - u1))"
            ;;
    esac
    t=$stamp
    first=$total
    b0=$bgt
    b1=$bgv
    u0=$uit
    u1=$uiv
done
