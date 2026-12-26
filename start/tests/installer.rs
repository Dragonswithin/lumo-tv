// SPDX-License-Identifier: GPL-2.0-or-later
//! What `install.sh` says after a restart of the TV, and whether it calls that a success.
//!
//! No TV and no network takes part. A small script stands for `ssh`. It answers the lines of the
//! installer from files in a folder, and an order to restart puts other answers there. This is
//! only about the installer's judgment. `whole.rs` tests what happens on the TV.
use std::path::Path;
use std::process::{Command, Stdio};

/// `$1` is the installer and `$2` its command. `$3` is the version that runs after the restart,
/// `$4` the switch of Lumo's own login, and `$5` says whether that login answers.
const WORLD: &str = r##"
set -eu; umask 022
at=$(mktemp -d); trap 'rm -r "$at"' EXIT; export at
mkdir -p "$at/tools" "$at/package" "$at/made/tree/etc"
echo b2 > "$at/made/tree/etc/version"; tar -C "$at/made" -cf "$at/package/lumo-system.tar" tree
: > "$at/package/lumo-start"; cp "$1" "$at/package/install.sh"; echo 'ssh-ed25519 AAAA' > "$at/keys"
state() { printf '%s\n' "runs lumo" "next lumo" "later lumo" "version $1" "own login $2" "keys for the own login 1"; }
echo first > "$at/boot"; state a1 "$4" > "$at/state"; state "$3" "$4" > "$at/after"; echo "$5" > "$at/answers"
printf '#!/bin/sh\n' > "$at/tools/sleep"
cat > "$at/tools/ssh" <<'SSH'
#!/bin/sh
for line; do :; done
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

/// Whether the installer was content, and all that it said.
fn install(command: &str, version: &str, switch: &str, answers: &str) -> (bool, String) {
    let installer = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");
    let done = Command::new("bash")
        .args(["-c", WORLD, "test"])
        .arg(installer)
        .args([command, version, switch, answers])
        .stdin(Stdio::null())
        .env("TMPDIR", Path::new(env!("CARGO_TARGET_TMPDIR")))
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
