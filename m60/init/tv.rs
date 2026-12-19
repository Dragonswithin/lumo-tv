// SPDX-License-Identifier: GPL-2.0-or-later
//! A single input path for Lumo Remote, the rear panel and IR.
use std::time::{Duration, Instant};

pub const INPUTS: [(&str, &str); 7] = [
    ("hdmi1", "HDMI-1"),
    ("hdmi2", "HDMI-2"),
    ("hdmi3", "HDMI-3"),
    ("hdmi4", "HDMI-4"),
    ("hdmi5", "HDMI-5"),
    ("comp", "Component"),
    ("av", "AV"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Ok,
    Back,
    Home,
    Menu,
    Info,
    VolumeUp,
    VolumeDown,
    Mute,
    Power(bool),
    Toggle,
    Input,
    Source(usize),
}

impl Key {
    // Values from the Android client's SmartCastProtocol.TvKey.
    pub fn phone(set: u64, code: u64) -> Option<Self> {
        Some(match (set, code) {
            (3, 8) => Self::Up,
            (3, 0) => Self::Down,
            (3, 1) => Self::Left,
            (3, 7) => Self::Right,
            (3, 2) => Self::Ok,
            (4, 0) | (9, 0) => Self::Back,
            (4, 15) => Self::Home,
            (4, 8) => Self::Menu,
            (4, 6) => Self::Info,
            (5, 1) => Self::VolumeUp,
            (5, 0) => Self::VolumeDown,
            (5, 4) => Self::Mute,
            (11, 0) => Self::Power(false),
            (11, 1) => Self::Power(true),
            _ => return None,
        })
    }
    pub fn wire(code: u8) -> Option<Self> {
        Some(match code {
            0x45 => Self::Up,
            0x46 => Self::Down,
            0x47 => Self::Left,
            0x48 => Self::Right,
            0x44 => Self::Ok,
            0x4a | 0x49 => Self::Back,
            0x2d | 0xdf => Self::Home,
            0x4f => Self::Menu,
            0x1b => Self::Info,
            2 => Self::VolumeUp,
            3 => Self::VolumeDown,
            9 => Self::Mute,
            8 => Self::Toggle,
            0x2f => Self::Input,
            0x81..=0x85 => Self::Source((code - 0x81) as usize),
            0x71 => Self::Source(5),
            0xa1 => Self::Source(6),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Wifi,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Setup,
    Connect,
    Home,
    About,
    Input,
    Asleep,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Tv {
    pub page: Page,
    pub focus: usize,
    pub selected: usize,
    pub volume: u8,
    pub muted: bool,
    pub paired: Option<Link>,
    pub choice: Link,
    pub audio_until: Option<Instant>,
    pub input_revision: u32,
}

impl Default for Tv {
    fn default() -> Self {
        Self {
            page: Page::Setup,
            focus: 0,
            selected: 0,
            volume: 20,
            muted: false,
            paired: None,
            choice: Link::Wifi,
            audio_until: None,
            input_revision: 1,
        }
    }
}

impl Tv {
    pub fn select(&mut self, id: usize) {
        if id >= INPUTS.len() {
            return;
        }
        self.focus = id;
        self.selected = id;
        self.input_revision = self.input_revision.wrapping_add(1);
        self.page = Page::Input;
    }

    pub fn set_audio(&mut self, volume: u8, muted: bool, now: Instant) {
        self.volume = volume.min(100);
        self.muted = muted;
        self.audio_until = Some(now + Duration::from_secs(2));
    }

    // The third contact on the M60-D1 is Input. While setting up the
    // phone, the two volume buttons navigate without changing audio.
    pub fn panel(&mut self, key: Key, now: Instant) {
        match (self.page, key) {
            (Page::Setup | Page::Connect, Key::VolumeUp | Key::VolumeDown) => {
                self.page = Page::Setup;
                self.choice = match self.choice {
                    Link::Wifi => Link::Bluetooth,
                    Link::Bluetooth => Link::Wifi,
                };
                self.audio_until = None;
            }
            (Page::Setup, Key::Input) => self.page = Page::Connect,
            (Page::Connect, Key::Input) => self.page = Page::Setup,
            _ => self.key(key, now),
        }
    }

    // Only the debounced local contact can request this gesture. The
    // receiver never maps an IR code or a phone command to a long press.
    pub fn hold_input(&mut self, now: Instant) {
        if let Some(link) = self.paired {
            self.audio_until = None;
            self.choice = link;
            self.focus = self.selected;
            self.page = if matches!(self.page, Page::Setup | Page::Connect) {
                Page::Home
            } else {
                Page::Setup
            };
        } else {
            self.panel(Key::Input, now);
        }
    }

    pub fn key(&mut self, key: Key, now: Instant) {
        use Key::*;
        use Page::{About, Asleep, Home as Sources, Setup};
        if self.page == Asleep {
            if matches!(key, Power(true) | Toggle | Home) {
                self.page = if self.paired.is_some() {
                    Sources
                } else {
                    Setup
                };
            }
            return;
        }
        if self.paired.is_none() && !matches!(key, Toggle | Power(_)) {
            return;
        }
        if matches!(self.page, Page::Setup | Page::Connect)
            && !matches!(key, Home | Back | Toggle | Power(_))
        {
            return;
        }
        match key {
            Power(false) | Toggle => {
                self.page = Asleep;
                self.audio_until = None;
            }
            Power(true) => {}
            VolumeUp => self.set_audio(self.volume + 1, false, now),
            VolumeDown => self.set_audio(self.volume.saturating_sub(1), false, now),
            Mute => self.set_audio(self.volume, !self.muted, now),
            Source(id) => self.select(id),
            Home | Back => {
                self.focus = self.selected;
                self.page = Sources;
                self.audio_until = None;
            }
            Info | Menu => self.page = if self.page == About { Sources } else { About },
            Input => {
                if self.page == Sources {
                    self.focus = (self.focus + 1) % INPUTS.len();
                } else {
                    self.page = Sources;
                }
            }
            Ok => match self.page {
                Sources => self.select(self.focus),
                About => self.hold_input(now),
                _ => self.page = Sources,
            },
            Up if self.page == Sources => self.page = About,
            Down if self.page == About => self.page = Sources,
            Left | Right if self.page == Sources => {
                let step = if key == Left { INPUTS.len() - 1 } else { 1 };
                self.focus = (self.focus + step) % INPUTS.len();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_is_not_selection() {
        let now = Instant::now();
        let mut tv = Tv {
            paired: Some(Link::Wifi),
            page: Page::Home,
            ..Tv::default()
        };
        tv.key(Key::Home, now);
        tv.key(Key::Left, now);
        assert_eq!(tv.focus, INPUTS.len() - 1);
        assert_eq!(tv.selected, 0);
        tv.key(Key::Ok, now);
        tv.key(Key::Back, now);
        assert_eq!(tv.focus, tv.selected);
        assert_eq!(tv.page, Page::Home);
    }
    #[test]
    fn sources_and_volume_are_bounded() {
        let mut tv = Tv {
            paired: Some(Link::Wifi),
            page: Page::Home,
            ..Tv::default()
        };
        let now = Instant::now();
        for _ in 0..120 {
            tv.key(Key::VolumeUp, now);
        }
        assert_eq!(tv.volume, 100);
        for _ in 0..120 {
            tv.key(Key::VolumeDown, now);
        }
        assert_eq!(tv.volume, 0);
        tv.select(usize::MAX);
        assert_eq!(tv.selected, 0);
        assert_eq!(Key::phone(3, 7), Key::wire(0x48));
    }
}
