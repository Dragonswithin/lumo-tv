// SPDX-License-Identifier: GPL-2.0-or-later
//! Who is paired with the TV: phones, which control it, and assistants, which have fewer
//! rights.
//!
//! The file has one line for each of them, a JSON object with these fields:
//!
//! - `id`: the name that the phone's program gave itself, which never changes.
//! - `name`: the name for people.
//! - `key`: the SHA-256 of the key that the phone sends with each request.
//! - `assistant`: `looks` or `changes`, see `Rights`. A phone does not have this field.
//! - `setup` and `left`: only for a key that no phone has used yet, see `unclaimed`.
//!
//! Only the phone has the key itself. It has 256 random bits, so its sum is enough to
//! recognize it and no help in finding it. For the same reason, comparing two sums needs
//! no special care.
//!
//! A line that is damaged is left out, and its phone has to be paired again. If the file
//! cannot be read at first, retry on activity. Only a viewer can enable temporary
//! pairing. After pairing this way the two lists stay separate until restart.
//!
//! Another file remembers whether the owner has switched all assistants off. They stay in
//! the list then.
use crate::chance::random;
use crate::store::Folder;
use lumo_line::json::{Value, hex, read, read_hex};
use ring::digest::{SHA256, digest};
use std::io::Result;
use std::time::{Duration, Instant};

mod library;
#[cfg(feature = "bluetooth-setup")]
mod unclaimed;
pub(crate) use library::Access;

const FILE: &str = "phones.json";
const ASSISTANTS: &str = "assistants";
const OFF: &str = "Off";
const ON: &str = "On";
/// One read for a batch of requests, with another chance before the
/// next 10 s refresh of Installed apps. No timer wakes an idle service.
const RETRY: Duration = Duration::from_secs(5);
/// The page of the menu where the owner removes a device has room for 100 rows, and each
/// device needs one.
pub const MOST: usize = 100;
/// A phone can have an earlier key beside one that it has not used yet.
const LINES: usize = if cfg!(feature = "bluetooth-setup") {
    2 * MOST
} else {
    MOST
};

type Sum = [u8; 32];

/// What somebody can do with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rights {
    /// Everything that the interface for phones has.
    Control,
    /// Only what `mcp` offers to an assistant. It can always look. To change something, it
    /// needs the owner, who allows that on the TV.
    Assist { may_change: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Phone {
    pub id: String,
    pub name: String,
    pub rights: Rights,
    sum: Sum,
}

impl Phone {
    fn read(line: &str) -> Option<Self> {
        let fields = read(line)?;
        let field = |name| fields.iter().find(|(known, _)| known == name);
        let text = |name| match field(name)? {
            (_, Value::Text(text)) => Some(text.clone()),
            _ => None,
        };
        let rights = match field("assistant") {
            None => Rights::Control,
            // Nobody gets more rights from a word that is damaged.
            Some(_) => match text("assistant")?.as_str() {
                "looks" => Rights::Assist { may_change: false },
                "changes" => Rights::Assist { may_change: true },
                _ => return None,
            },
        };
        Some(Self {
            id: text("id")?,
            name: text("name")?,
            rights,
            sum: read_hex(&text("key")?)?.try_into().ok()?,
        })
    }

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let mut fields = vec![
            ("id", self.id.as_str().into()),
            ("name", self.name.as_str().into()),
            ("key", hex(&self.sum).into()),
        ];
        if let Rights::Assist { may_change } = self.rights {
            let word = if may_change { "changes" } else { "looks" };
            fields.push(("assistant", word.into()));
        }
        fields
    }
}

fn sum(key: &str) -> Sum {
    let sum = digest(&SHA256, key.as_bytes());
    sum.as_ref().try_into().expect("SHA-256 has 32 bytes")
}

enum Storage {
    Ready,
    Unread {
        allow_temporary: bool,
    },
    /// A local pairing changed while the file was unavailable. Never
    /// replace either list with the other in this service lifetime.
    Temporary,
}

pub struct Phones {
    folder: Folder,
    storage: Storage,
    list: Vec<Phone>,
    /// An unreadable switch stays closed until its own read succeeds.
    assistants: Option<bool>,
    retry_at: Option<Instant>,
    library: library::Permissions,
    #[cfg(feature = "bluetooth-setup")]
    marks: unclaimed::Marks,
}

