// SPDX-License-Identifier: GPL-2.0-or-later
//! One short line per video. Never retain a packet, timestamp history,
//! foreign error string, or an identifier in these measurements.
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) enum Cause {
    Drained,
    Stop,
    Replaced,
    Rejected,
    Base,
    Timeout,
    Submit,
    Collect,
    Transfer,
    Closed,
    Broken,
    Transport,
}

impl Cause {
    pub fn name(self) -> &'static str {
        match self {
            Self::Drained => "drained",
            Self::Stop => "receiver stop",
            Self::Replaced => "new start",
            Self::Rejected => "receiver refusal",
            Self::Base => "base failed",
            Self::Timeout => "clock timeout",
            Self::Submit => "worker submit",
            Self::Collect => "worker collect",
            Self::Transfer => "frame transfer",
            Self::Closed => "end of file",
            Self::Broken => "broken pipe",
            Self::Transport => "transport",
        }
    }
}

/// Time visible to the player, including the wait to run again. Include
/// outstanding waits in the final sample even if the reply never came.
#[derive(Default)]
pub(super) struct Wait {
    pub start: Option<Instant>,
    longest: Duration,
}

impl Wait {
    /// Another look at the same wait changes nothing.
    pub fn begin(&mut self) {
        self.start.get_or_insert_with(Instant::now);
    }

    pub fn finish(&mut self, now: Instant) {
        if let Some(start) = self.start.take() {
            self.longest = self.longest.max(now.saturating_duration_since(start));
        }
    }
}

#[derive(Default)]
pub(super) struct Diagnostics {
    pub video: bool,
    pub high: usize,
    pub lag: i64,
    pub packet: Wait,
    pub screen: Wait,
}

impl Diagnostics {
    pub fn line(&mut self, cause: Cause, decode: &'static str, now: Instant) -> Option<String> {
        // A receiver Stop normally follows VideoDrained. Count it once.
        if !std::mem::take(&mut self.video) {
            return None;
        }
        self.packet.finish(now);
        self.screen.finish(now);
        Some(format!(
            "video: cause {} queue {} lag ms {} decode {} blocked ms packet {} screen {}\n",
            cause.name(),
            self.high,
            self.lag / 1000,
            decode,
            self.packet.longest.as_millis(),
            self.screen.longest.as_millis(),
        ))
    }
}

#[test]
fn even_extreme_samples_fit_one_sanitized_line() {
    for cause in [
        Cause::Drained,
        Cause::Stop,
        Cause::Replaced,
        Cause::Rejected,
        Cause::Base,
        Cause::Timeout,
        Cause::Submit,
        Cause::Collect,
        Cause::Transfer,
        Cause::Closed,
        Cause::Broken,
        Cause::Transport,
    ] {
        let mut d = Diagnostics {
            video: true,
            high: super::FRAMES,
            lag: i64::MAX,
            ..Diagnostics::default()
        };
        d.screen.longest = Duration::MAX;
        d.packet.longest = Duration::MAX;
        let line = d.line(cause, "picture", Instant::now()).unwrap();
        assert!(line.len() < 190 && line.ends_with('\n'));
        let text = line.strip_prefix("video: cause ").unwrap().trim_end();
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b' ')
        );
    }
}
