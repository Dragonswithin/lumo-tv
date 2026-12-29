// SPDX-License-Identifier: GPL-2.0-or-later
//! The frame converter: the chip between the main chip and the panel.
//!
//! Every picture passes through it. It takes the main chip's picture (HDMI-1 to
//! HDMI-4, analog inputs, video) or HDMI-5, which is connected to the converter
//! itself. It lays the screen layer over that, drives the backlight, and can cover all
//! of it with one color.
//!
//! A message is `fe`, a number, a command, a length, data and a checksum. Some commands only
//! do something (`tell`), others have an answer (`ask`). A question must be announced, and
//! the converter shows in a register when it listens and when its answer is ready. Each look at
//! that register clears it, and now and then also what the program writes there at that moment.
//! So an answer that seems to take long is looked for, see `hear`. The answer has the number of its
//! question. The next question passes over an answer that nobody has read: that of a question which
//! was given up, or of an order that answers although nobody needs it.
//!
//! Everything here waits, but a message gives up after `PATIENCE`. Several threads can share a
//! `Converter`: a lock keeps each message and its answer together, so they wait for each
//! other too.
//!
//! A converter that is starting takes messages, but its program reads none before the end
//! of the start. `wait_for_start` waits for that moment. The converter can also start again by
//! itself, see `pulse`. So the first order after a pause waits until the program reacts to a
//! greeting. If it does not, no orders go out until it shows a sign of life. An order behind
//! other orders does not wait, because one of them can keep the program busy for a second.
use crate::bus::Bus;
use crate::note;
use std::io::{Error, ErrorKind, Result};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

const CHIP: u8 = 0x36;
/// The converter's registers: an answer, its state, a message to it.
const ANSWER: u8 = 0;
const STATE: u8 = 1;
const MESSAGE: u8 = 2;
/// Its states: the answer is ready, and waiting for a question.
const READY: u8 = 0x02;
const LISTENING: u8 = 0xa5;

const BEGIN: u8 = 0xfe;
/// Shows the layer or not, and says that it arrives in 1920x1080 with 60 pictures per
/// second.
const LAYER: u16 = 0x0413;
const LAYER_FORM: (u16, [u8; 6]) = (0x0527, [1, 2, 0x9f, 0x9f, 60, 0]);
/// The message that announces a question. It is always the same.
const ANNOUNCE: [u8; 7] = [BEGIN, 0xff, 0xf0, 0, 1, 0, LISTENING];
/// The bytes that wait in the chip until its program takes them. During a start nobody
/// does, and what happens to one more is unknown.
const INPUT: usize = 32;
/// So a converter that is starting gets no more greetings than fit there.
const GREETINGS: u32 = (INPUT / ANNOUNCE.len()) as u32;
/// After its start, the program takes the bytes every 2.3 ms, and at once when there are 24.
/// So this long after a message there is room for the next one, whatever its length is.
const TAKEN: Duration = Duration::from_millis(3);
/// So it shows what it has done with a message a little later than that. A look just then could clear
/// the sign unseen, so the first one after a message comes when it is long there.
const FIRST_LOOK: Duration = Duration::from_millis(5);
/// The program throws an old answer away before it writes a new one, but not what is already on
/// its way out. That can be so many bytes.
const OUTPUT: usize = 32;
/// How long a question may take in all, or the greeting for an order. Some orders in front of a
/// question kept the converter in the TV busy for up to 2.4 seconds.
const PATIENCE: Duration = Duration::from_secs(4);
/// An answer was there 10 ms after its question in a TV, at the second look. After this time the
/// program is busy with something else, or its sign got lost.
const USUAL: Duration = Duration::from_millis(100);
/// For so long after the program has reacted, nobody doubts that it reads its messages. In a TV,
/// orders of the same job came up to 73 ms after an answer, and those of another one 120 ms or
/// more. So hardly any job needs more than one greeting for this, which takes 12 ms there.
const JOB: Duration = Duration::from_millis(100);
/// The time between two looks at the chip. Each look keeps the amplifier and the light sensor
/// from the line for half a millisecond.
const PAUSE: Duration = Duration::from_millis(10);
/// More data than any message or answer has that Lumo knows. The longest is a card for HDMI-5.
const MOST: usize = 512;

