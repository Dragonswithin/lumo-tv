// SPDX-License-Identifier: GPL-2.0-or-later
//! One private compositor for this receiver, prepared during startup.
mod launch;
mod movie;
mod pages;
mod pipes;

// Keep the receiver's C library independent of the optional window.
// Only the ARM launcher ever checks the TV's physical memory layout.
#[cfg(target_arch = "arm")]
#[allow(dead_code)]
#[path = "../../line/src/graphics.rs"]
mod layout;

#[cfg(not(target_arch = "arm"))]
mod layout {
    pub fn board_matches() -> bool {
        false
    }
}

pub use launch::Service;
pub use movie::Movie;
pub use pipes::Pipes;

pub fn start() -> Option<(Service, Pipes)> {
    if !layout::board_matches() {
        eprintln!("lumo-cast: graphics memory layout unavailable");
        return None;
    }
    match launch::start() {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("lumo-cast: graphics unavailable: {}", error.kind());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cast_and_web_windows_cannot_alias_each_other_or_the_fallback() {
        use crate::frames::{COUNT, FRAME, OFFSET};
        let web = 64 << 20;
        let graphics = 96 << 20;
        let fallback = 128 << 20;
        let bytes = FRAME * COUNT;
        for (start, end) in [(OFFSET, web), (web, graphics), (graphics, fallback)] {
            assert!(start.is_multiple_of(4096));
            assert!(start + bytes <= end);
        }
        assert!(fallback + FRAME * 2 <= 226 << 20);
    }
}
