// SPDX-License-Identifier: GPL-2.0-or-later
//! Pairs phones with the PIN that the base shows. A test reads it there, like the person in
//! front of the TV.
use super::*;
use crate::phones::tests::phones;
use crate::phones::{MOST, Rights};
use crate::program::tests::Base;
use crate::store::tests::Scratch;
use lumo_base::settings::Settings;
use lumo_base::tv::Tv;

struct Room {
    scratch: Scratch,
    base: Base,
    phones: Phones,
    pairing: Pairing,
    now: Instant,
}

type Answer = Result<Option<Value>, Refusal>;

impl Room {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        Self {
            base: Base::new(""),
            phones: phones(&scratch),
            scratch,
            pairing: Pairing::default(),
            now: Instant::now(),
        }
    }

    fn wait(&mut self, seconds: u64) {
        self.now += Duration::from_secs(seconds);
        self.pairing.expire(&mut self.base, self.now);
    }

    fn ask(&mut self, path: &str, body: &Value) -> Answer {
        let (base, phones) = (&mut self.base, &mut self.phones);
        self.pairing.answer(base, phones, self.now, (path, body))
    }

    fn start(&mut self, id: &str) -> Answer {
        let name = format!("Phone of {id}");
        self.ask(START, &json!({"DEVICE_ID": id, "DEVICE_NAME": name}))
    }

    /// The PIN on the screen.
    fn pin(&self) -> Option<String> {
        self.base.tv.pin().map(Into::into)
    }

    fn enter(&mut self, id: &str, item: &Value, pin: &str) -> Answer {
        let mut body = item.clone();
        body["DEVICE_ID"] = id.into();
        body["RESPONSE_VALUE"] = pin.into();
        self.ask(PAIR, &body)
    }

    /// Start, then answer with this PIN or with the right one.
    fn pair(&mut self, id: &str, pin: Option<&str>) -> Answer {
        let item = self.start(id).unwrap().unwrap();
        let shown = self.pin().unwrap();
        self.enter(id, &item, pin.unwrap_or(&shown))
    }
}

fn key(answer: Answer) -> String {
    let item = answer.unwrap().unwrap();
    item["AUTH_TOKEN"].as_str().unwrap().into()
}

#[test]
fn a_phone_is_paired_with_the_pin_on_the_screen() {
    let mut room = Room::new("pair");
    let item = room.start("one").unwrap().unwrap();
    assert_eq!(item["CHALLENGE_TYPE"], 1);
    let number = item["PAIRING_REQ_TOKEN"].as_u64().unwrap();
    assert!((100_000..1_000_000).contains(&number));
    let pin = room.pin().unwrap();
    assert!((1000..10_000).contains(&pin.parse().unwrap()));
    assert!(!item.to_string().contains(&pin));
    room.base.done();
    let key = key(room.enter("one", &item, &pin));
    assert_eq!(room.phones.find(&key).unwrap().name, "Phone of one");
    assert_eq!((room.pin(), room.pairing.deadline()), (None, None));
    let text = "Phone of one can control this TV now.";
    let orders = [
        json!({"order":"pin","request":number}),
        json!({"order": "say", "text": text}),
    ];
    assert_eq!(room.base.done(), orders);
    // The PIN was for one phone and one time.
    let again = room.enter("one", &item, &pin);
    assert_eq!(again, Err(Refusal::INVALID_PARAMETER));
    assert_eq!(room.phones.list().len(), 1);
}

#[test]
fn an_assistant_says_what_it_is_and_only_looks_at_first() {
    let mut room = Room::new("assistant");
    let begin = json!({"DEVICE_ID": "ai", "DEVICE_NAME": "Helper", "DEVICE_KIND": "assistant"});
    let item = room.ask(START, &begin).unwrap().unwrap();
    let pin = room.pin().unwrap();
    room.base.done();
    let key = key(room.enter("ai", &item, &pin));
    let rights = room.phones.find(&key).unwrap().rights;
    assert_eq!(rights, Rights::Assist { may_change: false });
    let text = "Helper can look at this TV now.";
    let said = json!({"order": "say", "text": text});
    assert_eq!(room.base.done().last(), Some(&said));
    for kind in [json!("robot"), json!(""), json!(1), json!(["assistant"])] {
        let mut other = begin.clone();
        other["DEVICE_KIND"] = kind;
        assert_eq!(room.ask(START, &other), Err(Refusal::INVALID_PARAMETER));
    }
    // Nobody has to look at a number that is of no use.
    room.phones.switch_assistants(false).unwrap();
    assert_eq!(room.ask(START, &begin), Err(Refusal::BLOCKED));
    assert_eq!(room.pin(), None);
    room.pair("one", None).unwrap();
}