impl Phones {
    /// `note` hears what the owner should know.
    pub fn open(folder: Folder, note: impl Fn(&str)) -> Self {
        let read = |file| {
            let text = folder.read(file);
            if let Err(e) = &text {
                note(&format!("cannot read which phones are paired: {e}"));
            }
            text
        };
        let text = read(FILE);
        let storage = if text.is_ok() {
            Storage::Ready
        } else {
            Storage::Unread {
                allow_temporary: false,
            }
        };
        let text = text.unwrap_or_default().unwrap_or_default();
        // The owner can have switched them off, if nobody can read that now.
        let assistants = read(ASSISTANTS)
            .ok()
            .map(|word| word.is_none_or(|value| value.trim() == ON));
        let list: Vec<_> = text.lines().filter_map(Phone::read).collect();
        let lost = text.lines().count() - list.len();
        if lost > 0 {
            note(&format!("{lost} of the paired phones are not readable"));
        }
        Self {
            library: library::Permissions::open(&folder),
            #[cfg(feature = "bluetooth-setup")]
            marks: unclaimed::Marks::read(&text),
            folder,
            storage,
            list,
            assistants,
            retry_at: None,
        }
    }

    /// Recover the two files independently. A missing file after a
    /// failed read is not permission to reset an owner's preferences.
    pub fn retry(&mut self, now: Instant) {
        if (!self.waiting() && self.assistants.is_some())
            || self.retry_at.is_some_and(|next| now < next)
        {
            return;
        }
        self.retry_at = Some(now + RETRY);
        self.assistants = match self.folder.read(ASSISTANTS) {
            Ok(Some(word)) => Some(word.trim() == ON),
            // Keep an initial default or a confirmed Off. Disappearance
            // cannot make an unreadable switch default to On.
            Ok(None) => self.assistants,
            Err(_) => None,
        };
        if !self.waiting() {
            return;
        }
        let Ok(Some(text)) = self.folder.read(FILE) else {
            return;
        };
        // Apply the same per-line checks as open. One bad record
        // must not lock out all the intact devices. A genuinely
        // empty file is how removing the last device is saved.
        let list: Vec<_> = text
            .lines()
            .filter_map(Phone::read)
            .take(LINES + 1)
            .collect();
        if list.len() <= LINES && (text.is_empty() || !list.is_empty()) {
            self.list = list;
            self.storage = Storage::Ready;
            #[cfg(feature = "bluetooth-setup")]
            {
                self.marks = unclaimed::Marks::read(&text);
            }
        }
    }

    pub fn waiting(&self) -> bool {
        matches!(self.storage, Storage::Unread { .. })
    }

    pub fn temporary(&self) -> bool {
        matches!(self.storage, Storage::Temporary)
    }

    pub fn may_pair(&self, assistant: bool) -> bool {
        match self.storage {
            Storage::Ready => true,
            Storage::Unread { allow_temporary } => allow_temporary && !assistant,
            Storage::Temporary => !assistant,
        }
    }

    /// Whether a new key would outlive a restart.
    #[cfg(feature = "bluetooth-setup")]
    pub(crate) fn can_save(&self) -> bool {
        matches!(self.storage, Storage::Ready)
    }

    pub fn allow_temporary(&mut self, on: bool) -> bool {
        if let Storage::Unread { allow_temporary } = &mut self.storage {
            *allow_temporary = on;
            return true;
        }
        false
    }

    pub fn list(&self) -> &[Phone] {
        &self.list
    }

    /// The same for people: each device once, whatever number of keys it has.
    pub fn devices(&self) -> impl Iterator<Item = &Phone> {
        let is_first = |(place, phone): &(usize, &Phone)| {
            self.list[..*place]
                .iter()
                .all(|before| before.id != phone.id)
        };
        let all = self.list.iter().enumerate();
        all.filter(is_first).map(|(_, phone)| phone)
    }

    /// The phone that has this key.
    pub fn find(&self, key: &str) -> Option<&Phone> {
        let sum = sum(key);
        self.list.iter().find(|phone| phone.sum == sum)
    }

    /// Whether this phone could be paired. One that is known already needs no new place.
    pub fn has_room(&self, id: &str) -> bool {
        self.others(id).count() < MOST
    }

    fn others(&self, id: &str) -> impl Iterator<Item = &Phone> {
        self.list.iter().filter(move |phone| phone.id != id)
    }

    /// Let a phone in. The answer is its new key. An earlier one does not count any more.
    /// If the list cannot be saved, nothing changes.
    pub fn add(&mut self, id: &str, name: &str) -> Result<String> {
        self.admit(id, name, Rights::Control)
    }

