// SPDX-License-Identifier: GPL-2.0-or-later
//! Lets several TVs talk to each other and to programs that look for them, in a home
//! network that exists only here. Its time goes from one thing to the next.
use super::*;

const TYPE: &str = "_viziocast._tcp.local";

fn service(title: &str, last: u8) -> Service {
    Service {
        title: title.into(),
        host: "lumo-tv".into(),
        address: Ipv4Addr::new(192, 0, 2, last),
        port: 7345,
        fields: ["dt=0", "mdl=M60-D1"].map(Into::into).into(),
    }
}

fn name(text: &str) -> Name {
    Name::new(&text.split('.').collect::<Vec<_>>())
}

fn ask(text: &str, kind: u16) -> Message {
    Message {
        questions: vec![Question {
            name: name(text),
            kind,
            is_private: false,
        }],
        ..Message::default()
    }
}

/// Milliseconds since the beginning, who has sent it, and what everybody has heard.
type Heard = (u128, usize, Message);

struct Home {
    begin: Instant,
    now: Instant,
    tvs: Vec<Responder>,
    heard: Vec<Heard>,
}

impl Home {
    fn new(services: &[Service]) -> Self {
        let now = Instant::now();
        let numbered = services.iter().zip(1u32..);
        let tvs = numbered.map(|(s, chance)| Responder::new(s.clone(), chance, now));
        Self {
            begin: now,
            now,
            tvs: tvs.collect(),
            heard: Vec::new(),
        }
    }

    /// Everybody but the sender hears a message, as it comes over the network.
    fn say(&mut self, sender: usize, message: &Message) {
        let message = Message::read(&message.write()).unwrap();
        for (_, tv) in self
            .tvs
            .iter_mut()
            .enumerate()
            .filter(|(tv, _)| *tv != sender)
        {
            assert_eq!(tv.hear(&message, false, self.now), None);
        }
        let time = (self.now - self.begin).as_millis();
        self.heard.push((time, sender, message));
    }

    /// Let so many milliseconds go by, and return what was heard.
    fn wait(&mut self, time: u64) -> Vec<Heard> {
        let end = self.now + Duration::from_millis(time);
        loop {
            let next = self.tvs.iter().filter_map(Responder::deadline).min();
            let Some(next) = next.filter(|next| *next <= end) else {
                self.now = end;
                return std::mem::take(&mut self.heard);
            };
            self.now = self.now.max(next);
            for sender in 0..self.tvs.len() {
                for message in self.tvs[sender].tick(self.now) {
                    self.say(sender, &message);
                }
            }
        }
    }

    /// One TV that has been there for a while.
    fn quiet() -> Self {
        let mut home = Self::new(&[service("Living Room", 7)]);
        home.wait(10_000);
        home
    }

    /// Ask as a program does, and return how long the answer took, with the answer.
    fn ask(&mut self, message: &Message) -> Option<(u128, Message)> {
        let start = (self.now - self.begin).as_millis();
        self.say(usize::MAX, message);
        let mut answers = self
            .wait(5000)
            .into_iter()
            .filter(|(_, tv, _)| *tv != usize::MAX);
        let (time, _, answer) = answers.next()?;
        assert!(answers.next().is_none());
        Some((time - start, answer))
    }

    fn titles(&self) -> Vec<String> {
        let title = |tv: &Responder| {
            let end = tv.end().expect("this TV has its names");
            let label = &end.answers[0].data[1..=usize::from(end.answers[0].data[0])];
            String::from_utf8(label.to_vec()).unwrap()
        };
        self.tvs.iter().map(title).collect()
    }
}

fn kinds(records: &[Record]) -> Vec<u16> {
    records.iter().map(|record| record.kind).collect()
}

