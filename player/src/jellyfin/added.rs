// SPDX-License-Identifier: GPL-2.0-or-later
//! What came into the libraries of Jellyfin last, for the first page.
//!
//! The server chooses: it has a new season there once, as its show, and leaves out what this person
//! has watched or a library that they hide from this list. Its answer is a bare list, so
//! `listing::pages` cannot read it. The first page works without this, so a slow or a failed answer
//! only leaves the row out. A revoked sign-in still ends the visit.
use super::catalog::item;
use super::*;

/// About three screens. Who looks for something older finds it in its library.
const MOST: usize = 24;
/// The others of the first page answer in much less. This one has to look through all libraries.
const PATIENCE: Duration = Duration::from_secs(2);

impl Active {
    pub(super) fn added(&self, until: Instant) -> Result<Vec<Item>> {
        let path = format!(
            "/Items/Latest?UserId={}&IncludeItemTypes=Movie,Episode,Video,MusicVideo&GroupItems=true&Limit={MOST}&EnableImages=true&ImageTypeLimit=1&EnableImageTypes=Primary&EnableUserData=true",
            self.user_id
        );
        let until = until.min(Instant::now() + PATIENCE);
        match self.client.json(&path, None, until).map_err(error) {
            Ok(list) => Ok(read(&list)),
            Err(EXPIRED) => Err(EXPIRED),
            Err(_) => Ok(Vec::new()),
        }
    }
}

fn read(answer: &Value) -> Vec<Item> {
    let list = answer.as_array().into_iter().flatten();
    list.filter_map(item).take(MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_films_and_shows_and_nothing_else() {
        let entry =
            |id: char, kind: &str| json!({"Id":id.to_string().repeat(32),"Type":kind,"Name":kind});
        let list = json!([
            entry('a', "Series"),
            entry('b', "Photo"),
            entry('c', "Movie")
        ]);
        let kinds: Vec<_> = read(&list).iter().map(|item| item.kind).collect();
        assert_eq!(kinds, [Kind::Show, Kind::Film]);
        let many: Vec<_> = (0..40).map(|_| entry('d', "Movie")).collect();
        assert_eq!(read(&many.into()).len(), MOST);
        for wrong in [json!({"Items":[entry('e', "Movie")]}), Value::Null] {
            assert!(read(&wrong).is_empty());
        }
    }
}
