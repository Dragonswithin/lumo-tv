// SPDX-License-Identifier: GPL-2.0-or-later
//! Messages of the domain name system, as far as the announcement needs them.
//!
//! A message has questions and records. The end of a name can be a pointer to an earlier
//! place in the message. Names in the data of a record are written out here, so that two
//! records are the same if their bytes are.
//!
//! Everybody in the home network can send such a message, so nothing in it is trusted.

/// The bytes of a message in one packet of a home network. A longer one is only for a
/// record that needs several packets by itself, and the TV has no use for such a record.
/// This also limits how much work a message can make.
pub const LONGEST: usize = 1472;

/// The kinds of records that this program knows.
pub const ADDRESS: u16 = 1;
pub const POINTER: u16 = 12;
pub const TEXT: u16 = 16;
pub const PLACE: u16 = 33;
/// It tells which kinds of records a name has, and so that it has no others.
pub const ONLY: u16 = 47;
/// In a question.
pub const ANY: u16 = 255;

const INTERNET: u16 = 1;
/// In a question, this bit asks for an answer to the sender alone. In a record, it says
/// that all older ones of the same kind are out of date.
const TOP: u16 = 0x8000;
/// The bits of a message that is an answer, by somebody who knows it first-hand.
const ANSWER: u16 = 0x8000;
const FIRST_HAND: u16 = 0x0400;
/// The bits for what a message is about. Zero is the only one in use.
const PURPOSE: u16 = 0x7800;
/// The two highest bits of a length mark a pointer.
const JUMP: u8 = 0xc0;
const LONGEST_LABEL: usize = 63;
const LONGEST_NAME: usize = 255;

/// The parts of a name between its dots, each behind its length, with a zero at the end.
#[derive(Clone, Debug)]
pub struct Name(Vec<u8>);

impl PartialEq for Name {
    /// Large and small letters of the English alphabet are the same. This never touches a
    /// length, because the longest is 63 and `A` is 65.
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}

impl Name {
    /// Each label is cut to the longest length.
    pub fn new(labels: &[&str]) -> Self {
        let mut bytes = Vec::new();
        for label in labels {
            let label = &label[..label.floor_char_boundary(LONGEST_LABEL)];
            bytes.push(label.len() as u8);
            bytes.extend(label.as_bytes());
        }
        bytes.push(0);
        Self(bytes)
    }

    /// Read the name at `place`, and move that behind it.
    fn read(message: &[u8], place: &mut usize) -> Option<Self> {
        let mut bytes = Vec::new();
        // Where to read, and where the name goes on after the first jump.
        let (mut at, mut start, mut end) = (*place, *place, None);
        loop {
            let length = *message.get(at)?;
            if length & JUMP == JUMP {
                let low = *message.get(at + 1)?;
                end = end.or(Some(at + 2));
                at = usize::from(u16::from_be_bytes([length & !JUMP, low]));
                // Only backwards, so that this has an end.
                if at >= start {
                    return None;
                }
                start = at;
                continue;
            }
            let label = message.get(at..=at + usize::from(length))?;
            bytes.extend(label);
            at += label.len();
            if usize::from(length) > LONGEST_LABEL || bytes.len() > LONGEST_NAME {
                return None;
            }
            if length == 0 {
                *place = end.unwrap_or(at);
                return Some(Self(bytes));
            }
        }
    }

    /// The whole name without a pointer.
    pub fn bytes(&self) -> Vec<u8> {
        self.0.clone()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub name: Name,
    pub kind: u16,
    /// The answer may go to the sender alone.
    pub is_private: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub name: Name,
    pub kind: u16,
    /// All older records of this kind are out of date.
    pub is_whole: bool,
    /// For how many seconds others may keep it. Zero takes it back.
    pub life: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub id: u16,
    pub is_answer: bool,
    pub questions: Vec<Question>,
    /// In a question, the ones that the sender knows already.
    pub answers: Vec<Record>,
    /// In a question, the ones that the sender wants to have.
    pub claims: Vec<Record>,
    pub additions: Vec<Record>,
}

/// Reads numbers and names one after the other.
struct Reader<'a> {
    message: &'a [u8],
    place: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let bytes = self.message.get(self.place..self.place + length)?;
        self.place += length;
        Some(bytes)
    }

    fn short(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.bytes(2)?.try_into().ok()?))
    }

    fn long(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn name(&mut self) -> Option<Name> {
        Name::read(self.message, &mut self.place)
    }

    /// Those of another network than the internet are left out.
    fn questions(&mut self, count: u16) -> Option<Vec<Question>> {
        let mut questions = Vec::new();
        for _ in 0..count {
            let (name, kind, class) = (self.name()?, self.short()?, self.short()?);
            if [INTERNET, ANY].contains(&(class & !TOP)) {
                questions.push(Question {
                    name,
                    kind,
                    is_private: class & TOP != 0,
                });
            }
        }
        Some(questions)
    }

    fn records(&mut self, count: u16) -> Option<Vec<Record>> {
        let mut records = Vec::new();
        for _ in 0..count {
            let (name, kind, class) = (self.name()?, self.short()?, self.short()?);
            let (life, length) = (self.long()?, usize::from(self.short()?));
            let start = self.place;
            let data = self.bytes(length)?;
            // A name in the data can point to an earlier place.
            let before = match kind {
                POINTER => Some(0),
                PLACE => Some(6),
                _ => None,
            };
            let data = match before {
                Some(before) => {
                    let numbers = data.get(..before)?;
                    let name = Name::read(self.message, &mut (start + before))?;
                    [numbers, &name.0].concat()
                }
                None => data.to_vec(),
            };
            if class & !TOP == INTERNET {
                let is_whole = class & TOP != 0;
                records.push(Record {
                    name,
                    kind,
                    is_whole,
                    life,
                    data,
                });
            }
        }
        Some(records)
    }
}