#[test]
fn a_tv_asks_for_its_names_and_then_tells_them() {
    let mut home = Home::new(&[service("Living Room", 7)]);
    let heard = home.wait(60_000);
    let start = heard[0].0;
    assert!(start < 250);
    let times: Vec<_> = heard.iter().map(|(time, ..)| time - start).collect();
    assert_eq!(times, [0, 250, 500, 750, 1750, 3750]);
    let (title, host) = (name(&format!("Living Room.{TYPE}")), name("lumo-tv.local"));
    for (_, _, question) in &heard[..3] {
        let names: Vec<_> = question
            .questions
            .iter()
            .map(|q| (q.name.clone(), q.kind, q.is_private))
            .collect();
        let expected = [&title, &host].map(|name| (name.clone(), ANY, false));
        assert_eq!(names, expected);
        assert_eq!(kinds(&question.claims), [PLACE, TEXT, ADDRESS]);
        assert!(question.claims.iter().all(|claim| !claim.is_whole));
    }
    for (_, _, told) in &heard[3..] {
        assert!(told.is_answer);
        let [service, place, text, address, kind] = &told.answers[..] else {
            panic!("{told:?}");
        };
        let expected = Record {
            name: name(TYPE),
            kind: POINTER,
            is_whole: false,
            life: 4500,
            data: title.bytes(),
        };
        assert_eq!(*service, expected);
        let expected = Record {
            name: title.clone(),
            kind: PLACE,
            is_whole: true,
            life: 120,
            data: [&[0, 0, 0, 0, 0x1c, 0xb1], &host.bytes()[..]].concat(),
        };
        assert_eq!(*place, expected);
        assert_eq!(
            (text.kind, &text.data[..]),
            (TEXT, &b"\x04dt=0\x0amdl=M60-D1"[..])
        );
        assert_eq!(
            (&address.name, &address.data[..]),
            (&host, &[192, 0, 2, 7][..])
        );
        assert_eq!(kind.name, name("_services._dns-sd._udp.local"));
        assert_eq!(kind.data, name(TYPE).bytes());
    }
}

#[test]
fn whoever_looks_for_it_gets_everything_at_once() {
    let mut home = Home::quiet();
    for (text, kind, expected) in [
        (TYPE, POINTER, POINTER),
        ("_VIZIOCAST._tcp.LOCAL", ANY, POINTER),
        ("_services._dns-sd._udp.local", POINTER, POINTER),
        ("living room._viziocast._tcp.local", PLACE, PLACE),
        ("Living Room._viziocast._tcp.local", TEXT, TEXT),
        ("lumo-tv.local", ADDRESS, ADDRESS),
    ] {
        let (time, answer) = home.ask(&ask(text, kind)).unwrap();
        assert_eq!(kinds(&answer.answers), [expected], "{text}");
        let others = if expected == POINTER { 5 } else { 4 };
        assert_eq!(answer.additions.len(), others);
        // Others can have the same service, so not everybody answers at once.
        let range = if expected == POINTER { 20..120 } else { 0..1 };
        assert!(range.contains(&time), "{text} {time}");
    }
    let mut both = ask(TYPE, POINTER);
    both.questions
        .extend(ask("lumo-tv.local", ADDRESS).questions);
    let (time, answer) = home.ask(&both).unwrap();
    assert_eq!(kinds(&answer.answers), [POINTER, ADDRESS]);
    assert!((20..120).contains(&time), "{time}");
    for (text, kind) in [
        ("_googlecast._tcp.local", POINTER),
        ("Bedroom._viziocast._tcp.local", PLACE),
        ("lumo.local", ADDRESS),
        ("local", ANY),
        ("", ANY),
    ] {
        assert_eq!(home.ask(&ask(text, kind)), None, "{text}");
    }
}

#[test]
fn it_says_what_does_not_exist() {
    let mut home = Home::quiet();
    // Kinds 28 and 13 are an address of the newer form and a description of the hardware.
    // 47 is the kind that says which ones there are.
    for (text, kind, bits) in [
        ("lumo-tv.local", 28, &[0, 1, 0x40][..]),
        (
            "Living Room._viziocast._tcp.local",
            13,
            &[0, 5, 0, 0, 0x80, 0, 0x40],
        ),
    ] {
        let (_, answer) = home.ask(&ask(text, kind)).unwrap();
        let expected = [&name(text).bytes()[..], bits].concat();
        assert_eq!(
            (answer.answers[0].kind, &answer.answers[0].data),
            (47, &expected)
        );
    }
}

#[test]
fn nobody_hears_twice_what_all_know() {
    let mut home = Home::quiet();
    let mut question = ask(TYPE, POINTER);
    let (_, answer) = home.ask(&question).unwrap();
    question.answers = answer.answers;
    assert_eq!(home.ask(&question), None);
    question.answers[0].life = 2250;
    assert_eq!(home.ask(&question), None);
    // Soon they would forget it.
    question.answers[0].life = 2249;
    assert!(home.ask(&question).is_some());
    question.answers[0].life = 4500;
    question.answers[0].data = name(&format!("Bedroom.{TYPE}")).bytes();
    assert!(home.ask(&question).is_some());
}

