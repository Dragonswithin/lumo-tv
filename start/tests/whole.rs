// SPDX-License-Identifier: GPL-2.0-or-later
//! The whole program with real mounts, on this computer.
//!
//! `unshare` gives each test a small world in which it is root and has mounts of its own. A
//! folder in it stands for the TV: `system` is a file system of its own that is read-only, as on
//! the TV, and `data` has Lumo's folder. The world ends with the test, and nothing outside
//! notices it.
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// A TV with the original system, and Lumo's folder beside it. `$start` is the program and
/// `$tv` the folder.
const BEGIN: &str = r##"
set -eu; umask 022
tv=$(mktemp -d); start="$1 root=$tv"
mkdir -p "$tv/system" "$tv/dev" "$tv/tmp" "$tv/proc" "$tv/data/lumo-system/tree/bin" "$tv/data/lumo-system/tree/original"
echo '0x68 ' > "$tv/tmp/boardid"; echo '0x27 ' > "$tv/tmp/panelid"
echo 'Linux version 3.10.0 #1 SMP Mon Dec 7 11:31:25 CST 2020' > "$tv/proc/version"
mount -t tmpfs system "$tv/system"
mkdir "$tv/system/bin"
printf '#!/bin/sh\necho reports > /dev/null\n' > "$tv/system/bin/process_coredump.sh"
touch -d 2008-08-01 "$tv/system/bin/process_coredump.sh"
chmod 755 "$tv/system/bin/process_coredump.sh"
echo original > "$tv/system/bin/run_plfapp.sh"
echo lumo > "$tv/data/lumo-system/tree/bin/run_plfapp.sh"
chmod 755 "$tv/system/bin/run_plfapp.sh" "$tv/data/lumo-system/tree/bin/run_plfapp.sh"
change() { mount --options-source disable -o "remount,$1" "$tv/system"; }
change ro
all() { (cd "$tv/system"; find . -type f -exec stat -c '%n %a %u %y' {} + -exec md5sum {} + | sort); }
before=$(all)
runs() { cat "$tv/system/bin/run_plfapp.sh"; }
is() { [ "$1" = "$2" ] || { echo "expected '$2' and got '$1'"; exit 1; }; }
fails() { if "$@" 2> /dev/null; then echo "should have failed: $*"; exit 1; fi; }
"##;

const END: &str = r#"umount -l "$tv/system" "$tv/system" 2> /dev/null || true; rm -r "$tv""#;

fn world(steps: &str) -> Output {
    let program = env!("CARGO_BIN_EXE_lumo-start");
    let script = format!("{BEGIN}\n{steps}\n{END}");
    Command::new("unshare")
        .args([
            "--user",
            "--map-root-user",
            "--mount",
            "bash",
            "-c",
            &script,
        ])
        .args([
            "test",
            program,
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/release.sh"),
        ])
        .stdin(Stdio::null())
        .env("TMPDIR", Path::new(env!("CARGO_TARGET_TMPDIR")))
        .output()
        .unwrap()
}

#[track_caller]
fn passes(steps: &str) {
    let done = world(steps);
    let text = String::from_utf8_lossy(&done.stdout).into_owned();
    let errors = String::from_utf8_lossy(&done.stderr).into_owned();
    assert!(done.status.success(), "{text}{errors}");
}

#[test]
fn without_a_decision_the_original_starts() {
    passes(
        r#"
        $start choose; is "$(runs)" original; is "$(all)" "$before"
        $start install; $start choose; is "$(runs)" original
        $start next original; $start choose; is "$(runs)" original
        is "$($start status | tr '\n' ';')" \
            "runs original;next original;later original;tries 0 of 3;the TV asks yes;version unknown;own login on;keys for the own login 0;new version no;former version no;"
        "#,
    );
}

