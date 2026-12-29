// SPDX-License-Identifier: GPL-2.0-or-later
//! What the receiver writes about itself, and what that says about casts.
//!
//! In daily use the receiver's standard error is one end of a connection that keeps messages apart,
//! so each one arrives here as a whole. `Messages::read` passes warnings and errors on to where this
//! program writes its own, and from there they get into the TV's log. It drops the notices, up to
//! ten per second, which would push everything else out of the kernel's 64 KB.
//!
//! Two of these notices are the only sign of a cast, and here they stay in their order:
//!
//! - The receiver wants the TV to show it, HDMI's One Touch Play, whenever somebody starts an app
//!   that has a picture. For the page that it opens by itself it does not.
//! - It opens that page as soon as nothing else runs. An app that ends says less, because the next
//!   one can be there already.
//!
//! Just before the first one comes a third, which says who starts the app. A phone that only asks
//! something, or that comes back to an app that runs, starts nothing. Neither does a receiver that
//! has started again: it opens its own page. So only this way is it certain that a person wants
//! something to be seen, and a TV that is off may turn on.
//!
//! A web page can write here, too, by its console and with line breaks. But the receiver begins each
//! message with the place in its own source, so no page can write something that counts as a sign.
use crate::helper;
use std::io::{Result, Write};
use std::os::fd::{AsRawFd, OwnedFd};

/// Makes the receiver write its notices, too.
pub const NOTICES: &str = "--v=0";
/// The largest message that is read as a whole. The rest of a longer one is lost.
const LARGEST: usize = 1 << 16;
/// A receiver without a pause must not keep `read` from coming back.
const MOST: usize = 1000;
/// What the receiver calls the starts by a program in the same network, in its own protocol and in
/// DIAL, which some phones and consoles use. Google's servers can start something as well, and the
/// receiver itself.
const SENDERS: [&str; 2] = ["FROM_CAST_V2", "FROM_DIAL"];
const ITSELF: &str = "FROM_LOCAL";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cast {
    /// Somebody has started an app, and it is certain that a sender has done so, or it is not.
    Begins { by_sender: bool },
    /// Nothing runs any more that somebody has started.
    Ends,
}

pub struct Messages {
    from_receiver: OwnedFd,
    message: Vec<u8>,
    /// Whether a sender has started an app that has not come to the screen yet.
    by_sender: bool,
}

impl Messages {
    /// The other end is for the receiver.
    pub fn open() -> Result<(Self, OwnedFd)> {
        let (from_receiver, receivers) = helper::connection()?;
        let message = vec![0; LARGEST];
        Ok((
            Self {
                from_receiver,
                message,
                by_sender: false,
            },
            receivers,
        ))
    }

    /// Take everything that has come since the last time. It does not wait for more.
    pub fn read(&mut self) -> Vec<Cast> {
        self.pass_on(&mut std::io::stderr())
    }

    fn pass_on(&mut self, log: &mut impl Write) -> Vec<Cast> {
        let (mut casts, mut by_sender) = (Vec::new(), self.by_sender);
        for _ in 0..MOST {
            let Some(message) = self.next() else { break };
            match notice(message) {
                Some((place, words)) => casts.extend(sign(place, words, &mut by_sender)),
                // Nobody is left to hear that the log is gone.
                None => drop(log.write_all(message)),
            }
        }
        self.by_sender = by_sender;
        casts
    }

    fn next(&mut self) -> Option<&[u8]> {
        let (file, room) = (self.from_receiver.as_raw_fd(), self.message.len());
        let place = self.message.as_mut_ptr().cast();
        // SAFETY: the kernel writes no more than there is room for.
        let size = unsafe { libc::recv(file, place, room, libc::MSG_DONTWAIT) };
        let size = usize::try_from(size).ok().filter(|size| *size > 0)?;
        self.message.get(..size)
    }
}

