// SPDX-License-Identifier: GPL-2.0-or-later
//! The line from the picture processor to the frame converter.
//!
//! It has eight lanes. A picture uses as many of them as its size and rate need, and
//! both ends must have the same number. After a change the converter has to measure how
//! late each lane is, and two seconds have to pass before that. A picture that is already
//! there would wait for them. So the converter hears the number as early as possible, while
//! the picture is still on its way: `Link` remembers how many lanes each socket needed last
//! and lets the converter `expect` as many as soon as somebody chooses that socket. If the
//! picture `need`s another number, the converter hears it at the first sight of the signal. The
//! processor's end changes with the picture itself. Until then, the converter waits for lanes
//! that nobody uses, as it also does when a large picture ends.
//!
//! The line does not say in which form it carries the colors, so both ends have to hear that
//! too, see `color`.
//!
//! `Link` never waits. The owner sets it up for a new picture, asks `settled` until the
//! picture can be shown, and then lets it `look_after` the line.
//!
//! Whether the right picture is on the line, only the converter can say. The processor
//! calls its output 1080p even while it sends 4K. The converter measures the columns, the
//! lines and the rate of what arrives, and looks them up in a list of its own. So
//! `look_after` compares its answer with what the lanes were set up for. If the picture was
//! right before, the lanes are disturbed, and measuring them again helps. If it never was,
//! the processor sends it wrongly, see `arrival`.
//!
//! While the processor shows only a layer of its own, no signal tells the number of lanes. The TV
//! showed that it sends 1080p at 60 Hz then: the converter saw nothing over eight lanes and the
//! picture over two. Movies from the TV's own decoder bring all lanes, see `picture::movie`.
//!
//! Both remedies can take a good picture from the screen. So they need an answer that is known
//! to mean a wrong one, for some seconds. What the converter in the TV says about most
//! pictures is not known yet, and an unexpected answer only goes into the log. If no remedy
//! changes a wrong one, it does not say anything about the picture either, see `useless`.
use crate::chips::{Chips, Step};
use crate::input::{Input, Path};
use crate::note;
use crate::signal::{Signal, is_none};
use std::time::{Duration, Instant};

/// Functions of the picture processor.
mod chip {
    use crate::chip::Call;
    /// Sends the picture over the line at all.
    pub const OPEN: Call = Call::picture("HDMITX_ForceVideoPath");
    /// The transmitter: switch it on, what goes in, what comes out, and no pattern of
    /// its own.
    pub const TRANSMIT: Call = Call::picture("HDMITX_SystemControl");
    pub const TAKE: Call = Call::picture("HDMITX_SetInputSignal");
    pub const GIVE: Call = Call::picture("HDMITX_SetSignal");
    pub const PATTERN: Call = Call::picture("HDMITX_SetTestPatternMode");
    /// The form of the colors that it sends.
    pub const COLOR: Call = Call::picture("SetUserFormat");
}

/// Messages to the converter.
mod converter {
    /// The form of the colors that arrive. It counts for the source on the screen, whichever
    /// that is, and replaces what the converter knows about it.
    pub const COLOR: u16 = 0x0503;
    pub const SIGNAL: u16 = 0x0506;
    pub const LANES: u16 = 0x050d;
    /// The size of the picture before the processor made it larger for the line. The converter
    /// chooses its tables for fine details by it: those for 720 and 1080 lines, for 4K, or for
    /// smaller pictures. HDMI-5 has no such message and keeps the last ones.
    pub const SIZE: u16 = 0x052e;
    pub const ADJUST_4K: u16 = 0x0536;
    pub const MEASURE_LANES: u16 = 0x053a;
}