#[test]
fn lumo_lies_over_the_original_and_changes_nothing_of_it() {
    passes(
        r#"
        $start next lumo original; $start choose
        is "$(runs)" lumo; is "$(cat "$tv/system/original/bin/run_plfapp.sh")" original
        is "$($start status | head -3 | tr '\n' ';')" "runs lumo;next original;later original;"
        fails touch "$tv/system/x"; fails touch "$tv/system/original/x"
        # Whoever deletes Lumo's folder cannot reach the original.
        is "$(ls "$tv/data/lumo-system/tree/original")" ""
        umount -l "$tv/system"; is "$(runs)" original; is "$(all)" "$before"
        # The next start.
        $start choose; is "$(runs)" original
        "#,
    );
}

#[test]
fn a_program_can_run_inside_the_original() {
    passes(
        r#"
        file=$tv/system/bin/run_plfapp.sh
        is "$($start inside cat "$file")" original
        $start next lumo; $start choose; is "$(runs)" lumo
        is "$($start inside cat "$file")" original
        # Also for what this program starts, and only for that.
        is "$($start inside sh -c "sh -c 'cat $file'")" original; is "$(runs)" lumo
        is "$($start inside ls "$tv/system")" bin
        fails $start inside "$tv/nothing"
        "#,
    );
}

#[test]
fn the_question_comes_and_goes_without_a_trace() {
    passes(
        r##"
        script=$tv/system/bin/process_coredump.sh; about() { stat -c '%a %u %g %y' "$script"; }; was=$(about)
        $start install; is "$(tail -n 1 "$script")" \
            "test -x /system/lumo/lumo-start && /system/lumo/lumo-start choose"
        is "$(about)" "$was"; cmp "$1" "$tv/system/lumo/lumo-start"
        fails touch "$tv/system/x"
        one=$(all); $start install; is "$(all)" "$one"
        $start remove; is "$(all)" "$before"; is "$(ls "$tv/system")" bin
        $start remove; is "$(all)" "$before"
        # The installed program can do both, too.
        installed="$tv/system/lumo/lumo-start root=$tv"
        $start install; one=$(all); $installed install; is "$(all)" "$one"
        echo rest > "$tv/dev/lumo-start-remove"; $installed remove; is "$(all)" "$before"
        is "$(ls "$tv/dev")" ""; fails touch "$tv/system/x"
        # From Lumo too, which goes on until the next start.
        for program in "$1" "$tv/system/original/lumo/lumo-start"; do
            $start install; $start next lumo; $start choose; "$program" "root=$tv" remove
            is "$(runs)" lumo; umount -l "$tv/system"; is "$(all)" "$before"
            is "$(ls "$tv/dev")" ""; fails touch "$tv/system/x"
        done
        "##,
    );
}

#[test]
fn only_the_named_keys_can_log_in_and_the_tv_keeps_its_own() {
    passes(
        r##"
        maker="$tv/data/lumo-system/tree/bin/lumo-hostkey"
        printf '#!/bin/sh\n[ "$1" = -y ] && exec grep -q secret "$3"; echo secret $$ > "$4"; echo public > "$4.pub"\n' > "$maker"
        chmod 755 "$maker"
        key='ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB owner@desk'
        allow() { echo "$1" | $start allow; }
        fails allow "$key"
        $start install
        is "$($start status | grep keys)" 'keys for the own login 0'
        is "$(allow "$key")" '1 key can log in'
        cd "$tv/system/lumo/access"
        is "$(stat -c '%a %n' . *)" "$(printf '700 .\n600 authorized_keys\n600 host_key\n644 host_key.pub')"
        is "$(cat authorized_keys)" "$key"
        own=$(cat host_key)
        is "$(ls "$tv/dev")" ''
        fails allow "$key
        nonsense"
        is "$(cat authorized_keys)" "$key"
        is "$(allow 'ssh-rsa AAAAB3 other')" '2 keys can log in'
        is "$(allow "$key")" '2 keys can log in'
        is "$(cat authorized_keys)" "$key
ssh-rsa AAAAB3 other"
        is "$(cat host_key)" "$own"
        fails touch "$tv/system/x"
        is "$($start status | grep keys)" 'keys for the own login 2'
        # A damaged key of the TV would keep everybody out.
        change rw; echo damaged > host_key; change ro
        allow "$key" > /dev/null
        is "$(cut -d' ' -f1 host_key)" secret
        cd /
        $start remove
        is "$(all)" "$before"
        "##,
    );
}