    /// The same for an assistant. At first it can only look, even if it was known before.
    pub fn add_assistant(&mut self, id: &str, name: &str) -> Result<String> {
        self.admit(id, name, Rights::Assist { may_change: false })
    }

    fn admit(&mut self, id: &str, name: &str, rights: Rights) -> Result<String> {
        if !self.may_pair(rights != Rights::Control) {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        let key = hex(&random::<32>()?);
        let phone = Phone {
            id: id.into(),
            name: name.into(),
            rights,
            sum: sum(&key),
        };
        self.save(self.others(id).cloned().chain([phone]).collect())?;
        Ok(key)
    }

    /// Whether an assistant may change something. The answer is whether there is one with
    /// this `id`.
    pub fn allow(&mut self, id: &str, may_change: bool) -> Result<bool> {
        let mut list = self.list.clone();
        let is_it = |phone: &&mut Phone| phone.id == id && phone.rights != Rights::Control;
        let Some(phone) = list.iter_mut().find(is_it) else {
            return Ok(false);
        };
        phone.rights = Rights::Assist { may_change };
        self.save(list)?;
        Ok(true)
    }

    /// Whether the owner lets assistants in.
    pub fn takes_assistants(&self) -> bool {
        self.assistants == Some(true)
    }

    pub fn switch_assistants(&mut self, on: bool) -> Result<()> {
        let word = if on { ON } else { OFF };
        self.folder.write(ASSISTANTS, &format!("{word}\n"))?;
        self.assistants = Some(on);
        Ok(())
    }

    /// Let a phone in no longer. The answer is whether it was paired.
    pub fn remove(&mut self, id: &str) -> Result<bool> {
        let list: Vec<_> = self.others(id).cloned().collect();
        let known = list.len() < self.list.len();
        if known {
            self.save(list)?;
        }
        Ok(known)
    }

    fn save(&mut self, list: Vec<Phone>) -> Result<()> {
        if matches!(self.storage, Storage::Ready) {
            let text: String = list.iter().map(|phone| self.line(phone)).collect();
            self.folder.write(FILE, &text)?;
        } else {
            self.storage = Storage::Temporary;
        }
        self.list = list;
        self.library.forget_absent(&self.list);
        #[cfg(feature = "bluetooth-setup")]
        self.marks.forget_absent(&self.list);
        Ok(())
    }

    fn line(&self, phone: &Phone) -> String {
        let fields = phone.fields();
        #[cfg(feature = "bluetooth-setup")]
        let fields = [fields, self.marks.fields(phone)].concat();
        format!("{}\n", Value::Object(fields))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::tests::Scratch;
    use std::cell::{Cell, RefCell};
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;

    /// The phones in this folder, for a test that expects no trouble.
    pub fn phones(scratch: &Scratch) -> Phones {
        Phones::open(scratch.folder(), |note| panic!("{note}"))
    }

    #[test]
    fn the_file_has_no_key() {
        let scratch = Scratch::new("phones");
        let mut phones = phones(&scratch);
        let key = phones.add("app-1", "Küche \"neu\"\u{1f4f1}").unwrap();
        assert_eq!(key.len(), 64);
        let text = scratch.folder().read(FILE).unwrap().unwrap();
        assert!(!text.contains(&key), "{text}");
        let known = super::tests::phones(&scratch);
        assert_eq!(known.list(), phones.list());
        assert_eq!(known.find(&key).unwrap().id, "app-1");
        for wrong in ["", &key[1..], &key.to_uppercase(), &hex(&sum(&key))] {
            assert_eq!(known.find(wrong), None);
        }
    }

    #[test]
    fn a_new_key_replaces_the_old_one() {
        let scratch = Scratch::new("phones-again");
        let mut phones = phones(&scratch);
        let first = phones.add("app-1", "Old name").unwrap();
        let other = phones.add("app-2", "Other").unwrap();
        let second = phones.add("app-1", "New name").unwrap();
        assert_eq!(phones.find(&first), None);
        assert_eq!(phones.find(&second).unwrap().name, "New name");
        assert_eq!(phones.list().len(), 2);
        assert!(phones.remove("app-1").unwrap());
        assert!(!phones.remove("app-1").unwrap());
        assert_eq!(phones.find(&second), None);
        assert_eq!(phones.find(&other).unwrap().id, "app-2");
        assert_eq!(super::tests::phones(&scratch).list(), phones.list());
    }

    #[test]
    fn an_assistant_gets_its_rights_from_the_owner() {
        let scratch = Scratch::new("phones-assistant");
        let mut phones = phones(&scratch);
        let phone = phones.add("app-1", "Phone").unwrap();
        let assistant = phones.add_assistant("ai-1", "Assistant").unwrap();
        let rights = |key: &str| super::tests::phones(&scratch).find(key).unwrap().rights;
        assert_eq!(rights(&phone), Rights::Control);
        assert_eq!(rights(&assistant), Rights::Assist { may_change: false });
        assert!(phones.allow("ai-1", true).unwrap());
        assert_eq!(rights(&assistant), Rights::Assist { may_change: true });
        assert!(!phones.allow("app-1", false).unwrap(), "it is a phone");
        assert!(!phones.allow("ai-2", true).unwrap());
        assert_eq!(rights(&phone), Rights::Control);
        // Whoever pairs it again has to allow it again.
        let again = phones.add_assistant("ai-1", "Assistant").unwrap();
        assert_eq!(rights(&again), Rights::Assist { may_change: false });

        assert!(phones.takes_assistants());
        phones.switch_assistants(false).unwrap();
        assert!(!super::tests::phones(&scratch).takes_assistants());
        phones.switch_assistants(true).unwrap();
        assert!(super::tests::phones(&scratch).takes_assistants());
    }

    #[test]
    fn damaged_rights_give_none() {
        let scratch = Scratch::new("phones-rights");
        let key = phones(&scratch).add_assistant("ai-1", "Assistant").unwrap();
        let text = scratch.folder().read(FILE).unwrap().unwrap();
        for damaged in ["\"look\"", "\"\"", "true", "null"] {
            let text = text.replacen("\"looks\"", damaged, 1);
            scratch.folder().write(FILE, &text).unwrap();
            let known = Phones::open(scratch.folder(), |_| {});
            assert_eq!(known.find(&key), None, "{damaged}");
        }
    }

    #[test]
    fn there_is_room_for_a_known_phone() {
        let scratch = Scratch::new("phones-full");
        let mut phones = phones(&scratch);
        for number in 0..MOST {
            assert!(phones.has_room("new"));
            phones.add(&format!("app-{number}"), "Phone").unwrap();
        }
        assert!(!phones.has_room("new"));
        assert!(phones.has_room("app-7"));
    }

    #[test]
    fn a_damaged_line_costs_one_phone() {
        let scratch = Scratch::new("phones-damaged");
        let mut phones = phones(&scratch);
        let keys: Vec<_> = (0..3)
            .map(|number| phones.add(&format!("app-{number}"), "Phone").unwrap())
            .collect();
        let text = scratch.folder().read(FILE).unwrap().unwrap();
        let damaged = text.replacen("app-1\",", "app-1", 1);
        scratch.folder().write(FILE, &damaged).unwrap();
        let notes = RefCell::new(Vec::new());
        let known = Phones::open(scratch.folder(), |note| {
            notes.borrow_mut().push(note.into())
        });
        let found = keys.iter().map(|key| known.find(key).is_some());
        assert_eq!(found.collect::<Vec<_>>(), [true, false, true]);
        let notes: Vec<String> = notes.into_inner();
        assert_eq!(notes, ["1 of the paired phones are not readable"]);
    }

    #[test]
    fn nothing_changes_if_the_list_cannot_be_saved() {
        let scratch = Scratch::new("phones-unsaved");
        let mut phones = phones(&scratch);
        let key = phones.add("app-1", "Phone").unwrap();
        std::fs::remove_dir_all(scratch.path()).unwrap();
        assert!(phones.add("app-1", "Again").is_err());
        assert!(phones.remove("app-1").is_err());
        assert_eq!(phones.find(&key).unwrap().name, "Phone");
    }

    #[test]
    fn assistants_stay_out_if_nobody_can_read_the_switch() {
        let scratch = Scratch::new("phones-switch");
        assert!(phones(&scratch).takes_assistants(), "nobody has chosen yet");
        phones(&scratch).switch_assistants(false).unwrap();
        let file = scratch.path().join(ASSISTANTS);
        set_permissions(&file, Permissions::from_mode(0o000)).unwrap();
        let unread = Phones::open(scratch.folder(), |_| ());
        set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        assert!(!unread.takes_assistants());
        phones(&scratch).switch_assistants(true).unwrap();
        assert!(phones(&scratch).takes_assistants());
    }

    #[test]
    fn damaged_switches_cannot_enable_assistants() {
        let scratch = Scratch::new("phones-assistant-switch");
        for value in ["", "Of", "Unknown", "Off\nOn"] {
            scratch.folder().write(ASSISTANTS, value).unwrap();
            assert!(!phones(&scratch).takes_assistants());
        }
    }

    #[test]
    fn retry_recovers_intact_records_and_rechecks_the_switch_independently() {
        let scratch = Scratch::new("phones-retry");
        let folder = scratch.folder();
        let mut original = phones(&scratch);
        let key = original.add("mine", "Phone").unwrap();
        let assistant = original.add_assistant("other", "Reader").unwrap();
        original.switch_assistants(true).unwrap();
        let list = folder.read(FILE).unwrap().unwrap() + "broken\n";
        let hide = |name: &str| {
            let path = scratch.path().join(name);
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(path).unwrap();
        };
        hide(FILE);
        hide(ASSISTANTS);
        let mut recovering = Phones::open(scratch.folder(), |_| ());
        let now = Instant::now();
        std::fs::remove_dir(scratch.path().join(FILE)).unwrap();
        recovering.retry(now); // Still missing.
        assert!(recovering.waiting());
        folder.write(FILE, &list).unwrap();
        recovering.retry(now + RETRY);
        assert!(!recovering.waiting());
        assert_eq!(recovering.find(&key).unwrap().id, "mine");
        assert_eq!(
            recovering.find(&assistant).unwrap().rights,
            Rights::Assist { may_change: false }
        );
        assert_eq!(folder.read(FILE).unwrap().unwrap(), list);
        assert!(!recovering.takes_assistants());
        std::fs::remove_dir(scratch.path().join(ASSISTANTS)).unwrap();
        recovering.retry(now + 2 * RETRY); // A vanished switch cannot enable it.
        assert!(!recovering.takes_assistants());
        folder.write(ASSISTANTS, "On\n").unwrap();
        recovering.retry(now + 3 * RETRY);
        assert!(recovering.takes_assistants());
        hide(ASSISTANTS);
        let mut closed = Phones::open(scratch.folder(), |_| ());
        std::fs::remove_dir(scratch.path().join(ASSISTANTS)).unwrap();
        folder.write(ASSISTANTS, "Off\n").unwrap();
        closed.retry(now);
        assert!(!closed.takes_assistants());

        // The list and switch may become available together. Recheck
        // an apparently absent preference before restoring assistants.
        std::fs::remove_file(scratch.path().join(ASSISTANTS)).unwrap();
        hide(FILE);
        let mut changed = Phones::open(scratch.folder(), |_| ());
        std::fs::remove_dir(scratch.path().join(FILE)).unwrap();
        folder.write(FILE, &list).unwrap();
        folder.write(ASSISTANTS, "Off").unwrap();
        changed.retry(now);
        assert!(!changed.waiting());
        assert!(!changed.takes_assistants());
    }

    #[test]
    fn a_list_that_cannot_be_read_stays() {
        let scratch = Scratch::new("phones-unread");
        let key = phones(&scratch).add("app-1", "Phone").unwrap();
        let allow = |mode| {
            let file = scratch.path().join(FILE);
            set_permissions(file, Permissions::from_mode(mode)).unwrap();
        };
        allow(0);
        let notes = Cell::new(0);
        let mut unread = Phones::open(scratch.folder(), |_| notes.set(notes.get() + 1));
        allow(0o600);
        // Preserve a way to use a phone when the list cannot recover.
        assert!(unread.add("app-2", "Other").is_err());
        assert!(unread.allow_temporary(true));
        assert!(unread.add_assistant("other", "Assistant").is_err());
        let other = unread.add("app-2", "Other").unwrap();
        unread.retry(Instant::now());
        assert_eq!(unread.find(&other).unwrap().id, "app-2");
        assert_eq!(unread.find(&key), None);
        assert!(unread.remove("app-2").unwrap());
        unread.retry(Instant::now() + RETRY);
        assert_eq!(unread.find(&key), None);
        assert_eq!((unread.find(&other), notes.get()), (None, 1));
        let after_restart = phones(&scratch);
        assert_eq!(after_restart.find(&key).unwrap().id, "app-1");
        assert_eq!(after_restart.list().len(), 1);
    }
}
