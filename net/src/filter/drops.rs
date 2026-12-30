// SPDX-License-Identifier: GPL-2.0-or-later
//! Reads how many packets for the TV its filter has dropped, for the menu.
//!
//! The kernel counts for each entry of a table. `dropped` asks for the present table of both
//! families, finds the entry that ends the list for incoming packets and takes its number. It
//! changes nothing, and it trusts nothing about the place or the form of that entry, because
//! somebody else can have replaced the table.
use super::*;
use crate::system::table_entries;

/// Only INPUT's final DROP counts. A return from the home chain can reach the very same
/// rule. FORWARD also ends in DROP and has its own counter.
fn incoming_drops(family: Family, info: &[u8; 84], rules: &[u8]) -> Option<u64> {
    let number = |at| u32::from_ne_bytes(info[at..at + 4].try_into().unwrap());
    if number(32) != HOOKS || number(80) as usize != rules.len() {
        return None;
    }
    // GET_INFO puts the hook offsets after valid_hooks, then the underflow offsets.
    let at = number(36 + (PLACES + COMING) * 4) as usize;
    let entry = rules.get(at..)?;
    let end = family.size();
    let pos = family.sizes();
    let target = u16::from_ne_bytes(entry.get(pos..pos + 2)?.try_into().ok()?) as usize;
    let next = u16::from_ne_bytes(entry.get(pos + 2..pos + 4)?.try_into().ok()?) as usize;
    // The kernel writes the target's name over its internal pointer. Padding is unspecified.
    let policy = entry.get(end..next)?;
    if target != end
        || policy.len() != HEAD + STEP
        || usize::from(u16::from_ne_bytes(policy[..2].try_into().ok()?)) != policy.len()
        || policy[2] != 0
        || policy[HEAD..HEAD + 4] != DROP.to_ne_bytes()
    {
        return None;
    }
    Some(u64::from_ne_bytes(
        entry.get(end - 16..end - 8)?.try_into().ok()?,
    ))
}

/// Read only on request. If either table is unavailable, avoid displaying a partial total.
pub fn dropped() -> Option<u64> {
    [Family::V4, Family::V6]
        .into_iter()
        .try_fold(0u64, |total, family| {
            let (info, entries) = table_entries(family == Family::V6, &filter_name()).ok()?;
            Some(total.saturating_add(incoming_drops(family, &info, entries.get(40..)?)?))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(bytes: &[u8], at: usize) -> usize {
        u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
    }

    #[test]
    fn read_only_the_incoming_policy_packet_count() {
        for family in [Family::V4, Family::V6] {
            let table = Table {
                coming: vec![Rule::new(What::Known, Then::Accept)],
                ..Table::default()
            };
            let t = bytes(family, &table);
            let mut info = [0; 84];
            info[..36].copy_from_slice(&t[..36]);
            info[36..76].copy_from_slice(&t[44..84]);
            info[76..].copy_from_slice(&t[36..44]);
            let mut entries = t[TOP..].to_vec();
            let policy = number(&info, 60);
            let packets = policy + family.size() - 16;
            entries[packets..packets + 8].copy_from_slice(&4_400_000_000u64.to_ne_bytes());
            entries[packets + 8..packets + 16].fill(42);
            let forwarded = number(&info, 64) + family.size() - 16;
            entries[forwarded..forwarded + 8].fill(1);
            entries[policy + family.size() + 4] = 1;
            assert_eq!(incoming_drops(family, &info, &entries), Some(4_400_000_000));
            assert_eq!(incoming_drops(family, &info, &entries[..packets]), None);
            entries[policy + family.size() + HEAD] ^= 1;
            assert_eq!(incoming_drops(family, &info, &entries), None);
            info[60..64].fill(255);
            assert_eq!(incoming_drops(family, &info, &entries), None);
        }
    }
}