/// What the converter hears about the size while there is no picture: the tables for 1080 lines.
const NO_SIZE: [u8; 10] = [2, 0, 2, 0, 2, 0, 0, 0, 0, 0];
/// How long after a change of their number the converter can measure the lanes.
const SETTLE: Duration = Duration::from_secs(2);
/// All lanes, for a 4K picture, and half of them, for a fast one. Most devices at a 4K TV send
/// 4K.
const ALL: u8 = 8;
const HALF: u8 = 4;
/// The lanes for every other picture.
const FEW: u8 = 2;
/// The sockets whose picture comes over the line.
const SOCKETS: usize = 4;
/// How often to check that the converter still sees the picture, and how often while that is in
/// doubt. The sound has to wait for each question, so a line that works hears few of them. If it
/// fails, help comes after about ten seconds, `PATIENCE` included.
const CHECK: Duration = Duration::from_secs(5);
const DOUBT_CHECK: Duration = Duration::from_secs(1);
/// The same while nothing but a page or movie from inside the TV is on its way. No sound waits then.
const ARRIVAL_CHECK: Duration = Duration::from_millis(100);
/// How long the converter has to miss the picture before that counts. The one in the TV had
/// recognized a new one when it was asked for the first time, after 2.9 seconds.
const PATIENCE: Duration = Duration::from_secs(5);
/// From so many pictures per second on, 1080p needs half of the lanes. The converter has to
/// see such a rate, too.
const FAST: u16 = 100;
/// How many measurements of the lanes in a row may fail. Each of them can disturb the picture,
/// so one that does not help must not go on for ever.
const REPAIRS: u8 = 3;
/// An unexpected answer counts when it comes for the second time. The first one can be from the
/// time in which the converter finds out what arrives.
const STEADY_ANSWER: u8 = 2;
/// Only 4K has so many columns. The processor sends everything else with 1920.
const LARGE_WIDTH: u16 = 3840;
/// The converter's number for the processor among its sources.
const PROCESSOR: u8 = 5;
/// Measure the lanes again although their number is the same.
const AGAIN: u8 = 0x80;

/// The processor's numbers for the pictures at its transmitter.
const SMALL: u32 = 0x83;
const LARGE: u32 = 0x186;
const OUTPUT: u32 = 0x61;
const RATE: u8 = 60;

/// The form in which the colors cross the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colors {
    /// The processor works with one color for two neighbors, which is enough for nearly all
    /// pictures from a camera, and sends the result as RGB.
    Shared,
    /// It was told to keep the color of every pixel, and sends that apart from the brightness
    /// (4:4:4).
    Kept,
    /// It does the same without being told. That is so with every timing of computers, see
    /// `signal::is_of_computers`.
    OfComputers,
}

impl Colors {
    /// What the processor hears for it, and what the converter.
    fn numbers(self) -> (u32, u8) {
        match self {
            Self::Shared => (9, 6),
            Self::Kept => (1, 8),
            Self::OfComputers => (9, 8),
        }
    }
}

pub struct Link {
    /// The number of lanes that the converter expects, 0 before it has heard one.
    lanes: u8,
    /// How many the last picture of each socket needed, 0 if there was none.
    usual: [u8; SOCKETS],
    /// When the converter heard another number, until it has measured the lanes.
    changed: Option<Instant>,
    /// Whether it has to measure them although their number is the same.
    again: bool,
    checked: Instant,
    /// Since when the converter misses the present picture. A new one begins like that.
    doubt: Option<Instant>,
    /// Whether nothing was wrong with the present picture before.
    was_right: bool,
    /// How many remedies it has had in a row, and how many answers were unexpected.
    tried: u8,
    unexpected: u8,
    /// With so many lanes, no remedy has changed the converter's answer. All three numbers are
    /// powers of two, so each of them has a bit here.
    useless: u8,
    /// What the processor and the converter have heard about the colors. Both are unknown
    /// after the start.
    sent: Option<u32>,
    expected: Option<u8>,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            lanes: 0,
            usual: [0; SOCKETS],
            changed: None,
            again: false,
            checked: Instant::now(),
            doubt: None,
            was_right: false,
            tried: 0,
            unexpected: 0,
            useless: 0,
            sent: None,
            expected: None,
        }
    }
}

/// What an answer of the converter means for the picture on the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sight {
    Right,
    /// Nothing, something that the converter cannot make out, or a picture with long lines
    /// where the processor should send short ones.
    Wrong,
    /// Nobody knows.
    Unexpected,
}

/// What helps when the converter does not see the right picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Remedy {
    /// Measure the lanes again.
    Lanes,
    /// Let the processor start again with the signal.
    Signal,
}

impl Link {
    /// Open the line once after the start of the TV. It carries no picture yet.
    pub fn open(&self, chips: &Chips) {
        chips.call(chip::OPEN, &[1]);
        chips.tell(converter::SIZE, &NO_SIZE);
    }

    /// What the converter has to hear after its start so that its end of the line is ready for
    /// the first picture. If the processor does not know that yet, it is probably a 4K picture.
    pub fn begin(&mut self, picture: Option<Signal>) -> Vec<Step> {
        self.use_lanes(picture.map_or(ALL, lanes))
    }