/// The connection to the converter.
pub struct Converter(Mutex<Talk<Chip>>);

/// The chip on its line, and the time. The tests have their own.
trait Wire {
    fn read(&mut self, register: u8, data: &mut [u8]) -> Result<()>;
    fn write(&mut self, message: &[u8]) -> Result<()>;
    fn time(&self) -> Duration;
    fn rest(&mut self, time: Duration);
}

struct Chip {
    bus: Arc<Bus>,
    begin: Instant,
}

impl Wire for Chip {
    fn read(&mut self, register: u8, data: &mut [u8]) -> Result<()> {
        self.bus.read(CHIP, register, data)
    }

    fn write(&mut self, message: &[u8]) -> Result<()> {
        self.bus.write(CHIP, MESSAGE, message)
    }

    fn time(&self) -> Duration {
        self.begin.elapsed()
    }

    fn rest(&mut self, time: Duration) {
        sleep(time);
    }
}

/// One message after the other.
struct Talk<W> {
    wire: W,
    /// The number of the last message.
    number: u8,
    /// When the last bytes went out.
    sent: Duration,
    program: Program,
}

/// What the last message has shown about the converter's program.
enum Program {
    /// It has not reacted to a greeting or a question. It is like that at first, too.
    Silent,
    /// It has reacted at this time.
    Reacted(Duration),
    /// It got an order, and nobody has looked since then.
    Works,
    /// The message did not arrive, so it has shown nothing.
    Lost,
}

impl<W: Wire> Talk<W> {
    fn new(wire: W) -> Self {
        Self {
            wire,
            number: 0,
            sent: Duration::ZERO,
            program: Program::Silent,
        }
    }

    fn tell(&mut self, command: u16, data: &[u8]) -> Result<()> {
        match self.program {
            Program::Works => {}
            Program::Reacted(at) if self.wire.time() - at < JOB => {}
            Program::Reacted(_) | Program::Lost => self.announce(self.wire.time() + PATIENCE)?,
            // One more greeting would only take time, and room in a chip that keeps few of them.
            Program::Silent => match self.state()? {
                READY | LISTENING => {}
                state => return Err(late(state, LISTENING)),
            },
        }
        self.program = Program::Lost;
        self.put(command, data)?;
        self.program = Program::Works;
        Ok(())
    }

    fn ask(&mut self, command: u16, data: &[u8]) -> Result<Vec<u8>> {
        let end = self.wire.time() + PATIENCE;
        self.announce(end)?;
        self.program = Program::Lost;
        self.put(command, data)?;
        self.program = Program::Silent;
        self.hear(end)
    }

    /// Wait for the answer to the last message and read it. If the program does not show that it is
    /// ready, look for the answer itself from time to time. To ask again would be wrong: the
    /// converter counts some questions, see `pulse`.
    fn hear(&mut self, end: Duration) -> Result<Vec<u8>> {
        let begin = self.wire.time();
        loop {
            let look = end.min(self.wire.time() + USUAL);
            match self.wait(READY, look) {
                Ok(()) => {
                    self.program = Program::Reacted(self.wire.time());
                    return self.answer(end);
                }
                // An error of the line, or the end of all patience.
                Err(error) if self.wire.time() < look || look == end => return Err(error),
                Err(_) => {}
            }
            // `look` is over, so this goes once through what is there.
            if let Ok(answer) = self.answer(look) {
                let now = self.wire.time();
                note!(
                    "the converter had answered without a sign, found after {:?}",
                    now - begin
                );
                self.program = Program::Reacted(now);
                return Ok(answer);
            }
        }
    }

    /// Greet the program and wait until it has done everything before that and listens.
    fn announce(&mut self, end: Duration) -> Result<()> {
        self.program = Program::Lost;
        self.send(&ANNOUNCE)?;
        self.program = Program::Silent;
        self.wait(LISTENING, end)?;
        self.program = Program::Reacted(self.wire.time());
        Ok(())
    }

    fn put(&mut self, command: u16, data: &[u8]) -> Result<()> {
        if data.len() > MOST {
            return Err(Error::new(ErrorKind::InvalidInput, "too much data"));
        }
        self.number = self.number.wrapping_add(1);
        self.send(&message(self.number, command, data))
    }