/// Remembers where names are in the message, to point to them.
#[derive(Default)]
struct Writer<'a> {
    message: Vec<u8>,
    names: Vec<(&'a [u8], u16)>,
}

impl<'a> Writer<'a> {
    fn short(&mut self, number: u16) {
        self.message.extend(number.to_be_bytes());
    }

    fn name(&mut self, name: &'a Name) {
        let mut rest = &name.0[..];
        // Until only the zero is left.
        while rest.len() > 1 {
            let mut names = self.names.iter();
            if let Some((_, place)) = names.find(|(known, _)| known.eq_ignore_ascii_case(rest)) {
                return self.short(u16::from(JUMP) << 8 | place);
            }
            if let Ok(place) = u16::try_from(self.message.len())
                && place >> 14 == 0
            {
                self.names.push((rest, place));
            }
            let (label, after) = rest.split_at(1 + usize::from(rest[0]));
            self.message.extend(label);
            rest = after;
        }
        self.message.push(0);
    }

    fn record(&mut self, record: &'a Record) {
        self.name(&record.name);
        self.short(record.kind);
        self.short(INTERNET | if record.is_whole { TOP } else { 0 });
        self.message.extend(record.life.to_be_bytes());
        // Old programs do not expect a pointer here.
        self.short(record.data.len() as u16);
        self.message.extend(&record.data);
    }
}

impl Message {
    /// `None` if it is damaged or about something else.
    pub fn read(message: &[u8]) -> Option<Self> {
        let mut reader = Reader { message, place: 0 };
        let (id, bits) = (reader.short()?, reader.short()?);
        let mut counts = [0; 4];
        for count in &mut counts {
            *count = reader.short()?;
        }
        if bits & PURPOSE != 0 {
            return None;
        }
        Some(Self {
            id,
            is_answer: bits & ANSWER != 0,
            questions: reader.questions(counts[0])?,
            answers: reader.records(counts[1])?,
            claims: reader.records(counts[2])?,
            additions: reader.records(counts[3])?,
        })
    }

    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::default();
        writer.short(self.id);
        writer.short(if self.is_answer {
            ANSWER | FIRST_HAND
        } else {
            0
        });
        writer.short(self.questions.len() as u16);
        let lists = [&self.answers, &self.claims, &self.additions];
        lists
            .iter()
            .for_each(|list| writer.short(list.len() as u16));
        for question in &self.questions {
            writer.name(&question.name);
            writer.short(question.kind);
            writer.short(INTERNET | if question.is_private { TOP } else { 0 });
        }
        for record in lists.into_iter().flatten() {
            writer.record(record);
        }
        writer.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> Name {
        Name::new(&text.split('.').collect::<Vec<_>>())
    }

