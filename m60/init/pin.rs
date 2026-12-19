// SPDX-License-Identifier: GPL-2.0-or-later
//! Short-lived PIN shown only on the setup screen.
pub fn generate() -> crate::Result<u16> {
    // Rejection sampling keeps all four-digit values equally likely.
    loop {
        let mut bytes = [0; 2];
        getrandom::fill(&mut bytes).map_err(|_| "BUSY")?;
        if let Some(code) = reduce(u16::from_le_bytes(bytes)) {
            return Ok(code);
        }
    }
}

fn reduce(n: u16) -> Option<u16> {
    (n < 60000).then_some(n % 10000)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_codes_including_leading_zeros_have_the_same_count() {
        let mut counts = [0u8; 10000];
        for value in 0..=u16::MAX {
            if let Some(code) = reduce(value) {
                counts[usize::from(code)] += 1;
            }
        }
        assert_eq!(counts, [6; 10000]);
    }
}
