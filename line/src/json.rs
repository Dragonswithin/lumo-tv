// SPDX-License-Identifier: GPL-2.0-or-later
//! The small part of JSON that the programs need: they write any value into one line, and
//! they read one flat object, whose values are texts, whole numbers or yes and no.
//!
//! Some names can be any bytes, like the one of a radio network, but JSON only knows text.
//! `show_name` and `read_name` give every name a text and find the bytes again.
use std::fmt::{Display, Formatter, Result, Write as _};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Nothing,
    Flag(bool),
    Number(i64),
    Text(String),
    List(Vec<Value>),
    Object(Vec<(&'static str, Value)>),
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Flag(value)
    }
}
impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Number(value)
    }
}
impl From<Vec<Value>> for Value {
    fn from(values: Vec<Value>) -> Self {
        Self::List(values)
    }
}
impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Nothing, Into::into)
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut Formatter) -> Result {
        let mut list =
            |ends: [char; 2], count: usize, one: &dyn Fn(usize, &mut Formatter) -> Result| {
                f.write_char(ends[0])?;
                for i in 0..count {
                    if i > 0 {
                        f.write_char(',')?;
                    }
                    one(i, f)?;
                }
                f.write_char(ends[1])
            };
        match self {
            Self::Nothing => f.write_str("null"),
            Self::Flag(value) => write!(f, "{value}"),
            Self::Number(value) => write!(f, "{value}"),
            Self::Text(text) => quote(text, f),
            Self::List(values) => {
                list(['[', ']'], values.len(), &|i, f| write!(f, "{}", values[i]))
            }
            Self::Object(fields) => list(['{', '}'], fields.len(), &|i, f| {
                quote(fields[i].0, f)?;
                write!(f, ":{}", fields[i].1)
            }),
        }
    }
}

fn quote(text: &str, f: &mut Formatter) -> Result {
    f.write_char('"')?;
    for c in text.chars() {
        match c {
            '"' | '\\' => write!(f, "\\{c}")?,
            '\0'..' ' | '\u{7f}' => write!(f, "\\u{:04x}", c as u32)?,
            _ => f.write_char(c)?,
        }
    }
    f.write_char('"')
}

/// The fields of one flat object. `None` if the line is anything else.
pub fn read(line: &str) -> Option<Vec<(String, Value)>> {
    let mut rest = Reader(line.trim());
    let mut fields = Vec::new();
    rest.expect('{')?;
    if rest.expect('}').is_none() {
        loop {
            let name = rest.text()?;
            rest.expect(':')?;
            fields.push((name, rest.value()?));
            if rest.expect(',').is_none() {
                rest.expect('}')?;
                break;
            }
        }
    }
    rest.0.is_empty().then_some(fields)
}

struct Reader<'a>(&'a str);

impl Reader<'_> {
    /// Go over a sign and the space around it.
    fn expect(&mut self, sign: char) -> Option<()> {
        self.0 = self.0.trim_start().strip_prefix(sign)?.trim_start();
        Some(())
    }

    fn value(&mut self) -> Option<Value> {
        if self.0.starts_with('"') {
            return self.text().map(Value::Text);
        }
        let end = self.0.find([',', '}'])?;
        let (word, rest) = self.0.split_at(end);
        self.0 = rest;
        match word.trim_end() {
            "null" => Some(Value::Nothing),
            "true" => Some(Value::Flag(true)),
            "false" => Some(Value::Flag(false)),
            number => number.parse().ok().map(Value::Number),
        }
    }

    fn text(&mut self) -> Option<String> {
        let mut text = String::new();
        let mut signs = self.0.strip_prefix('"')?.chars();
        loop {
            match signs.next()? {
                '"' => break,
                '\\' => text.push(match signs.next()? {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'u' => {
                        let first = unit(&mut signs)?;
                        // Signs outside the first plane are written as two units.
                        let code = if (0xd800..0xdc00).contains(&first) {
                            let second = (signs.next()? == '\\' && signs.next()? == 'u')
                                .then(|| unit(&mut signs))??;
                            let second = (0xdc00..0xe000).contains(&second).then_some(second)?;
                            0x1_0000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                        } else {
                            first
                        };
                        char::from_u32(code)?
                    }
                    sign @ ('"' | '\\' | '/') => sign,
                    _ => return None,
                }),
                sign if sign >= ' ' => text.push(sign),
                _ => return None,
            }
        }
        self.0 = signs.as_str();
        Some(text)
    }
}