#[test]
fn a_changed_script_is_left_alone() {
    passes(
        r##"
        change rw
        echo "/system/lumo/other" >> "$tv/system/bin/process_coredump.sh"
        change ro; before=$(all)
        fails $start install; fails $start remove; is "$(all)" "$before"
        "##,
    );
}

#[test]
fn another_model_keeps_its_own_system() {
    passes(&format!(
        r##"{VERSIONS}
        panel=$tv/tmp/panelid; is "$(waits)" "no no "
        echo '0x17 ' > "$panel"; fails $start install; is "$(all)" "$before"
        version two > "$tv/two"; fails $start update < "$tv/two"; is "$(waits)" "no no "
        # Also with a card from an M60-D1 in it. That is no failed start of Lumo.
        echo '0x27 ' > "$panel"; $start install; $start next lumo; plan=$(cat "$at/plan")
        echo '0x17 ' > "$panel"; fails $start choose; is "$(runs)" original
        rm "$panel"; fails $start choose; is "$(runs)" original; is "$(cat "$at/plan")" "$plan"
        echo '0x27 ' > "$panel"; built=$(cat "$tv/proc/version"); echo newer > "$tv/proc/version"
        fails $start choose; is "$(runs)" original; echo "$built" > "$tv/proc/version"
        rm "$panel"
        fails $start check
        # The way back is open on every TV.
        $start remove; is "$(all)" "$before"
        echo '0x27 ' > "$panel"; $start choose; is "$(runs)" lumo
        "##
    ));
}

#[test]
fn a_check_changes_nothing() {
    passes(
        r##"
        is "$($start check)" "This TV can have Lumo"; is "$(all)" "$before"
        $start install; $start next lumo; $start choose; is "$($start check)" "This TV can have Lumo"
        is "$(runs)" lumo; umount -l "$tv/system"; $start remove
        change rw; echo "/system/lumo/other" >> "$tv/system/bin/process_coredump.sh"; change ro
        fails $start check
        "##,
    );
}

#[test]
fn a_restart_goes_to_the_system_that_runs() {
    passes(
        r##"
        mkdir "$tv/sbin"; printf '#!/bin/sh\necho "$@" > %s\n' "$tv/orders" > "$tv/sbin/MCUCommand"
        chmod 755 "$tv/sbin/MCUCommand"; $start restart; is "$(cat "$tv/orders")" "0x15 0x05 0x02"
        # Lumo hears it itself. Here nobody listens, and then the controller gets nothing either.
        rm "$tv/orders"; $start next lumo; $start choose; fails $start restart; fails test -e "$tv/orders"
        "##,
    );
}

#[test]
fn a_bad_folder_ends_with_the_original() {
    passes(
        r#"
        tree=$tv/data/lumo-system/tree; plan=$tv/data/lumo-system/plan
        $start next lumo; chmod 777 "$tree/bin"; fails $start choose
        is "$(runs)" original; is "$(all)" "$before"; is "$(cat "$plan")" "lumo 1"
        chmod 755 "$tree/bin"; rm "$tree/bin/run_plfapp.sh"; fails $start choose
        is "$(runs)" original; echo x > "$tree/bin/run_plfapp.sh"; chmod 755 "$tree/bin/run_plfapp.sh"
        # Nobody could remember this start, so it must not happen.
        echo lumo > "$plan"; mkdir "$tv/data/lumo-system/plan.new"; fails $start choose
        is "$(runs)" original; rmdir "$tv/data/lumo-system/plan.new"; $start choose; is "$(runs)" x
        "#,
    );
}

