// SPDX-License-Identifier: GPL-2.0-or-later
//! What the device on HDMI-5 says about its colors.
//!
//! The converter answers two questions about that: in which form the colors come, and which colors
//! the values stand for. Its answer about the signal, see `signal`, has neither. For HDMI-1 to
//! HDMI-4, the picture processor takes care of both by itself.
//!
//! By its program, the converter only looks at this when a signal begins. So its answers stay the
//! same if a device says something else later without a break.
//!
//! `Picture::describe_colors` asks once for each picture and writes the answers into the log. A number
//! without a known meaning stays a number there.
use std::fmt::{Display, Formatter, Result};

/// The two answers, in the converter's own numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SocketColors {
    form: u32,
    set: u32,
}

impl SocketColors {
    /// From the answers about the form and the set of the colors. Each has four bytes.
    pub fn from_converter(form: &[u8], set: &[u8]) -> Option<Self> {
        let number = |answer: &[u8]| Some(u32::from_le_bytes(answer.try_into().ok()?));
        Some(Self {
            form: number(form)?,
            set: number(set)?,
        })
    }
}

impl Display for SocketColors {
    fn fmt(&self, f: &mut Formatter) -> Result {
        match self.form {
            1 => write!(f, "RGB"),
            4 => write!(f, "4:4:4"),
            7 => write!(f, "4:2:2"),
            10 => write!(f, "4:2:0"),
            form => write!(f, "form {form}"),
        }?;
        match self.set {
            0 => write!(f, " with the colors of BT.601"),
            1 => write!(f, " with the colors of BT.709"),
            2 => write!(f, " with the colors of BT.2020"),
            set => write!(f, " with color set {set}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_has_the_names_that_people_know() {
        let name = |form: u32, set: u32| {
            let answers = [form.to_le_bytes(), set.to_le_bytes()];
            SocketColors::from_converter(&answers[0], &answers[1]).map(|colors| colors.to_string())
        };
        let known = "RGB with the colors of BT.709";
        assert_eq!(name(1, 1).as_deref(), Some(known));
        let wide = "4:2:2 with the colors of BT.2020";
        assert_eq!(name(7, 2).as_deref(), Some(wide));
        // The converter has a number for what it does not know, too.
        assert_eq!(name(12, 4).as_deref(), Some("form 12 with color set 4"));
    }

    #[test]
    fn an_answer_of_another_length_says_nothing() {
        assert_eq!(SocketColors::from_converter(&[1, 0, 0, 0], &[]), None);
        assert_eq!(SocketColors::from_converter(&[1], &[1, 0, 0, 0]), None);
    }
}
