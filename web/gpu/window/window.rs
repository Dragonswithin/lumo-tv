// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the ARM graphics driver sees this surface. Reuse Lumo's DirectFB
//! calling convention, with separate frames and a private presentation socket.
//! Neither the receiver nor any of its media code is linked.
#![cfg(all(target_arch = "arm", target_env = "gnu"))]

#[path = "../../../cast/src/directfb.rs"]
mod directfb;
#[path = "../../../cast/src/old_libc.rs"]
mod old_libc;

mod cxx {
    pub type This = *mut std::ffi::c_void;
}

mod frames {
    #[cfg(not(feature = "cast"))]
    pub use super::slots::OFFSET;
    pub use super::slots::{COUNT, FRAME, HEIGHT, MEMORY, ROW, WIDTH};
    // The two programs may be alive together. Their windows cannot
    // share any scanout buffer, including the one currently being drawn.
    #[cfg(feature = "cast")]
    pub const OFFSET: u32 = 96 << 20;
    #[cfg(feature = "cast")]
    const _: () = {
        assert!(super::slots::OFFSET + COUNT * FRAME <= OFFSET);
        assert!(OFFSET + COUNT * FRAME <= 128 << 20);
    };
    pub const SCREEN: i32 = 1;
    pub const SHOWN: u8 = 0;
}

#[allow(dead_code)]
#[path = "../../../line/src/graphics.rs"]
mod slots;

// No device diagnostics or page data ever belong in the frame stream.
fn say(_: &str) {}
