// SPDX-License-Identifier: GPL-2.0-or-later
//! What a phone can know about Google's Cast receiver on this TV before it sends a picture.
//!
//! Every device in the network can announce a receiver with the name of this TV. So `lumo-cast`
//! says by which number the real one announces itself, and `lumo-phone` tells that to the phones
//! that it has paired. The receiver also takes any size and rate, without a word about what the TV
//! can play. That depends on its decoder, so the chips say whether they take the movies.
//!
//! Both are in `state` as long as the owner lets the receiver run, and stay while the TV only looks
//! switched off.
use super::Tv;
use lumo_line::cast::video::Code;
use lumo_line::json::Value;

/// The usual sizes of a screen, the largest first.
const SIZES: [[u16; 2]; 4] = [[3840, 2160], [2560, 1440], [1920, 1080], [1280, 720]];

/// The largest picture that the TV's decoder takes from a phone, and how often per second. A phone
/// sends H.264, and in that code the decoder manages less than in those of films.
///
/// The main processor can also decode H.264, but not even half of that in time. Then a phone hears
/// nothing and has to send what every receiver can show, 1280x720 with 30 pictures per second.
fn largest() -> Option<String> {
    let mut sizes = SIZES.into_iter();
    sizes.find_map(|[width, height]| {
        let rate = Code::H264.rate([width, height])?;
        Some(format!("{width}x{height}@{rate}"))
    })
}

#[derive(Clone, Debug, Default)]
pub(super) struct Receiver {
    pub(super) number: Option<String>,
    /// Whether the TV's own decoder takes the movies.
    has_decoder: bool,
}

impl Tv {
    /// `worker::News::Movies`.
    pub fn takes_movies(&mut self, has_decoder: bool) {
        self.receiver.has_decoder = has_decoder;
    }

    /// Take the number. False if it is none: 32 hexadecimal digits, and not only zeros. The receiver
    /// talks to the whole network, so what it calls itself is not to be trusted.
    pub(super) fn meet_receiver(&mut self, number: &str) -> bool {
        let is_digit = |digit: u8| matches!(digit, b'0'..=b'9' | b'a'..=b'f');
        let is_one = number.len() == 32
            && number.bytes().all(is_digit)
            && number.bytes().any(|digit| digit != b'0');
        if is_one {
            // The launcher reads this from disk before the receiver
            // starts. Its first app event establishes readiness.
            self.receiver.number = Some(number.into());
        }
        is_one
    }

    pub(super) fn describe_receiver(&self) -> Value {
        let number = self.receiver.number.as_deref();
        let Some(number) = number.filter(|_| self.may_cast()) else {
            return Value::Nothing;
        };
        let video = largest().filter(|_| self.receiver.has_decoder);
        Value::Object(vec![("number", number.into()), ("video", video.into())])
    }
}
