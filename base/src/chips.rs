// SPDX-License-Identifier: GPL-2.0-or-later
//! The two chips that the picture passes through, and how to tell them something.
//!
//! The picture processor takes calls and the frame converter takes messages. A step that
//! one of them refuses is reported and left out, because a TV with a fault in one step
//! is better than one without a picture. Whoever cannot live with that gets to know it.
//!
//! After the TV was switched on, the processor is ready first. The converter is busy with its
//! own start for up to five seconds and must not hear anything in this time but the greetings
//! of `pulse`. So `Chips` keeps the messages until `converter_listens`, and the processor
//! can begin. Nobody can ask the converter before that.
use crate::chip::{Call, Chip};
use crate::converter::Converter;
use crate::note;
use std::cell::RefCell;
use std::sync::Arc;

/// One thing to tell a chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A function of the picture processor with its values.
    Call(Call, Vec<u32>),
    /// A message to the converter with its data.
    Tell(u16, Vec<u8>),
}

/// The connection to both chips.
pub struct Chips {
    pub chip: Arc<Chip>,
    pub converter: Arc<Converter>,
    /// What the converter has missed so far, `None` once it listens.
    missed: RefCell<Option<Vec<Step>>>,
}

impl Chips {
    /// The connection while the converter may still be busy with its start.
    pub fn new(chip: Arc<Chip>, converter: Arc<Converter>) -> Self {
        let missed = RefCell::new(Some(Vec::new()));
        Self {
            chip,
            converter,
            missed,
        }
    }

    /// The start of the converter is over, and it hears every message from now on. The answer
    /// is what it has missed. It belongs after what the converter must hear first.
    pub fn converter_listens(&self) -> Vec<Step> {
        self.missed.take().unwrap_or_default()
    }

    /// Take all these steps. Returns whether none of them got lost.
    pub fn run(&self, steps: &[Step]) -> bool {
        let mut all = true;
        for step in steps {
            all &= match step {
                Step::Call(function, values) => self.call(*function, values),
                Step::Tell(message, data) => self.tell(*message, data),
            };
        }
        all
    }

    pub fn call(&self, function: Call, values: &[u32]) -> bool {
        let done = self.chip.call(function, values);
        if let Err(error) = &done {
            note!("picture: {function:x?} {values:x?}: {error}");
        }
        done.is_ok()
    }

    pub fn tell(&self, message: u16, data: &[u8]) -> bool {
        if let Some(missed) = &mut *self.missed.borrow_mut() {
            missed.push(Step::Tell(message, data.to_vec()));
            return true;
        }
        let done = self.converter.tell(message, data);
        if let Err(error) = &done {
            note!("picture: message {message:04x} {data:02x?}: {error}");
        }
        done.is_ok()
    }
}