    #[test]
    fn a_message_comes_out_as_it_went_in() {
        let (instance, host) = (name("My TV._viziocast._tcp.local"), name("lumo-tv.local"));
        let record = |name: &Name, kind, data: Vec<u8>| Record {
            name: name.clone(),
            kind,
            is_whole: kind != POINTER,
            life: 120,
            data,
        };
        let message = Message {
            id: 7,
            is_answer: true,
            questions: vec![Question {
                name: name("_viziocast._tcp.local"),
                kind: ANY,
                is_private: true,
            }],
            answers: vec![record(
                &name("_viziocast._tcp.local"),
                POINTER,
                instance.bytes(),
            )],
            claims: vec![record(
                &instance,
                PLACE,
                [&[0, 0, 0, 0, 0x1c, 0xb1], &host.bytes()[..]].concat(),
            )],
            additions: vec![
                record(&instance, TEXT, b"\x04dt=0".to_vec()),
                record(&host, ADDRESS, vec![192, 0, 2, 7]),
            ],
        };
        let bytes = message.write();
        assert_eq!(Message::read(&bytes), Some(message));
        // Each name after the first is short: 12 + 27 + 41 + 39 + 17 + 24.
        assert_eq!(bytes.len(), 160);
        // Anything, from the internet, for the sender alone.
        assert_eq!(bytes[35..39], [0, 255, 0x80, 1]);
        // No part of it is a whole message, and none of them is a problem.
        for length in 0..bytes.len() {
            assert_eq!(Message::read(&bytes[..length]), None, "{length}");
        }
    }

    #[test]
    fn a_question_reads_as_others_write_it() {
        let question =
            b"\0\0\0\0\0\x01\0\x01\0\0\0\0\x0a_viziocast\x04_tcp\x05local\0\0\x0c\x80\x01\
            \xc0\x0c\0\x0c\0\x01\0\0\x11\x94\0\x05\x02TV\xc0\x0c";
        let message = Message::read(question).unwrap();
        let service = name("_VizioCast._TCP.local");
        assert!(!message.is_answer && message.questions[0].is_private);
        assert_eq!(message.questions[0].name, service);
        let known = &message.answers[0];
        assert_eq!(
            (known.kind, known.life, known.is_whole),
            (POINTER, 4500, false)
        );
        assert_eq!(known.data, name("TV._viziocast._tcp.local").bytes());
    }

    #[test]
    fn a_name_is_only_pointed_to_where_a_pointer_can_reach() {
        for (place, length) in [(0x3fff, 2), (0x4000, 3)] {
            let mut writer = Writer {
                message: vec![0; place],
                names: Vec::new(),
            };
            let name = name("a");
            writer.name(&name);
            writer.name(&name);
            assert_eq!(writer.message.len(), place + 3 + length);
        }
    }

    #[test]
    fn hostile_names_have_an_end() {
        let read = |bytes: &[u8]| {
            let mut place = 12;
            let message = [&[0; 12], bytes].concat();
            Name::read(&message, &mut place).map(|name| (name.0.len(), place))
        };
        assert_eq!(read(b"\x01a\0"), Some((3, 15)));
        assert_eq!(read(b"\0"), Some((1, 13)));
        // To itself, forwards, in a circle, to nowhere, and two lengths that do not exist.
        for bytes in [
            &b"\xc0\x0c"[..],
            b"\xc0\x0e\x01a\0",
            b"\x01a\xc0\x0c",
            b"\xff\xff",
            b"\xc0",
            b"\x40a\0",
            b"\x80a\0",
            b"\x05abc",
            b"",
        ] {
            assert_eq!(read(bytes), None, "{bytes:?}");
        }
        let long = [&[63][..], &[b'x'; 63]].concat().repeat(4);
        assert_eq!(read(&[&long[..], b"\0"].concat()), None);
        for (last, result) in [(61, Some((255, 12 + 255))), (62, None)] {
            let end = [&[last as u8][..], &vec![b'x'; last], b"\0"].concat();
            assert_eq!(read(&[&long[..192], &end[..]].concat()), result);
        }
    }

    #[test]
    fn other_messages_are_left_alone() {
        let mut bytes = Message::default().write();
        assert_eq!(bytes, [0; 12]);
        assert_eq!(Message::read(&bytes), Some(Message::default()));
        bytes[2] = 0x28;
        assert_eq!(Message::read(&bytes), None);
        // The records of another network are not for this program, but the rest is.
        let mut message = Message::default();
        for kind in [TEXT, ADDRESS] {
            message.answers.push(Record {
                name: name("a.local"),
                kind,
                is_whole: true,
                life: 1,
                data: vec![1, 2, 3, 4],
            });
        }
        let mut bytes = message.write();
        // The class of the first record is behind its name and its kind.
        bytes[12 + 9 + 2 + 1] = 3;
        let kinds: Vec<_> = Message::read(&bytes)
            .unwrap()
            .answers
            .iter()
            .map(|r| r.kind)
            .collect();
        assert_eq!(kinds, [ADDRESS]);
    }

    #[test]
    fn a_long_label_is_cut_at_a_letter() {
        let long = name(&"ü".repeat(40));
        assert_eq!(long, name(&"ü".repeat(31)));
        assert_eq!(long.0.len(), 1 + 62 + 1);
    }
}
