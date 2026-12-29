// SPDX-License-Identifier: GPL-2.0-or-later
//! Audiobooks on Jellyfin, made into the lists of `library::books`.
//!
//! The server has an entry for each file and none for a book of several files. It puts a book of one
//! file in the place of its folder.
//!
//! It keeps a place only after the first five minutes of a file and before the last five, but it
//! always knows when a file was heard. Both together are the place in the book.
use super::catalog::{item, number};
use super::*;
use crate::library::books::{File, chapters, is_one};

/// More chapters in one file than anybody writes down.
const MARKS: usize = 1000;

fn file(data: &Value) -> Option<File> {
    let item = item(data).filter(|item| item.kind == Kind::Book)?;
    let marks = data["Chapters"].as_array().into_iter().flatten();
    let mark = |mark: &Value| (time(&mark["StartPositionTicks"]), text(&mark["Name"], 180));
    let disc = number(&data["ParentIndexNumber"]).unwrap_or(1);
    Some(File {
        item,
        number: number(&data["IndexNumber"]).map(|number| (disc, number)),
        marks: marks.take(MARKS).map(mark).collect(),
        heard: text(&data["UserData"]["LastPlayedDate"], 40),
    })
}

impl Active {
    /// The chapters of the book with this file.
    pub(super) fn book(&self, data: &Value, until: Instant) -> Result<Vec<Item>> {
        let one = file(data).ok_or(GONE)?;
        let folder = identifier(&data["ParentId"]).ok();
        if let (Some(folder), Some(album)) = (folder, &one.item.album) {
            return self.folder_with_book(folder, album, Some(album), until);
        }
        // Files without a tag belong together if there is nothing else in their folder.
        if let Some(folder) = folder
            && let Some(name) = self.named_after(folder, until)?
        {
            return self.folder_with_book(folder, &name, None, until);
        }
        Ok(chapters(&one.item.name.clone(), vec![one]))
    }

    /// The name of this folder, if all of it is one book.
    fn named_after(&self, folder: &str, until: Instant) -> Result<Option<String>> {
        let data = self.get(folder, until)?;
        let above = identifier(&data["ParentId"]).and_then(|above| self.get(above, until));
        // At the top of a library, files have nothing to do with each other.
        if above.is_ok_and(|above| above["Type"] == "AggregateFolder") {
            return Ok(None);
        }
        let path = format!("/Items?ParentId={folder}&");
        let is_book = is_one(&self.read(&path, MOST_ITEMS, until, item)?);
        Ok(text(&data["Name"], 180).filter(|_| is_book))
    }

    /// The same for the files of a folder with this tag.
    pub(super) fn folder_with_book(
        &self,
        folder: &str,
        name: &str,
        album: Option<&str>,
        until: Instant,
    ) -> Result<Vec<Item>> {
        let path = format!(
            "/Items?ParentId={folder}&IncludeItemTypes=AudioBook&Fields=Chapters&SortBy=SortName&SortOrder=Ascending&"
        );
        let mut files = self.read(&path, MOST_ITEMS, until, file)?;
        files.retain(|file| file.item.album.as_deref() == album);
        Ok(chapters(name, files))
    }

    /// Whether somebody can listen to anything in this library with books.
    pub(super) fn has_sound(&self, library: &str, until: Instant) -> Result<bool> {
        let path = format!("/Items?ParentId={library}&Recursive=true&IncludeItemTypes=AudioBook&");
        Ok(!self.read(&path, 1, until, item)?.is_empty())
    }
}