    /// The same when somebody has chosen the socket with this source: another picture like its
    /// last.
    pub fn expect(&mut self, source: u32) -> Vec<Step> {
        match self.usual[place(source)] {
            0 => Vec::new(),
            lanes => self.use_lanes(lanes),
        }
    }

    /// The same as soon as the processor has recognized this signal of the socket.
    pub fn need(&mut self, source: u32, signal: Signal) -> Vec<Step> {
        let lanes = lanes(signal);
        self.usual[place(source)] = lanes;
        self.use_lanes(lanes)
    }

    /// The same for a picture from inside the TV: a page alone, or movies from the TV's own
    /// decoder, for which the processor uses `all` lanes whatever their size is.
    pub fn own(&mut self, all: bool) -> Vec<Step> {
        self.use_lanes(if all { ALL } else { FEW })
    }

    fn use_lanes(&mut self, lanes: u8) -> Vec<Step> {
        if lanes == self.lanes {
            return Vec::new();
        }
        (self.lanes, self.changed) = (lanes, Some(Instant::now()));
        vec![Step::Tell(converter::LANES, vec![lanes, 0, 0])]
    }

    /// Prepare the line for a new picture. The converter has heard the lanes that it `need`s.
    pub fn set_up(&mut self, chips: &Chips, path: Path, signal: Signal) {
        let large = signal.height == 2160 || path == Path::Inside && self.lanes == ALL;
        if path != Path::Converter {
            chips.tell(converter::SIZE, &size(signal));
        }
        // The transmitter also gives the time for Lumo's layer, so it matters for HDMI-5.
        let input = if large { LARGE } else { SMALL };
        chips.call(chip::TRANSMIT, &[1]);
        chips.call(chip::TAKE, &[input, RATE.into()]);
        chips.call(chip::GIVE, &[OUTPUT, RATE.into()]);
        chips.call(chip::PATTERN, &[1]);
        if large {
            chips.tell(converter::ADJUST_4K, &[PROCESSOR, OUTPUT as u8, RATE, 0]);
        }
        (self.checked, self.doubt, self.was_right) = (Instant::now(), None, false);
        (self.tried, self.unexpected) = (0, 0);
    }

    /// Another picture comes over the same lanes, without a break.
    pub fn resize(&self, chips: &Chips, signal: Signal) {
        chips.tell(converter::SIZE, &size(signal));
    }

    /// The processor starts again with the signal. The lanes are measured again with it. That
    /// takes no more time, and maybe the last measurement was wrong and not the signal.
    pub fn start_again(&mut self) {
        (self.changed, self.again) = (Some(Instant::now()), true);
    }

    /// What both ends have to hear about this form of the colors. If they disagree, dark gray
    /// turns purple. So `Colors::Kept` is only for a device that sends a color for every pixel:
    /// with any other, the processor stays with its usual form and does not say so. The
    /// converter would take the message for HDMI-5 if that is on the screen, and it reads the
    /// form of that socket by itself. So there is nothing to say for it, and what the line's
    /// end knows stays as it is.
    pub fn color(&mut self, path: Path, colors: Colors) -> Vec<Step> {
        if path == Path::Converter {
            return Vec::new();
        }
        let (sent, expected) = colors.numbers();
        let mut steps = Vec::new();
        if self.sent.replace(sent) != Some(sent) {
            steps.push(Step::Call(chip::COLOR, vec![sent]));
        }
        if self.expected.replace(expected) != Some(expected) {
            steps.push(Step::Tell(converter::COLOR, vec![expected]));
        }
        steps
    }

    /// The converter was told to take its picture from the line. With that it forgets in
    /// which form the colors arrive.
    pub fn chosen_again(&mut self) {
        self.expected = None;
    }

    /// Whether the picture can be shown. This finishes a change of the lanes when it is
    /// time for that. The picture of HDMI-5 never waits for them, because it does not use the
    /// line.
    pub fn settled(&mut self, chips: &Chips, path: Path) -> bool {
        if path == Path::Converter {
            return true;
        }
        if let Some(since) = self.changed {
            if since.elapsed() < SETTLE && !(path == Path::Inside && self.arrives(chips)) {
                return false;
            }
            let again = if self.again { AGAIN } else { 0 };
            chips.tell(
                converter::MEASURE_LANES,
                &[PROCESSOR, self.lanes | again, 0],
            );
            if path == Path::Inside {
                let (lanes, time) = (self.lanes, since.elapsed());
                note!("{lanes} lanes for Chromecast after {time:?}");
            }
            (self.changed, self.again) = (None, false);
        }
        self.checked = Instant::now();
        self.doubt = (!self.is_useless()).then_some(self.checked);
        true
    }

