// SPDX-License-Identifier: GPL-2.0-or-later
//! The one line that puts Lumo's program in a stock program's place.
//!
//! It goes directly before the script's last line, which starts the stock
//! program, and repeats that command as an argument. The script's own line
//! stays as it is and still runs if the starter is missing, damaged or says
//! no. `add` and `remove` only transform bytes. The caller chooses the file,
//! writes it and keeps a copy.
use crate::Program;

const SHELL: &[u8] = b"#!/bin/sh\n";
/// Any mention of this folder means that the script was already changed.
const FOLDER: &[u8] = b"/system/lumo/";

/// Where the script's last line begins, and the command that it starts. Only
/// a plain `exec PATH ARGUMENT...` with this program's path is accepted,
/// because the shell reads the command a second time in the added line.
fn command<'a>(script: &'a [u8], program: &Program) -> Option<(usize, &'a str)> {
    script.strip_prefix(SHELL)?;
    let last = script.strip_suffix(b"\n")?.rsplit(|b| *b == b'\n').next()?;
    let command = std::str::from_utf8(last).ok()?.strip_prefix("exec ")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "$_/.=- ".contains(c);
    let path = command.split(' ').next()?;
    (command.chars().all(plain) && path.ends_with(program.stock))
        .then(|| (script.len() - 1 - last.len(), command))
}

fn line(program: &Program, command: &str) -> String {
    let (name, starter) = (program.name, "/system/lumo/lumo-starter");
    format!("test \"$({starter} ask {name})\" = yes && exec {starter} run {name} {command}\n")
}

fn mentions(script: &[u8]) -> bool {
    script.windows(FOLDER.len()).any(|part| part == FOLDER)
}

/// The script with the line added, or None if it is not the expected kind of
/// script or already refers to Lumo's folder.
pub fn add(script: &[u8], program: &Program) -> Option<Vec<u8>> {
    let (at, command) = command(script, program)?;
    (!mentions(script)).then(|| {
        [
            &script[..at],
            line(program, command).as_bytes(),
            &script[at..],
        ]
        .concat()
    })
}

/// The script without the line, or None if the exact line is not where `add`
/// puts it or if anything else refers to Lumo's folder.
pub fn remove(script: &[u8], program: &Program) -> Option<Vec<u8>> {
    let (at, command) = command(script, program)?;
    let before = script[..at].strip_suffix(line(program, command).as_bytes())?;
    let restored = [before, &script[at..]].concat();
    (before.ends_with(b"\n") && !mentions(&restored)).then_some(restored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MANAGER;

    const STOCK: &[u8] = b"#!/bin/sh\nexport A=1\n\nexec $ROOT/bin/manage serve mode=x\n";
    const CHANGED: &str = "#!/bin/sh\nexport A=1\n\n\
        test \"$(/system/lumo/lumo-starter ask manager)\" = yes && \
        exec /system/lumo/lumo-starter run manager $ROOT/bin/manage serve mode=x\n\
        exec $ROOT/bin/manage serve mode=x\n";

    #[test]
    fn the_line_repeats_the_stock_command_before_it() {
        let changed = add(STOCK, &MANAGER).unwrap();
        assert_eq!(std::str::from_utf8(&changed).unwrap(), CHANGED);
        assert_eq!(remove(&changed, &MANAGER).unwrap(), STOCK);
    }

    #[test]
    fn earlier_edits_by_the_owner_survive_removal() {
        let changed = add(STOCK, &MANAGER).unwrap();
        let own = b"#!/bin/sh\n/own/tool &\n";
        let edited = [&own[..], &changed[SHELL.len()..]].concat();
        let expected = [&own[..], &STOCK[SHELL.len()..]].concat();
        assert_eq!(remove(&edited, &MANAGER).unwrap(), expected);
    }

    #[test]
    fn other_scripts_are_refused() {
        for script in [
            &b""[..],
            b"#!/bin/sh\n",
            b"#!/bin/sh\nexec /bin/manage",
            b"#!/bin/sh\n/bin/manage serve\n",
            b"#!/bin/sh\nexec /bin/other /bin/manage\n",
            b"#!/bin/sh\nexec /bin/manage; id\n",
            b"#!/bin/sh\nexec /bin/manage 'a\n",
            b"#!/bin/sh\nexec /bin/manage \\\n",
            b"#!/bin/sh\nexec /bin/manage a\nid\n",
            b"#!/bin/bash\nexec /bin/manage\n",
            b"\x7fELF",
        ] {
            assert_eq!(add(script, &MANAGER), None);
        }
    }

    #[test]
    fn only_the_exact_line_is_removed() {
        let changed = add(STOCK, &MANAGER).unwrap();
        assert_eq!(add(&changed, &MANAGER), None);
        assert_eq!(remove(STOCK, &MANAGER), None);
        // The owner changed the stock command after the line was added.
        let text = CHANGED.replace(
            "\nexec $ROOT/bin/manage serve",
            "\nexec $ROOT/bin/manage other",
        );
        assert_eq!(remove(text.as_bytes(), &MANAGER), None);
        let twice = CHANGED.replace("\n\n", "\n\n/system/lumo/lumo-fallback &\n");
        assert_eq!(remove(twice.as_bytes(), &MANAGER), None);
    }
}
