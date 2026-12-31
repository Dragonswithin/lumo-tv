// SPDX-License-Identifier: GPL-2.0-or-later
//! The keymap of a virtual keyboard, made by libxkbcommon and given to the compositor. It
//! comes from a checked layout name (`named`, for `input`) or from our own text (`read`, for
//! `typing`). It also has the state of the modifiers, which the compositor expects after
//! each key. The compositor gets the whole keymap, so it needs no layout files for it.
use crate::invalid;
use crate::layer::private_file;
use crate::wire::Wire;
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::{Result, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::ptr::NonNull;

#[repr(C)]
struct Names {
    rules: *const c_char,
    model: *const c_char,
    layout: *const c_char,
    variant: *const c_char,
    options: *const c_char,
}

type Handle = *mut c_void;
#[link(name = "xkbcommon")]
unsafe extern "C" {
    fn xkb_context_new(flags: u32) -> Handle;
    fn xkb_context_unref(context: Handle);
    fn xkb_keymap_new_from_names(context: Handle, names: *const Names, flags: u32) -> Handle;
    fn xkb_keymap_new_from_string(
        context: Handle,
        text: *const c_char,
        format: u32,
        flags: u32,
    ) -> Handle;
    fn xkb_keymap_get_as_string(keymap: Handle, format: u32) -> *mut c_char;
    fn xkb_keymap_unref(keymap: Handle);
    fn xkb_state_new(keymap: Handle) -> Handle;
    fn xkb_state_update_key(state: Handle, key: u32, direction: u32) -> u32;
    pub(crate) fn xkb_state_serialize_mods(state: Handle, components: u32) -> u32;
    fn xkb_state_serialize_layout(state: Handle, components: u32) -> u32;
    fn xkb_state_unref(state: Handle);
    #[cfg(test)]
    pub(crate) fn xkb_state_key_get_one_sym(state: Handle, key: u32) -> u32;
    #[cfg(test)]
    pub(crate) fn xkb_state_key_get_utf32(state: Handle, key: u32) -> u32;
}

/// XKB_KEYMAP_FORMAT_TEXT_V1, which is also the number that Wayland has for it.
const FORMAT: u32 = 1;

/// The live state, which keeps its keymap.
pub(crate) struct Keymap(NonNull<c_void>);

impl Drop for Keymap {
    fn drop(&mut self) {
        // SAFETY: This uniquely owns the reference returned by xkb_state_new.
        unsafe { xkb_state_unref(self.0.as_ptr()) }
    }
}

impl Keymap {
    /// `device` is the virtual keyboard that gets it.
    pub fn named(
        wire: &Wire,
        device: u32,
        dir: &Path,
        layout: &str,
        variant: &str,
    ) -> Result<Self> {
        let valid = |name: &str| {
            name.len() <= 64
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        };
        if layout.is_empty() || !valid(layout) || !valid(variant) {
            return Err(invalid("invalid XKB layout or variant"));
        }
        let layout = CString::new(layout).unwrap();
        let variant = CString::new(variant).unwrap();
        let names = Names {
            rules: c"evdev".as_ptr(),
            model: c"pc105".as_ptr(),
            layout: layout.as_ptr(),
            variant: variant.as_ptr(),
            options: c"".as_ptr(),
        };
        // SAFETY: All strings live beyond this call, which keeps none of them.
        Self::make(wire, device, dir, |context| unsafe {
            xkb_keymap_new_from_names(context, &names, 0)
        })
    }

    pub fn read(wire: &Wire, device: u32, dir: &Path, text: &str) -> Result<Self> {
        let text = CString::new(text).map_err(|_| invalid("keymap text"))?;
        // SAFETY: The text lives beyond this call, which keeps none of it.
        Self::make(wire, device, dir, |context| unsafe {
            xkb_keymap_new_from_string(context, text.as_ptr(), FORMAT, 0)
        })
    }

    fn make(
        wire: &Wire,
        device: u32,
        dir: &Path,
        compile: impl FnOnce(Handle) -> Handle,
    ) -> Result<Self> {
        let (mut file, _) = private_file(dir, 0)?;
        // SAFETY: The state keeps a keymap reference. The serialized string is malloc'd.
        let (state, text) = unsafe {
            let context = xkb_context_new(0);
            if context.is_null() {
                return Err(invalid("XKB context"));
            }
            let map = compile(context);
            xkb_context_unref(context);
            if map.is_null() {
                return Err(invalid("XKB keymap"));
            }
            let state = NonNull::new(xkb_state_new(map));
            let p = xkb_keymap_get_as_string(map, FORMAT);
            xkb_keymap_unref(map);
            let text = if p.is_null() {
                None
            } else {
                let bytes = CStr::from_ptr(p).to_bytes_with_nul().to_vec();
                libc::free(p.cast());
                Some(bytes)
            };
            (Self(state.ok_or_else(|| invalid("XKB state"))?), text)
        };
        let text = text.ok_or_else(|| invalid("keymap text"))?;
        file.write_all(&text)?;
        wire.request(device, 0, &[FORMAT, text.len() as u32], Some(file.as_fd()))?;
        Ok(state)
    }

    /// After each key. The compositor hears of the modifiers if they have changed.
    pub fn update(&mut self, wire: &Wire, device: u32, code: u32, pressed: u32) -> Result<()> {
        let state = self.0.as_ptr();
        // SAFETY: Only this seat accesses the live XKB state. XKB codes
        // start at eight while both evdev and Wayland keys start at zero.
        let mods = unsafe {
            if xkb_state_update_key(state, code + 8, pressed) == 0 {
                return Ok(());
            }
            [
                xkb_state_serialize_mods(state, 1),
                xkb_state_serialize_mods(state, 2),
                xkb_state_serialize_mods(state, 4),
                xkb_state_serialize_layout(state, 128),
            ]
        };
        wire.send(device, 2, &mods)
    }

    #[cfg(test)]
    pub fn state(&self) -> Handle {
        self.0.as_ptr()
    }
}
