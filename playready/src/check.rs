// SPDX-License-Identifier: GPL-2.0-or-later
//! The usual licence calls as far as a TV without an account can take them, for `playready check`:
//! set the header of a film that does not exist, ask for its key's name and have the library write
//! the question for a licence. They go through `Licences::answer`, the way that a player's calls go.
//!
//! The header and the name of its key are made up here. No question for a licence leaves this
//! process: it names this TV, so it is neither printed nor kept, and nothing is asked of a service.
//! Each line has the step, the library's number and lengths, nothing else.
use crate::licence::Licences;
use crate::wire::{self, Reader, Writer, ask};

/// The key that no service has: these letters, as the 16 bytes of its name.
const KEY: &str = "THVtbyBjaGVjayBrZXkhIQ==";
/// The number of the property that is the header of a film.
const HEADER: u32 = 7;
/// The address of a service in the header. The library wants one before it writes a question and only
/// hands it back. Nothing is sent there, and `.invalid` can never be a place.
const SERVICE: &str = "https://licence.invalid/";
/// Room for that address.
const ADDRESS: u32 = 1024;

/// A PlayReady object with one record, the header, as the licence scheme describes both.
fn header() -> Vec<u8> {
    let text = format!(
        "<WRMHEADER xmlns=\"http://schemas.microsoft.com/DRM/2007/03/PlayReadyHeader\" \
         version=\"4.0.0.0\"><DATA><PROTECTINFO><KEYLEN>16</KEYLEN><ALGID>AESCTR</ALGID>\
         </PROTECTINFO><KID>{KEY}</KID><LA_URL>{SERVICE}</LA_URL></DATA>\
         </WRMHEADER>"
    );
    let record: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    // The object's length and number of records, then the record's kind and length.
    let mut object = (record.len() as u32 + 10).to_le_bytes().to_vec();
    for word in [1, 1, record.len() as u16] {
        object.extend(word.to_le_bytes());
    }
    object.extend(record);
    object
}

pub(crate) fn run(licences: &mut Licences, say: &dyn Fn(&str)) {
    let step = |name: &str, answer: &[u8], lengths: &dyn Fn(&mut Reader) -> String| {
        let mut answer = Reader(answer);
        let result = answer.word().unwrap_or(wire::FAILED as u32);
        say(&format!("check: {name}: {result:#010x}{}", lengths(&mut answer)));
    };
    let nothing = |_: &mut Reader| String::new();
    let question = Writer::new(ask::REINITIALIZE).done();
    step("start again", &licences.answer(&question), &nothing);
    let header = header();
    let question = Writer::new(ask::PROPERTY).word(HEADER).field(&header).done();
    let length = |_: &mut Reader| format!(", length {}", header.len());
    step("header", &licences.answer(&question), &length);
    let question = Writer::new(ask::HEADER_KEY).done();
    let length = |answer: &mut Reader| format!(", length {}", answer.field().map_or(0, <[u8]>::len));
    step("key's name", &licences.answer(&question), &length);
    let right: Vec<u8> = "Play".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let question = Writer::new(ask::USUAL_CHALLENGE).word(1).field(&right);
    let question = question.word(ADDRESS).word((wire::LONGEST / 4) as u32).done();
    let lengths = |answer: &mut Reader| {
        let [address, question] = [answer.word(), answer.word()].map(Option::unwrap_or_default);
        format!(", lengths {address} and {question}")
    };
    step("question for a licence", &licences.answer(&question), &lengths);
}
