// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo Player plays films and music and shows photos from the owner's own servers.
//!
//! The base of Lumo TV draws its pages, knows the keys and plays the pictures and the sound.
//! `lumo_line::player` has the words between the two. In here everything meets at one interface, the
//! `library`: what the pages, the film and the assistants want from a server, whatever program runs
//! there. `sample` is a library without any server, for tests and drawn pictures.
//!
//! What comes next, and in which order, is in `docs/lumo-player.md`.
mod audio;
pub mod controller;
mod failure;
pub mod feed;
pub mod fetch;
pub mod immich;
pub mod jellyfin;
mod jpeg;
pub mod library;
pub mod logins;
pub mod matroska;
pub mod mcp;
pub mod mp4;
pub mod music;
pub mod pace;
pub mod pages;
pub mod playback;
mod png;
pub mod sample;
pub mod servers;
pub mod service;
pub mod subsonic;
pub mod subtitles;
pub mod transport;
mod usb;
mod video;
pub mod wire;
pub mod words;
mod work;
