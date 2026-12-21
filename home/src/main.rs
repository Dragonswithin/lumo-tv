// SPDX-License-Identifier: GPL-2.0-or-later
//! One foreground input stream and an optional software display stream.
use lumo_home::{Home, Message, Page, Reply, Screen, render};
use serde::Serialize;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::time::{Duration, Instant};

#[derive(Serialize)]
struct Output {
    #[serde(flatten)]
    reply: Reply,
    screen: Screen,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_app: Option<serde_json::Value>,
    bytes: usize,
}

struct Display<W> {
    out: W,
    frames: bool,
    revision: u64,
}

impl<W: Write> Display<W> {
    fn send(&mut self, home: &Home, reply: Reply) -> io::Result<()> {
        let screen = home.screen();
        let pixels =
            if self.frames && self.revision != screen.revision && screen.page != Page::Closed {
                render::frame(screen)
            } else {
                Vec::new()
            };
        self.revision = screen.revision;
        serde_json::to_writer(
            &mut self.out,
            &Output {
                reply,
                screen,
                current_app: home.visible_local().map(|app| app.identity()),
                bytes: pixels.len(),
            },
        )?;
        self.out.write_all(b"\n")?;
        self.out.write_all(&pixels)?;
        self.out.flush()
    }
}

fn serve(frames: bool) -> io::Result<()> {
    let mut stream = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let mut display = Display {
        out: io::stdout().lock(),
        frames,
        revision: 0,
    };
    let mut home = Home::new(Duration::from_secs(8));
    let mut input = [0; 2048];
    let mut line = Vec::with_capacity(input.len());
    let mut discard = false;
    loop {
        if let Some(event) = home.expire(Instant::now()) {
            display.send(&home, event)?;
        }
        let timeout = home.deadline().map_or(-1, |end| {
            end.saturating_duration_since(Instant::now())
                .as_nanos()
                .div_ceil(1_000_000) as i32
        });
        let mut pfd = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: pfd is initialized, and stream owns its fd for this entire call.
        let n = unsafe { libc::poll(&mut pfd, 1, timeout) };
        if n == 0 {
            continue;
        }
        if n < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        let size = match stream.read(&mut input) {
            Ok(0) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        for &b in &input[..size] {
            if b != b'\n' {
                if line.len() < input.len() {
                    line.push(b);
                } else {
                    discard = true;
                }
                continue;
            }
            let msg = if discard {
                None
            } else {
                serde_json::from_slice::<Message>(&line).ok()
            };
            line.clear();
            discard = false;
            let now = Instant::now();
            if let Some(event) = home.expire(now) {
                display.send(&home, event)?;
            }
            let event = msg.map_or(Reply::Ignored, |msg| home.handle(msg, now));
            display.send(&home, event)?;
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let frames = match (args.next().as_deref(), args.next()) {
        (Some("--events"), None) => false,
        (Some("--frames"), None) => true,
        _ => {
            eprintln!("Usage: lumo-home --events | --frames");
            std::process::exit(2);
        }
    };
    if let Err(error) = serve(frames)
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        eprintln!("Home stopped after an I/O error");
        std::process::exit(1);
    }
}
