// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules of `tabs` with engines that only note what is asked of them. Nothing here
//! starts a program. The time is a number that the test moves on.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct State {
    page: &'static str,
    expanded: bool,
    needs: bool,
    trims: bool,
    ended: bool,
    stopping: bool,
    /// Its processes take their time.
    lingers: bool,
    gone: Gone,
}

struct Fake(Rc<RefCell<State>>);

impl Run for Fake {
    fn expanded(&self) -> bool {
        self.0.borrow().expanded
    }
    fn needs_memory(&self) -> bool {
        self.0.borrow().needs
    }
    fn balance(&mut self) -> Result<bool> {
        Ok(std::mem::take(&mut self.0.borrow_mut().trims))
    }
    fn ended(&mut self) -> Result<bool> {
        Ok(self.0.borrow().ended)
    }
    fn begin_stop(&mut self) {
        self.0.borrow_mut().stopping = true;
    }
    fn finish(&mut self) -> Result<Option<Gone>> {
        let state = self.0.borrow();
        assert!(state.stopping, "asked to finish without a stop");
        Ok((!state.lingers).then_some(state.gone))
    }
}

struct Desk {
    engines: Rc<RefCell<Vec<Rc<RefCell<State>>>>>,
    /// What the next starts answer instead of an engine.
    refusals: Rc<RefCell<VecDeque<ErrorKind>>>,
    visible: Rc<RefCell<Option<Instant>>>,
}

impl Start for Desk {
    type Engine = Fake;
    fn start(&mut self, page: &'static str) -> Result<(Fake, OwnedFd)> {
        if let Some(kind) = self.refusals.borrow_mut().pop_front() {
            return Err(kind.into());
        }
        let running = |s: &&Rc<RefCell<State>>| Rc::strong_count(s) > 1;
        let count = self.engines.borrow().iter().filter(running).count();
        assert!(count < LIVE, "a third engine");
        let state = Rc::new(RefCell::new(State {
            page,
            ..State::default()
        }));
        self.engines.borrow_mut().push(state.clone());
        Ok((Fake(state), std::fs::File::open("/dev/null")?.into()))
    }
    fn visible_since(&self) -> Option<Instant> {
        *self.visible.borrow()
    }
}

struct Window {
    tabs: Tabs<Desk>,
    engines: Rc<RefCell<Vec<Rc<RefCell<State>>>>>,
    refusals: Rc<RefCell<VecDeque<ErrorKind>>>,
    visible: Rc<RefCell<Option<Instant>>>,
    now: Instant,
}

impl Window {
    fn new() -> Self {
        let now = Instant::now();
        let (engines, refusals) = (Rc::default(), Rc::default());
        let visible = Rc::new(RefCell::new(Some(now)));
        let tabs = Tabs::new(Desk {
            engines: Rc::clone(&engines),
            refusals: Rc::clone(&refusals),
            visible: visible.clone(),
        });
        Self {
            tabs,
            engines,
            refusals,
            visible,
            now,
        }
    }

    fn ask(&mut self, id: usize, turn: u8, act: Act) {
        self.tabs.request(Request::Tab(id, turn, act), self.now);
    }

    /// Some steps of 10 ms, and what the window hears, as "slot turn words".
    fn hear(&mut self) -> Vec<String> {
        let mut heard = Vec::new();
        for _ in 0..5 {
            self.now += HURRY;
            self.tabs.step(self.now);
            for Reply { slot, turn, notice } in self.tabs.replies() {
                let word = match notice {
                    Notice::Live(_) => "live".to_owned(),
                    other => format!("{other:?}").to_lowercase(),
                };
                heard.push(format!("{slot} {turn} {word}"));
            }
        }
        heard
    }

    fn open(&mut self, id: usize, turn: u8) -> Vec<String> {
        self.ask(id, turn, Act::Open("medium"));
        self.hear()
    }

    /// Changes the engine that was started as number `i`.
    fn set(&self, i: usize, change: impl FnOnce(&mut State)) {
        change(&mut self.engines.borrow()[i].borrow_mut());
    }

    fn end(&self, i: usize, code: i32) {
        self.set(i, |engine| {
            engine.ended = true;
            engine.gone.code = Some(code);
        });
    }

