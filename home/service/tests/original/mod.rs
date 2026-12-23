// SPDX-License-Identifier: GPL-2.0-or-later
//! Writes a list of paired phones the way the original manager does.
//!
//! The order of the instructions is the one of Python 2's faster pickle module for
//! format 2 and a class without a base. It was compared with the file of a real TV by
//! its instructions and lengths alone. All names and keys here are made up.
#![allow(dead_code)]

/// Grows by one instruction after the other.
pub struct Pickle {
    pub data: Vec<u8>,
    kept: u8,
    class: Option<u8>,
}

impl Pickle {
    pub fn new() -> Self {
        Self {
            data: vec![0x80, 2],
            kept: 0,
            class: None,
        }
    }

    pub fn add(&mut self, data: &[u8]) -> &mut Self {
        self.data.extend(data);
        self
    }

    /// Keep what has just been made, like the original does with everything.
    pub fn keep(&mut self) -> &mut Self {
        let at = self.kept;
        self.kept += 1;
        self.add(&[b'q', at])
    }

    /// A text as Python 2 has it from a phone's request, or a name in its own code.
    pub fn text(&mut self, text: &str) -> &mut Self {
        if text.is_ascii() {
            self.add(&[b'U', text.len() as u8])
        } else {
            self.add(b"X").add(&(text.len() as u32).to_le_bytes())
        };
        self.add(text.as_bytes()).keep()
    }

    /// One phone. Without a key, it has asked for a PIN and not entered it.
    pub fn phone(&mut self, id: &str, name: &str, key: Option<&str>) -> &mut Self {
        self.text(id).add(b"(");
        match self.class {
            Some(at) => self.add(&[b'h', at]),
            None => {
                self.class = Some(self.kept);
                self.add(b"cREST.PairedDevice\nPairedDevice\n").keep()
            }
        };
        self.add(b"o").keep().add(b"}").keep().add(b"(");
        self.text("allEvents").add(&[0x89]);
        self.text("name").text(name);
        self.text("pin");
        match key {
            Some(_) => self.add(b"N"),
            None => self.text("4711"),
        };
        self.text("authToken");
        match key {
            Some(key) => self.text(key),
            None => self.add(b"N"),
        };
        self.text("myEvents").add(b"]").keep();
        self.text("numberOfChallenges").add(b"K\x00");
        self.text("pairingReqToken")
            .add(b"J")
            .add(&123_456_u32.to_le_bytes());
        self.text("version").add(b"K\x02");
        self.text("id").text(id);
        self.add(b"ub")
    }
}

/// The whole file. The original writes a single phone in a slightly shorter way.
pub fn list(phones: &[(&str, &str, Option<&str>)]) -> Vec<u8> {
    let mut pickle = Pickle::new();
    pickle.add(b"}").keep();
    if phones.len() > 1 {
        pickle.add(b"(");
    }
    for (id, name, key) in phones {
        pickle.phone(id, name, *key);
    }
    match phones.len() {
        0 => {}
        1 => drop(pickle.add(b"s")),
        _ => drop(pickle.add(b"u")),
    }
    pickle.add(b".").data.clone()
}
