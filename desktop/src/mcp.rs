// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-desktop mcp`: what an assistant may know about the desktop, over standard input and
//! output. It only reads, opens no port and ends with its client.
//!
//! The scope is fixed when the program starts. On the TV it is the installed desktop, see
//! `Store::look`, which takes no lock and so never keeps the desktop from opening. On a computer
//! it is one folder for `--review`: a copy of an installed one, or the folder with the
//! `lumo-desktop.bin` that `package.sh` makes. `running` finds out what the desktop does now.
//!
//! No answer has a window title, a file name, an address or typed text. A damaged image is an
//! answer (`verified` is false), and only a check that couldn't be made is an error.
use crate::health::Health;
use crate::home;
use crate::install::{hash, package};
use crate::session;
use crate::store::{FOLDER, INTERFACE, Stamp, Store};
use crate::trouble::Trouble;
use lumo_line::desktop::{HOME, HOME_NOTE};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{self, BufRead, ErrorKind, Read, Result, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

mod running;
#[cfg(test)]
mod tests;

const MAX: u64 = 65_536;
const INFO: &str = "Use desktop_status first. Lumo Desktop is an optional extra of Lumo TV. This connection reads one TV or one folder on this computer, see scope. No tool opens, pauses, installs, updates or removes the desktop, and none shows window titles, file names, addresses or typed text. The person does all that in the TV's menu under System, Apps, Desktop. Sizes are bytes and times are milliseconds. null means unknown or not kept.";
const TOOLS: [(&str, &str); 3] = [
    (
        "desktop_status",
        "Read whether a desktop is installed, its version, whether it is closed, open or paused, and the free space.",
    ),
    (
        "desktop_verify",
        "Read the whole image, about 200 MB, and compare it with its size and SHA-256. This takes a while on the TV. verified is false for a damaged image.",
    ),
    (
        "desktop_health",
        "Read how long the last starts took until the first picture, how often the desktop crashed or didn't start, its memory now, and whether a repair of its files has failed. A visit counts when it is over.",
    ),
];

pub struct Scope {
    folder: PathBuf,
    /// Only on the TV. None for a folder on a computer, where nothing runs.
    tv: Option<Tv>,
}

struct Tv {
    /// `/proc`, another folder only in tests.
    proc: PathBuf,
    /// How much memory has to be available to open.
    needed: u64,
}

/// The image that this connection is about.
struct Image {
    stamp: Stamp,
    file: std::result::Result<File, Trouble>,
}

impl Scope {
    pub fn tv(needed: u64) -> Self {
        let proc = "/proc".into();
        Self {
            folder: FOLDER.into(),
            tv: Some(Tv { proc, needed }),
        }
    }

    pub fn review(folder: &Path) -> Result<Self> {
        if !folder.is_absolute() || !folder.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("expected the absolute path of a folder"));
        }
        Ok(Self {
            folder: folder.to_owned(),
            tv: None,
        })
    }

    fn name(&self) -> &'static str {
        match (&self.tv, self.package()) {
            (Some(_), _) => "this TV",
            (None, false) => "review of an installed folder",
            (None, true) => "review of a package",
        }
    }

    /// The path of a package that `package.sh` has made.
    fn package(&self) -> bool {
        let file = self.folder.join(package::FILE).symlink_metadata();
        self.tv.is_none() && file.is_ok_and(|m| m.is_file())
    }

    fn image(&self) -> std::result::Result<Image, Trouble> {
        if !self.package() {
            let (stamp, file) = Store::look(&self.folder)?;
            return Ok(Image { stamp, file });
        }
        let mut file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.folder.join(package::FILE))?;
        let stamp = package::claimed(&mut file)?.ok_or(Trouble::WrongStamp)?;
        let file = match stamp.interface {
            INTERFACE => Ok(file),
            _ => Err(Trouble::OtherVersion),
        };
        Ok(Image { stamp, file })
    }

    fn call(&self, name: &str) -> std::result::Result<Value, Trouble> {
        match name {
            "desktop_status" => self.status(),
            "desktop_verify" => self.verify(),
            _ => self.health(),
        }
    }

    fn status(&self) -> std::result::Result<Value, Trouble> {
        let (stamp, trouble) = match self.image() {
            Ok(image) => (Some(image.stamp), image.file.err()),
            Err(trouble) => (None, Some(trouble)),
        };
        let problem = trouble.map(problem).transpose()?;
        let running = self
            .tv
            .as_ref()
            .map(|tv| running::look(&tv.proc, &self.folder));
        let free = self.tv.as_ref().and_then(|_| free(&self.folder));
        Ok(json!({
            "scope": self.name(),
            "installed": self.tv.as_ref().map(|_| problem != Some("not_installed")),
            "problem": problem,
            "image": stamp.map(|stamp| json!({
                "version": &stamp.sha256[..12],
                "interface": stamp.interface,
                "bytes": stamp.bytes,
            })),
            "program": {"version": env!("CARGO_PKG_VERSION"), "interface": INTERFACE},
            "state": running.as_ref().map(|now| now.state()),
            "job": running.as_ref().and_then(|now| now.job()),
            "has_personal_files": self.tv.as_ref()
                .map(|_| self.folder.join(HOME).symlink_metadata().is_ok()),
            "free_bytes": free,
        }))
    }

    fn verify(&self) -> std::result::Result<Value, Trouble> {
        let checked = self.image().and_then(|image| {
            let done = hash(image.file?, image.stamp.bytes, |_| Ok(()), &mut |_| {});
            match done {
                Ok(sum) if sum == image.stamp.sha256 => Ok(image.stamp.bytes),
                Ok(_) => Err(Trouble::WrongStamp),
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => Err(Trouble::WrongStamp),
                Err(e) => Err(e.into()),
            }
        });
        let (bytes, problem) = match checked {
            Ok(bytes) => (Some(bytes), None),
            Err(trouble) => (None, Some(problem(trouble)?)),
        };
        Ok(json!({
            "scope": self.name(),
            "verified": problem.is_none(),
            "problem": problem,
            "bytes_read": bytes,
            "signature": match &self.tv {
                Some(_) => "checked when it was installed",
                None => "not checked, only the TV has the key",
            },
        }))
    }

    fn health(&self) -> std::result::Result<Value, Trouble> {
        let Some(tv) = &self.tv else {
            return Ok(json!({"scope": self.name(), "state": null, "memory": null}));
        };
        let now = running::look(&tv.proc, &self.folder);
        let visits = match Store::look(&self.folder) {
            Ok((stamp, _)) => Some(Health::read(&self.folder, &stamp)),
            Err(trouble) => problem(trouble).map(|_| None)?,
        };
        Ok(json!({
            "scope": self.name(),
            "state": now.state(),
            "visits_with_this_image": visits.map(|health| json!({
                "count": health.visits,
                "crashes": health.crashes,
                "failed_starts": health.failures,
                "last_starts_ms": health.starts,
            })),
            "repair_has_failed": self.folder.join(HOME_NOTE).symlink_metadata().is_ok(),
            "memory": {
                "available_bytes": session::memory_sample().map(|sample| sample.available),
                "needed_to_open_bytes": tv.needed,
                "desktop_bytes": now.memory("memory.usage_in_bytes"),
                "desktop_most_bytes": now.memory("memory.max_usage_in_bytes"),
                "desktop_limit_bytes": now.memory("memory.limit_in_bytes"),
                // A paused desktop that had to leave the memory.
                "desktop_on_storage_bytes": now.memory("memory.memsw.usage_in_bytes")
                    .zip(now.memory("memory.usage_in_bytes"))
                    .map(|(both, memory)| both.saturating_sub(memory)),
            },
        }))
    }

    fn reply(&self, request: &Value) -> Option<Value> {
        let id = request.get("id")?;
        let ok = |result: Value| json!({"jsonrpc":"2.0","id":id,"result":result});
        let error = |code: i32, text: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":text}});
        if request["jsonrpc"] != "2.0" || !(id.is_string() || id.is_number()) {
            return Some(error(-32600, "Invalid request"));
        }
        Some(match request["method"].as_str() {
            Some("initialize") => ok(json!({
                "protocolVersion":"2025-06-18","capabilities":{"tools":{}},
                "serverInfo":{"name":"lumo-desktop","version":env!("CARGO_PKG_VERSION")},"instructions":INFO,
            })),
            Some("ping") => ok(json!({})),
            Some("tools/list") => ok(json!({"tools":TOOLS.map(|(name, description)| json!({
                "name":name,"description":description,
                "inputSchema":{"type":"object","properties":{},"additionalProperties":false},
                "annotations":{"readOnlyHint":true,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true},
            }))})),
            Some("tools/call") => {
                let params = &request["params"];
                let name = params["name"].as_str().unwrap_or_default();
                let has_words = params
                    .get("arguments")
                    .is_some_and(|given| given != &json!({}));
                if has_words || !TOOLS.iter().any(|(tool, _)| *tool == name) {
                    return Some(error(-32602, "Unknown tool or arguments"));
                }
                let answer = self.call(name);
                let failed = answer.is_err();
                let answer = answer.unwrap_or_else(|trouble| json!({"error":failure(&trouble)}));
                ok(json!({"structuredContent":answer,"isError":failed,
                    "content":[{"type":"text","text":answer.to_string()}]}))
            }
            _ => error(-32601, "Method not found"),
        })
    }
}

/// What is wrong with a desktop, or an error if that couldn't be found out.
fn problem(trouble: Trouble) -> std::result::Result<&'static str, Trouble> {
    match trouble {
        Trouble::NotInstalled => Ok("not_installed"),
        Trouble::WrongStamp => Ok("damaged"),
        Trouble::OtherVersion => Ok("other_version"),
        other => Err(other),
    }
}

fn failure(trouble: &Trouble) -> &'static str {
    match trouble {
        Trouble::Other(error) if error.kind() == ErrorKind::PermissionDenied => "not_permitted",
        _ => "not_readable",
    }
}

/// Also before anything is installed, when only a folder above is there.
fn free(folder: &Path) -> Option<u64> {
    folder.ancestors().find_map(|path| home::free(path).ok())
}

/// One request per line. A client that sends more than 64 KiB at once is none of ours.
pub fn serve(scope: &Scope, mut input: impl BufRead, mut output: impl Write) -> Result<()> {
    loop {
        let mut line = Vec::new();
        if input.by_ref().take(MAX + 1).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.len() as u64 > MAX {
            return Err(io::Error::other("the request is too long"));
        }
        let answer = match serde_json::from_slice(&line) {
            Ok(request) => scope.reply(&request),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(answer) = answer {
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
    }
}