fn unit(signs: &mut std::str::Chars) -> Option<u32> {
    (0..4).try_fold(0, |unit, _| Some(unit << 4 | signs.next()?.to_digit(16)?))
}

const HEX: &str = "hex:";

/// It has its whole length from the start. A text that grows leaves its beginning behind in
/// memory, and this one can be secret.
pub fn hex(bytes: &[u8]) -> String {
    let text = String::with_capacity(2 * bytes.len());
    bytes.iter().fold(text, |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub fn read_hex(text: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let digit = |sign: u8| char::from(sign).to_digit(16);
    let byte = |pair: &[u8; 2]| Some((digit(pair[0])? << 4 | digit(pair[1])?) as u8);
    let bytes: Option<_> = pairs.iter().map(byte).collect();
    bytes.filter(|_| rest.is_empty())
}

/// The text for a name. Names that are no clean text become `hex:` and their bytes.
pub fn show_name(name: &[u8]) -> String {
    match str::from_utf8(name) {
        Ok(text) if !text.contains(char::is_control) && !text.starts_with(HEX) => text.into(),
        _ => HEX.to_owned() + &hex(name),
    }
}

pub fn read_name(text: &str) -> Option<Vec<u8>> {
    match text.strip_prefix(HEX) {
        Some(digits) => read_hex(digits),
        None => Some(text.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_become_one_line() {
        let value = Value::Object(vec![
            ("name", "a \"b\" \\ \n ü".into()),
            ("list", Value::List(vec![1i64.into(), true.into()])),
            ("signal", None::<i64>.into()),
            ("more", Value::Object(vec![])),
        ]);
        let expected = r#"{"name":"a \"b\" \\ \u000a ü","list":[1,true],"signal":null,"more":{}}"#;
        assert_eq!(value.to_string(), expected);
    }

    #[test]
    fn a_flat_object_can_be_read() {
        let line = r#" { "do" : "join", "name":"\u00fc \ud83d\ude00 \"x\" \\ \/","hidden":true,"n":-5 , "k":null}  "#;
        let fields = read(line).unwrap();
        let field = |name: &str| fields.iter().find(|(n, _)| n == name).unwrap().1.clone();
        assert_eq!(field("do"), "join".into());
        assert_eq!(field("name"), "ü 😀 \"x\" \\ /".into());
        assert_eq!(field("hidden"), true.into());
        assert_eq!((field("n"), field("k")), ((-5).into(), Value::Nothing));
        assert_eq!(read("{}"), Some(vec![]));
    }

    #[test]
    fn everything_else_is_refused() {
        for line in [
            "",
            "{",
            "}",
            "[]",
            "1",
            "{\"a\"}",
            "{\"a\":}",
            "{\"a\":1",
            "{\"a\":1,}",
            "{,}",
            "{\"a\":1}x",
            "{a:1}",
            "{\"a\":\"\\x\"}",
            "{\"a\":\"\\ud83d\"}",
            "{\"a\":\"b",
            "{\"a\":\"\\udc00\"}",
            "{\"a\":{}}",
            "{\"a\":[1]}",
            "{\"a\":1.5}",
            "{\"a\":\"\u{1}\"}",
        ] {
            assert_eq!(read(line), None, "{line}");
        }
    }

    #[test]
    fn what_is_written_can_be_read_again() {
        for text in ["", "\"", "\\", "\u{0}\u{1f}\u{7f}", "ü 😀", "{\"a\":1}"] {
            let line = Value::Object(vec![("a", text.into())]).to_string();
            assert_eq!(read(&line), Some(vec![("a".into(), text.into())]));
        }
    }

    #[test]
    fn every_name_has_a_text() {
        for (name, text) in [
            (&b"Home"[..], "Home"),
            ("Müller".as_bytes(), "Müller"),
            (b"\xff\x00", "hex:ff00"),
            (b"a\nb", "hex:610a62"),
            (b"hex:41", "hex:6865783a3431"),
        ] {
            assert_eq!(show_name(name), text);
            assert_eq!(read_name(text).as_deref(), Some(name));
        }
        assert_eq!(read_name("hex:4"), None);
        assert_eq!(read_name("hex:zz"), None);
    }
}
