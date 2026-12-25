// SPDX-License-Identifier: GPL-2.0-or-later
//! How the elements of the screen come, change and go.
//!
//! An `Element` knows its place and its look. A `Part` holds one while it is visible, and
//! moves it in and out. The small ones also fade. In every picture, `Part::follow` says
//! which areas of the screen look different now. `View` clears them and lets all parts
//! draw there with `Part::draw`, so parts may lie over each other.
//!
//! While an element comes or goes, a `Print` of it takes the place of drawing it, so it does
//! not matter how much there is to draw. `Change` keeps the canvas of a print for the next
//! one, because the kernel takes long to give new memory.
use crate::area::Area;
use crate::canvas::Canvas;
use crate::motion::Glide;
use crate::raster::BLOCK;
use std::time::{Duration, Instant};

/// How long an element takes to appear and to disappear.
pub const FADE: Duration = Duration::from_millis(180);

/// What happens in one picture to all parts together.
pub struct Change<'a> {
    /// The last picture, and where the parts are in it.
    pub screen: &'a Canvas,
    pub places: Vec<Area>,
    /// The areas of the screen that look different.
    pub areas: Vec<Area>,
    /// The canvases that no part needs now.
    pub spare: Vec<Canvas>,
}

impl Change<'_> {
    /// Whether no more than one part was in an area.
    fn is_single(&self, area: Area) -> bool {
        let there = |place: &&Area| !place.common(area).is_empty();
        self.places.iter().filter(there).count() <= 1
    }
}

/// What an element needs after a step in time.
#[derive(Default)]
pub struct Step {
    /// The areas of the screen that look different now, also those that it has left.
    pub again: Vec<Area>,
    /// When it moves on by itself.
    pub next: Option<Instant>,
}

pub trait Element {
    /// What the element shows.
    type State;
    /// Whether it fades while it comes and goes. One that does not has to begin its way
    /// outside of the screen. Then most of its pixels stay the same on the way, which
    /// makes a large panel much faster.
    const FADES: bool = true;

    fn new(state: &Self::State, now: Instant) -> Self;

    /// Move on to this time, with a new state or, while the element goes, without one.
    fn follow(&mut self, state: Option<&Self::State>, now: Instant) -> Step;

    /// Everything that `draw` may change on the screen.
    fn area(&self) -> Area;

    /// How far to the right and down of its place it begins and ends, in pixels.
    fn way(&self) -> (i32, i32);

    /// Draw the element at its place.
    fn draw(&self, canvas: &mut Canvas);
}

/// The picture of an element on its way, as far as it has been on the screen.
struct Print {
    canvas: Canvas,
    /// The place of the element, and the area of the canvas around it.
    place: Area,
    around: Area,
    /// The part that is drawn already.
    drawn: Area,
}

/// The smallest area of whole blocks around another one. Everything in a print has such a
/// size. So what is flat stays flat although it is drawn in several parts, and if the
/// element only moves up or down, it is flat on the screen too.
fn blocks(area: Area) -> Area {
    let step = BLOCK as i32;
    let x = area.x.div_euclid(step) * step;
    let right = (area.right() + step - 1).div_euclid(step) * step;
    Area::new(x, area.y, right - x, area.height)
}

impl Print {
    fn new(place: Area, old: Option<Canvas>) -> Self {
        let around = blocks(place);
        Self {
            canvas: Canvas::from_old(old, around),
            place,
            around,
            drawn: Area::default(),
        }
    }

    /// Take the element from the screen, where it is alone at its place.
    fn take(&mut self, screen: &Canvas) {
        self.canvas.lay(-self.around.x, -self.around.y, screen, 1.0);
        self.drawn = self.around;
    }

    /// Draw what is still missing in an area.
    fn add(&mut self, element: &impl Element, area: Area) {
        if area.is_empty() {
            return;
        }
        let area = self.drawn.around(blocks(area));
        for part in area.without(self.drawn) {
            self.canvas.moved(-self.around.x, -self.around.y, |canvas| {
                canvas.within(part, |canvas| element.draw(canvas));
            });
        }
        self.drawn = area;
    }
}

/// An element while it is visible.
pub struct Part<T> {
    element: Option<T>,
    presence: Glide,
    /// Where the element is now, and how present it is there, 0 to 1.
    now: (Area, f32),
    /// While the element comes or goes.
    print: Option<Print>,
}

impl<T> Default for Part<T> {
    fn default() -> Self {
        Self {
            element: None,
            presence: Glide::new(0.0, FADE),
            now: (Area::default(), 0.0),
            print: None,
        }
    }
}

impl<T: Element> Part<T> {
    pub fn is_visible(&self) -> bool {
        self.element.is_some()
    }

    /// Where the element is now. Without one, this is empty.
    pub fn place(&self) -> Area {
        self.now.0
    }

    /// Go on to this time. Without a state the element disappears. What looks different
    /// now is added to `change`. Returns when the next picture is due.
    pub fn follow(
        &mut self,
        state: Option<&T::State>,
        now: Instant,
        change: &mut Change,
    ) -> Option<Instant> {
        if let (None, Some(state)) = (&self.element, state) {
            self.element = Some(T::new(state, now));
        }
        let element = self.element.as_mut()?;
        let step = element.follow(state, now);
        let target = if state.is_some() { 1.0 } else { 0.0 };
        let presence = self.presence.toward(target, now);
        let place = element.area();
        let away = |way: i32| ((1.0 - presence) * way as f32) as i32;
        let area = place.moved(away(element.way().0), away(element.way().1));
        let (before, was) = std::mem::replace(&mut self.now, (area, presence));
        let is_new = !step.again.is_empty();
        let rests = (was, presence) == (1.0, 1.0);
        if is_new || rests {
            change.spare.extend(self.print.take().map(|old| old.canvas));
        }
        if !rests {
            let print = self.print.get_or_insert_with(|| {
                let mut print = Print::new(place, change.spare.pop());
                if was == 1.0 && !is_new && change.is_single(print.around) {
                    print.take(change.screen);
                }
                print
            });
            let seen = area.common(Area::SCREEN);
            print.add(element, seen.moved(place.x - area.x, place.y - area.y));
        }
        // Near the end of the way, one step can be less than a pixel.
        let moved = area != before || (T::FADES || presence == 1.0) && presence != was;
        if rests {
            change.areas.extend(step.again);
        } else if moved || is_new {
            change.areas.push(before.around(area));
        }
        if self.presence.moves(now) {
            return Some(now);
        }
        if state.is_none() {
            change.spare.extend(self.print.take().map(|old| old.canvas));
            *self = Self::default();
            return None;
        }
        step.next
    }

    /// Draw the element as it is now over what is on the canvas.
    pub fn draw(&self, canvas: &mut Canvas) {
        let (area, presence) = self.now;
        if canvas.visible(area).is_empty() {
            return;
        }
        match (&self.print, &self.element) {
            (Some(print), _) => {
                let presence = if T::FADES { presence } else { 1.0 };
                let left = print.place.x - print.around.x;
                canvas.lay(area.x - left, area.y, &print.canvas, presence);
            }
            (None, Some(element)) => element.draw(canvas),
            (None, None) => {}
        }
    }
}