/// Home Assistant sends the numbers as it got them, and others send texts.
#[test]
fn a_pin_can_be_a_number_or_a_text() {
    let mut room = Room::new("numbers");
    for is_number in [false, true] {
        let item = room.start("one").unwrap().unwrap();
        let pin = room.pin().unwrap();
        let number = &item["PAIRING_REQ_TOKEN"];
        let body = if is_number {
            json!({"DEVICE_ID": "one", "CHALLENGE_TYPE": 1, "PAIRING_REQ_TOKEN": number,
                "RESPONSE_VALUE": pin.parse::<u32>().unwrap()})
        } else {
            json!({"DEVICE_ID": "one", "DEVICE_NAME": "ignored", "CHALLENGE_TYPE": "1",
                "PAIRING_REQ_TOKEN": number.to_string(), "RESPONSE_VALUE": format!(" {pin} ")})
        };
        key(room.ask(PAIR, &body));
    }
}

#[test]
fn an_old_key_counts_until_the_new_one_is_confirmed() {
    let mut room = Room::new("again");
    let first = key(room.pair("one", None));
    let wrong = room.pair("one", Some("0000"));
    assert_eq!(wrong, Err(Refusal::CHALLENGE_INCORRECT));
    room.wait(600);
    assert!(room.phones.find(&first).is_some(), "anyone can ask");
    let second = key(room.pair("one", None));
    assert!(room.phones.find(&first).is_none());
    assert!(room.phones.find(&second).is_some());
}

#[test]
fn a_pin_leaves_by_itself_and_belongs_to_one_phone() {
    let mut room = Room::new("alone");
    room.start("one").unwrap();
    let first = room.pin();
    room.wait(60);
    assert_eq!(room.start("two"), Err(Refusal::BLOCKED));
    assert_eq!(room.pin(), first);
    // The same phone may ask again, for example after its app was closed.
    room.start("one").unwrap();
    room.wait(119);
    assert!(room.pin().is_some());
    room.wait(1);
    assert_eq!(room.pin(), None);
    room.start("two").unwrap();
}

#[test]
fn a_phone_can_cancel_only_its_own_attempt() {
    let mut room = Room::new("cancel");
    room.start("one").unwrap();
    let other = room.ask(CANCEL, &json!({"DEVICE_ID": "two", "DEVICE_NAME": "Two"}));
    assert_eq!(other, Err(Refusal::PAIRING_DENIED));
    assert!(room.pin().is_some());
    for _ in 0..2 {
        let own = json!({"DEVICE_ID": "one", "DEVICE_NAME": "One"});
        assert_eq!(room.ask(CANCEL, &own), Ok(None));
        assert_eq!(room.pin(), None);
    }
    let nobody = room.ask(CANCEL, &json!({}));
    assert_eq!(nobody, Err(Refusal::INVALID_PARAMETER));
}

/// A stranger could otherwise try all 9000 PINs, a few with each attempt.
#[test]
fn wrong_pins_count_across_attempts_and_each_pause_is_longer() {
    let mut room = Room::new("guess");
    let wrong = [
        ("one", Refusal::CHALLENGE_INCORRECT),
        ("two", Refusal::CHALLENGE_INCORRECT),
        ("three", Refusal::MAX_CHALLENGES_EXCEEDED),
    ];
    let mut pause = 90;
    for round in 0..8 {
        for (id, why) in wrong {
            assert_eq!(room.pair(id, Some("0000")), Err(why), "round {round}");
            let _ = room.ask(CANCEL, &json!({"DEVICE_ID": id}));
        }
        assert_eq!(room.pin(), None);
        room.wait(pause - 1);
        assert_eq!(room.start("four"), Err(Refusal::BLOCKED), "round {round}");
        room.wait(1);
        pause = 3600.min(pause * 2);
    }
    // Somebody in front of the TV ends that.
    key(room.pair("one", None));
    for (_, why) in wrong {
        assert_eq!(room.pair("two", Some("0000")), Err(why));
    }
    room.wait(90);
    room.start("two").unwrap();
}