/// Use the production writer and keep the content-derived name.
const VERSIONS: &str = r#"
at=$tv/data/lumo-system
fixture=$2
version() {
    rm -rf "$tv/made"; mkdir "$tv/made"
    bash "$fixture" "$tv/made" "$1"
}
restart() { if [ -d "$tv/system/original" ]; then umount -l "$tv/system"; fi; $start choose; runs; }
named() { $start status | grep '^version'; }
waits() { $start status | tail -2 | cut -d ' ' -f 3 | tr '\n' ' '; }
"#;

#[test]
fn an_update_takes_over_at_the_next_start_and_goes_if_it_fails() {
    passes(&format!(
        r#"{VERSIONS}
        $start next lumo; is "$(restart)" lumo; is "$(waits)" "no no "
        version two | $start update; is "$(runs)" lumo; is "$(waits)" "yes no "
        is "$(named)" "version unknown"
        is "$(restart)" two; is "$(named)" "version $(cat "$tv/made/tree/etc/version")"; is "$(waits)" "no yes "; is "$(cat "$at/plan")" "lumo 1"
        # It has three tries, and then the one before it has three.
        is "$(restart)" two; is "$(restart)" two; is "$(cat "$at/plan")" "lumo 3"
        is "$(restart)" lumo; is "$(waits)" "no no "; is "$(cat "$at/plan")" "lumo 1"
        is "$(named)" "version unknown"
        is "$(cat "$at/failed/bin/run_plfapp.sh")" two
        is "$(restart)" lumo; is "$(restart)" lumo; is "$(restart)" original
        # A person can still choose, and another version has a new chance.
        version three | $start update; is "$(restart)" three
        umount -l "$tv/system"; is "$(all)" "$before"
        "#
    ));
}

#[test]
fn the_first_version_comes_the_same_way() {
    passes(&format!(
        r#"{VERSIONS}
        $start status > /dev/null
        # A login can leave every right to a new file, or none.
        for mask in 000 077; do
            rm -r "$at"; version one > "$tv/one"; (umask "$mask"; $start update < "$tv/one")
            is "$(stat -c %a "$at" "$at/new/bin" "$at/new/bin/lumo-base" | tr '\n' ' ')" "755 755 755 "
        done
        is "$(restart)" original
        $start next lumo original; is "$(restart)" one; is "$(restart)" original
        is "$(ls "$at" | tr '\n' ' ')" "plan tree "
        "#
    ));
}

#[test]
fn half_an_archive_changes_nothing() {
    passes(&format!(
        r#"{VERSIONS}
        $start next lumo; is "$(restart)" lumo; one=$(cd "$at"; find . | sort)
        version two | head -c 3000 | fails $start update; fails $start update < /dev/null
        echo "not an archive" | fails $start update
        is "$(cd "$at"; find . | sort)" "$one"; is "$(restart)" lumo
        # An older one that nobody has started yet stays, too.
        version two | $start update; version three | head -c 2000 | fails $start update
        is "$(restart)" two
        "#
    ));
}

#[test]
fn a_power_cut_while_a_version_is_deleted_harms_no_other() {
    passes(&format!(
        r#"{VERSIONS}
        # What is mounted in a folder ends its deletion on the way, as a power cut does.
        halfway() {{
            mkdir "$at/$1/held"; mount -t tmpfs held "$at/$1/held"
            fails "${{@:2}}"; umount "$at"/*/held
        }}
        $start next lumo; version two | $start update; is "$(restart)" two
        # That one has worked, so the version before it goes for the third one.
        echo lumo > "$at/plan"; version three | $start update; umount -l "$tv/system"
        halfway former $start choose; is "$(runs)" original
        is "$(restart)" three; is "$(cat "$at/former/bin/run_plfapp.sh")" two
        # A waiting version goes for a newer one. What is left of it never starts.
        version four | $start update; version five > "$tv/five"
        halfway new $start update < "$tv/five"
        is "$(waits)" "no yes "; is "$(restart)" three
        $start update < "$tv/five"; is "$(restart)" five
        is "$(ls "$at" | tr '\n' ' ')" "former plan tree "
        "#
    ));
}
