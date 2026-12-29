// SPDX-License-Identifier: GPL-2.0-or-later
//! What `install.sh` says after a restart of the TV, whether it calls that a success, and which
//! folders its `remove` takes.
//!
//! No TV and no network takes part. A small script stands for `ssh`. It answers the lines of the
//! installer from files in a folder, and an order to restart puts other answers there. Only the
//! lines about the TV's data are carried out, in a folder that stands for it. `whole.rs` tests what
//! else happens on the TV.
use std::path::Path;
use std::process::{Command, Stdio};

/// `$1` is the installer. This puts it beside the two files of the version b2.
const BEGIN: &str = r##"
set -eu; umask 022
at=$(mktemp -d); trap 'rm -r "$at"' EXIT; export at
mkdir -p "$at/tools" "$at/package" "$at/made/tree/etc"
echo b2 > "$at/made/tree/etc/version"; tar -C "$at/made" -cf "$at/package/lumo-system.tar" tree
: > "$at/package/lumo-start"; cp "$1" "$at/package/install.sh"
"##;

/// `$2` is the command. `$3` is the version that runs after the restart, `$4` the switch of Lumo's
/// own login, and `$5` says whether that login answers.
const WORLD: &str = r##"
echo 'ssh-ed25519 AAAA' > "$at/keys"
state() { printf '%s\n' "runs lumo" "next lumo" "later lumo" "version $1" "own login $2" "keys for the own login 1"; }
echo first > "$at/boot"; state a1 "$4" > "$at/state"; state "$3" "$4" > "$at/after"; echo "$5" > "$at/answers"
printf '#!/bin/sh\n' > "$at/tools/sleep"
cat > "$at/tools/ssh" <<'SSH'
#!/bin/sh
for line; do :; done
case " $* " in *' -o ControlPath=none '*) ;; *) exit 5 ;; esac
case $line in
    *'mktemp -d /tmp/lumo-trial.'*) echo /tmp/lumo-trial.0123456789; exit ;;
    *"cat '/tmp/lumo-trial.0123456789/lumo-start'"*) exit 0 ;;
    *"rmdir '/tmp/lumo-trial.0123456789'"*) exit 0 ;;
esac
case " $* " in *' -p 2222 '*) grep -q yes "$at/answers" && cat "$at/state"; exit ;; esac
case $line in
    *boot_id*status*) cat "$at/boot" "$at/state" ;;
    *boot_id*) cat "$at/boot" ;;
    *'lumo-start restart') echo second > "$at/boot"; cp "$at/after" "$at/state" ;;
    *host_key.pub*) echo 'ssh-ed25519 AAAA' ;;
    *status*) cat "$at/state" ;;
    *) cat > /dev/null ;;
esac
SSH
chmod 755 "$at/tools/"*
PATH="$at/tools:$PATH" KEYS="$at/keys" sh "$at/package/install.sh" root@tv "$2" 2>&1
"##;

/// A TV that runs its own system, with Lumo beside it. `$2` is the answer to every question, and each
/// word after it a command. The last line names the folders that the TV's data has then.
const REMOVAL: &str = r##"
answer=$2; shift 2
for name in Factory lumo lumo-cast lumo-extras lumo-hub lumo-net lumo-of-mine lumo-phone lumo-player lumo-player-other lumo-system; do
    mkdir -p "$at/data/$name"; : > "$at/data/$name/file"
done
cat > "$at/tools/ssh" <<'SSH'
#!/bin/sh
for line; do :; done
case " $* " in *' -o ControlPath=none '*) ;; *) exit 5 ;; esac
case $line in
    *'mktemp -d /tmp/lumo-trial.'*) echo /tmp/lumo-trial.0123456789; exit ;;
    *"cat '/tmp/lumo-trial.0123456789/lumo-start'"*) exit 0 ;;
    *"rmdir '/tmp/lumo-trial.0123456789'"*) exit 0 ;;
esac
line=$(printf %s "$line" | sed "s#/data/#$at/data/#g; s#/tmp/lumo-trial.0123456789/lumo-start remove#:#")
case $line in
    *status*) echo 'runs original' ;;
    *' du '* | *' rm '*) eval "$line" ;;
    *) cat > /dev/null ;;
esac
SSH
chmod 755 "$at/tools/ssh"; good=0
for command; do
    # shellcheck disable=SC2086 # A command can have two words.
    echo "$answer" | PATH="$at/tools:$PATH" sh "$at/package/install.sh" root@tv $command 2>&1 || good=1
