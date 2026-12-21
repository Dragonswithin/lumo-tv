// SPDX-License-Identifier: GPL-2.0-or-later
//! A local, single-stream program. There is no device or network transport.
mod replay;

use lumo_manager::{AppId, Event, Input, Manager, Mode, Reason};
use replay::Format;
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::time::{Duration, Instant};

const MAX_LINE: usize = 4096;
const HELP: &str = "Usage: lumo-manager [--from-status | --from-inputs | --simulate] [--app ID]... [--timeout-ms N]
Default: observe only. Supply one JSON record per line, EOF to stop.
--from-status reads saved Lumo CLI status objects.
--from-inputs reads saved input lists. Both replay modes are observe-only.
--simulate accepts local intents for the simulator only. No TV adapter is linked.";

struct Options {
    mode: Mode,
    catalog: BTreeSet<AppId>,
    timeout: Duration,
    format: Format,
}

fn options() -> Result<Option<Options>, &'static str> {
    let mut options = Options {
        mode: Mode::Observe,
        catalog: BTreeSet::new(),
        timeout: Duration::from_secs(4),
        format: Format::Commands,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--from-status" | "--from-inputs" => {
                if options.format != Format::Commands {
                    return Err("Choose one replay format");
                }
                options.format = if arg == "--from-status" {
                    Format::Status
                } else {
                    Format::Inputs
                };
            }
            "--simulate" => options.mode = Mode::Simulate,
            "--app" => {
                let app = AppId::try_from(args.next().ok_or("Missing app ID")?)?;
                if !options.catalog.insert(app) || options.catalog.len() > 64 {
                    return Err("Expected at most 64 distinct app IDs");
                }
            }
            "--timeout-ms" => {
                let ms = args
                    .next()
                    .and_then(|n| n.parse::<u64>().ok())
                    .filter(|n| (1..=60_000).contains(n))
                    .ok_or("Expected 1-60000 ms")?;
                options.timeout = Duration::from_millis(ms);
            }
            _ => return Err("Unknown option"),
        }
    }
    if options.format != Format::Commands && options.mode == Mode::Simulate {
        return Err("Status replay is observation only");
    }
    Ok(Some(options))
}

#[derive(Serialize)]
struct Reply<'a> {
    #[serde(flatten)]
    event: Event,
    state: &'a Manager,
}

fn emit(out: &mut impl Write, manager: &Manager, event: Event) -> io::Result<()> {
    serde_json::to_writer(
        &mut *out,
        &Reply {
            event,
            state: manager,
        },
    )?;
    out.write_all(b"\n")?;
    out.flush()
}

fn expire(out: &mut impl Write, manager: &mut Manager) -> io::Result<()> {
    if let Some(e) = manager.expire(Instant::now()) {
        emit(out, manager, e)?;
    }
    Ok(())
}

fn wait(input: &File, due: Option<Instant>) -> io::Result<bool> {
    let timeout = due.map_or(-1, |time| {
        let left = time.saturating_duration_since(Instant::now());
        left.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32
    });
    let mut fd = libc::pollfd {
        fd: input.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one initialized pollfd and a borrowed file that stays open during poll.
    let n = unsafe { libc::poll(&mut fd, 1, timeout) };
    if n < 0 {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
        return Ok(false);
    }
    Ok(n > 0)
}

fn serve(opts: Options) -> io::Result<()> {
    let mut input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let mut out = io::stdout().lock();
    let mut manager = Manager::new(opts.mode, opts.catalog.clone(), opts.timeout);
    let mut seq = 0;
    let mut buf = [0; MAX_LINE];
    let mut line = Vec::with_capacity(MAX_LINE);
    let mut discard = false;
    loop {
        expire(&mut out, &mut manager)?;
        if !wait(&input, manager.deadline())? {
            continue;
        }
        let n = match input.read(&mut buf) {
            Ok(0) => {
                expire(&mut out, &mut manager)?;
                if !line.is_empty() || discard {
                    let e = if opts.format != Format::Commands {
                        manager.handle(Input::Lost {}, Instant::now())
                    } else {
                        Event::Ignored {
                            reason: Reason::InvalidRecord,
                        }
                    };
                    emit(&mut out, &manager, e)?;
                }
                if manager.deadline().is_some() {
                    let e = manager.handle(Input::Lost {}, Instant::now());
                    emit(&mut out, &manager, e)?;
                }
                return Ok(());
            }
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        for &byte in &buf[..n] {
            if byte != b'\n' {
                if line.len() < MAX_LINE {
                    line.push(byte);
                } else {
                    discard = true;
                }
                continue;
            }
            // Consume an oversized record as a unit, including any possible
            // command-looking suffix. Never echo malformed input.
            let action = if opts.format != Format::Commands {
                // One-shot CLI output is indented. The remote session uses
                // one compact object per line. Accept both with the same cap.
                match opts.format.decode(&line, &mut seq, &opts.catalog) {
                    Err(e) if e.is_eof() && !discard && line.len() < MAX_LINE => {
                        if !line.iter().all(u8::is_ascii_whitespace) {
                            line.push(b'\n');
                        } else {
                            line.clear();
                        }
                        continue;
                    }
                    Ok(action) if !discard => Some(action),
                    _ => Some(Input::Lost {}),
                }
            } else if discard {
                None
            } else {
                serde_json::from_slice::<Input>(&line).ok()
            };
            let now = Instant::now();
            if let Some(e) = manager.expire(now) {
                emit(&mut out, &manager, e)?;
            }
            let event = match action {
                Some(action) => manager.handle(action, now),
                None => Event::Ignored {
                    reason: Reason::InvalidRecord,
                },
            };
            emit(&mut out, &manager, event)?;
            discard = false;
            line.clear();
        }
    }
}

fn main() {
    match options() {
        Ok(Some(opt)) => match serve(opt) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {}
            Err(e) => {
                eprintln!("Local stream failed. {e}");
                std::process::exit(1);
            }
        },
        Ok(None) => println!("{HELP}"),
        Err(e) => {
            eprintln!("{e}\n{HELP}");
            std::process::exit(2);
        }
    }
}