    fn send(&mut self, message: &[u8]) -> Result<()> {
        let since = self.wire.time().saturating_sub(self.sent);
        if since < TAKEN {
            self.wire.rest(TAKEN - since);
        }
        let done = self.wire.write(message);
        self.sent = self.wire.time();
        done
    }

    /// What the program has done last, or 0 if it has done nothing since the last look.
    fn state(&mut self) -> Result<u8> {
        let mut state = [0];
        self.wire.read(STATE, &mut state)?;
        Ok(state[0])
    }

    fn wait(&mut self, wanted: u8, end: Duration) -> Result<()> {
        let since = self.wire.time().saturating_sub(self.sent);
        if since < FIRST_LOOK {
            self.wire.rest(FIRST_LOOK - since);
        }
        loop {
            let state = self.state()?;
            if state == wanted {
                return Ok(());
            }
            if self.wire.time() >= end {
                return Err(late(state, wanted));
            }
            self.wire.rest(PAUSE);
        }
    }

    /// Read the answer to the last message, behind everything that is still in front of it. After
    /// `end` it goes through all of that only once.
    fn answer(&mut self, end: Duration) -> Result<Vec<u8>> {
        let mut head = [0; 4];
        self.wire.read(ANSWER, &mut head)?;
        let mut passed = 0;
        let length = loop {
            match head {
                [BEGIN, number, low, high] if number == self.number => {
                    break usize::from(u16::from_le_bytes([low, high]));
                }
                _ if passed < OUTPUT => passed += 1,
                // This was all of an old answer, and the new one is not there yet.
                _ if self.wire.time() < end => {
                    self.wire.rest(PAUSE);
                    passed = 0;
                }
                _ => return Err(Error::new(ErrorKind::TimedOut, "converter: no answer")),
            }
            head.rotate_left(1);
            self.wire.read(ANSWER, &mut head[3..])?;
        };
        if length > MOST {
            let text = format!("converter: an answer of {length} bytes");
            return Err(Error::new(ErrorKind::InvalidData, text));
        }
        let mut answer = vec![0; length];
        self.wire.read(ANSWER, &mut answer)?;
        Ok(answer)
    }

    /// Greet the converter until it listens. A greeting waits in the chip for the end of the
    /// start, so one is enough, unless it comes before the chip's input is on. Then it is lost.
    /// So there are more of them, evenly over the whole `limit`.
    fn greet(&mut self, limit: Duration) -> Result<Greeted> {
        let begin = self.wire.time();
        let (mut greetings, mut last) = (0, Duration::ZERO);
        loop {
            let state = self.state();
            let time = self.wire.time() - begin;
            let is_due = greetings == 0 || time - last >= limit / GREETINGS;
            match state {
                Ok(LISTENING) if greetings > 0 => {
                    self.program = Program::Reacted(self.wire.time());
                    let waited = time - last;
                    return Ok(Greeted {
                        time,
                        greetings,
                        waited,
                    });
                }
                state if time >= limit => return Err(late(state?, LISTENING)),
                // A chip that does not even answer its address would lose the greeting.
                Ok(_) if is_due && greetings < GREETINGS => {
                    // It counts even after an error, because a part of it can have arrived.
                    (greetings, last) = (greetings + 1, time);
                    if let Err(error) = self.send(&ANNOUNCE) {
                        note!("a greeting for the converter: {error}");
                    }
                }
                _ => {}
            }
            self.wire.rest(PAUSE);
        }
    }
}

/// When a converter listened for the first time, after how many greetings, and how long
/// after the last one.
#[derive(Debug)]
struct Greeted {
    time: Duration,
    greetings: u32,
    waited: Duration,
}

fn late(state: u8, wanted: u8) -> Error {
    let text = format!("converter: state {state:02x} instead of {wanted:02x}");
    Error::new(ErrorKind::TimedOut, text)
}

fn message(number: u8, command: u16, data: &[u8]) -> Vec<u8> {
    let mut message = vec![BEGIN, number];
    message.extend(command.to_le_bytes());
    message.extend((data.len() as u16 + 1).to_le_bytes());
    message.extend(data);
    let sum = message[1..].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    message.push(sum);
    message
}