done
echo; ls "$at/data" | paste -sd ' '; exit $good
"##;

/// Whether the installer was content, and all that it said.
fn install(command: &str, version: &str, switch: &str, answers: &str) -> (bool, String) {
    run(WORLD, &[command, version, switch, answers])
}

/// The same for commands that take Lumo away, and the folders that the TV still has.
fn remove(answer: &str, commands: &[&str]) -> (bool, String, String) {
    let (is_content, text) = run(REMOVAL, &[&[answer], commands].concat());
    let (said, left) = text.trim_end().rsplit_once('\n').unwrap();
    (is_content, said.into(), left.into())
}

fn run(world: &str, words: &[&str]) -> (bool, String) {
    let installer = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");
    let done = Command::new("bash")
        .args(["-c", &format!("{BEGIN}{world}"), "test"])
        .arg(installer)
        .args(words)
        .stdin(Stdio::null())
        .env("TMPDIR", Path::new(env!("CARGO_TARGET_TMPDIR")))
        .env("LC_ALL", "C")
        .env_remove("SSH")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&done.stdout).into_owned();
    (done.status.success(), text)
}

#[test]
fn the_version_from_here_has_to_run() {
    for (command, good) in [
        ("update", "The new version runs."),
        ("try", "Lumo runs. Look"),
    ] {
        let (is_content, text) = install(command, "b2", "on", "yes");
        assert!(is_content && text.contains(good), "{command}: {text}");
        // The TV has gone back to the one before, or it is one from before the names.
        for other in ["a1", "unknown", "b2b"] {
            let (is_content, text) = install(command, other, "on", "yes");
            assert!(!is_content && !text.contains(good), "{command}: {text}");
            assert!(text.contains("The one before it runs again"), "{text}");
        }
    }
}

#[test]
fn a_login_that_does_not_work_is_no_success() {
    for command in ["update", "try"] {
        let (is_content, text) = install(command, "b2", "on", "no");
        assert!(!is_content, "{command}: {text}");
        assert!(text.contains("login on port 2222 does not work"), "{text}");
        // Its owner has switched it off, so nothing is wrong.
        let (is_content, text) = install(command, "b2", "off", "no");
        assert!(is_content, "{command}: {text}");
    }
}

#[test]
fn what_apps_have_stored_goes_only_with_the_word_for_it() {
    let all = "Factory lumo lumo-cast lumo-extras lumo-hub lumo-net lumo-of-mine lumo-phone lumo-player lumo-player-other lumo-system";
    let kept = "Factory lumo-cast lumo-extras lumo-hub lumo-of-mine lumo-player lumo-player-other";

    let (is_content, said, left) = remove("y", &["remove"]);
    assert!(is_content && left == kept, "{left}: {said}");
    let line = said
        .lines()
        .find_map(|line| line.strip_prefix("These stay on the TV: "));
    let (there, word) = line.and_then(|line| line.split_once(". ")).expect(&said);
    assert!(word.ends_with("root@tv remove --with-data"), "{word}");
    let names = there.split(", ").map(|folder| {
        let (size, name) = folder.split_once(' ').expect(there);
        assert!(size.starts_with(|c: char| c.is_ascii_digit()), "{there}");
        name.rsplit_once("/data/").expect(there).1
    });
    assert!(
        names.eq(["lumo-cast", "lumo-extras", "lumo-hub", "lumo-player"]),
        "{there}"
    );

    // Also for somebody who has read that line and wants them gone after all.
    for commands in [
        &["remove --with-data"][..],
        &["remove", "remove --with-data"],
    ] {
        let (is_content, said, left) = remove("y", commands);
        assert!(
            is_content && left == "Factory lumo-of-mine lumo-player-other",
            "{left}: {said}"
        );
        assert!(said.contains("These go as well"), "{said}");
    }
    // Nothing of them is there any more.
    let (is_content, said, _) = remove("y", &["remove --with-data", "remove"]);
    assert!(is_content && !said.contains("These stay"), "{said}");

    for (answer, command) in [
        ("n", "remove"),
        ("n", "remove --with-data"),
        ("", "remove --with-data"),
        ("y", "remove --with-everything"),
        ("y", "remove --with-data now"),
        ("y", "update --with-data"),
    ] {
        let (is_content, said, left) = remove(answer, &[command]);
        assert!(!is_content && left == all, "{command}: {left}: {said}");
    }
}
