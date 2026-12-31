// SPDX-License-Identifier: GPL-2.0-or-later
//! How the pages say what a `library` knows: times, numbers of episodes, languages, tracks, and
//! whether the TV gets a film as it is.
use crate::library::{Item, Kind, Medium, Picture, Range, Title, Track};
use std::time::Duration;

/// A text of a server as one line of at most `limit` letters. `None` if nothing can be seen of it.
pub(crate) fn clean(text: &str, limit: usize) -> Option<String> {
    let visible = |ch: &char| {
        !ch.is_control()
            && !matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    // A second time changes nothing. The saved sign-in is checked that way.
    let letters = text.chars().filter(visible);
    let letters = letters.skip_while(|ch| ch.is_whitespace());
    let line: String = letters.take(limit).collect();
    let line = line.trim_end();
    (!line.is_empty()).then(|| line.to_owned())
}

/// How long something is, such as `1 h 32 min`. Less than a minute counts as one.
pub fn long(time: Duration) -> String {
    let minutes = time.as_secs().div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{} min", minutes.max(1)),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// How long something plays, if the server knows it. Many videos have only some seconds.
pub fn length(item: &Item) -> Option<String> {
    let words = if item.kind == Kind::Video {
        place
    } else {
        long
    };
    (!item.length.is_zero()).then(|| words(item.length))
}

/// A place in a film, such as `1:02:05`.
pub fn place(position: Duration) -> String {
    let seconds = position.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Such as `June 2024`.
pub fn month(year: u32, month: u8) -> Option<String> {
    let name = MONTHS.get(usize::from(month).checked_sub(1)?)?;
    Some(format!("{name} {year}"))
}

/// When a photo was taken, such as `June 2, 2024, 10:05`, from a time as `2024-06-02T10:05:00`.
pub fn time(date: &str) -> Option<String> {
    let (day, time) = date.split_once('T')?;
    let mut day = day.splitn(3, '-').map(|part| part.parse::<u32>().ok());
    let (year, month, day) = (day.next()??, day.next()??, day.next()??);
    let mut time = time.splitn(3, ':').map(|part| part.parse::<u32>().ok());
    let (hour, minute) = (time.next()??, time.next()??);
    if !(1..=31).contains(&day) || year == 0 || hour > 23 || minute > 59 {
        return None;
    }
    let name = MONTHS.get(usize::try_from(month).ok()?.checked_sub(1)?)?;
    Some(format!("{name} {day}, {year}, {hour}:{minute:02}"))
}

/// `S2 E4`, as far as the numbers are known.
pub fn number(item: &Item) -> String {
    let part = |letter: &str, number: Option<u32>| number.map(|number| format!("{letter}{number}"));
    let parts = [part("S", item.season), part("E", item.episode)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// An episode with its number and its name. Anything else has only a name.
pub fn numbered(item: &Item) -> String {
    list([Some(number(item)), Some(item.name.clone())])
}

/// The same for somebody who has time to read.
pub fn full_number(item: &Item) -> Option<String> {
    match (item.season, item.episode) {
        (Some(season), Some(episode)) => Some(format!("Season {season}, episode {episode}")),
        (None, Some(episode)) => Some(format!("Episode {episode}")),
        _ => None,
    }
}

/// How much of it is still to see, if somebody has begun.
pub fn left(item: &Item) -> Option<String> {
    let left = item.length.checked_sub(item.position)?;
    (!item.position.is_zero() && !left.is_zero()).then(|| format!("{} left", long(left)))
}

/// How far somebody has come with it. Nothing before the first time, and nothing for music.
pub fn status(item: &Item) -> Option<String> {
    let word = match item.kind {
        Kind::Book | Kind::Chapter => "Heard",
        _ => "Watched",
    };
    let is_over = item.is_seen && !item.kind.is_music();
    left(item).or_else(|| is_over.then(|| word.into()))
}

/// What is known of these, with a point between two of them.
pub fn list<const N: usize>(parts: [Option<String>; N]) -> String {
    let there = parts.into_iter().flatten().filter(|part| !part.is_empty());
    there.collect::<Vec<_>>().join(" · ")
}

/// The name of a language in English, and whether the TV has its letters.
fn language(code: &str) -> Option<(&'static str, bool)> {
    let known = |names: &[(&'static str, &'static str)]| {
        let is_it = |(codes, _): &&(&str, &str)| codes.split(' ').any(|known| known == code);
        names.iter().find(is_it).map(|(_, name)| *name)
    };
    let latin = known(&LATIN).map(|name| (name, true));
    latin.or_else(|| known(&OTHERS).map(|name| (name, false)))
}

/// Keep the same three-letter codes for language preferences when a
/// subtitle on disk uses a short tag such as en or es.
pub(crate) fn subtitle_language(code: &str) -> Option<&'static str> {
    LATIN
        .iter()
        .chain(OTHERS.iter())
        .map(|(tags, _)| *tags)
        .find(|tags| tags.split(' ').any(|tag| tag == code))?
        .split(' ')
        .next()
}

/// ISO 639-2, including alternate codes, then the two-letter tag.
const LATIN: [(&str, &str); 36] = [
    ("eng en", "English"),
    ("spa es", "Spanish"),
    ("fre fra fr", "French"),
    ("ger deu de", "German"),
    ("ita it", "Italian"),
    ("por pt", "Portuguese"),
    ("dut nld nl", "Dutch"),
    ("swe sv", "Swedish"),
    ("nor nob nno no", "Norwegian"),
    ("dan da", "Danish"),
    ("fin fi", "Finnish"),
    ("ice isl is", "Icelandic"),
    ("pol pl", "Polish"),
    ("cze ces cs", "Czech"),
    ("slo slk sk", "Slovak"),
    ("slv sl", "Slovenian"),
    ("hrv hr", "Croatian"),
    ("bos bs", "Bosnian"),
    ("hun hu", "Hungarian"),
    ("rum ron ro", "Romanian"),
    ("tur tr", "Turkish"),
    ("est et", "Estonian"),
    ("lav lv", "Latvian"),
    ("lit lt", "Lithuanian"),
    ("alb sqi sq", "Albanian"),
    ("cat ca", "Catalan"),
    ("baq eus eu", "Basque"),
    ("glg gl", "Galician"),
    ("gle ga", "Irish"),
    ("wel cym cy", "Welsh"),
    ("lat la", "Latin"),
    ("ind id", "Indonesian"),
    ("may msa ms", "Malay"),
    ("fil tgl tl", "Filipino"),
    ("swa sw", "Swahili"),
    ("afr af", "Afrikaans"),
];
const OTHERS: [(&str, &str); 26] = [
    ("rus ru", "Russian"),
    ("ukr uk", "Ukrainian"),
    ("bel be", "Belarusian"),
    ("bul bg", "Bulgarian"),
    ("mac mkd mk", "Macedonian"),
    ("srp sr", "Serbian"),
    ("gre ell el", "Greek"),
    ("heb he", "Hebrew"),
    ("ara ar", "Arabic"),
    ("per fas fa", "Persian"),
    ("urd ur", "Urdu"),
    ("hin hi", "Hindi"),
    ("ben bn", "Bengali"),
    ("pan pa", "Punjabi"),
    ("mar mr", "Marathi"),
    ("tam ta", "Tamil"),
    ("tel te", "Telugu"),
    ("kan kn", "Kannada"),
    ("mal ml", "Malayalam"),
    ("tha th", "Thai"),
    ("vie vi", "Vietnamese"),
    ("chi zho zh", "Chinese"),
    ("jpn ja", "Japanese"),
    ("kor ko", "Korean"),
    ("geo kat ka", "Georgian"),
    ("arm hye hy", "Armenian"),
];

/// What a track is called.
pub fn track(track: &Track) -> String {
    let code = track.language.as_deref();
    let language = code.and_then(language).map(|(name, _)| name);
    match (language, track.name.as_deref()) {
        (Some(language), None) => language.into(),
        // The name often says the language again.
        (Some(language), Some(name)) if name.contains(language) => name.into(),
        (Some(language), Some(name)) => format!("{language}, {name}"),
        (None, Some(name)) => name.into(),
        (None, None) => format!("Track {}", track.number),
    }
}

/// How many channels its sound has, as people say it.
pub fn channels(track: &Track) -> String {
    match track.channels {
        0 => String::new(),
        1 => "Mono".into(),
        2 => "Stereo".into(),
        count @ (6 | 8) => format!("{}.1", count - 1),
        count => format!("{count} channels"),
    }
}

/// Why somebody could not read these subtitles, or nothing.
pub fn obstacle(track: &Track) -> &'static str {
    let code = track.language.as_deref();
    let is_readable = code.and_then(language).is_none_or(|(_, is_latin)| is_latin);
    match track.medium {
        Medium::Subtitles if !is_readable && !track.is_drawn => {
            "The TV has no letters for this language yet."
        }
        _ => "",
    }
}

fn picture(picture: &Picture) -> String {
    // A film from a phone can stand upright.
    let long = picture.width.max(picture.height);
    let short = picture.width.min(picture.height);
    let size = match long.max(short.saturating_mul(16) / 9) {
        3200.. => "4K",
        2240.. => "1440p",
        1600.. => "1080p",
        1200.. => "720p",
        _ => "SD",
    };
    let range = match picture.range {
        Range::Sdr => return size.into(),
        Range::Hdr10 => "HDR10",
        Range::Hlg => "HLG",
        Range::DolbyVision => "Dolby Vision",
    };
    format!("{size} {range}")
}

/// What the TV gets of a film with these tracks, in one honest line. `reduced` says that the server
/// could not make this film in 4K, or not fast enough, so that it now makes it in 1080p.
pub fn form(
    title: &Title,
    sound: Option<&Track>,
    subtitles: Option<&Track>,
    reduced: bool,
) -> String {
    if title.only_picture {
        return format!("{}   ·   Picture only", picture(&title.picture));
    }
    let is_drawn = subtitles.is_some_and(|track| track.is_drawn);
    let is_sound_original = sound.is_none_or(|track| track.is_original);
    let file = picture(&title.picture);
    if title.picture.is_original && !is_drawn {
        let form = if is_sound_original {
            "Plays as it is"
        } else {
            "The server converts the sound"
        };
        return format!("{file}   ·   {form}");
    }
    // A new picture never has HDR, and it is as large as the file unless the server gave up on 4K.
    if reduced && crate::jellyfin::is_large(&title.picture) {
        return "Converted to 1080p".into();
    }
    let size = file.split(' ').next().unwrap_or_default();
    format!("{size}   ·   Converted by the server")
}

/// The beginning of a longer text, up to the end of a word.
pub fn cut(text: &str, letters: usize) -> String {
    if letters == 0 {
        return String::new();
    }
    let Some((limit, next)) = text.char_indices().nth(letters - 1) else {
        return text.into();
    };
    if limit + next.len_utf8() == text.len() {
        return text.into();
    }
    let mut short = text[..limit].to_owned();
    if !next.is_whitespace()
        && !matches!(next, ',' | ';' | ':' | '.' | '-')
        && let Some(end) = short.rfind(char::is_whitespace).filter(|end| *end > 0)
    {
        short.truncate(end);
    }
    let end = short.trim_end_matches([',', ';', ':', '.', '-', ' ']).len();
    short.truncate(end);
    short + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;
    use crate::sample::Sample;

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn a_photo_has_the_time_of_its_place() {
        let photo = "2024-06-02T09:05:59.000Z";
        assert_eq!(time(photo).as_deref(), Some("June 2, 2024, 9:05"));
        assert_eq!(month(1999, 12).as_deref(), Some("December 1999"));
        for wrong in [
            "",
            "2024-06-02",
            "2024-13-02T10:00",
            "2024-06-00T10:00",
            "2024-06-02T24:00",
            "x-06-02T1:1",
            "2024-06-02T10",
        ] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
        assert_eq!((month(2024, 0), month(2024, 13)), (None, None));
    }

    #[test]
    fn times_are_as_long_as_they_have_to_be() {
        for (seconds, expected) in [
            (0, "1 min"),
            (61, "2 min"),
            (3600, "1 h"),
            (5520, "1 h 32 min"),
        ] {
            assert_eq!(long(Duration::from_secs(seconds)), expected);
        }
        for (seconds, expected) in [(0, "0:00"), (65, "1:05"), (3725, "1:02:05")] {
            assert_eq!(place(Duration::from_secs(seconds)), expected);
        }
    }

    #[test]
    fn an_episode_has_its_numbers_and_a_film_what_is_left() {
        let home = Sample::default().home().unwrap();
        let [film, episode] = &home.begun[..] else {
            panic!()
        };
        assert_eq!((number(film), full_number(film)), (String::new(), None));
        assert_eq!(left(film).as_deref(), Some("49 min left"));
        assert_eq!(number(episode), "S2 E4");
        assert_eq!(full_number(episode).as_deref(), Some("Season 2, episode 4"));
        assert_eq!(left(&home.next[0]), None);
        let special = Item {
            season: None,
            ..episode.clone()
        };
        assert_eq!(number(&special), "E4");
        assert_eq!(full_number(&special).as_deref(), Some("Episode 4"));
        let over = Item {
            position: film.length + MINUTE,
            ..film.clone()
        };
        assert_eq!(left(&over), None);
    }

    #[test]
    fn a_track_is_called_what_people_call_it() {
        let named = |code: Option<&str>, name: Option<&str>, medium, channels| Track {
            number: 3,
            medium,
            language: code.map(Into::into),
            name: name.map(Into::into),
            channels,
            is_original: true,
            is_usual: false,
            is_drawn: false,
        };
        let sound = |code, name, count| named(code, name, Medium::Sound, count);
        for (track, title, note) in [
            (sound(Some("eng"), None, 6), "English", "5.1"),
            (
                sound(Some("deu"), Some("Kommentar"), 2),
                "German, Kommentar",
                "Stereo",
            ),
            (
                sound(Some("eng"), Some("English (Atmos)"), 8),
                "English (Atmos)",
                "7.1",
            ),
            (sound(None, Some("Music"), 4), "Music", "4 channels"),
            (sound(Some("xyz"), None, 1), "Track 3", "Mono"),
        ] {
            let found = (super::track(&track), super::channels(&track));
            assert_eq!(found, (title.into(), note.into()));
            assert_eq!(obstacle(&track), "");
        }
        let words = |code| obstacle(&named(Some(code), None, Medium::Subtitles, 0));
        assert_eq!([words("ger"), words("zxx")], [""; 2]);
        assert!(words("ell").contains("no letters"));
        assert_eq!(obstacle(&sound(Some("ell"), None, 2)), "");
    }

    #[test]
    fn one_line_says_what_the_server_has_to_do() {
        let mut sample = Sample::default();
        let mut form = |name: &str| {
            let id = sample.search(name).unwrap().remove(0).id;
            let mut title = sample.title(&id).unwrap();
            let sound = title.tracks[0].clone();
            let first = super::form(&title, Some(&sound), None, false);
            title.picture.is_original = false;
            title.picture.range = Range::DolbyVision;
            [first, super::form(&title, Some(&sound), None, false)]
        };
        assert_eq!(
            form("Blue Hour"),
            [
                "4K HDR10   ·   Plays as it is",
                "4K   ·   Converted by the server",
            ]
        );
        assert_eq!(
            form("Night Flight"),
            [
                "1080p   ·   The server converts the sound",
                "1080p   ·   Converted by the server",
            ]
        );
        let blue = sample.search("Blue").unwrap().remove(0).id;
        let title = sample.title(&blue).unwrap();
        let of = |track: &Track| super::form(&title, Some(&title.tracks[0]), Some(track), false);
        assert_eq!(of(&title.tracks[2]), "4K HDR10   ·   Plays as it is");
        let mut disc = title.tracks[4].clone();
        assert_eq!(of(&disc), "4K   ·   Converted by the server");
        let slow = super::form(&title, Some(&title.tracks[0]), Some(&disc), true);
        assert_eq!(slow, "Converted to 1080p");
        // The TV needs no letters for these.
        disc.language = Some("ell".into());
        assert_eq!(obstacle(&disc), "");
        let wide = Picture {
            width: 3840,
            height: 1606,
            range: Range::Sdr,
            is_original: true,
        };
        assert_eq!(picture(&wide), "4K");
        let old = Picture {
            width: 1440,
            height: 1080,
            ..wide
        };
        assert_eq!(picture(&old), "1080p");
    }

    #[test]
    fn a_picture_on_its_side_has_the_same_size() {
        for (width, height, size) in [
            (2160, 3840, "4K"),
            (1080, 1920, "1080p"),
            (720, 1280, "720p"),
            (480, 854, "SD"),
        ] {
            for (width, height) in [(width, height), (height, width)] {
                let range = Range::Sdr;
                let film = Picture {
                    width,
                    height,
                    range,
                    is_original: true,
                };
                assert_eq!(picture(&film), size, "{width}x{height}");
            }
        }
    }

    #[test]
    fn a_text_ends_with_a_word() {
        assert_eq!(
            cut("The last ferry has left.", 30),
            "The last ferry has left."
        );
        assert_eq!(cut("The last ferry, it has left.", 16), "The last ferry…");
        assert_eq!(cut("Überfahrtsgesellschaft", 5), "Über…");
        assert_eq!(cut("Short", 0), "");
        assert_eq!(cut("Stars", 1), "…");
        assert_eq!(cut("Qué tal", 7), "Qué tal");
        assert_eq!(cut("Time to go home", 11), "Time to go…");
        assert_eq!(cut("Time to go home", 10), "Time to…");
        let ferry = cut("The last ferry has left.", 20);
        assert!(ferry.chars().count() <= 20, "{ferry}");
    }
}
