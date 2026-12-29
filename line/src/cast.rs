// SPDX-License-Identifier: GPL-2.0-or-later
//! The names of the Chromecast input, which is there only with the extra program `lumo-cast`.
//! The base shows it and `lumo-phone` offers it to phones, so both have to use the same ones.

pub mod h264;
pub mod late;
pub mod media;
pub mod memory;
pub mod priority;
pub mod seal;
pub mod sound;
pub mod video;

/// Not `cast`: that is the input for the apps of the original system, and Lumo Remote then
/// offers those apps.
pub const ID: &str = "chromecast";
pub const NAME: &str = "Chromecast";

/// `lumo-cast` gives this variable to the receiver, and so to its own library in there, on a TV that
/// can show a movie in Dolby Vision.
pub const DOLBY_VISION: &str = "LUMO_CAST_DOLBY_VISION";