#[test]
fn many_questions_have_one_answer_in_a_second() {
    let mut home = Home::quiet();
    let mut times = Vec::new();
    for _ in 0..100 {
        home.say(1, &ask(TYPE, POINTER));
        home.say(1, &ask("lumo-tv.local", ADDRESS));
        let heard = home.wait(30).into_iter();
        times.extend(heard.filter(|(_, tv, _)| *tv == 0).map(|(time, ..)| time));
    }
    let times: Vec<_> = times.iter().map(|time| time - times[0]).collect();
    assert_eq!(times, [0, 1000, 2000, 3000]);
}

#[test]
fn an_answer_can_be_for_one_alone() {
    let mut home = Home::quiet();
    let now = home.now;
    let tv = &mut home.tvs[0];
    let mut question = ask(TYPE, POINTER);
    question.id = 77;
    question.questions[0].is_private = true;
    let answer = tv.hear(&question, false, now).unwrap();
    assert_eq!((answer.id, answer.questions.len()), (0, 0));
    assert_eq!(answer.answers[0].life, 4500);
    assert!(answer.additions[0].is_whole);
    // A program that asks from another port knows nothing about multicast.
    question.questions[0].is_private = false;
    let answer = tv.hear(&question, true, now).unwrap();
    assert_eq!((answer.id, &answer.questions), (77, &question.questions));
    let mut records = answer.answers.iter().chain(&answer.additions);
    assert!(records.all(|record| record.life <= 10 && !record.is_whole));
    assert_eq!(tv.deadline(), None);
    // As soon as one of them is for everybody, all of them are.
    question.questions[0].is_private = true;
    question
        .questions
        .push(ask("lumo-tv.local", ADDRESS).questions[0].clone());
    assert_eq!(tv.hear(&question, false, now), None);
    assert!(tv.deadline().is_some());
}

#[test]
fn a_second_tv_with_the_same_name_gets_a_number() {
    let mut home = Home::quiet();
    for (last, title) in [(8, "Living Room (2)"), (9, "Living Room (3)")] {
        let chance = last.into();
        let tv = Responder::new(service("Living Room", last), chance, home.now);
        home.tvs.push(tv);
        let heard = home.wait(20_000).into_iter();
        assert_eq!(home.titles().last().unwrap(), title);
        let its = name(&format!("{title}.{TYPE}"));
        let questions = heard.flat_map(|(_, _, message)| message.questions);
        assert_eq!(questions.filter(|question| question.name == its).count(), 3);
    }
    assert_eq!(home.titles()[0], "Living Room");
    let (_, answer) = home.ask(&ask("lumo-tv-2.local", ADDRESS)).unwrap();
    assert_eq!(answer.answers[0].data, [192, 0, 2, 8]);
}

#[test]
fn tvs_that_start_together_share_the_names_out() {
    for count in 2..6 {
        let services: Vec<_> = (1..=count)
            .map(|last| service("Living Room", last))
            .collect();
        let mut home = Home::new(&services);
        // With these pauses, all of them ask before any of them has heard an answer.
        let heard = home.wait(60_000).into_iter();
        let told = heard.filter(|(_, _, message)| message.is_answer);
        let mut told: Vec<_> = told
            .filter(|(_, _, message)| message.answers[0].kind == POINTER)
            .map(|(_, tv, message)| (tv, message.answers[0].data.clone()))
            .collect();
        told.sort();
        told.dedup();
        // Nobody has told a name that somebody else got in the end.
        assert_eq!(told.len(), usize::from(count));
        let mut titles = home.titles();
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), usize::from(count), "{titles:?}");
        assert!(titles.contains(&"Living Room".into()), "{titles:?}");
        assert_eq!(home.wait(60_000), []);
    }
}

#[test]
fn two_homes_can_become_one() {
    let (mut one, other) = (Home::quiet(), Home::new(&[service("Living Room", 8)]));
    let mut other = other;
    other.wait(10_000);
    one.tvs.append(&mut other.tvs);
    assert_eq!(one.titles(), ["Living Room", "Living Room"]);
    // They notice it as soon as somebody asks.
    one.say(2, &ask(&format!("Living Room.{TYPE}"), PLACE));
    one.wait(60_000);
    let mut titles = one.titles();
    titles.sort();
    assert_eq!(titles, ["Living Room", "Living Room (2)"]);
}

