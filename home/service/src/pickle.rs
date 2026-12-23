// SPDX-License-Identifier: GPL-2.0-or-later
//! Reads the list of paired phones that the original manager has saved.
//!
//! That program is written in Python 2 and saves its list as a pickle, a small
//! program for a stack machine. A general reader would let the file create any
//! object. This one knows only the instructions of a dictionary of plain
//! records, builds no objects and runs nothing. A file with anything else is
//! refused as a whole, and the TV then has no phones from before Lumo.
//!
//! phones.rs decides which of the phones count. Nothing here writes.
use serde_json::{Map, Value};

/// The original keeps at most 30 phones, each with about 200 bytes.
const LIMIT: usize = 65_536;
const DEEP: usize = 1024;

/// A phone as the original has saved it.
#[derive(Debug, PartialEq)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub key: String,
}

#[derive(Debug, PartialEq)]
pub struct Unreadable;

/// What can be on the stack.
#[derive(Clone)]
enum Slot {
    Mark,
    /// The class of the records. Its name does not matter, because none is made.
    Class,
    Value(Value),
}

struct Machine<'a> {
    data: &'a [u8],
    stack: Vec<Slot>,
    /// Words that the file uses again. Lists and records never are.
    memo: Vec<Option<Slot>>,
}

/// The phones that have finished pairing. An open attempt has no key yet.
pub fn phones(data: &[u8]) -> Result<Vec<Record>, Unreadable> {
    if data.len() > LIMIT {
        return Err(Unreadable);
    }
    let machine = Machine {
        data,
        stack: Vec::new(),
        memo: Vec::new(),
    };
    let Value::Object(list) = machine.run()? else {
        return Err(Unreadable);
    };
    let text = |record: &Value, name: &str| record[name].as_str().map(str::to_owned);
    let phones = list.values().filter_map(|record| {
        Some(Record {
            id: text(record, "id")?,
            name: text(record, "name")?,
            key: text(record, "authToken").filter(|key| !key.is_empty())?,
        })
    });
    Ok(phones.collect())
}

