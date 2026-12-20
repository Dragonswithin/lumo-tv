// SPDX-License-Identifier: GPL-2.0-or-later
//! A single input path for Lumo Remote, the rear panel and IR.
use crate::captions::Size;
use crate::video::{Playback, Selection, Signal};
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
// The player is a Home action, never a physical input in the phone API.
pub const PREVIEW: usize = INPUTS.len();
pub const JELLYFIN: usize = PREVIEW + 1;
pub const WATCHLIST: usize = JELLYFIN + 1;
pub const APPS: usize = WATCHLIST + 1;
pub const BROWSER: usize = APPS + 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Seek {
    Backward,
    Forward,
    Absolute(Duration),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Film {
    pub name: String,
    pub resume: Duration,
    pub timeline: crate::media::Timeline,
    pub has_720p_option: bool,
    pub conversion: bool,
    pub hdr: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Library {
    pub code: Option<String>,
    pub titles: Vec<Film>,
    pub prefer_720: bool,
    pub subtitle: Option<u16>,
    pub audio_pair: Option<[u16; 2]>,
    pub prefer_alternate: bool,
    pub selection_note: Option<&'static str>,
    pub row: usize,
    pub problem: Option<&'static str>,
}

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
    Apps,
    Browser,
    Opening,
    AppError,
    SignIn,
    Manual,
    Authorizing,
    Library,
    Download,
    LibraryError,
    Player,
    Paused,
    PlayerError,
    About,
    Input,
    Asleep,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Tv {
    pub page: Page,
    pub focus: usize,
    pub selected: usize,
    pub wake_on_input: bool,
    pub volume: u8,
    pub muted: bool,
    pub captions: Size,
    pub paired: Option<Link>,
    pub choice: Link,
    pub audio_until: Option<Instant>,
    pub input_revision: u32,
    pub signal: Signal,
    pub video_until: Option<Instant>,
    pub apps: crate::apps::State,
    pub library: Option<Library>,
    pub seek: Option<Seek>,
}

impl Default for Tv {
    fn default() -> Self {
        Self {
            page: Page::Setup,
            focus: 0,
            selected: 0,
            wake_on_input: false,
            volume: 20,
            muted: false,
            captions: Size::Off,
            paired: None,
            choice: Link::Wifi,
            audio_until: None,
            input_revision: 1,
            signal: Signal::Unavailable,
            video_until: None,
            apps: Default::default(),
            library: None,
            seek: None,
        }
    }
}

impl Tv {
    pub fn in_player(&self) -> bool {
        matches!(self.page, Page::Player | Page::Paused)
    }

    pub fn receiving(&self) -> bool {
        self.focus == JELLYFIN
            && (matches!(self.page, Page::Library | Page::Download) || self.in_player())
    }

    pub fn audio_pair(&self) -> Option<[u16; 2]> {
        if self.focus == JELLYFIN && self.in_player() {
            self.library.as_ref()?.audio_pair
        } else {
            None
        }
    }

    pub fn alternate_audio(&self) -> bool {
        self.audio_pair().is_some() && self.library.as_ref().is_some_and(|l| l.prefer_alternate)
    }

    pub fn conversion(&self) -> bool {
        self.focus == JELLYFIN
            && self
                .library
                .as_ref()
                .and_then(|lib| lib.titles.get(lib.row))
                .is_some_and(|film| film.conversion)
    }

    pub fn title(&self) -> &str {
        if self.focus == JELLYFIN
            && let Some(lib) = &self.library
        {
            return lib
                .titles
                .get(lib.row)
                .map_or("Jellyfin", |film| film.name.as_str());
        }
        "First Light"
    }

    pub fn home_card(&self, index: usize) -> bool {
        index == PREVIEW
            || (self.apps.enabled
                && match index {
                    JELLYFIN => self.apps.version != 0,
                    WATCHLIST => self.apps.watchlist,
                    APPS | BROWSER => true,
                    _ => false,
                })
    }

    pub fn text_focus(&self) -> bool {
        matches!(self.page, Page::Browser | Page::Library) && self.apps.selecting()
    }

    pub fn open_library(&mut self) {
        if let Some(lib) = &mut self.library {
            lib.problem = None;
            lib.code = None;
            self.page = if lib.titles.is_empty() {
                Page::SignIn
            } else {
                Page::Library
            };
        }
    }

    pub fn tuning(&self) -> Option<Selection> {
        (self.page == Page::Input && self.paired.is_some() && Selection::supported(self.selected))
            .then_some(Selection {
                input: self.selected,
                revision: self.input_revision,
            })
    }

    pub fn playback(&self) -> Option<Playback> {
        self.tuning().map(|selection| Playback {
            selection,
            volume: self.volume,
            muted: self.muted,
        })
    }

    pub fn measure(&mut self, selection: Selection, signal: Signal, now: Instant) -> bool {
        if self.tuning() != Some(selection) {
            return false;
        }
        self.signal = signal;
        self.video_until =
            matches!(signal, Signal::Live(..)).then_some(now + Duration::from_secs(2));
        true
    }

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
                if self.paired.is_none() {
                    self.page = Setup;
                } else if self.wake_on_input && key != Home {
                    self.select(self.selected);
                } else {
                    self.focus = self.selected;
                    self.page = Sources;
                }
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
            Back if self.focus == BROWSER
                && (self.in_player() || self.page == Page::PlayerError) =>
            {
                self.page = Page::Browser;
                self.audio_until = None;
            }
            Back if self.focus == JELLYFIN && (self.in_player() || self.page == Page::Download) => {
                self.page = Page::Library;
                self.audio_until = None;
            }
            Back | Ok | Down | Up | Left | Right if self.page == Page::Apps => {
                crate::apps::manage(self, key)
            }
            Back if matches!(
                self.page,
                Page::SignIn
                    | Page::Manual
                    | Page::Authorizing
                    | Page::Library
                    | Page::LibraryError
                    | Page::Opening
                    | Page::Browser
                    | Page::AppError
            ) =>
            {
                self.page = Sources;
                self.audio_until = None;
            }
            Back if self.in_player() || self.page == Page::PlayerError => {
                self.focus = PREVIEW;
                self.page = Sources;
                self.audio_until = None;
            }
            Home | Back => {
                self.focus = self.selected;
                self.page = Sources;
                self.audio_until = None;
            }
            Info if self.page == Page::Input => {
                if matches!(self.signal, Signal::Live(..)) {
                    self.video_until = Some(now + Duration::from_secs(3));
                }
            }
            Info if self.in_player() => {
                self.video_until = self
                    .video_until
                    .is_none()
                    .then_some(now + Duration::from_secs(5));
            }
            Info | Menu => self.page = if self.page == About { Sources } else { About },
            Input => {
                if self.page == Sources && self.focus < INPUTS.len() {
                    self.focus = (self.focus + 1) % INPUTS.len();
                } else {
                    self.focus = self.selected;
                    self.page = Sources;
                }
            }
            Ok | Up | Down | Left | Right if matches!(self.page, Page::Browser | Page::Library) => {
                self.apps.key(key)
            }
            Ok => match self.page {
                Sources if self.focus == PREVIEW => self.page = Page::Player,
                Sources if self.focus == APPS && self.apps.enabled => self.page = Page::Apps,
                Sources if self.home_card(self.focus) => self.page = Page::Opening,
                Page::Opening => {}
                Page::AppError => self.page = Page::Opening,
                Page::LibraryError => self.open_library(),
                Page::SignIn | Page::Manual | Page::Authorizing | Page::Download => {}
                Page::PlayerError => self.page = Page::Player,
                Sources => self.select(self.focus),
                Page::Player => self.page = Page::Paused,
                Page::Paused => self.page = Page::Player,
                About => self.hold_input(now),
                _ => self.page = Sources,
            },
            Down if matches!(self.page, Page::SignIn | Page::LibraryError)
                && self.focus == JELLYFIN
                && self.library.as_ref().is_some_and(|l| l.titles.is_empty()) =>
            {
                if let Some(lib) = &mut self.library {
                    lib.problem = None;
                    lib.code = None;
                }
                self.page = Page::Manual;
            }
            Up if self.page == Page::Manual => self.open_library(),
            Up if self.in_player() => self.captions = self.captions.next(),
            Down if self.in_player() => self.captions = Size::Off,
            Up if self.page == Sources && self.focus < PREVIEW => self.focus = PREVIEW,
            Left | Right if self.video_until.is_some() && self.audio_pair().is_some() => {
                if let Some(lib) = &mut self.library {
                    lib.prefer_alternate = key == Right;
                    self.video_until = Some(now + Duration::from_secs(5));
                }
            }
            Left | Right if self.in_player() => {
                self.seek = Some(if key == Left {
                    Seek::Backward
                } else {
                    Seek::Forward
                });
            }
            Down if self.page == Sources && self.focus >= PREVIEW => self.focus = self.selected,
            Down if self.page == About => self.page = Sources,
            Left | Right if self.page == About => self.wake_on_input = key == Right,
            Left | Right if self.page == Sources && self.focus >= PREVIEW => {
                if self.apps.enabled {
                    let step = if key == Left { -1 } else { 1 };
                    loop {
                        self.focus = self
                            .focus
                            .saturating_add_signed(step)
                            .clamp(PREVIEW, BROWSER);
                        if self.home_card(self.focus) {
                            break;
                        }
                    }
                }
            }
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
    fn info_switches_only_a_real_pair_without_seeking() {
        let now = Instant::now();
        let mut tv = Tv {
            page: Page::Paused,
            paired: Some(Link::Wifi),
            focus: JELLYFIN,
            library: Some(Library {
                audio_pair: Some([2, 3]),
                ..Library::default()
            }),
            ..Tv::default()
        };
        tv.key(Key::Info, now);
        tv.key(Key::Right, now);
        assert!(tv.alternate_audio() && tv.seek.is_none());
        tv.key(Key::Left, now);
        assert!(!tv.alternate_audio() && tv.seek.is_none());
        tv.key(Key::Right, now);
        tv.key(Key::Info, now);
        tv.key(Key::Right, now);
        assert!(tv.alternate_audio() && tv.seek.take() == Some(Seek::Forward));
        tv.focus = PREVIEW;
        tv.key(Key::Info, now);
        tv.key(Key::Left, now);
        assert!(!tv.alternate_audio() && tv.seek == Some(Seek::Backward));
    }

    #[test]
    fn player_preserves_the_last_input_and_releases_it_on_exit() {
        let now = Instant::now();
        let mut tv = Tv {
            paired: Some(Link::Wifi),
            ..Tv::default()
        };
        tv.select(3);
        let previous = tv.tuning().unwrap();
        tv.key(Key::Home, now);
        tv.key(Key::Up, now);
        tv.key(Key::Down, now);
        assert_eq!(tv.focus, 3);
        tv.key(Key::Up, now);
        tv.key(Key::Ok, now);
        assert_eq!(tv.page, Page::Player);
        assert_eq!(tv.tuning(), None);
        assert_eq!(tv.selected, 3);
        tv.key(Key::Ok, now);
        tv.key(Key::Mute, now);
        assert!(tv.muted && tv.page == Page::Paused);
        tv.key(Key::Ok, now);
        assert_eq!(tv.page, Page::Player);
        tv.key(Key::Back, now);
        assert_eq!((tv.page, tv.focus), (Page::Home, PREVIEW));
        tv.key(Key::Ok, now);
        tv.key(Key::Source(3), now);
        assert!(tv.tuning().is_some() && tv.tuning() != Some(previous));
        assert!(!tv.in_player());
    }
    #[test]
    fn wake_choice_retunes_the_last_input_and_home_always_opens_home() {
        let now = Instant::now();
        let mut tv = Tv {
            paired: Some(Link::Bluetooth),
            ..Tv::default()
        };
        tv.select(4);
        let initial = tv.tuning().unwrap();
        tv.key(Key::Toggle, now);
        tv.key(Key::Toggle, now);
        assert_eq!(tv.page, Page::Home);
        tv.key(Key::Menu, now);
        tv.key(Key::Right, now);
        tv.key(Key::Toggle, now);
        tv.key(Key::Power(true), now);
        assert_eq!((tv.page, tv.selected), (Page::Input, 4));
        assert_ne!(tv.tuning().unwrap(), initial);
        tv.key(Key::Toggle, now);
        tv.key(Key::Home, now);
        assert_eq!(tv.page, Page::Home);
        tv.key(Key::Menu, now);
        tv.key(Key::Left, now);
        assert!(!tv.wake_on_input);
    }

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
    fn ignore_stale_measurements_on_return_to_the_same_input() {
        let now = Instant::now();
        let mut tv = Tv::default();
        tv.select(4);
        assert_eq!(tv.tuning(), None);
        tv.paired = Some(Link::Wifi);
        let first = tv.tuning().unwrap();
        tv.key(Key::Back, now);
        assert!(!tv.measure(first, Signal::Failed, now));
        tv.select(4);
        assert!(!tv.measure(first, Signal::Failed, now));
        assert!(tv.measure(tv.tuning().unwrap(), Signal::Unplugged, now));
        assert_eq!(tv.signal, Signal::Unplugged);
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
