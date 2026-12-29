// SPDX-License-Identifier: GPL-2.0-or-later
//! Extras that are not part of Lumo: programs of others, which the owner brings as one file each.
//!
//! They are on the data partition, so a new release of Lumo leaves them alone, and so does a TV
//! that is made as new. Each is a squashfs image that one program of Lumo opens. Without the file
//! that program does not start, and the menu does not show anything of it. `lumo-base` looks for the
//! files once at its start.
use crate::install;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// `clean` leaves this folder alone.
pub const FOLDER: &str = "/data/lumo-extras";
/// `cast` is Google's Cast receiver, for `lumo-cast`.
const NAMES: [&str; 1] = ["cast"];
/// An image begins with this word, and has its length in bytes as a number of 8 bytes at `LENGTH`.
/// It can be followed by zeros up to a whole block.
const MAGIC: &[u8] = b"hsqs";
const LENGTH: usize = 40;
/// Only `lumo-cast` opens it, as root. An extra can have files that belong to this one TV.
const RIGHTS: u32 = 0o600;

/// Bring an extra, or a newer one in its place.
pub fn put(folder: &Path, name: &str, image: &[u8]) -> Result<()> {
    let place = place(folder, name)?;
    if !is_whole(image) {
        let text = "this is no squashfs image, or a part of it is missing";
        return Err(Error::new(ErrorKind::InvalidData, text));
    }
    fs::create_dir_all(folder)?;
    install::replace(&place, image, RIGHTS, None)
}

/// Take an extra away. `lumo-base` deletes what the extra has stored at its next start.
pub fn remove(folder: &Path, name: &str) -> Result<()> {
    fs::remove_file(place(folder, name)?)?;
    // Without this it comes back if the power goes within the next seconds.
    File::open(folder)?.sync_all()
}

fn place(folder: &Path, name: &str) -> Result<PathBuf> {
    if !NAMES.contains(&name) {
        let text = format!("the extras are: {}", NAMES.join(", "));
        return Err(Error::new(ErrorKind::InvalidInput, text));
    }
    Ok(folder.join(name).with_extension("img"))
}

fn is_whole(image: &[u8]) -> bool {
    let length = image
        .get(LENGTH..LENGTH + 8)
        .and_then(|bytes| bytes.try_into().ok());
    let length = length.map(u64::from_le_bytes);
    image.starts_with(MAGIC) && length.is_some_and(|length| length <= image.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_image_takes_the_place_of_the_one_before() {
        let folder = std::env::temp_dir().join(format!("lumo-extra-{}", std::process::id()));
        let image = |length: u64, fill: u8| {
            let mut image = vec![fill; 200];
            image[..4].copy_from_slice(MAGIC);
            image[LENGTH..LENGTH + 8].copy_from_slice(&length.to_le_bytes());
            image
        };
        let file = folder.join("cast.img");
        put(&folder, "cast", &image(180, 1)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), image(180, 1));
        for broken in [&image(201, 2)[..], &image(200, 2)[1..], b"hsqs", b""] {
            assert!(put(&folder, "cast", broken).is_err());
        }
        assert!(put(&folder, "../cast", &image(200, 2)).is_err());
        assert_eq!(fs::read(&file).unwrap(), image(180, 1));
        put(&folder, "cast", &image(200, 2)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), image(200, 2));
        remove(&folder, "cast").unwrap();
        assert!(!file.exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
