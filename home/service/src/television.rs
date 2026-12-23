// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV as a phone sees it.
//!
//! Most values belong to the TV's settings service. A few belong to its manager, which
//! is Lumo now: the paired phones, the versions of some programs, and the numbers that
//! VIZIO gave this TV. `Television` answers for those itself and hands every other
//! path on. A phone's request always goes through it (service.rs).
use crate::phones::Phones;
use lumo_home::apps::List;
use lumo_home::status::Refusal;
use lumo_home::tv::{Reading, Tv};
use serde_json::{Value, json};

const PHONES: &str = "tv_settings/system/mobile_devices/paired_devices";
const REMOVE: &str = "tv_settings/system/mobile_devices/delete_paired_device";
const NEW_NUMBER: &str = "tv_settings/system/reset_and_admin/advertising/tvad_id_reset";
const ABOUT: &str = "tv_settings/system/system_information/tv_information/";
/// 1 if the TV is on and 0 in the standby of Quick Start. In all other states, the TV
/// refuses to say.
pub const POWER: &str = "state/device/power_mode";

/// The TV, with what only its manager needs of it.
pub trait Host: Tv {
    /// Return keys that the TV has handed to its manager, so it does with them what it
    /// does without one. The keys do not come back a second time.
    fn give_back(&mut self, keys: &Value) -> Result<(), Refusal>;
}

/// Whether the TV says that it is on. Its programs also run in the standby of Quick Start,
/// and for a moment while the TV turns itself off.
pub fn is_on(tv: &mut impl Tv) -> bool {
    tv.read(POWER).is_ok_and(|power| power.value == 1)
}

pub struct Television<'a, T> {
    pub tv: &'a mut T,
    pub phones: &'a mut Phones,
}

impl<T: Tv> Television<'_, T> {
    fn paired(&self) -> Value {
        let phones = self.phones.list();
        phones
            .map(|phone| json!({"DEVICE ID": phone.id, "DEVICE NAME": phone.name}))
            .collect()
    }

    /// The version of a program that the TV can run.
    fn program(&mut self, name: &str) -> Result<Reading, Refusal> {
        let versions = self.tv.read("system/binaries/version")?.value;
        Ok(versions[name].clone().into())
    }

    fn remove(&mut self, id: &Value) -> Result<(), Refusal> {
        let id = id.as_str().ok_or(Refusal::TYPE_ERROR)?;
        if id.is_empty() {
            return Err(Refusal::INVALID_PARAMETER);
        }
        match self.phones.remove(id) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refusal::OUT_OF_RANGE),
            Err(_) => Err(Refusal::FAILURE),
        }
    }
}

impl<T: Tv> Tv for Television<'_, T> {
    fn read(&mut self, path: &str) -> Result<Reading, Refusal> {
        if path == PHONES {
            return Ok(self.paired().into());
        }
        match path.strip_prefix(ABOUT) {
            Some("scpl_version") => Ok(Value::from(env!("CARGO_PKG_VERSION")).into()),
            // VIZIO's own number of this TV, for its services.
            Some("device_instance_id") => Err(Refusal::NOT_SUPPORTED),
            // Without an answer the original has no version either.
            Some("airplay_version") => Ok(self
                .tv
                .read("airplay/property?prop=sdkBuildVersion")
                .unwrap_or_default()),
            // The original's word for a program that is not there.
            Some("appletv_version") => Ok(Value::from("0.0.0").into()),
            Some("chromium_version") => self.program("CONJURE"),
            Some("viziondk_version") => self.program("VIZIONDK"),
            _ => self.tv.read(path),
        }
    }

    fn write(&mut self, path: &str, kind: &str, value: &Value) -> Result<(), Refusal> {
        match path {
            REMOVE => self.remove(value),
            // Nobody gets an advertising number from Lumo, so there is none to replace.
            // The TV does not know this path. It leaves the number to its manager.
            NEW_NUMBER => Ok(()),
            _ => self.tv.write(path, kind, value),
        }
    }

    fn press(&mut self, keys: &Value) -> Result<(), Refusal> {
        self.tv.press(keys)
    }

    fn apps(&mut self) -> List {
        self.tv.apps()
    }
}