    /// Whether the converter already sees the right picture over the new lanes. Nobody has to wait
    /// longer then.
    fn arrives(&mut self, chips: &Chips) -> bool {
        if self.checked.elapsed() < ARRIVAL_CHECK {
            return false;
        }
        self.checked = Instant::now();
        let answer = chips.converter.ask(converter::SIGNAL, &[0]);
        answer.is_ok_and(|answer| sight(&answer, self.lanes) == Sight::Right)
    }

    fn is_useless(&self) -> bool {
        self.useless & self.lanes != 0
    }

    /// Whether the picture on the screen can be a wrong one or none at all, because the converter
    /// has not seen it yet or does not see it any more. If it was right before, one wrong answer
    /// is not enough for that.
    pub fn is_in_doubt(&self) -> bool {
        let is_new = !self.was_right || self.tried > 0;
        self.doubt
            .is_some_and(|since| is_new || since < self.checked)
    }

    /// Whether the converter still has to get used to another number of lanes.
    pub fn is_changing(&self) -> bool {
        self.changed.is_some()
    }

    /// Repair the line if the converter does not see the `signal` that the processor has. Call
    /// this while its picture is on the screen. The answer is whether the processor has to
    /// start again with the signal. That is only possible if it `is_first`, as `Arrival` says.
    pub fn look_after(&mut self, chips: &Chips, signal: Signal, is_first: bool) -> bool {
        let pause = match self.doubt {
            Some(_) => DOUBT_CHECK,
            None => CHECK,
        };
        self.checked.elapsed() >= pause && self.look(chips, signal, is_first)
    }

    /// The same without a pause. The converter only answers when it is done with a new picture.
    pub fn look(&mut self, chips: &Chips, signal: Signal, is_first: bool) -> bool {
        let now = Instant::now();
        let answer = match chips.converter.ask(converter::SIGNAL, &[0]) {
            Ok(answer) => answer,
            Err(error) => {
                note!("picture: the line: {error}");
                // That says nothing about the picture.
                (self.checked, self.doubt) = (now, None);
                return false;
            }
        };
        let sight = sight(&answer, self.lanes);
        let remedy = self.judge(sight, is_first, now);
        if remedy.is_some() || self.is_news(sight) {
            let lanes = self.lanes;
            note!("{signal}: the converter sees {answer:02x?} on {lanes} lanes, {sight:?}");
        }
        if remedy == Some(Remedy::Lanes) {
            note!("the lanes are measured again");
            let lanes = self.lanes | AGAIN;
            chips.tell(converter::MEASURE_LANES, &[PROCESSOR, lanes, 0]);
        }
        remedy == Some(Remedy::Signal)
    }

    /// Whether the log needs this answer. One line for each picture is enough.
    fn is_news(&mut self, sight: Sight) -> bool {
        if sight == Sight::Unexpected {
            self.unexpected = self.unexpected.saturating_add(1);
        }
        sight == Sight::Unexpected && self.unexpected == STEADY_ANSWER
    }

    /// What to do after this answer of the converter.
    fn judge(&mut self, sight: Sight, is_first: bool, now: Instant) -> Option<Remedy> {
        self.checked = now;
        if sight != Sight::Wrong {
            (self.doubt, self.was_right, self.tried) = (None, true, 0);
            if sight == Sight::Right {
                self.useless &= !self.lanes;
            }
            return None;
        }
        if self.is_useless() || now - *self.doubt.get_or_insert(now) < PATIENCE {
            return None;
        }
        self.doubt = Some(now);
        self.tried += 1;
        match self.tried {
            1 if self.was_right => Some(Remedy::Lanes),
            _ if is_first => Some(Remedy::Signal),
            ..=REPAIRS => Some(Remedy::Lanes),
            _ => {
                note!("nothing helps, so this answer does not count any more");
                self.useless |= self.lanes;
                self.doubt = None;
                None
            }
        }
    }
}

