// SPDX-License-Identifier: GPL-2.0-or-later
//! Four bytes retained across cold boots in one virtual lab window.
//! Only display and sound preferences belong here. No device identity,
//! pairing material, account data or playback history.
use crate::{
    captions::Size,
    tv::{INPUTS, Tv},
    uio::{Device, Region},
};

const OFFSET: usize = 24; // Reserved word in the virtual media control page.
const VERSION: u32 = 0x4c53_4000;

fn encode(tv: &Tv) -> u32 {
    VERSION
        | tv.selected as u32
        | (u32::from(tv.volume) << 3)
        | (u32::from(tv.muted) << 10)
        | (u32::from(tv.wake_on_input) << 11)
        | ((tv.captions as u32) << 12)
}

fn restore(tv: &mut Tv, word: u32) {
    let selected = (word & 7) as usize;
    let volume = ((word >> 3) & 127) as u8;
    if word & 0xffff_c000 != VERSION || selected >= INPUTS.len() || volume > 100 {
        return;
    }
    tv.captions = match (word >> 12) & 3 {
        0 => Size::Off,
        1 => Size::Standard,
        2 => Size::Large,
        _ => return,
    };
    tv.selected = selected;
    tv.focus = selected;
    tv.volume = volume;
    tv.muted = word & (1 << 10) != 0;
    tv.wake_on_input = word & (1 << 11) != 0;
}

pub struct Settings(Region);

impl Settings {
    pub fn open(tv: &mut Tv) -> Option<Self> {
        let page = Device::open("virtual-media").ok()?.map(0, 4096).ok()?;
        restore(tv, page.word(OFFSET));
        Some(Self(page))
    }

    pub fn update(&self, tv: &Tv, last: &Tv) {
        let word = encode(tv);
        if word != encode(last) {
            self.0.put_word(OFFSET, word);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tv::{Link, Page};

    #[test]
    fn cold_boot_keeps_preferences_and_always_starts_unpaired() {
        for input in 0..INPUTS.len() {
            for volume in [0, 1, 20, 50, 100] {
                for (muted, wake_on_input) in
                    [(true, true), (true, false), (false, true), (false, false)]
                {
                    let old = Tv {
                        selected: input,
                        captions: if muted { Size::Large } else { Size::Standard },
                        volume,
                        muted,
                        wake_on_input,
                        paired: Some(Link::Bluetooth),
                        page: Page::Input,
                        ..Tv::default()
                    };
                    let mut new = Tv::default();
                    restore(&mut new, encode(&old));
                    assert_eq!(
                        (new.selected, new.focus, new.volume),
                        (input, input, volume)
                    );
                    assert_eq!((new.muted, new.wake_on_input), (muted, wake_on_input));
                    assert!(new.captions == old.captions);
                    assert!(new.paired.is_none() && new.page == Page::Setup);
                }
            }
        }
    }

    #[test]
    fn ignore_erased_unsupported_and_invalid_settings_as_a_unit() {
        for word in [
            0,
            u32::MAX,
            VERSION | 7,
            VERSION | (101 << 3),
            VERSION ^ 0x4000,
            VERSION | 0x3000,
        ] {
            let mut tv = Tv::default();
            restore(&mut tv, word);
            assert!(tv == Tv::default());
        }
    }
}
