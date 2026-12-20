// SPDX-License-Identifier: GPL-2.0-or-later
//! The input worker sleeps outside the selected input. Slow transfers
//! never run in the UI, phone or rear button threads.
use crate::{Event, Result, amplifier::Amplifier, frcx::Converter, i2c::Bus, receiver};
use std::{
    fmt,
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender},
    time::{Duration, Instant},
};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Color {
    Rgb,
    Y422,
    Y444,
}

impl Color {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Y422 => "YCbCr 4:2:2",
            Self::Y444 => "YCbCr 4:4:4",
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Timing {
    pub width: u16,
    pub height: u16,
    pub interlaced: bool,
    pub millihz: u32,
    pub color: Color,
}

impl Timing {
    // The modes in edid.py. Interlaced refresh counts fields per second.
    pub fn vic(self) -> Option<u8> {
        Some(
            match (self.width, self.height, self.interlaced, self.millihz) {
                (640, 480, false, 59_940 | 60_000) => 1,
                (1280, 720, false, 59_940 | 60_000) => 4,
                (1920, 1080, true, 59_940 | 60_000) => 5,
                (1920, 1080, false, 59_940 | 60_000) => 16,
                (1280, 720, false, 50_000) => 19,
                (1920, 1080, false, 50_000) => 31,
                (1920, 1080, false, 23_976 | 24_000) => 32,
                (1920, 1080, false, 25_000) => 33,
                (1920, 1080, false, 29_970 | 30_000) => 34,
                (3840, 2160, false, 23_976 | 24_000) => 93,
                (3840, 2160, false, 25_000) => 94,
                (3840, 2160, false, 29_970 | 30_000) => 95,
                _ => return None,
            },
        )
    }
}

// The converter only reports whole kHz. Never infer a PCM word size
// or an exact sample rate from that value.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Audio {
    Unreported,
    RateKhz(u8),
    Stereo { hz: u32, bits: u8 },
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Signal {
    Unavailable,
    Unplugged,
    Searching,
    Unsupported,
    Failed,
    Live(Timing, Audio),
}

// Keep the diagnostic line and the on-screen label in agreement. Both
// rates are integer measurements in thousandths of the displayed unit.
fn decimal(value: u32) -> String {
    let text = format!("{}.{:03}", value / 1000, value % 1000);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self::Live(mode, audio) = self else {
            return write!(f, "{self:?}");
        };
        let scan = if mode.interlaced { 'i' } else { 'p' };
        write!(
            f,
            "{}x{}{}  {} Hz    /    {}    /    ",
            mode.width,
            mode.height,
            scan,
            decimal(mode.millihz),
            mode.color.label()
        )?;
        match *audio {
            Audio::Unreported => f.write_str("No audio detected"),
            Audio::RateKhz(rate) => write!(f, "Audio {rate} kHz"),
            Audio::Stereo { hz, bits } => write!(f, "PCM {} kHz  {bits}-bit", decimal(hz)),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Selection {
    pub input: usize,
    pub revision: u32,
}

impl Selection {
    pub fn supported(input: usize) -> bool {
        input < 5
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Playback {
    pub selection: Selection,
    pub volume: u8,
    pub muted: bool,
}

/// Require two matching measurements before revealing a picture. A lost
/// lock or a changed timing hides it on the first observed change.
#[derive(Default)]
struct Lock {
    previous: Option<Timing>,
}

impl Lock {
    fn observe(&mut self, signal: Signal) -> Signal {
        if let Signal::Live(timing, _) = signal {
            if self.previous.replace(timing) != Some(timing) {
                return Signal::Searching;
            }
        } else {
            self.previous = None;
        }
        signal
    }
}

struct Outputs {
    converter: Converter,
    amplifier: Amplifier,
}

impl Outputs {
    fn open() -> Result<Self> {
        let bus = Bus::open()?;
        Ok(Self {
            converter: Converter::open(bus.clone())?,
            amplifier: Amplifier::new(bus),
        })
    }
}

#[derive(Default)]
struct Inputs {
    outputs: Option<Outputs>,
    receiver: Option<receiver::Receiver>,
    lock: Lock,
}

impl Inputs {
    fn stop(&mut self) {
        if let Some(out) = &mut self.outputs {
            out.amplifier.apply(None);
            if out.converter.cover(true).is_err() {
                self.outputs = None;
            }
        }
        if let Some(rx) = &mut self.receiver
            && let Err(reason) = rx.disconnect()
        {
            println!("LUMO video error {reason}");
        }
    }

    fn sound(&mut self, playback: Playback, signal: Signal) {
        if let Some(out) = &mut self.outputs {
            let audio = matches!(
                signal,
                Signal::Live(_, Audio::Stereo { .. } | Audio::RateKhz(_))
            );
            out.amplifier
                .apply(audio.then_some((playback.volume, playback.muted)));
        }
    }

    fn poll(&mut self, input: usize, changed: bool) -> Result<Signal> {
        let start = self.outputs.is_none();
        if start {
            self.outputs = Some(Outputs::open()?);
        }
        let out = self.outputs.as_mut().unwrap();
        let dev = &mut out.converter;
        if start || changed {
            self.lock = Lock::default();
            out.amplifier.apply(None);
            if input == 4 {
                dev.select_hdmi5()?;
                if let Some(rx) = &mut self.receiver
                    && let Err(reason) = rx.disconnect()
                {
                    // HDMI 5 is independent of the shared receiver.
                    println!("LUMO video error {reason}");
                }
            } else {
                dev.select_main()?;
                if self.receiver.is_none() {
                    self.receiver = Some(receiver::Receiver::start()?);
                }
            }
        }
        let sample = if input == 4 {
            dev.sample_hdmi5()?
        } else {
            self.receiver.as_mut().unwrap().sample(input)?
        };
        let signal = self.lock.observe(sample);
        match signal {
            Signal::Live(mode, _) if input < 4 => dev.show_main(mode)?,
            Signal::Live(..) => dev.cover(false)?,
            _ => dev.cover(true)?,
        }
        Ok(signal)
    }
}

pub fn run(tx: SyncSender<Event>, rx: Receiver<Option<Playback>>) {
    let mut inputs = Inputs::default();
    let mut selected: Option<Playback> = None;
    let mut previous = None;
    let mut deadline = Instant::now();
    loop {
        let command = if selected.is_some() {
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let changed = match command {
            Ok(next) => {
                let next = rx.try_iter().last().unwrap_or(next);
                let changed = next.map(|p| p.selection) != selected.map(|p| p.selection);
                selected = next;
                if changed {
                    previous = None;
                } else if let (Some(playback), Some(signal)) = (next, previous)
                    && Instant::now() < deadline
                {
                    // A new key can arrive before the next AVI packet.
                    // Keep both the last measurement and the next poll
                    // deadline, even through a stream of volume changes.
                    inputs.sound(playback, signal);
                    continue;
                }
                changed
            }
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let Some(playback) = selected else {
            inputs.stop();
            continue;
        };
        let signal = match inputs.poll(playback.selection.input, changed) {
            Ok(signal) => signal,
            Err(reason) => {
                inputs.stop();
                inputs.outputs = None;
                if previous != Some(Signal::Failed) {
                    println!("LUMO video error {reason}");
                }
                Signal::Failed
            }
        };
        inputs.sound(playback, signal);
        let timeout = match signal {
            Signal::Failed => 1500,
            Signal::Searching => 100,
            _ => 240,
        };
        deadline = Instant::now() + Duration::from_millis(timeout);
        if Some(signal) != previous {
            previous = Some(signal);
            if tx.send(Event::Video(playback.selection, signal)).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_is_fresh_across_retiming_and_loss() {
        let a = Timing {
            width: 1920,
            height: 1080,
            interlaced: false,
            millihz: 60_000,
            color: Color::Rgb,
        };
        let b = Timing {
            millihz: 59_940,
            ..a
        };
        let mut lock = Lock::default();
        for timing in [a, b, a] {
            let signal = Signal::Live(timing, Audio::RateKhz(48));
            assert_eq!(lock.observe(signal), Signal::Searching);
            assert_eq!(lock.observe(signal), signal);
        }
        let silent = Signal::Live(a, Audio::Unreported);
        assert_eq!(lock.observe(silent), silent);
        assert_eq!(lock.observe(Signal::Unplugged), Signal::Unplugged);
        assert_eq!(lock.observe(silent), Signal::Searching);
        assert_eq!(Timing { height: 0, ..a }.vic(), None);
        assert_eq!(
            Timing {
                millihz: 120_000,
                ..a
            }
            .vic(),
            None
        );
    }
}
