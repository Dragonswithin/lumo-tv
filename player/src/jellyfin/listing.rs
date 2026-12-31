// SPDX-License-Identifier: GPL-2.0-or-later
//! A list of the server, read in pages until its end.
//!
//! `pages` knows when a list is over: the server says how many there are, repeats itself, or has had
//! nothing for the caller for `OTHERS` entries. Progress counts in entries of the server, before the
//! caller has chosen from them. One time limit holds for all pages together.
use super::*;
use std::collections::HashSet;

/// A folder can have this many other entries in a row before its next film. The server leaves out
/// the photos, but a folder for everything can have thousands of books. They would use up the time
/// of the whole call.
const OTHERS: usize = 1024;
/// Entries in one answer. Each takes about 450 bytes, far below the limit for an answer. The way to
/// the server and back counts more: in steps of 64, a server that needs a tenth of a second for an
/// answer took 8 s for `MOST_ITEMS`, which is all the time that a call has.
const STEP: usize = 256;

/// What `form` makes of the first `max` entries, each of them once. `fetch` gets the number of the
/// first entry of a page and how many it may have.
fn pages<T>(
    max: usize,
    form: impl Fn(&Value) -> Option<T>,
    mut fetch: impl FnMut(usize, usize) -> Result<Value>,
) -> Result<Vec<T>> {
    let mut start = 0;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut unnumbered = Vec::new();
    let mut others = 0;
    while start < max {
        let count = (max - start).min(STEP);
        let answer = fetch(start, count)?;
        let list = answer["Items"].as_array().ok_or(BAD)?;
        if list.is_empty() {
            break;
        }
        let ids = list.iter().take(count);
        let ids: Vec<_> = ids
            .map(|v| identifier(&v["Id"]).ok().map(str::to_ascii_lowercase))
            .collect();
        let before = result.len();
        // The same title can come twice while a library changes, also a whole page of them.
        result.extend(list.iter().zip(&ids).filter_map(|(entry, id)| {
            let is_new = seen.insert(id.clone()?);
            is_new.then(|| form(entry)).flatten()
        }));
        match &answer["StartIndex"] {
            // Some servers omit the position. Stop if they ignore StartIndex and return the same page
            // over and over.
            Value::Null if ids == unnumbered => break,
            Value::Null => unnumbered = ids,
            offset if offset.as_u64() == Some(start as u64) => unnumbered.clear(),
            _ => return Err(BAD),
        }
        others = match result.len() == before {
            true => others + list.len(),
            false => 0,
        };
        start += list.len();
        if total(&answer).is_none_or(|all| all <= start) || others >= OTHERS {
            break;
        }
    }
    Ok(result)
}

/// How many entries the server has in this list.
fn total(answer: &Value) -> Option<usize> {
    answer["TotalRecordCount"].as_u64()?.try_into().ok()
}

impl Active {
    pub(super) fn entries(&self, api: &str, max: usize, until: Instant) -> Result<Vec<Item>> {
        self.read(api, max, until, catalog::item)
    }

    /// Everything in a list that `form` makes something of.
    pub(super) fn read<T>(
        &self,
        api: &str,
        max: usize,
        until: Instant,
        form: impl Fn(&Value) -> Option<T>,
    ) -> Result<Vec<T>> {
        pages(max, form, |start, count| {
            self.answer(api, start, count, until)
        })
    }

    /// The whole list, or nothing if the server has more than `long` entries in it. Its first answer
    /// is enough to know that.
    pub(super) fn unless_longer(
        &self,
        api: &str,
        long: usize,
        until: Instant,
    ) -> Result<Option<Vec<Item>>> {
        let mut is_longer = false;
        let result = pages(long, catalog::item, |start, count| {
            let answer = self.answer(api, start, count, until)?;
            is_longer |= total(&answer).is_some_and(|all| all > long);
            // An error ends the reading. Nobody sees this one.
            if is_longer { Err(BAD) } else { Ok(answer) }
        });
        if is_longer {
            Ok(None)
        } else {
            result.map(Some)
        }
    }

    /// How many entries are in a list, without any of them.
    pub(super) fn count(&self, api: &str, until: Instant) -> Result<usize> {
        total(&self.answer(api, 0, 0, until)?).ok_or(BAD)
    }