/// The place and the words of a notice. It begins like `[2:23:INFO:file.cc(408)] `, with the numbers
/// of the process and the thread. Warnings, errors, what other libraries write and the words of this
/// program are none.
fn notice(message: &[u8]) -> Option<(&str, &str)> {
    let line = message.split(|byte| *byte == b'\n').next()?;
    // Only the end can be cut in the middle of a letter.
    let line = match std::str::from_utf8(line) {
        Ok(line) => line,
        Err(error) => std::str::from_utf8(&line[..error.valid_up_to()]).ok()?,
    };
    let (head, words) = line.strip_prefix('[')?.split_once("] ")?;
    let mut parts = head.splitn(4, ':');
    let mut number = || parts.next()?.parse::<u32>().ok();
    number().and(number())?;
    (parts.next()? == "INFO").then_some((parts.next()?, words))
}

/// What the part of the receiver that starts and ends apps has to say about casts. `by_sender` is for
/// the next app that comes to the screen, and counts only once.
fn sign(place: &str, words: &str, by_sender: &mut bool) -> Option<Cast> {
    if !place.starts_with("application_manager_impl.cc(") {
        return None;
    }
    if words.contains("OneTouchPlay") {
        let by_sender = std::mem::take(by_sender);
        return Some(Cast::Begins { by_sender });
    }
    let start = words.strip_prefix("Starting app:")?;
    // What a sender can choose itself, like its name, comes later in the line.
    let (_, from) = start.split_once("launch_from=")?;
    let from = from.split(',').next()?;
    *by_sender = SENDERS.contains(&from);
    (from == ITSELF).then_some(Cast::Ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixDatagram;

    /// What gets into the log of the receiver's messages, and the casts that they are about.
    fn read(messages: &[&str]) -> (String, Vec<Cast>) {
        let (mut ours, receivers) = Messages::open().unwrap();
        // The name of this type does not matter, it only writes.
        let receiver = UnixDatagram::from(receivers);
        for message in messages {
            receiver.send(message.as_bytes()).unwrap();
        }
        let mut log = Vec::new();
        let casts = ours.pass_on(&mut log);
        (String::from_utf8(log).unwrap(), casts)
    }

    const BEGINS: &str = "[2:2:INFO:application_manager_impl.cc(1086)] Application manager \
                          triggering HDMI CEC OneTouchPlay.\n";
    const ENDS: &str = "[2:2:INFO:application_manager_impl.cc(637)] Starting app: app_id=0A1B2C3D, \
                        session_id=, launch_from=FROM_LOCAL, , session_owner=\n";

    const SENDER: Cast = Cast::Begins { by_sender: true };
    const UNCERTAIN: Cast = Cast::Begins { by_sender: false };

    fn start(from: &str) -> String {
        ENDS.replace("FROM_LOCAL", from)
    }

    #[test]
    fn the_receiver_says_when_somebody_casts() {
        let another = start("FROM_CAST_V2");
        let stopped = "[2:2:INFO:application_manager_impl.cc(1600)] App stopped: 0A1B2C3D\n";
        let all = [&*another, BEGINS, &another, BEGINS, stopped, ENDS];
        let (log, casts) = read(&all);
        assert_eq!(casts, [SENDER, SENDER, Cast::Ends]);
        assert_eq!(log, "");
    }

    #[test]
    fn it_is_certain_only_right_after_the_start_by_a_sender() {
        for from in SENDERS {
            assert_eq!(read(&[&start(from), BEGINS]).1, [SENDER]);
        }
        for from in [
            "FROM_CCS",
            "FROM_UNKNOWN",
            "",
            "FROM_CAST_V2X",
            "FROM_DIAL FROM",
        ] {
            assert_eq!(read(&[&start(from), BEGINS]).1, [UNCERTAIN], "{from}");
        }
        let sender = start("FROM_CAST_V2");
        // Nobody has started anything, or it has come to the screen already.
        assert_eq!(read(&[BEGINS]).1, [UNCERTAIN]);
        assert_eq!(read(&[&sender, BEGINS, BEGINS]).1, [SENDER, UNCERTAIN]);
        // The start of a sender did not work, and the receiver goes on with its own page.
        let casts = read(&[&sender, ENDS, BEGINS]).1;
        assert_eq!(casts, [Cast::Ends, UNCERTAIN]);
        // The name of a sender is part of the line.
        let named = |from: &str, name: &str| start(from).replace("owner=", name);
        let own = named("FROM_LOCAL", "owner=launch_from=FROM_CAST_V2,");
        assert_eq!(read(&[&own, BEGINS]).1, [Cast::Ends, UNCERTAIN]);
        let other = named("FROM_CAST_V2", "owner=launch_from=FROM_LOCAL,");
        assert_eq!(read(&[&other, BEGINS]).1, [SENDER]);
    }

    #[test]
    fn a_start_counts_although_its_two_messages_come_apart() {
        let (mut ours, receivers) = Messages::open().unwrap();
        let receiver = UnixDatagram::from(receivers);
        receiver.send(start("FROM_DIAL").as_bytes()).unwrap();
        assert_eq!(ours.read(), []);
        receiver.send(BEGINS.as_bytes()).unwrap();
        assert_eq!(ours.read(), [SENDER]);
        receiver.send(BEGINS.as_bytes()).unwrap();
        assert_eq!(ours.read(), [UNCERTAIN]);
    }

    #[test]
    fn only_notices_are_kept_from_the_log() {
        let others = [
            "[2:31:WARNING:media.cc(12)] It is late.\n",
            "[45:45:ERROR:page.cc(3)] No picture.\nMore about it.\n",
            "lumo-cast: the receiver ended with 1\n",
            // Pieces of one line, as many programs write them.
            "Received signal ",
            "11",
            "\n",
            "[no brackets",
            "\n",
            "[a:b:INFO:c.cc(1)] is no number\n",
        ];
        let notices = [
            "[2:2:INFO:some_file.cc(1)] So it is.\nIn two lines.\n",
            "[1234:5:INFO:CONSOLE(7)] \"Hello\", source: https://example.com/ (7)\n",
        ];
        let all = [&others[..4], &notices, &others[4..], &notices].concat();
        assert_eq!(read(&all), (others.concat(), vec![]));
        // Nothing is there, and the receiver can be gone.
        assert_eq!(read(&[]), (String::new(), vec![]));
        let (mut ours, _) = Messages::open().unwrap();
        assert_eq!(ours.read(), []);
    }

    #[test]
    fn a_page_cannot_pretend_that_somebody_casts() {
        let console = |text: &str| format!("[2:2:INFO:CONSOLE(1)] \"{text}\", source: x (1)\n");
        let error = |text: &str| format!("[2:2:ERROR:CONSOLE(1)] \"{text}\", source: x (1)\n");
        for text in [
            BEGINS,
            ENDS,
            &["\n", BEGINS].concat(),
            &["] ", ENDS].concat(),
        ] {
            for message in [console(text), error(text)] {
                assert_eq!(read(&[&message]).1, [], "{message}");
            }
        }
    }

    #[test]
    fn a_message_can_have_any_length_and_any_letters() {
        let long = "\u{e9}".repeat(LARGEST);
        let (_, casts) = read(&[&[BEGINS, &long].concat(), ENDS]);
        assert_eq!(casts, [UNCERTAIN, Cast::Ends]);
        let long = format!("[2:2:INFO:application_manager_impl.cc(1)] {long}");
        assert_eq!(read(&[&long]), (String::new(), vec![]));
        // More than one look can take.
        let (mut ours, receivers) = Messages::open().unwrap();
        let receiver = UnixDatagram::from(receivers);
        receiver.set_nonblocking(true).unwrap();
        let sent = (0..2 * MOST).take_while(|_| receiver.send(BEGINS.as_bytes()).is_ok());
        let sent = sent.count();
        let read = [ours.read().len(), ours.read().len()];
        assert_eq!((read[0] <= MOST, read[0] + read[1]), (true, sent));
    }
}
