// SPDX-License-Identifier: GPL-2.0-or-later
//! In the M60-D1 guest, selecting Cast from HDMI-1 changed the Settings
//! layout and both input lists. The separate physical leaf stayed on
//! HDMI-1. A third field, the source type, identified Cast. Do not
//! apply this interpretation to unrelated requests.
use super::{AppsInput, Input, Snapshot};

/// An exact comparison target for an acknowledged request. It is never
/// returned as an observation. Only independently read rows can be used.
#[must_use]
pub struct CastOnHdmi1 {
    expected: Vec<Input>,
    cast: usize,
}

/// One reading is insufficient. A second list / leaf / type / list exchange
/// must agree before the caller receives a source or can check again.
#[must_use]
pub struct CastSample {
    check: CastOnHdmi1,
    observed: Vec<Input>,
}

impl CastOnHdmi1 {
    pub(crate) fn new(start: &Snapshot) -> Option<Self> {
        let physical = &start.rows[start.selected];
        if physical.cname != "hdmi1"
            || !physical.enabled
            || !physical.visible
            || start.apps_input()? != (AppsInput::Cast, false)
        {
            return None;
        }
        let mut expected = start.rows.clone();
        let cast = expected.iter().position(|row| row.cname == "cast")?;
        expected[start.selected].selected = false;
        expected[cast].selected = true;
        Some(Self { expected, cast })
    }

    pub fn sample(
        self,
        before: Vec<Input>,
        physical: &str,
        source_type: &str,
        after: &[Input],
    ) -> Option<CastSample> {
        (is_cast(physical, source_type) && before == self.expected && after == before).then_some(
            CastSample {
                check: self,
                observed: before,
            },
        )
    }
}

fn is_cast(physical: &str, source_type: &str) -> bool {
    physical == "hdmi1" && source_type.eq_ignore_ascii_case("cast")
}

impl CastSample {
    pub fn confirm(
        self,
        before: &[Input],
        physical: &str,
        source_type: &str,
        after: &[Input],
    ) -> Option<(CastOnHdmi1, Snapshot)> {
        if !is_cast(physical, source_type) || before != self.observed || after != before {
            return None;
        }
        let snapshot = Snapshot {
            rows: self.observed,
            selected: self.check.cast,
        };
        Some((self.check, snapshot))
    }
}