    fn answer(&self, api: &str, start: usize, count: usize, until: Instant) -> Result<Value> {
        let path = format!(
            "{api}UserId={}&StartIndex={start}&Limit={count}&EnableImages=true&ImageTypeLimit=1&EnableImageTypes=Primary&EnableUserData=true",
            self.user_id
        );
        self.client.json(&path, None, until).map_err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::catalog::item;
    use super::*;

    #[test]
    fn a_mixed_library_keeps_films_after_pages_with_no_new_rows() {
        let mut requests = Vec::new();
        let result = pages(3 * STEP + 1, item, |start, count| {
            requests.push((start, count));
            let items: Vec<_> = (start..start + count)
                .map(|i| {
                    let kind = if i < STEP { "Photo" } else { "Movie" };
                    // An entire page of duplicate titles can also appear while a library changes.
                    let id = if (2 * STEP..3 * STEP).contains(&i) {
                        i - STEP
                    } else {
                        i
                    };
                    json!({"Id":format!("{id:032x}"),"Type":kind,"Name":format!("Item {id}")})
                })
                .collect();
            Ok(json!({"StartIndex":start,"Items":items,"TotalRecordCount":10000}))
        })
        .unwrap();
        assert_eq!(
            requests,
            [(0, STEP), (STEP, STEP), (2 * STEP, STEP), (3 * STEP, 1)]
        );
        assert_eq!(result.len(), STEP + 1);
        assert_eq!(result[0].name, format!("Item {STEP}"));
        assert_eq!(result.last().unwrap().name, format!("Item {}", 3 * STEP));
    }

    #[test]
    fn missing_offsets_allow_skipped_items_but_a_repeated_page_stops() {
        let mut requests = Vec::new();
        let result = pages(MOST_ITEMS, item, |start, _| {
            requests.push(start);
            assert!(requests.len() <= 3);
            let (kind, id) = if start == 0 {
                ("Photo", 1)
            } else {
                ("Movie", 2)
            };
            Ok(
                json!({"Items":[{"Id":format!("{id:032x}"),"Type":kind,"Name":"Film"}],
                       "TotalRecordCount":5000}),
            )
        })
        .unwrap();
        assert_eq!(requests, [0, 1, 2]);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].name, "Film");
    }

    #[test]
    fn a_wrong_offset_never_labels_one_part_of_a_library_as_another() {
        for offset in [json!(0), json!(-1), json!("0")] {
            let result = pages(2 * STEP, item, |start, _| {
                let at = if start == 0 { json!(0) } else { offset.clone() };
                Ok(json!({"StartIndex":at,"Items":[{"Type":"Photo"}],"TotalRecordCount":2}))
            });
            assert_eq!(result, Err(BAD));
        }
    }

    // Serves this many entries in pages. The first of them are photos.
    // The listener closes with the last expected request.
    fn folder(
        photos: usize,
        films: usize,
        requests: usize,
    ) -> (Active, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let client = Client::new(&address, "id", Arc::new(RootCertStore::empty())).unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..requests {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = [0; 4096];
                let n = stream.read(&mut head).unwrap();
                let head = std::str::from_utf8(&head[..n]).unwrap();
                let (_, start) = head.split_once("StartIndex=").unwrap();
                let start: usize = start.split_once('&').unwrap().0.parse().unwrap();
                let items: Vec<_> = (start..photos + films)
                    .take(STEP)
                    .map(|i| {
                        let kind = if i < photos { "Photo" } else { "Movie" };
                        json!({"Id":format!("{i:032x}"),"Name":format!("{i}"),"Type":kind})
                    })
                    .collect();
                let body =
                    json!({"Items":items,"StartIndex":start,"TotalRecordCount":photos+films})
                        .to_string();
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        let active = Active {
            name: "Server".into(),
            user: "Viewer".into(),
            user_id: "a".repeat(32),
            client,
            check: None,
            opened: None,
            edition: None,
            played_edition: None,
            progress_on_listing: false,
            playing: None,
            pace: Latest::default(),
        };
        (active, server)
    }
    #[test]
    fn films_after_many_photos_are_still_in_the_folder() {
        let (active, server) = folder(2 * STEP + 2, 3, 3);
        let films = active.entries("/Items?", MOST_ITEMS, end()).unwrap();
        let names: Vec<_> = films.iter().map(|film| film.name.as_str()).collect();
        let expected: Vec<_> = (0..3).map(|i| (2 * STEP + 2 + i).to_string()).collect();
        assert_eq!(names, expected);
        server.join().unwrap();
        // Nothing to show in all of it.
        let (active, server) = folder(5000, 0, OTHERS / STEP);
        assert_eq!(active.entries("/Items?", MOST_ITEMS, end()), Ok(vec![]));
        server.join().unwrap();
        // The longest list leaves a slow server a quarter of a second for each answer.
        let requests = MOST_ITEMS.div_ceil(STEP);
        assert!(PATIENCE / requests as u32 >= Duration::from_millis(250));
        let (active, server) = folder(0, MOST_ITEMS, requests);
        let films = active.entries("/Items?", MOST_ITEMS, end()).unwrap();
        assert_eq!(films.len(), MOST_ITEMS);
        server.join().unwrap();
    }
}
