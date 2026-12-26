// SPDX-License-Identifier: GPL-2.0-or-later
//! The names of the Chromecast input, which is there only with the extra program `lumo-cast`.
//! The base shows it and `lumo-phone` offers it to phones, so both have to use the same ones.

/// Not `cast`: that is the input for the apps of the original system, and Lumo Remote then
/// offers those apps.
pub const ID: &str = "chromecast";
pub const NAME: &str = "Chromecast";
