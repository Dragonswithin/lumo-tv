// SPDX-License-Identifier: GPL-2.0-or-later
//! First pairing on an unconfigured Lumo TV. The rear buttons are local
//! inputs, never handset key codes. A completed setup no longer owns them.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Wifi,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    VolumeUp,
    VolumeDown,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Choose,
    Connect,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Setup {
    step: Step,
    choice: Link,
    revision: u64,
    ready: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            step: Step::Choose,
            choice: Link::Wifi,
            revision: 1,
            ready: false,
        }
    }
}

impl Setup {
    /// The service verified an existing transport-bound owner before
    /// opening any enrollment window. No in-progress challenge survives.
    pub fn paired(link: Link) -> Self {
        Self {
            choice: link,
            step: Step::Complete,
            ..Self::default()
        }
    }

    pub fn step(self) -> Step {
        self.step
    }
    pub fn choice(self) -> Link {
        self.choice
    }
    pub fn revision(self) -> u64 {
        self.revision
    }

    /// Only the display can acknowledge a frame. The phone cannot open
    /// the enrollment window or acknowledge a choice on the owner's behalf.
    pub fn presented(&mut self, revision: u64) -> bool {
        if revision != self.revision || self.ready || self.step == Step::Complete {
            return false;
        }
        self.ready = true;
        true
    }

    pub fn selected(self) -> Option<Link> {
        (self.step == Step::Connect && self.ready).then_some(self.choice)
    }

    fn change(&mut self, step: Step) {
        self.step = step;
        self.revision += 1;
        self.ready = false;
    }

    /// A true return requests a new frame. Close any outstanding challenge
    /// whenever the selected link disappears, even if it is later reselected.
    pub fn press(&mut self, button: Button) -> bool {
        if self.step == Step::Complete {
            return false;
        }
        match button {
            Button::VolumeUp | Button::VolumeDown => {
                self.choice = match self.choice {
                    Link::Wifi => Link::Bluetooth,
                    Link::Bluetooth => Link::Wifi,
                };
                self.change(Step::Choose);
            }
            Button::Input if self.ready && self.step == Step::Choose => {
                self.change(Step::Connect);
            }
            _ => return false,
        }
        true
    }

    /// Invoke only when pairing on the selected link has actually completed.
    pub fn finish(&mut self, link: Link) -> bool {
        if self.selected() != Some(link) {
            return false;
        }
        self.change(Step::Complete);
        true
    }
}