    fn wait(&mut self, seconds: u64) -> Vec<String> {
        self.now += Duration::from_secs(seconds);
        self.hear()
    }
}

#[test]
fn a_page_opens_and_closes_and_leaves_nothing() {
    let mut w = Window::new();
    assert!(w.tabs.is_empty() && w.tabs.due(w.now).is_none());
    assert_eq!(w.open(0, 1), ["0 1 live"]);
    w.set(0, |engine| assert_eq!(engine.page, "medium"));
    assert_eq!(w.tabs.due(w.now), Some(w.now + WATCH));
    w.ask(0, 1, Act::Close);
    assert!(w.hear().is_empty(), "the window asked for it");
    assert!(w.tabs.is_empty() && w.tabs.due(w.now).is_none());
}

#[test]
fn a_third_page_puts_the_one_in_the_background_to_sleep() {
    let mut w = Window::new();
    assert_eq!(w.open(0, 1), ["0 1 live"]);
    assert_eq!(w.open(1, 1), ["1 1 live"]);
    assert_eq!(w.open(2, 1), ["0 1 sleep", "2 1 live"]);
    w.ask(1, 1, Act::Show);
    assert_eq!(w.open(0, 2), ["2 1 sleep", "0 2 live"]);
}

#[test]
fn the_next_page_waits_until_the_last_one_is_gone() {
    let mut w = Window::new();
    w.open(0, 1);
    w.set(0, |engine| engine.lingers = true);
    assert!(w.open(0, 2).is_empty());
    assert_eq!(w.tabs.due(w.now), Some(w.now + HURRY));
    // Only the last of several wishes for one tab counts.
    assert!(w.open(0, 3).is_empty());
    w.set(0, |engine| engine.lingers = false);
    assert_eq!(w.hear(), ["0 3 live"]);
}

#[test]
fn an_engine_that_never_ends_costs_one_page_and_a_pause_costs_none() {
    let mut w = Window::new();
    w.open(0, 1);
    w.set(0, |engine| engine.lingers = true);
    w.open(0, 2);
    *w.visible.borrow_mut() = None;
    assert!(w.wait(60).is_empty());
    *w.visible.borrow_mut() = Some(w.now);
    assert!(w.wait(4).is_empty());
    assert_eq!(w.wait(1), ["0 2 dead"]);
    // The other place is free.
    assert_eq!(w.open(1, 1), ["1 1 live"]);
}

#[test]
fn a_page_that_has_grown_sleeps_before_a_second_one_starts() {
    let mut w = Window::new();
    w.open(0, 1);
    w.set(0, |engine| engine.expanded = true);
    assert_eq!(w.open(1, 1), ["0 1 sleep", "1 1 live"]);
}

#[test]
fn a_new_page_may_take_the_memory_of_one_other() {
    let mut w = Window::new();
    let short = |w: &Window, times| {
        w.refusals
            .borrow_mut()
            .extend(vec![ErrorKind::OutOfMemory; times]);
    };
    short(&w, 1);
    assert_eq!(w.open(0, 1), ["0 1 full"]);
    assert_eq!(w.open(0, 2), ["0 2 live"]);
    short(&w, 1);
    assert_eq!(w.open(1, 1), ["0 2 sleep", "1 1 live"]);
    short(&w, 2);
    assert_eq!(w.open(0, 3), ["1 1 sleep", "0 3 full"]);
    // Another error says nothing about memory.
    w.refusals.borrow_mut().push_back(ErrorKind::NotFound);
    assert_eq!(w.open(0, 4), ["0 4 dead"]);
}

#[test]
fn a_lost_network_earns_one_more_try_of_the_same_page() {
    let mut w = Window::new();
    w.open(0, 1);
    w.end(0, NET_LOST);
    assert_eq!(w.hear(), ["0 1 netlost"]);
    w.ask(0, 1, Act::Again(true));
    assert_eq!(w.hear(), ["0 1 live"]);
    w.end(1, NET_LOST);
    assert_eq!(w.hear(), ["0 1 dead"]);
    // Nothing is on offer any more.
    w.ask(0, 1, Act::Again(true));
    assert!(w.hear().is_empty());

    w.open(0, 2);
    w.end(2, NET_LOST);
    w.hear();
    w.ask(0, 2, Act::Again(false));
    assert_eq!(w.hear(), ["0 2 dead"]);
}

