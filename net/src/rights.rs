// SPDX-License-Identifier: GPL-2.0-or-later
//! Gives up what the network does not need, before the program hears the first stranger.
//!
//! The program reads what routers, time servers and radio networks send. A fault in that must
//! not hand over the whole TV. So `give_up` makes it a user of its own, who has only the kernel's
//! rights for networks. Nothing that it starts can get more. The one step that needs all rights is
//! in another process, see `helper`.
//!
//! Before that, `hand_over` gives this user the program's folders. It can fail, for example if the
//! storage cannot be written any more. Then the program can still go on as root, because nothing
//! about it is different yet.
//!
//! This happens while there is a single thread, because the kernel keeps rights for each thread.
use crate::system::keep_rights;
use lumo_line::process::become_user;
use lumo_line::server::GROUP;
use std::fs::{Metadata, OpenOptions, create_dir_all, read_dir, symlink_metadata};
use std::io::Result;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, fchown, lchown};
use std::path::Path;

/// The program's own number as a user. `lumo-phone` has 7345 and `lumo-hub` 7346.
const USER: u32 = 7347;

/// The numbers of the rights in the kernel's `capability.h`: a port below 1024, which the answers
/// about an address come to, everything about interfaces, routes, radio and firewall, and packets
/// as they are.
const RIGHTS: [u32; 3] = [10, 12, 13];

/// Let these folders be there, and let the user that `give_up` makes of the program have them.
pub fn hand_over(folders: &[&Path]) -> Result<()> {
    for folder in folders {
        create_dir_all(folder)?;
        give(folder, USER)?;
    }
    Ok(())
}

/// Go on without the rights of root, for good.
pub fn give_up() -> Result<()> {
    keep_rights(&RIGHTS, || become_user(USER, GROUP))
}

/// Let a folder and the files in it belong to this user.
///
/// Every start does this. An older version of the program is root and leaves files that only root
/// can read. After a way back to it, the known networks would otherwise be lost.
fn give(folder: &Path, user: u32) -> Result<()> {
    for file in read_dir(folder)? {
        let mut options = OpenOptions::new();
        // Neither a link nor something that lets a reader wait.
        options.read(true);
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let Ok(file) = options.open(file?.path()) else {
            // Whoever has the folder can delete a link or an old socket without having it.
            continue;
        };
        if is_left_by(0, &file.metadata()?) {
            fchown(&file, Some(user), None)?;
        }
    }
    if symlink_metadata(folder)?.uid() != user {
        lchown(folder, Some(user), None)?;
    }
    Ok(())
}

/// Whether a file in the folder is one that this user has put there. The user who has the folder
/// can give a second name in it to a file from another folder, and must not get that one.
fn is_left_by(user: u32, file: &Metadata) -> bool {
    file.is_file() && file.nlink() == 1 && file.uid() == user
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::Folder;

    #[test]
    fn a_folder_that_is_given_away_is_left_alone() {
        let folder = Folder::new("rights");
        create_dir_all(&folder.0).unwrap();
        let own = symlink_metadata(&folder.0).unwrap().uid();
        // A link into nothing. Whoever follows it fails.
        std::os::unix::fs::symlink("nowhere", folder.0.join("link")).unwrap();
        give(&folder.0, own).unwrap();
        // Only root can give something to somebody else.
        if own != 0 {
            assert!(give(&folder.0, USER).is_err());
            assert_eq!(symlink_metadata(&folder.0).unwrap().uid(), own);
        }
    }

    #[test]
    fn only_a_plain_file_with_a_single_name_counts() {
        let folder = Folder::new("rights-names");
        create_dir_all(&folder.0).unwrap();
        let [file, second, link] = ["file", "second", "link"].map(|name| folder.0.join(name));
        std::fs::write(&file, "").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let about = |path: &Path| symlink_metadata(path).unwrap();
        let own = about(&file).uid();
        assert!(is_left_by(own, &about(&file)));
        assert!(!is_left_by(own + 1, &about(&file)));
        assert!(!is_left_by(own, &about(&link)));
        assert!(!is_left_by(own, &about(&folder.0)));
        std::fs::hard_link(&file, &second).unwrap();
        assert!(!is_left_by(own, &about(&file)) && !is_left_by(own, &about(&second)));
    }

    #[test]
    fn a_folder_that_cannot_be_is_an_error_and_not_the_end() {
        let folder = Folder::new("rights-storage");
        create_dir_all(&folder.0).unwrap();
        // A folder cannot be below a file, for root neither.
        std::fs::write(folder.0.join("file"), "").unwrap();
        assert!(hand_over(&[&folder.0.join("file/settings")]).is_err());
    }
}
