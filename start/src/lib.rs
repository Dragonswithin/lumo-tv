// SPDX-License-Identifier: GPL-2.0-or-later
//! Which system the TV starts: Lumo's base or the whole original one.
//!
//! Nothing of the original goes away. It stays on the system partition, and Lumo's programs
//! are in a folder on the data partition. The locked `init` runs a small script of the
//! original before it starts any service. One more line in this script asks this program:
//!
//! - **Lumo:** its folder is laid over `/system` (`cover`). From then on `init` finds only
//!   Lumo's programs there, and none of the original's services can start.
//! - **The original:** nothing happens at all, and the TV starts as it always did.
//!
//! So the way back needs no copy, no repair and no working program of Lumo. `plan` holds what
//! the next starts do. Whatever goes wrong before Lumo's folder is in its place, such as a
//! full card, a missing file or a factory reset, ends with the original. So does a TV of
//! another `model` or with another version of the firmware.
//!
//! `hook` knows the script and its line, and `install` puts both onto the system partition and
//! takes them away again. `lumo-base` uses `plan` to say that a start has worked.
//!
//! `login` is Lumo's own SSH server for the owner, which needs neither the original nor `lumo-base`.
//!
//! **A TV can also have nothing but Lumo** (`docs/alone.md`). Then `lumo-first` asks for one of the
//! `releases` on the system partition, and nothing of the above is there. `clean` has deleted it.
//!
//! Such a TV can also take a new release from a USB drive, see `update`. `usb` has the signed files for
//! the desktop and the web apps, which are no part of a release.
//!
//! A new version of Lumo comes as an `archive` and takes the place of the present one at the
//! next start. If it does not work, the former one comes back, see `versions`. `restart` is
//! for a login that wants to see the change now.
pub mod archive;
pub mod clean;
pub mod cover;
pub mod distribution;
pub mod extra;
pub mod hook;
pub mod install;
pub mod login;
pub mod model;
pub mod parts;
pub mod plan;
pub mod releases;
pub mod restart;
pub mod stock;
pub mod update;
#[cfg(any(test, feature = "usb"))]
pub mod usb;
pub mod versions;

/// The folder for the installed system. A reset by the person deletes other folders.
pub const FOLDER: &str = "/data/lumo-system";
/// What lies over `/system` while Lumo runs, inside of `FOLDER`. The folder in an archive has
/// the same name.
pub const TREE: &str = "tree";
/// Where `init` and all programs look for their files.
pub const SYSTEM: &str = "/system";