impl Converter {
    pub fn new(bus: Arc<Bus>) -> Self {
        let begin = Instant::now();
        Self(Mutex::new(Talk::new(Chip { bus, begin })))
    }

    fn talk(&self) -> MutexGuard<'_, Talk<Chip>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for the end of the converter's start, for `limit` at most. That takes a few
    /// milliseconds if it was long ago. The log says when it was.
    pub fn wait_for_start(&self, limit: Duration) -> Result<()> {
        let greeted = self.talk().greet(limit)?;
        note!(
            "the converter listens after {} ms, {} ms after greeting {}",
            greeted.time.as_millis(),
            greeted.waited.as_millis(),
            greeted.greetings
        );
        Ok(())
    }

    /// Send a command that has no answer. A converter that is starting again gets none: its input
    /// would not keep them, and it has to be set up again anyway.
    pub fn tell(&self, command: u16, data: &[u8]) -> Result<()> {
        self.talk().tell(command, data)
    }

    /// Prepare for a change of the layer's line. `form` announces its resolution again,
    /// and `visible` opens or closes the line.
    pub fn layer(&self, visible: Option<bool>, form: bool) -> Result<()> {
        if form {
            self.tell(LAYER_FORM.0, &LAYER_FORM.1)?;
        }
        match visible {
            Some(visible) => self.tell(LAYER, &[visible.into()]),
            None => Ok(()),
        }
    }

