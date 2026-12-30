// SPDX-License-Identifier: GPL-2.0-or-later
//! Entering Player and returning from one server must work even if
//! every server is asleep. The picker reads only saved account state.
use super::*;
use crate::library::Special;
use player::browse::Section;

pub(super) fn multiple(library: &dyn Library) -> bool {
    Special::ALL
        .into_iter()
        .any(|which| library.special_account(which).is_some())
}

pub(super) fn account(library: &dyn Library, source: Source) -> Option<Account> {
    match source {
        Source::Jellyfin => Some(library.main_account()),
        Source::Immich => library.special_account(Special::Photos),
        Source::Music => library.special_account(Special::Music),
        Source::Usb => None,
    }
}

pub(super) fn signed_in(library: &dyn Library, source: Source) -> bool {
    matches!(account(library, source), Some(Account::SignedIn { .. }))
}

fn setup(source: Source) -> &'static str {
    match source {
        Source::Jellyfin => account::SETUP,
        Source::Immich => "photos",
        Source::Music => "music",
        Source::Usb => Source::Usb.page(),
    }
}

impl Visit {
    pub(super) fn sources(&mut self, library: &dyn Library) -> Page {
        self.clear_shelves();
        let connected = !self.local && matches!(library.identity(), Account::SignedIn { .. });
        if !connected {
            self.signed_in = false;
        }
        let mut page = Page {
            title: "Choose a source".into(),
            summary: Section::Sources.label().into(),
            ..Page::default()
        };
        if self.local {
            page.about = "Network is off. You can still browse a USB drive.".into();
        } else if let Some(notice) = self.access_notice {
            page.about = notice.into();
        }
        for source in Source::ALL {
            if source == Source::Usb && library.has_usb() {
                page.rows.push(
                    link(source.page(), source.name(), source.page(), "Local")
                        .with_help("Videos, photos and music"),
                );
                continue;
            }
            if self.local {
                continue;
            }
            let Some(status) = account(library, source) else {
                continue;
            };
            let (destination, status) = match status {
                Account::SignedIn { .. } => (source.page(), "Signed in"),
                Account::Nobody => (setup(source), "Set up"),
                Account::Code { .. } => continue,
            };
            let description = match source {
                Source::Jellyfin => "Movies, shows, music and books",
                Source::Immich => "Photos, albums and videos",
                Source::Music => "Music from a Subsonic server",
                Source::Usb => continue,
            };
            page.rows.push(
                link(source.page(), source.name(), destination, status).with_help(description),
            );
        }
        if connected {
            page.rows.push(
                link("settings", "Settings", "settings", "")
                    .with_help("Add a source or manage your accounts."),
            );
        }
        page
    }

    fn insert(about: &str, help: &str) -> Page {
        Page {
            title: Source::Usb.name().into(),
            about: about.into(),
            rows: vec![
                Row::new("retry", "Check Again", Value::Action).with_help(help),
                Row::new("back", "Back", Value::Leave),
            ],
            ..Page::default()
        }
    }

    pub(super) fn drive_gone(
        &mut self,
        library: &mut dyn Library,
        address: &str,
        name: &str,
    ) -> Result<Reply> {
        library.release_usb();
        self.clear_shelves();
        self.source = Some(Source::Usb);
        let page = Self::insert("Drive disconnected", crate::usb::CHANGED);
        let mut lines = page.lines(address);
        if name != Source::Usb.page() {
            lines.push(page::go(Source::Usb.page()));
        }
        self.visible = Some((Source::Usb.page().into(), page));
        Ok(Reply {
            lines,
            effect: Effect::None,
        })
    }

    pub(super) fn drive(&mut self, library: &mut dyn Library) -> Result<Page> {
        if self.home.is_none() || self.source != Some(Source::Usb) {
            self.clear_shelves();
            self.source = Some(Source::Usb);
            self.home = Some(match library.source_home(Source::Usb) {
                Ok(home) if home.folders.is_empty() => {
                    return Ok(Self::insert(
                        "No drive connected",
                        "Insert a drive while the TV is on, then choose Check Again.",
                    ));
                }
                Ok(home) => home,
                Err(why) => return Ok(Self::insert("Can’t read this drive", why)),
            });
        }
        let home = self.home.as_ref().ok_or(STALE)?;
        let mut page = Page {
            title: Source::Usb.name().into(),
            ..Page::default()
        };
        for (i, folder) in home.folders.iter().enumerate() {
            let summary = folder.note.as_deref().unwrap_or_default();
            let help = [
                "Browse folders and supported media. The drive stays read only.",
                "Browse folders for MP4, M4V, MOV, MKV and WebM videos.",
                "Browse folders for JPEG and PNG photos.",
                "Browse MP3, FLAC, Opus, WAV, M4A and AAC music.",
            ][i % 4];
            page.rows.push(
                link(
                    &folder.id,
                    &folder.name,
                    &format!("list.{}", folder.id),
                    summary,
                )
                .with_help(help),
            );
        }
        page.rows.push(
            Row::new("retry", "Check Again", Value::Action)
                .with_help("Refresh the list after changing drives."),
        );
        Ok(page)
    }

    /// A retry stays with its server. A revoked sign-in has to go
    /// through the same account cleanup as a refusal on a deeper page.
    pub(super) fn source(&mut self, library: &mut dyn Library, source: Source) -> Result<Page> {
        let Some(Account::SignedIn { server, .. }) = account(library, source) else {
            return Err(STALE);
        };
        if self.source != Some(source) {
            self.clear_shelves();
            self.source = Some(source);
        }
        if self.home.is_none() {
            match library.source_home(source) {
                Ok(home) => {
                    self.home = Some(home);
                    self.shelf.take_if(|s| shelves::is_of_home(&s.name));
                }
                Err(why) if signed_in(library, source) => {
                    let mut page = account::try_again(why);
                    page.title = source.name().into();
                    return Ok(page);
                }
                Err(why) => return Err(why),
            }
        }
        let mut page = shelves::home(self.home.as_ref().ok_or(STALE)?, &server);
        page.title = source.name().into();
        if source == Source::Immich
            && let Some(short) = page.rows.iter_mut().find(|row| row.id == "pm-short")
        {
            short.help = "Videos up to one minute long.".into();
        }
        Ok(page)
    }
}