#[test]
fn another_try_never_costs_a_tab_its_page() {
    let mut w = Window::new();
    w.open(0, 1);
    w.end(0, NET_LOST);
    w.hear();
    w.open(1, 1);
    w.open(2, 1);
    w.ask(0, 1, Act::Again(true));
    assert_eq!(w.hear(), ["0 1 dead"]);
    assert_eq!(w.tabs.live(), [1, 2]);
}

#[test]
fn each_end_has_its_own_word_and_memory_counts_most() {
    let mut w = Window::new();
    for (turn, code, word) in [
        (1, BAD_CERTIFICATE, "certificate"),
        (2, 83, "dead"),
        (3, 0, "dead"),
    ] {
        w.open(0, turn);
        w.end(usize::from(turn) - 1, code);
        assert_eq!(w.hear(), [format!("0 {turn} {word}")]);
    }
    w.open(0, 4);
    w.set(3, |engine| engine.gone.pressure = true);
    w.end(3, NET_LOST);
    assert_eq!(w.hear(), ["0 4 full"]);
}

#[test]
fn what_crossed_with_a_reply_does_nothing() {
    let mut w = Window::new();
    w.open(0, 1);
    for (turn, act) in [
        (0, Act::Close),
        (2, Act::Stop),
        (1, Act::Open("desk")),
        (3, Act::Open("desk")),
    ] {
        w.ask(0, turn, act);
    }
    w.ask(1, 0, Act::Close);
    assert!(w.hear().is_empty());
    assert_eq!(w.tabs.live(), [0]);
    w.tabs.tabs[0].turn = u8::MAX;
    assert_eq!(w.open(0, 0), ["0 0 live"]);
}

#[test]
fn the_visible_page_gets_memory_from_the_others_first() {
    let mut w = Window::new();
    w.open(2, 1);
    w.end(0, NET_LOST);
    assert_eq!(w.hear(), ["2 1 netlost"]);
    w.open(0, 1);
    w.open(1, 1);
    w.set(1, |engine| engine.lingers = true);
    w.set(2, |engine| (engine.needs, engine.trims) = (true, true));
    assert!(
        w.hear().is_empty(),
        "the other one has not given it back yet"
    );
    w.set(1, |engine| engine.lingers = false);
    assert_eq!(w.hear(), ["0 1 sleep", "1 1 trim"]);
    w.set(2, |engine| engine.needs = false);
    // The offer to the third tab is still there.
    w.ask(2, 1, Act::Again(true));
    assert_eq!(w.hear(), ["2 1 live"]);
}

#[test]
fn the_window_has_two_seconds_on_screen_for_its_own_picture() {
    let mut w = Window::new();
    let watch = |w: &mut Window, turn, on| w.tabs.request(Request::Frame(turn, on), w.now);
    watch(&mut w, 7, true);
    assert_eq!(w.tabs.due(w.now), Some(w.now + FRAME));
    assert!(w.wait(1).is_empty());
    watch(&mut w, 6, false);
    // A pause starts the time again.
    *w.visible.borrow_mut() = None;
    assert!(w.wait(9).is_empty() && w.tabs.due(w.now).is_none());
    *w.visible.borrow_mut() = Some(w.now);
    assert!(w.wait(1).is_empty());
    assert_eq!(w.wait(1), ["255 7 frametimeout"]);
    assert!(w.wait(9).is_empty());
    watch(&mut w, 8, true);
    watch(&mut w, 8, false);
    assert!(w.wait(9).is_empty());
}

#[test]
fn a_lost_window_ends_everything() {
    let mut w = Window::new();
    w.open(0, 1);
    w.open(1, 1);
    w.set(0, |engine| engine.lingers = true);
    w.ask(2, 1, Act::Open("desk"));
    w.tabs.end_all();
    assert!(w.hear().is_empty() && !w.tabs.is_empty());
    w.set(0, |engine| engine.lingers = false);
    assert!(w.hear().is_empty() && w.tabs.is_empty());
    assert_eq!(w.engines.borrow().len(), 2);
}