    /// Send a command and return its answer.
    pub fn ask(&self, command: u16, data: &[u8]) -> Result<Vec<u8>> {
        self.talk().ask(command, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::mem::take;

    const LIMIT: Duration = Duration::from_secs(10);
    const NEVER: Duration = Duration::MAX;

    /// A converter that starts, with a clock of its own. All times count from the beginning
    /// of the wait.
    struct Starting {
        time: Duration,
        /// When it answers its address, when its input keeps something, and when its program
        /// begins to read.
        there: Duration,
        on: Duration,
        reads: Duration,
        /// The bytes that nobody has read, and all greetings.
        unread: usize,
        greetings: u32,
    }

    impl Starting {
        fn new(there: Duration, on: Duration, reads: Duration) -> Self {
            Self {
                time: Duration::ZERO,
                there,
                on,
                reads,
                unread: 0,
                greetings: 0,
            }
        }

        /// The time that a transfer takes on the TV.
        fn transfer(&mut self, time: Duration) -> Result<()> {
            self.time += time;
            match self.time >= self.there {
                true => Ok(()),
                false => Err(Error::other("nobody has this address")),
            }
        }
    }

    impl Wire for &mut Starting {
        fn read(&mut self, register: u8, data: &mut [u8]) -> Result<()> {
            assert_eq!((register, data.len()), (STATE, 1));
            self.transfer(Duration::from_micros(430))?;
            data[0] = match self.time >= self.reads && self.unread > 0 {
                true => LISTENING,
                false => 0,
            };
            Ok(())
        }

        fn write(&mut self, message: &[u8]) -> Result<()> {
            assert_eq!(message, ANNOUNCE);
            self.transfer(Duration::from_micros(890))?;
            self.greetings += 1;
            if self.time >= self.on {
                self.unread += ANNOUNCE.len();
            }
            assert!(
                self.unread <= INPUT,
                "nobody knows what happens to the rest"
            );
            Ok(())
        }

        fn time(&self) -> Duration {
            self.time
        }

        fn rest(&mut self, time: Duration) {
            self.time += time;
        }
    }

    fn milliseconds(time: u64) -> Duration {
        Duration::from_millis(time)
    }

    fn greet(chip: &mut Starting, limit: Duration) -> Result<Greeted> {
        Talk::new(chip).greet(limit)
    }

    /// A converter at work, with a clock of its own.
    #[derive(Default)]
    struct Working {
        time: Duration,
        /// Until then nobody answers its address, and its program works on something else and
        /// reads no message.
        gone: Duration,
        busy: Duration,
        /// Whether that is its start, when the input is all that it has.
        is_starting: bool,
        /// When its input was full last, the messages behind that, and all commands so far.
        full: Duration,
        unread: VecDeque<Vec<u8>>,
        commands: Vec<u16>,
        /// What it has done last. Each look clears that.
        state: u8,
        /// So many answers from now on get lost in that way before anybody has seen the state.
        unseen: u32,
        /// The shortest time from a message to a look at the state.
        soonest: Option<Duration>,
        /// What the next bytes of `ANSWER` are: those on their way out, and the rest.
        output: VecDeque<u8>,
        rest: VecDeque<u8>,
    }

    /// Orders and questions of this converter. An answer is the data of its question twice, or
    /// one byte for an order that has an answer.
    const ORDER: u16 = 0x0402;
    const LONG_ORDER: u16 = 0x050e;
    const ORDER_WITH_ANSWER: u16 = 0x0536;
    const QUESTION: u16 = 0x0106;
    const GREETING: u16 = 0x00f0;

    impl Working {
        /// Forget everything and start. Nobody answers the address for a moment.
        fn start_again(&mut self, away: u64) {
            *self = Self {
                time: self.time,
                gone: self.time + milliseconds(away),
                busy: self.time + milliseconds(5550),
                is_starting: true,
                ..Self::default()
            };
        }

        fn is_there(&self) -> Result<()> {
            match self.time >= self.gone {
                true => Ok(()),
                false => Err(Error::other("nobody has this address")),
            }
        }

        fn work(&mut self) {
            self.is_starting &= self.time < self.busy;
            while self.time >= self.busy {
                let Some(message) = self.unread.pop_front() else {
                    break;
                };
                let command = u16::from_le_bytes([message[2], message[3]]);
                self.commands.push(command);
                match command {
                    LONG_ORDER => self.busy = self.time + milliseconds(2400),
                    QUESTION | ORDER_WITH_ANSWER => {
                        let data = match command {
                            QUESTION => message[6..message.len() - 1].repeat(2),
                            _ => vec![1],
                        };
                        self.rest.clear();
                        self.rest.extend([BEGIN, message[1]]);
                        self.rest.extend((data.len() as u16).to_le_bytes());
                        self.rest.extend(data);
                        self.send_on();
                        self.state = match self.unseen.checked_sub(1) {
                            Some(left) => {
                                self.unseen = left;
                                0
                            }
                            None => READY,
                        };
                    }
                    ORDER => self.state = READY,
                    _ => self.state = message[6],
                }
            }
            self.send_on();
        }

        fn send_on(&mut self) {
            let room = OUTPUT - self.output.len();
            let ready = self.rest.len().min(room);
            self.output.extend(self.rest.drain(..ready));
        }

        /// The time for some bytes, the address and the register.
        fn transfer(&mut self, bytes: usize) {
            self.time += Duration::from_micros(90) * (bytes as u32 + 3);
        }
    }

    impl Wire for Working {
        fn read(&mut self, register: u8, data: &mut [u8]) -> Result<()> {
            if register == STATE {
                let since = self.time - self.full;
                self.soonest = Some(self.soonest.map_or(since, |time| time.min(since)));
            }
            self.transfer(data.len());
            self.is_there()?;
            for byte in data {
                self.work();
                *byte = match register {
                    STATE => take(&mut self.state),
                    _ => self.output.pop_front().unwrap_or(0xff),
                };
            }
            Ok(())
        }

        fn write(&mut self, message: &[u8]) -> Result<()> {
            let empty = self.full + Duration::from_micros(2300);
            assert!(self.time >= empty, "there can be no room for this");
            self.transfer(message.len());
            self.is_there()?;
            self.full = self.time;
            self.unread.push_back(message.to_vec());
            self.work();
            let unread: usize = self.unread.iter().map(Vec::len).sum();
            assert!(!self.is_starting || unread <= INPUT, "too much");
            Ok(())
        }

        fn time(&self) -> Duration {
            self.time
        }

        fn rest(&mut self, time: Duration) {
            self.time += time;
        }
    }

    /// A converter that has started long ago.
    fn working() -> Talk<Working> {
        let mut talk = Talk::new(Working::default());
        talk.greet(LIMIT).unwrap();
        talk.wire.commands.clear();
        talk.wire.soonest = None;
        talk
    }

    #[test]
    fn a_converter_that_starts_again_gets_no_orders() {
        let mut talk = working();
        talk.ask(QUESTION, &[1]).unwrap();
        talk.wire.start_again(10);
        talk.wire.rest(milliseconds(300));
        // Somebody chooses another picture mode just then. All of it costs one greeting.
        let begin = talk.wire.time;
        for _ in 0..30 {
            assert!(talk.tell(ORDER, &[7; 4]).is_err());
        }
        assert!(talk.wire.time - begin < PATIENCE + milliseconds(30));
        assert_eq!(talk.wire.unread, [ANNOUNCE]);
        // The next question meets the end of the start.
        assert_eq!(talk.ask(QUESTION, &[2]).unwrap(), [2, 2]);
        talk.tell(ORDER, &[7; 4]).unwrap();
        assert_eq!(talk.wire.commands, [GREETING, GREETING, QUESTION, ORDER]);
    }

    #[test]
    fn a_start_in_the_middle_of_a_job_ends_the_job() {
        // The address can be there again for the first greeting, or only for a later one.
        for away in [5, 10, 40] {
            let mut talk = working();
            talk.tell(ORDER, &[]).unwrap();
            talk.wire.start_again(away);
            for _ in 0..30 {
                assert!(talk.tell(ORDER, &[7; 4]).is_err());
            }
            assert_eq!(talk.wire.unread, [ANNOUNCE]);
        }
    }

    #[test]
    fn a_message_that_gets_lost_on_the_line_costs_no_other_one() {
        for question in [false, true] {
            let mut talk = working();
            talk.wire.gone = talk.wire.time + milliseconds(4);
            if question {
                assert!(talk.ask(QUESTION, &[1]).is_err());
            } else {
                assert!(talk.tell(ORDER, &[]).is_err());
            }
            for _ in 0..2 {
                talk.tell(ORDER, &[]).unwrap();
            }
            assert_eq!(talk.wire.commands, [GREETING, ORDER, ORDER]);
        }
    }

    #[test]
    fn only_the_first_order_after_a_pause_needs_a_greeting() {
        let mut talk = working();
        for (pause, expected) in [
            (75, &[ORDER, ORDER, ORDER][..]),
            (120, &[GREETING, ORDER, ORDER, ORDER]),
        ] {
            talk.ask(QUESTION, &[1]).unwrap();
            talk.wire.commands.clear();
            talk.wire.rest(milliseconds(pause));
            let begin = talk.wire.time;
            for _ in 0..3 {
                talk.tell(ORDER, &[]).unwrap();
            }
            assert_eq!(talk.wire.commands, expected);
            assert!(talk.wire.time - begin < milliseconds(25));
        }
    }

    #[test]
    fn a_program_that_goes_on_after_a_long_time_gets_orders_again() {
        let mut talk = working();
        talk.wire.busy = talk.wire.time + milliseconds(4500);
        assert!(talk.ask(QUESTION, &[1]).is_err());
        assert!(talk.tell(ORDER, &[]).is_err());
        talk.wire.rest(milliseconds(600));
        talk.tell(ORDER, &[]).unwrap();
        assert_eq!(talk.wire.commands, [GREETING, ORDER]);
    }

    #[test]
    fn every_message_finds_room() {
        let mut talk = working();
        let begin = talk.wire.time;
        for length in [0, 1, 4, 100, 260, 4, 4, 4, 23, 0] {
            talk.tell(ORDER, &vec![7; length]).unwrap();
        }
        assert_eq!(talk.ask(QUESTION, &[5]).unwrap(), [5, 5]);
        assert_eq!(talk.wire.commands[..10], [ORDER; 10]);
        assert_eq!(talk.wire.commands[10..], [GREETING, QUESTION]);
        // Half of the time goes by on the line.
        let time = talk.wire.time - begin;
        assert!(time < milliseconds(90), "{time:?}");
        assert!(talk.tell(ORDER, &[0; MOST + 1]).is_err());
    }

    #[test]
    fn an_answer_can_be_longer_than_what_is_on_its_way() {
        let mut talk = Talk::new(Working::default());
        let answer = talk.ask(QUESTION, &[9; 130]).unwrap();
        assert_eq!(answer, [9; 260]);
        assert!(talk.ask(QUESTION, &[]).unwrap().is_empty());
        assert!(talk.ask(QUESTION, &[0; 300]).is_err(), "too long");
        assert_eq!(talk.ask(QUESTION, &[3]).unwrap(), [3, 3]);
    }

    #[test]
    fn a_question_waits_for_the_orders_before_it() {
        let mut talk = working();
        let begin = talk.wire.time;
        talk.tell(LONG_ORDER, &[]).unwrap();
        assert_eq!(talk.ask(QUESTION, &[1]).unwrap(), [1, 1]);
        let time = talk.wire.time - begin;
        assert!(time > milliseconds(2400) && time < milliseconds(2440));
    }

    #[test]
    fn an_answer_that_nobody_needs_does_not_hold_up_the_next_question() {
        let mut talk = working();
        for orders in 1..5 {
            for _ in 0..orders {
                talk.tell(ORDER_WITH_ANSWER, &[5, 0x61, 60, 0]).unwrap();
            }
            let begin = talk.wire.time;
            assert_eq!(talk.ask(QUESTION, &[7]).unwrap(), [7, 7]);
            let time = talk.wire.time - begin;
            assert!(time < milliseconds(35), "{orders}: {time:?}");
        }
    }

    #[test]
    fn a_question_that_was_given_up_does_not_answer_the_next_one() {
        // The next answer can come right behind the old one, or much later.
        for order in [ORDER, LONG_ORDER] {
            let mut talk = Talk::new(Working::default());
            talk.send(&ANNOUNCE).unwrap();
            talk.wire.rest(milliseconds(5));
            talk.wire.busy = milliseconds(4500);
            let error = talk.ask(QUESTION, &[1; 40]).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::TimedOut);
            let time = talk.wire.time;
            assert!(time >= PATIENCE && time < PATIENCE + milliseconds(20));
            // `tell` would wait for a sign of life.
            talk.put(order, &[]).unwrap();
            assert_eq!(talk.ask(QUESTION, &[2; 40]).unwrap(), [2; 80]);
            let quick = talk.wire.time < milliseconds(4560);
            assert_eq!(quick, order == ORDER, "{:?}", talk.wire.time);
            assert_eq!(talk.ask(QUESTION, &[3]).unwrap(), [3, 3]);
        }
    }

    #[test]
    fn nobody_looks_while_the_program_may_just_show_what_it_has_done() {
        let mut talk = working();
        let begin = talk.wire.time;
        talk.tell(ORDER, &[]).unwrap();
        assert_eq!(talk.ask(QUESTION, &[1]).unwrap(), [1, 1]);
        assert!(
            talk.wire.soonest >= Some(FIRST_LOOK),
            "{:?}",
            talk.wire.soonest
        );
        let time = talk.wire.time - begin;
        assert!(
            time < milliseconds(20),
            "one look is enough each time: {time:?}"
        );
    }

    #[test]
    fn an_answer_whose_sign_got_lost_is_found_and_nobody_asks_twice() {
        let mut talk = working();
        talk.wire.unseen = 1;
        // Behind an old answer, too.
        talk.tell(ORDER_WITH_ANSWER, &[5]).unwrap();
        talk.wire.unseen = 1;
        let begin = talk.wire.time;
        assert_eq!(talk.ask(QUESTION, &[7; 6]).unwrap(), [7; 12]);
        let time = talk.wire.time - begin;
        assert!(time > USUAL && time < USUAL + milliseconds(50), "{time:?}");
        // The program reads its messages, so the next order needs no greeting.
        talk.tell(ORDER, &[]).unwrap();
        let commands = [ORDER_WITH_ANSWER, GREETING, QUESTION, ORDER];
        assert_eq!(talk.wire.commands, commands);
        assert_eq!(talk.ask(QUESTION, &[8]).unwrap(), [8, 8]);
    }

    #[test]
    fn a_program_that_is_busy_after_the_greeting_answers_when_it_is_done() {
        let mut talk = working();
        talk.announce(PATIENCE).unwrap();
        let begin = talk.wire.time;
        talk.wire.busy = begin + milliseconds(2400);
        talk.put(QUESTION, &[4]).unwrap();
        assert_eq!(talk.hear(begin + PATIENCE).unwrap(), [4, 4]);
        let time = talk.wire.time - begin;
        assert!(
            time >= milliseconds(2400) && time < milliseconds(2440),
            "{time:?}"
        );
    }

    #[test]
    fn a_converter_that_stops_costs_a_question_no_more_than_its_patience() {
        let mut talk = Talk::new(Working::default());
        assert_eq!(talk.ask(QUESTION, &[1]).unwrap(), [1, 1]);
        let begin = talk.wire.time;
        talk.wire.busy = NEVER;
        for state in [0, LISTENING, READY] {
            talk.wire.state = state;
            assert!(talk.ask(QUESTION, &[2]).is_err());
        }
        let time = talk.wire.time - begin;
        assert!(time < 3 * (PATIENCE + milliseconds(30)), "{time:?}");
    }

    #[test]
    fn a_greeting_waits_for_the_end_of_the_start() {
        // A TV's converter, whose start ended 4.47 seconds after Lumo's first greeting.
        let end = milliseconds(4470);
        let mut chip = Starting::new(Duration::ZERO, Duration::ZERO, end);
        let greeted = greet(&mut chip, LIMIT).unwrap();
        assert!(greeted.time >= end && greeted.time < end + milliseconds(20));
        // The second greeting is not the one that it answers.
        assert_eq!(greeted.greetings, 2);
        assert!(greeted.waited > milliseconds(1900));
        // One that has started long ago.
        let mut chip = Starting::new(Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let greeted = greet(&mut chip, LIMIT).unwrap();
        assert!(greeted.greetings == 1 && greeted.time < milliseconds(20));
    }

    #[test]
    fn another_greeting_follows_a_lost_one() {
        let mut chip = Starting::new(Duration::ZERO, milliseconds(300), milliseconds(1200));
        let greeted = greet(&mut chip, LIMIT).unwrap();
        assert_eq!((greeted.greetings, chip.greetings), (2, 2));
        assert!(greeted.time < milliseconds(2520), "{greeted:?}");
        assert!(greeted.waited < milliseconds(20), "{greeted:?}");
    }

    #[test]
    fn a_start_of_any_length_up_to_the_limit_is_noticed() {
        for on in (0..7500).step_by(50) {
            for reads in (on..9900).step_by(50) {
                let (on, reads) = (milliseconds(on), milliseconds(reads));
                let greeted = greet(&mut Starting::new(Duration::ZERO, on, reads), LIMIT).unwrap();
                let latest = reads.max(on + LIMIT / GREETINGS) + milliseconds(40);
                assert!(greeted.time < latest, "{on:?} {reads:?} {greeted:?}");
            }
        }
    }

    #[test]
    fn a_converter_that_never_listens_hears_no_more_than_it_can_keep() {
        let mut chip = Starting::new(Duration::ZERO, Duration::ZERO, NEVER);
        let error = greet(&mut chip, LIMIT).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert_eq!((chip.greetings, chip.unread), (4, 28));
        assert!(chip.time >= LIMIT && chip.time < LIMIT + milliseconds(20));
    }

    #[test]
    fn nobody_is_greeted_who_does_not_answer_the_address() {
        let (there, end) = (milliseconds(3000), milliseconds(3500));
        let mut chip = Starting::new(there, there, end);
        let greeted = greet(&mut chip, LIMIT).unwrap();
        assert_eq!((greeted.greetings, chip.greetings), (1, 1));
        assert!(greeted.time < end + milliseconds(20));
        // The error of the line is the reason then.
        let mut chip = Starting::new(NEVER, NEVER, NEVER);
        let error = greet(&mut chip, LIMIT).unwrap_err();
        assert_eq!(error.to_string(), "nobody has this address");
        assert!(chip.greetings == 0 && chip.time < LIMIT + milliseconds(20));
    }

    #[test]
    fn messages_have_the_form_that_the_converter_takes() {
        assert_eq!(message(1, 0x0104, &[]), [0xfe, 1, 4, 1, 1, 0, 7]);
        assert_eq!(message(3, 0x0113, &[2]), [0xfe, 3, 0x13, 1, 2, 0, 2, 0x1b]);
        let cover = [0xfe, 0x15, 2, 4, 5, 0, 0xff, 0, 0, 0, 0x1f];
        assert_eq!(message(0x15, 0x0402, &[0xff, 0, 0, 0]), cover);
    }
}