impl Machine<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8], Unreadable> {
        let (head, tail) = self.data.split_at_checked(count).ok_or(Unreadable)?;
        self.data = tail;
        Ok(head)
    }

    /// A number of up to four bytes, the lowest first.
    fn number(&mut self, bytes: usize) -> Result<u32, Unreadable> {
        let mut number = [0; 4];
        number[..bytes].copy_from_slice(self.take(bytes)?);
        Ok(u32::from_le_bytes(number))
    }

    fn text(&mut self, bytes: usize) -> Result<Value, Unreadable> {
        let size = self.number(bytes)? as usize;
        let text = std::str::from_utf8(self.take(size)?).map_err(|_| Unreadable)?;
        Ok(text.into())
    }

    fn line(&mut self) -> Result<(), Unreadable> {
        let end = self.data.iter().position(|&byte| byte == b'\n');
        self.take(end.ok_or(Unreadable)? + 1).map(drop)
    }

    fn push(&mut self, value: impl Into<Value>) {
        self.stack.push(Slot::Value(value.into()));
    }

    fn pop(&mut self) -> Result<Value, Unreadable> {
        match self.stack.pop() {
            Some(Slot::Value(value)) => Ok(value),
            _ => Err(Unreadable),
        }
    }

    /// Everything above the last mark, in its order.
    fn above(&mut self) -> Result<Vec<Slot>, Unreadable> {
        let mark = self
            .stack
            .iter()
            .rposition(|slot| matches!(slot, Slot::Mark));
        let mark = mark.ok_or(Unreadable)?;
        let slots = self.stack.split_off(mark + 1);
        self.stack.pop();
        Ok(slots)
    }

    fn values(&mut self) -> Result<Vec<Value>, Unreadable> {
        let slots = self.above()?.into_iter();
        let values = slots.map(|slot| match slot {
            Slot::Value(value) => Ok(value),
            _ => Err(Unreadable),
        });
        values.collect()
    }

    /// Put names and values into the dictionary below them.
    fn set(&mut self, values: Vec<Value>) -> Result<(), Unreadable> {
        let Some(Slot::Value(Value::Object(map))) = self.stack.last_mut() else {
            return Err(Unreadable);
        };
        let mut values = values.into_iter();
        while let Some(name) = values.next() {
            let name = name.as_str().ok_or(Unreadable)?.to_owned();
            map.insert(name, values.next().ok_or(Unreadable)?);
        }
        Ok(())
    }

    fn add(&mut self, values: Vec<Value>) -> Result<(), Unreadable> {
        let Some(Slot::Value(Value::Array(list))) = self.stack.last_mut() else {
            return Err(Unreadable);
        };
        list.extend(values);
        Ok(())
    }

    fn keep(&mut self, at: u32) -> Result<(), Unreadable> {
        let at = usize::try_from(at).ok().filter(|&at| at < LIMIT);
        let at = at.ok_or(Unreadable)?;
        if self.memo.len() <= at {
            self.memo.resize(at + 1, None);
        }
        let slot = self.stack.last().ok_or(Unreadable)?;
        let word = matches!(slot, Slot::Class | Slot::Value(Value::String(_)));
        self.memo[at] = word.then(|| slot.clone());
        Ok(())
    }

    fn recall(&mut self, at: u32) -> Result<(), Unreadable> {
        let slot = self.memo.get(at as usize).cloned().flatten();
        self.stack.push(slot.ok_or(Unreadable)?);
        Ok(())
    }

    fn run(mut self) -> Result<Value, Unreadable> {
        // The version of the format comes first.
        if self.take(2)? != [0x80, 2] {
            return Err(Unreadable);
        }
        loop {
            if self.stack.len() > DEEP {
                return Err(Unreadable);
            }
            match self.take(1)?[0] {
                b'.' => {
                    let value = self.pop()?;
                    let done = self.stack.is_empty() && self.data.is_empty();
                    return done.then_some(value).ok_or(Unreadable);
                }
                b'(' => self.stack.push(Slot::Mark),
                b'}' => self.push(Map::new()),
                b']' => self.push(Vec::<Value>::new()),
                b'N' => self.push(Value::Null),
                0x88 => self.push(true),
                0x89 => self.push(false),
                b'K' => {
                    let number = self.number(1)?;
                    self.push(number);
                }
                b'M' => {
                    let number = self.number(2)?;
                    self.push(number);
                }
                b'J' => {
                    let number = self.number(4)?.cast_signed();
                    self.push(number);
                }
                b'X' | b'T' => {
                    let text = self.text(4)?;
                    self.push(text);
                }
                b'U' => {
                    let text = self.text(1)?;
                    self.push(text);
                }
                b'c' => {
                    self.line()?;
                    self.line()?;
                    self.stack.push(Slot::Class);
                }
                // A record of the class, made without arguments.
                b'o' => match self.above()?.as_slice() {
                    [Slot::Class] => self.push(Map::new()),
                    _ => return Err(Unreadable),
                },
                // Its fields, which replace nothing.
                b'b' => {
                    let fields = self.pop()?;
                    match (self.pop()?, fields) {
                        (Value::Object(empty), Value::Object(fields)) if empty.is_empty() => {
                            self.push(fields);
                        }
                        _ => return Err(Unreadable),
                    }
                }
                b's' => {
                    let value = self.pop()?;
                    let name = self.pop()?;
                    self.set(vec![name, value])?;
                }
                b'u' => {
                    let values = self.values()?;
                    self.set(values)?;
                }
                b'a' => {
                    let value = self.pop()?;
                    self.add(vec![value])?;
                }
                b'e' => {
                    let values = self.values()?;
                    self.add(values)?;
                }
                b'q' => {
                    let at = self.number(1)?;
                    self.keep(at)?;
                }
                b'r' => {
                    let at = self.number(4)?;
                    self.keep(at)?;
                }
                b'h' => {
                    let at = self.number(1)?;
                    self.recall(at)?;
                }
                b'j' => {
                    let at = self.number(4)?;
                    self.recall(at)?;
                }
                _ => return Err(Unreadable),
            }
        }
    }
}