/// What this answer of the converter means while the processor sends a picture over so many
/// lanes.
fn sight(answer: &[u8], lanes: u8) -> Sight {
    let Some(seen) = Signal::from_converter(answer) else {
        return if is_none(answer) {
            Sight::Wrong
        } else {
            Sight::Unexpected
        };
    };
    match (lanes, seen.width, seen.height) {
        (ALL, LARGE_WIDTH, 2160) => Sight::Right,
        (HALF, 1920, 1080) if seen.rate < FAST => Sight::Unexpected,
        (2 | HALF, 1920, 1080) => Sight::Right,
        (2 | HALF, LARGE_WIDTH, _) => Sight::Wrong,
        _ => Sight::Unexpected,
    }
}

/// The place of a source of the processor in `Link::usual`.
fn place(source: u32) -> usize {
    (source - Input::FIRST_SOURCE) as usize
}

/// How many lanes a picture needs. The processor turns all smaller ones into 1080p.
fn lanes(signal: Signal) -> u8 {
    match (signal.height, signal.rate) {
        (2160, _) => ALL,
        (1080, FAST..) if !signal.interlaced => HALF,
        _ => FEW,
    }
}

/// What the converter hears about the size: the lines of one half if the picture comes in two.
fn size(signal: Signal) -> [u8; 10] {
    let height = if signal.interlaced {
        signal.height / 2
    } else {
        signal.height
    };
    let ([a, b], [c, d]) = (signal.width.to_le_bytes(), height.to_le_bytes());
    [0, 0, 2, 0, 2, 0, a, b, c, d]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(width: u16, height: u16, interlaced: bool, rate: u16) -> Signal {
        Signal {
            width,
            height,
            interlaced,
            rate,
            hdr: None,
        }
    }

    #[test]
    fn both_ends_of_the_line_hear_the_same_form_of_the_colors_and_only_once() {
        let mut link = Link::default();
        let line = Path::Chip(22);
        let usual = [
            Step::Call(chip::COLOR, vec![9]),
            Step::Tell(converter::COLOR, vec![6]),
        ];
        let every = [
            Step::Call(chip::COLOR, vec![1]),
            Step::Tell(converter::COLOR, vec![8]),
        ];
        assert_eq!(link.color(line, Colors::Shared), usual);
        assert_eq!(link.color(line, Colors::Shared), []);
        assert_eq!(link.color(line, Colors::Kept), every);
        assert_eq!(link.color(line, Colors::Shared), usual);
        // The processor does this one by itself, so only the converter has to know.
        assert_eq!(link.color(line, Colors::OfComputers), every[1..]);
        assert_eq!(link.color(line, Colors::Kept), every[..1]);
        assert_eq!(link.color(line, Colors::OfComputers), usual[..1]);
        assert_eq!(link.color(line, Colors::Shared), usual[1..]);
    }

    #[test]
    fn hdmi_5_never_gets_the_form_of_the_line() {
        let mut link = Link::default();
        assert_eq!(link.color(Path::Converter, Colors::Shared), []);
        assert_eq!(link.color(Path::Converter, Colors::Kept), []);
        // The line has not heard anything through that.
        assert_eq!(link.color(Path::Chip(22), Colors::Shared).len(), 2);
        assert_eq!(link.color(Path::Converter, Colors::Kept), []);
        assert_eq!(link.color(Path::Chip(22), Colors::Shared), []);
    }

    #[test]
    fn a_converter_that_comes_back_to_the_line_hears_the_form_again() {
        let mut link = Link::default();
        let line = Path::Chip(22);
        assert_eq!(link.color(line, Colors::Kept).len(), 2);
        link.chosen_again();
        // The processor still sends the same. To tell it again would take half a second.
        let told = [Step::Tell(converter::COLOR, vec![8])];
        assert_eq!(link.color(line, Colors::Kept), told);
        assert_eq!(link.color(line, Colors::Kept), []);
    }

    #[test]
    fn a_socket_that_is_chosen_again_gets_the_lanes_of_its_last_picture_at_once() {
        let mut link = Link::default();
        let tell = |lanes| [Step::Tell(converter::LANES, vec![lanes, 0, 0])];
        let [player, console] = [Input::FIRST_SOURCE + 2, Input::FIRST_SOURCE];
        assert_eq!(link.begin(None), tell(8));
        // As expected, so there is nothing to wait for.
        assert_eq!(link.expect(player), []);
        assert_eq!(link.need(player, signal(3840, 2160, false, 60)), []);
        // Nobody knows this socket yet.
        assert_eq!(link.expect(console), []);
        assert_eq!(link.need(console, signal(1920, 1080, false, 120)), tell(4));
        assert_eq!(link.expect(player), tell(8));
        assert_eq!(link.expect(console), tell(4));
        // It sends something else now.
        assert_eq!(link.need(console, signal(1280, 720, false, 60)), tell(2));
        assert_eq!(link.expect(player), tell(8));
        assert_eq!(link.expect(console), tell(2));
        // After the start of the TV, the first picture can be there before the converter is.
        let mut link = Link::default();
        assert_eq!(link.begin(Some(signal(1920, 1080, false, 60))), tell(2));
    }

    /// A picture over so many lanes that has just come on the screen.
    fn new_picture(lanes: u8) -> Link {
        Link {
            lanes,
            doubt: Some(Instant::now()),
            ..Link::default()
        }
    }

    /// What is done about a picture that the converter misses in each of so many looks, one per
    /// second, and when.
    fn remedies(link: &mut Link, looks: u64, is_first: bool) -> Vec<(u64, Remedy)> {
        let begin = Instant::now();
        let looks = (0..looks).filter_map(|second| {
            let now = begin + Duration::from_secs(second);
            Some((second, link.judge(Sight::Wrong, is_first, now)?))
        });
        looks.collect()
    }

    const THREE_TIMES: [(u64, Remedy); 3] =
        [(5, Remedy::Lanes), (10, Remedy::Lanes), (15, Remedy::Lanes)];

    #[test]
    fn a_repair_that_does_not_help_is_not_tried_for_ever() {
        let mut link = new_picture(2);
        assert_eq!(link.judge(Sight::Right, false, Instant::now()), None);
        // It can be a disturbance that goes away.
        assert_eq!(remedies(&mut link, 5, false), []);
        assert_eq!(link.judge(Sight::Right, false, Instant::now()), None);
        assert_eq!(remedies(&mut link, 1000, false), THREE_TIMES);
        // The picture came back, so the next loss is a new one.
        assert_eq!(link.judge(Sight::Right, false, Instant::now()), None);
        assert_eq!(remedies(&mut link, 11, false), THREE_TIMES[..2]);
    }

    #[test]
    fn one_wrong_answer_puts_only_a_new_picture_in_doubt() {
        let mut link = new_picture(2);
        let begin = Instant::now();
        let mut doubts = String::new();
        for (second, answer) in (0..).zip("??+-+--+-------+".chars()) {
            let sight = match answer {
                '+' => Sight::Right,
                _ => Sight::Wrong,
            };
            link.judge(sight, true, begin + Duration::from_secs(second));
            doubts.push(if link.is_in_doubt() { '?' } else { '.' });
        }
        // The last loss is long enough for a remedy, and the doubt stays until that has helped.
        assert_eq!(doubts, "??....?..??????.");
    }

    #[test]
    fn a_picture_that_was_never_right_needs_a_new_start_and_not_other_lanes() {
        // The converter may need a moment for it.
        assert_eq!(remedies(&mut new_picture(4), 5, true), []);
        let expected = [(5, Remedy::Signal)];
        assert_eq!(remedies(&mut new_picture(4), 6, true), expected);
        // It has had its new start.
        assert_eq!(remedies(&mut new_picture(4), 1000, false), THREE_TIMES);
    }

    #[test]
    fn a_picture_that_was_right_gets_a_new_start_only_if_other_lanes_do_not_help() {
        let mut link = new_picture(4);
        assert_eq!(link.judge(Sight::Right, true, Instant::now()), None);
        let expected = [(5, Remedy::Lanes), (10, Remedy::Signal)];
        assert_eq!(remedies(&mut link, 11, true), expected);
    }

    #[test]
    fn an_answer_that_nothing_changes_does_not_count_any_more() {
        let mut link = new_picture(2);
        remedies(&mut link, 19, false);
        assert!(link.is_in_doubt());
        assert_eq!(remedies(&mut link, 1000, false), []);
        assert!(!link.is_in_doubt());
        // The next pictures over as many lanes stay on the screen, but not those over more.
        let next = |lanes| Link {
            useless: link.useless,
            ..new_picture(lanes)
        };
        assert_eq!(remedies(&mut next(2), 1000, true), []);
        let expected = [(5, Remedy::Signal)];
        assert_eq!(remedies(&mut next(8), 6, true), expected);
        // It has seen one after all.
        let mut link = next(2);
        assert_eq!(link.judge(Sight::Right, true, Instant::now()), None);
        link.doubt = None;
        assert_eq!(remedies(&mut link, 6, true), [(5, Remedy::Lanes)]);
    }

    #[test]
    fn nothing_is_done_about_an_unexpected_answer_but_the_log_has_it_once() {
        let mut link = new_picture(2);
        let begin = Instant::now();
        let mut news = Vec::new();
        for second in 0..1000 {
            let now = begin + Duration::from_secs(second);
            // Even a wrong one before and after it is too short.
            let sight = match second % 5 {
                4 => Sight::Unexpected,
                _ => Sight::Wrong,
            };
            assert_eq!(link.judge(sight, true, now), None);
            // Nobody has to wait for anything after it.
            assert!(sight == Sight::Wrong || !link.is_in_doubt());
            if link.is_news(sight) {
                news.push(second);
            }
        }
        assert_eq!(news, [9]);
    }

    /// The converter in the TV has given the first three of these answers: to 4K 60 from the
    /// processor, and at HDMI-5 to no signal and to one in its first second.
    #[test]
    fn only_an_answer_that_is_known_counts_against_a_picture() {
        let large = [0x61, 0x8f, 0, 0, 0x0f, 0x70, 8, 1, 60, 0, 0x8f, 0x55, 0xf7];
        let nothing = [0x7f, 3, 0, 0, 0, 0, 0, 1, 60, 0, 3, 0, 0];
        let unsteady = [0, 2, 0, 0xff, 0x0a, 0xff, 2, 1, 60, 0, 2, 0, 0];
        let answer = |width: u16, lines: u16, rate: u16| {
            let [[a, b], [c, d], [e, f]] = [width, lines, rate].map(u16::to_le_bytes);
            [0x9f, 0, 0, a, b, c, d, 1, e, f, 0, 0, 0]
        };
        use Sight::{Right, Unexpected, Wrong};
        for (answer, [two, four, eight]) in [
            (large, [Wrong, Wrong, Right]),
            (nothing, [Wrong; 3]),
            (unsteady, [Wrong; 3]),
            // Everything below 4K arrives in 1080p, some of it with twice its rate.
            (answer(1920, 1080, 60), [Right, Unexpected, Unexpected]),
            (answer(1920, 1080, 48), [Right, Unexpected, Unexpected]),
            (answer(1920, 1080, 100), [Right, Right, Unexpected]),
            (answer(1920, 1080, 120), [Right, Right, Unexpected]),
            // The long lines of 4K around a picture in 1080p.
            (answer(3840, 1080, 60), [Wrong, Wrong, Unexpected]),
            // Another way to count or to say it is no reason to take the picture away.
            (answer(1920, 1125, 60), [Unexpected; 3]),
            (answer(1936, 1080, 120), [Unexpected; 3]),
            (answer(1280, 720, 60), [Unexpected; 3]),
            (answer(1920, 1080, 0), [Unexpected; 3]),
            (answer(0, 0, 0), [Unexpected; 3]),
        ] {
            let sights = [2, 4, 8].map(|lanes| sight(&answer, lanes));
            assert_eq!(sights, [two, four, eight], "{answer:02x?}");
        }
        assert_eq!(sight(&[], 2), Unexpected);
        assert_eq!(sight(&nothing[..5], 2), Unexpected);
    }

    #[test]
    fn the_converter_expects_the_lanes_and_the_size_that_the_processor_sends() {
        for (picture, count, sent) in [
            (signal(3840, 2160, false, 30), 8, [0, 0x0f, 0x70, 8]),
            (signal(3840, 2160, false, 60), 8, [0, 0x0f, 0x70, 8]),
            (signal(1920, 1080, false, 60), 2, [0x80, 7, 0x38, 4]),
            (signal(1920, 1080, false, 24), 2, [0x80, 7, 0x38, 4]),
            (signal(1920, 1080, false, 120), 4, [0x80, 7, 0x38, 4]),
            (signal(1920, 1080, true, 60), 2, [0x80, 7, 0x1c, 2]),
            (signal(1280, 720, false, 60), 2, [0, 5, 0xd0, 2]),
            (signal(720, 480, false, 60), 2, [0xd0, 2, 0xe0, 1]),
        ] {
            assert_eq!(lanes(picture), count, "{picture}");
            assert_eq!(size(picture)[..6], [0, 0, 2, 0, 2, 0]);
            assert_eq!(size(picture)[6..], sent, "{picture}");
        }
    }
}