/// A wrong answer leaves more time, because somebody is typing.
#[test]
fn a_wrong_pin_can_be_corrected() {
    let mut room = Room::new("correct");
    let item = room.start("one").unwrap().unwrap();
    let pin = room.pin().unwrap();
    room.wait(110);
    let wrong = room.enter("one", &item, "0000");
    assert_eq!(wrong, Err(Refusal::CHALLENGE_INCORRECT));
    room.wait(39);
    key(room.enter("one", &item, &pin));
}

#[test]
fn an_answer_has_to_fit_its_attempt() {
    let mut room = Room::new("fit");
    let mut good = room.start("one").unwrap().unwrap();
    let pin = room.pin().unwrap();
    good["DEVICE_ID"] = "one".into();
    good["RESPONSE_VALUE"] = pin.as_str().into();
    for (field, value, why) in [
        ("DEVICE_ID", json!("two"), Refusal::PAIRING_DENIED),
        ("CHALLENGE_TYPE", json!(2), Refusal::PAIRING_DENIED),
        ("PAIRING_REQ_TOKEN", json!(1), Refusal::PAIRING_DENIED),
        ("PAIRING_REQ_TOKEN", Value::Null, Refusal::INVALID_PARAMETER),
        ("RESPONSE_VALUE", json!([pin]), Refusal::INVALID_PARAMETER),
        ("RESPONSE_VALUE", json!(""), Refusal::INVALID_PARAMETER),
    ] {
        let mut body = good.clone();
        body[field] = value;
        assert_eq!(room.ask(PAIR, &body), Err(why), "{field}");
    }
    // None of these was a guess.
    key(room.ask(PAIR, &good));
}

#[test]
fn names_are_plain_and_short() {
    let mut room = Room::new("names");
    let long = "x".repeat(129);
    for (id, name) in [
        ("", "One"),
        ("one", ""),
        ("one", " "),
        ("one", "a\nb"),
        (&long, "One"),
    ] {
        let body = json!({"DEVICE_ID": id, "DEVICE_NAME": name});
        assert_eq!(room.ask(START, &body), Err(Refusal::INVALID_PARAMETER));
    }
    let nobody = room.ask(START, &json!({"DEVICE_ID": "one"}));
    assert_eq!(nobody, Err(Refusal::INVALID_PARAMETER));
    assert_eq!(room.base.done(), [] as [Value; 0]);
}

/// The base cuts a sentence that is longer than its line.
#[test]
fn a_long_name_leaves_room_for_the_sentence() {
    let mut room = Room::new("long");
    let name = "\u{1f4f1}".repeat(32) + "x";
    let body = json!({"DEVICE_ID": "one", "DEVICE_NAME": name});
    assert_eq!(room.ask(START, &body), Err(Refusal::INVALID_PARAMETER));
    let body = json!({"DEVICE_ID": "one", "DEVICE_NAME": "x".repeat(128)});
    let item = room.ask(START, &body).unwrap().unwrap();
    let pin = room.pin().unwrap();
    key(room.enter("one", &item, &pin));
    let said = room.base.done().pop().unwrap();
    let text = said["text"].as_str().unwrap();
    assert!(
        text.chars().count() <= 80 && text.ends_with(" now."),
        "{text}"
    );
}

#[test]
fn a_full_list_shows_no_pin_to_another_phone() {
    let mut room = Room::new("full");
    for number in 0..MOST {
        room.phones.add(&number.to_string(), "Phone").unwrap();
    }
    let one_more = room.start("one more");
    assert_eq!(one_more, Err(Refusal::TOO_MANY_PAIRED_DEVICES));
    assert_eq!(room.base.done(), [] as [Value; 0]);
    key(room.pair("7", None));
}

/// The phone must not believe that it is paired if the TV forgets that.
#[test]
fn a_phone_that_cannot_be_saved_is_not_paired() {
    let mut room = Room::new("unsaved");
    std::fs::remove_dir_all(room.scratch.path()).unwrap();
    assert_eq!(room.pair("one", None), Err(Refusal::FAILURE));
    assert_eq!((room.phones.list().len(), room.pin()), (0, None));
}

