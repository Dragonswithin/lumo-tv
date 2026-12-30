// SPDX-License-Identifier: GPL-2.0-or-later
//! Keep the first eight distinct mismatch groups for one worker visit.
//! The reader never copies the unexpected piece or any event payload.
use lumo_line::radio::end::{BUCKETS, SIZE, write_mismatches};
use std::sync::Mutex;

type Rows = [([u8; 8], u32); BUCKETS];
static ROWS: Mutex<Rows> = Mutex::new([([0; 8], 0); BUCKETS]);

/// Called for an interrupt continuation only, before discarding the
/// unfinished event. Complete interleaved events are counted elsewhere.
pub fn event_mismatch(held: &[u8], piece_len: usize) {
    if let Ok(mut rows) = ROWS.try_lock() {
        record(&mut rows, held, piece_len);
    }
}

fn record(rows: &mut Rows, held: &[u8], piece_len: usize) {
    let &[event, length, ..] = held else { return };
    let announced = usize::from(length) + 2;
    if held.len() >= announced || !(1..=16).contains(&piece_len) {
        return;
    }
    // Only LE Meta has a subevent. Only legacy, directed and extended
    // advertising reports have a report count at the following offset.
    let subevent = if event == 0x3e {
        held.get(2).copied().unwrap_or(0)
    } else {
        0
    };
    let reports = if matches!(subevent, 0x02 | 0x0b | 0x0d) {
        held.get(3).copied().unwrap_or(0)
    } else {
        0
    };
    let tail = u8::from(piece_len < 16 && piece_len == announced % 16);
    let [a, b] = (announced as u16).to_le_bytes();
    let [c, d] = ((held.len() + piece_len) as u16).to_le_bytes();
    let key = [event, subevent, reports, tail, a, b, c, d];
    if let Some((fields, count)) = rows.iter_mut().find(|(k, n)| *n == 0 || *k == key) {
        *fields = key;
        *count = count.saturating_add(1);
    }
}

pub(super) fn write(raw: &mut [u8; SIZE]) {
    // A panic can occur with this lock held. Do not wait or allocate.
    if let Ok(rows) = ROWS.try_lock() {
        write_mismatches(raw, &rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::radio::end::Report;

    fn display(rows: &Rows) -> String {
        let mut raw = [0; SIZE];
        write_mismatches(&mut raw, rows);
        let report = Report(raw);
        report.mismatches().unwrap().to_string()
    }

    #[test]
    fn totals_include_header_and_new_piece_and_ignore_payload() {
        let mut rows = Rows::default();
        let mut held = [0; 16];
        held[..4].copy_from_slice(&[62, 43, 2, 1]);
        record(&mut rows, &held, 13);
        held[4..].fill(255);
        record(&mut rows, &held, 13);
        record(&mut rows, &held, 5);
        held[..4].copy_from_slice(&[62, 30, 2, 2]);
        record(&mut rows, &held, 5);
        held[..4].copy_from_slice(&[62, 20, 3, 100]);
        record(&mut rows, &held, 16);
        held[..4].copy_from_slice(&[14, 20, 2, 200]);
        record(&mut rows, &held, 16);
        assert!(display(&rows).ends_with(concat!(
            " 62/2/1/45/29/1/2 62/2/1/45/21/0/1 62/2/2/32/21/0/1",
            " 62/3/0/22/32/0/1 14/0/0/22/32/0/1"
        )));
    }

    #[test]
    fn no_wrap_and_no_eviction_when_the_eight_slots_fill() {
        let mut rows = Rows::default();
        for invalid in [&[][..], &[62], &[62, 0]] {
            record(&mut rows, invalid, 8);
        }
        let mut held = [0; 256];
        held[..4].copy_from_slice(&[62, 255, 13, 1]);
        record(&mut rows, &held, 0);
        record(&mut rows, &held, 17);
        for n in 1..=9 {
            held[3] = n;
            record(&mut rows, &held, 16);
        }
        rows[0].1 = u32::MAX;
        for n in [1, 8] {
            held[3] = n;
            record(&mut rows, &held, 16);
        }
        let text = display(&rows);
        assert_eq!(text.matches(" 62/13/").count(), 8);
        assert!(text.contains(" 62/13/1/257/272/0/4294967295"));
        assert!(text.ends_with(" 62/13/8/257/272/0/2"));
    }
}
