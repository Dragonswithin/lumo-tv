// SPDX-License-Identifier: GPL-2.0-or-later
//! The lines about which streaming apps stand on Hub's first page.
//!
//! They are no `Setting`, so no phone can read or change them. `tv::hub::services` has the page
//! where a person chooses. Only a choice that differs from `FIRST` has a line. So an app of
//! `FIRST` that comes to the TV later stands there by itself.
use super::Settings;
use lumo_line::web::valid_id;

/// The ones that most people look for.
const FIRST: [&str; 5] = ["prime-video", "tubi", "youtube", "youtube-tv", "netflix"];
const APP: &str = "hub.card.";
const SHOWN: &str = "Shown";
const HIDDEN: &str = "Hidden";

impl Settings {
    pub(crate) fn is_on_hub(&self, id: &str) -> bool {
        match self.lines.get(&format!("{APP}{id}")).map(String::as_str) {
            Some(SHOWN) => true,
            Some(HIDDEN) => false,
            _ => FIRST.contains(&id),
        }
    }

    pub(crate) fn put_on_hub(&mut self, id: &str, shown: bool) {
        if !valid_id(id) {
            return;
        }
        let line = format!("{APP}{id}");
        if shown == FIRST.contains(&id) {
            self.lines.remove(&line);
        } else {
            let word = if shown { SHOWN } else { HIDDEN };
            self.lines.insert(line, word.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_outlives_a_restart_and_the_usual_ones_need_no_line() {
        let mut settings = Settings::default();
        let usual = settings.text();
        assert!(settings.is_on_hub("tubi") && !settings.is_on_hub("plex"));
        settings.put_on_hub("tubi", false);
        settings.put_on_hub("plex", true);
        settings.put_on_hub("not an app", true);
        let mut again = Settings::read(&settings.text());
        assert!(!again.is_on_hub("tubi") && again.is_on_hub("plex"));
        assert!(again.is_on_hub("netflix") && !again.is_on_hub("not an app"));
        again.put_on_hub("tubi", true);
        again.put_on_hub("plex", false);
        assert_eq!(again.text(), usual);
    }
}