#[test]
fn only_records_of_somebody_else_are_a_conflict() {
    let mut home = Home::quiet();
    let title = format!("Living Room.{TYPE}");
    let record = |text: &str, kind, life, data: &[u8]| Message {
        is_answer: true,
        answers: vec![Record {
            name: name(text),
            kind,
            is_whole: true,
            life,
            data: data.into(),
        }],
        ..Message::default()
    };
    let own = b"\x04dt=0\x0amdl=M60-D1";
    for (message, is_conflict) in [
        (record(&title, TEXT, 4500, own), false),
        (record(&title, TEXT, 0, b"\x04dt=1"), false),
        (record(&title, 13, 4500, b"other"), false),
        (
            record("Bedroom._viziocast._tcp.local", TEXT, 4500, b""),
            false,
        ),
        (
            record(TYPE, POINTER, 4500, &name("Bedroom.local").bytes()),
            false,
        ),
        (record(&title, TEXT, 4500, b"\x04dt=1"), true),
        (record(&title, TEXT, 1, b"\x04dt=1"), true),
        (record("lumo-tv.local", ADDRESS, 120, &[192, 0, 2, 8]), true),
    ] {
        home.say(1, &message);
        let heard = home.wait(20_000);
        let asks = heard
            .iter()
            .any(|(_, tv, heard)| *tv == 0 && !heard.is_answer);
        assert_eq!(asks, is_conflict, "{message:?}");
        // Nobody else defends the name, so it stays.
        assert_eq!(home.titles(), ["Living Room"]);
    }
}

/// Somebody who says that everything of this TV is theirs.
fn enemy(tv: &Responder) -> Message {
    let theirs = |mut record: Record| {
        record.data.push(1);
        record
    };
    Message {
        is_answer: true,
        answers: tv.question().claims.into_iter().map(theirs).collect(),
        ..Message::default()
    }
}

#[test]
fn after_many_conflicts_a_tv_asks_less_often() {
    let mut home = Home::quiet();
    let pauses = [(); 16].map(|()| {
        let enemy = enemy(&home.tvs[0]);
        home.say(1, &enemy);
        home.tvs[0].deadline().unwrap() - home.now
    });
    let is_short = |pause: &Duration| *pause < Duration::from_millis(250);
    assert!(pauses[..14].iter().all(is_short), "{pauses:?}");
    assert_eq!(pauses[14..], [Duration::from_secs(5); 2]);
}

#[test]
fn an_enemy_cannot_make_it_noisy() {
    let mut home = Home::quiet();
    let mut count = 0;
    for _ in 0..600 {
        let enemy = enemy(&home.tvs[0]);
        home.say(1, &enemy);
        let heard = home.wait(100).into_iter();
        count += heard.filter(|(_, tv, _)| *tv == 0).count();
    }
    // That is a minute.
    assert!(count < 60, "{count}");
}

#[test]
fn a_tv_takes_its_names_back() {
    let mut home = Home::new(&[service("Living Room", 7)]);
    home.wait(600);
    assert_eq!(home.tvs[0].end(), None);
    home.wait(600);
    let end = home.tvs[0].end().unwrap();
    assert_eq!(kinds(&end.answers), [POINTER, PLACE, TEXT, ADDRESS]);
    assert!(end.is_answer && end.answers.iter().all(|record| record.life == 0));
}

#[test]
fn a_field_is_cut_to_what_its_length_can_say() {
    let long = "x".repeat(300);
    assert_eq!(text(&[long]), [&[255][..], &[b'x'; 255]].concat());
}

#[test]
fn numbers_fit_behind_long_names() {
    let form = |number| format!(" ({number})");
    assert_eq!(numbered("Küche", 1, form), "Küche");
    assert_eq!(numbered("Küche", 12, form), "Küche (12)");
    let long = "ü".repeat(40);
    assert_eq!(numbered(&long, 1, form), "ü".repeat(31));
    assert_eq!(numbered(&long, 2, form), format!("{} (2)", "ü".repeat(29)));
}