#[test]
fn dismissed_prompts_cannot_replace_a_phone_or_block_another() {
    let mut room = Room::new("dismissed");
    let first = key(room.pair("one", None));
    for key in ["back", "exit", "off", "listen"] {
        let item = room.start("one").unwrap().unwrap();
        let pin = room.pin().unwrap();
        room.base.ask(&json!({"order":"press","key":key})).unwrap();
        if matches!(key, "off" | "listen") {
            assert_eq!(room.start("one"), Err(Refusal::BLOCKED));
            room.base.ask(&json!({"order":"press","key":"on"})).unwrap();
        }
        assert_eq!(room.enter("one", &item, &pin), Err(Refusal::BLOCKED));
        assert_eq!(room.pin(), None);
        assert!(room.phones.find(&first).is_some());
    }
    let stale = room.start("one").unwrap().unwrap();
    let pin = room.pin().unwrap();
    room.base
        .ask(&json!({"order":"press","key":"back"}))
        .unwrap();
    let second = room.start("two").unwrap().unwrap();
    let new_pin = room.pin().unwrap();
    assert_eq!(
        room.enter("one", &stale, &pin),
        Err(Refusal::PAIRING_DENIED)
    );
    key(room.enter("two", &second, &new_pin));
    assert!(room.phones.find(&first).is_some());
}

#[test]
fn an_unanswered_confirmation_or_closed_permission_leaves_no_new_key() {
    let mut room = Room::new("lost-confirmation");
    let item = room.start("one").unwrap().unwrap();
    let pin = room.pin().unwrap();
    room.base.runs = false;
    assert_eq!(room.enter("one", &item, &pin), Err(Refusal::BUSY));
    room.base.runs = true;
    assert_eq!(
        room.enter("one", &item, &pin),
        Err(Refusal::INVALID_PARAMETER)
    );
    let request = json!({"DEVICE_ID":"ai","DEVICE_NAME":"AI","DEVICE_KIND":"assistant"});
    let item = room.ask(START, &request).unwrap().unwrap();
    let pin = room.pin().unwrap();
    room.phones.switch_assistants(false).unwrap();
    assert_eq!(room.enter("ai", &item, &pin), Err(Refusal::BLOCKED));
    assert_eq!(room.pin(), None);
    assert!(room.phones.list().is_empty());
}

/// An older Base ignores the new field. It still checks the screen mark on removal.
struct Earlier(Base);
impl Program for Earlier {
    fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
        let mut line = order.clone();
        line.as_object_mut().unwrap().remove("request");
        self.0.ask(&line)
    }
    fn tell(&mut self, _: &Value) -> Result<(), Failure> {
        unreachable!()
    }
}

#[test]
fn earlier_base_requires_a_visible_prompt_and_the_same_screen() {
    let mut room = Room::new("earlier-prompt");
    let mut base = Earlier(Base::new(""));
    let mut pair = |base: &mut Earlier, cancel: bool| {
        let body = json!({"DEVICE_ID":"a","DEVICE_NAME":"One"});
        let mut item = room
            .pairing
            .start(base, &room.phones, room.now, &body)
            .unwrap();
        item["DEVICE_ID"] = "a".into();
        item["RESPONSE_VALUE"] = base.0.tv.pin().unwrap().into();
        if cancel {
            base.ask(&json!({"order":"press","key":"back"})).unwrap();
        }
        room.pairing.pair(base, &mut room.phones, room.now, &item)
    };
    assert_eq!(pair(&mut base, true), Err(Refusal::BLOCKED));
    assert!(pair(&mut base, false).is_ok());
    assert!(
        base.0
            .done()
            .iter()
            .any(|o| o["order"] == "pin" && o["seen"].is_string())
    );
}

#[test]
fn a_tv_that_looks_switched_off_shows_no_pin() {
    let mut room = Room::new("off");
    room.base.tv = Tv::asleep(Settings::read(""), room.now);
    assert_eq!(room.start("one"), Err(Refusal::BLOCKED));
    assert_eq!((room.pin(), room.pairing.deadline()), (None, None));
    let on = json!({"order": "press", "key": "on"});
    room.base.ask(&on).unwrap();
    key(room.pair("two", None));
}

#[test]
fn without_a_screen_there_is_no_attempt() {
    let mut room = Room::new("silent");
    room.base.runs = false;
    assert_eq!(room.start("one"), Err(Refusal::BUSY));
    assert_eq!(room.pairing.deadline(), None);
    room.base.runs = true;
    key(room.pair("two", None));
}
