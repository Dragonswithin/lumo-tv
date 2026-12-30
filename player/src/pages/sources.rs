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

fn account(library: &dyn Library, source: Source) -> Option<Account> {
    match source {
        Source::Jellyfin => Some(library.main_account()),
        Source::Immich => library.special_account(Special::Photos),
        Source::Music => library.special_account(Special::Music),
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
    }
}

impl Visit {
    pub(super) fn sources(&mut self, library: &dyn Library) -> Page {
        self.clear_shelves();
        let connected = matches!(library.identity(), Account::SignedIn { .. });
        if !connected {
            self.access = Access::Off;
        }
        let mut page = Page {
            title: "Choose a source".into(),
            summary: Section::Sources.label().into(),
            ..Page::default()
        };
        for source in Source::ALL {
            let Some(status) = account(library, source) else {
                continue;
            };
            let (destination, status) = match status {
                Account::SignedIn { .. } => (source.page(), "Signed in"),
                Account::Nobody if !connected => (setup(source), "Set up"),
                _ => continue,
            };
            let description = match source {
                Source::Jellyfin => "Movies, shows, music and books",
                Source::Immich => "Photos, albums and videos",
                Source::Music => "Music from a Subsonic server",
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
