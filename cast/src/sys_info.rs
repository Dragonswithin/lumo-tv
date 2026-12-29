// SPDX-License-Identifier: GPL-2.0-or-later
//! What Google's receiver wants to know about the device: `CastSysInfo` of `chromecast/public`.
//!
//! Without an answer the receiver takes the TV for a developer's device and opens Chrome's
//! debugging port to the network. So this says that it is a finished product. The serial number
//! stays empty, and the receiver then uses the network address, which every device at home sees anyway.
//!
//! The receiver also asks for the model through its board-name field
//! when preparing protected playback. Use the same actual TV model for
//! both requests. This supplies no serial number, licence or credentials.
use crate::cxx::{List, Object, Table, Text, This, end};
use std::ffi::c_void;

const PRODUCTION: i32 = 2;

#[repr(C)]
struct Info {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    build_type: extern "C" fn(This) -> i32,
    release_channel: extern "C" fn(This) -> Text,
    serial_number: extern "C" fn(This) -> Text,
    product_name: extern "C" fn(This) -> Text,
    device_model: extern "C" fn(This) -> Text,
    board_name: extern "C" fn(This) -> Text,
    board_revision: extern "C" fn(This) -> Text,
    manufacturer: extern "C" fn(This) -> Text,
    system_build: extern "C" fn(This) -> Text,
    country: extern "C" fn(This) -> Text,
    languages: extern "C" fn(This) -> List,
    wifi: extern "C" fn(This) -> Text,
    access_point: extern "C" fn(This) -> Text,
}

extern "C" fn build_type(_: This) -> i32 {
    PRODUCTION
}
extern "C" fn stable(_: This) -> Text {
    "stable-channel".into()
}
extern "C" fn model(_: This) -> Text {
    "M60-D1".into()
}
extern "C" fn maker(_: This) -> Text {
    "VIZIO".into()
}
extern "C" fn nothing(_: This) -> Text {
    "".into()
}
/// The language of the receiver's own pages, until a phone names another one. Lumo's menus are in
/// English too. The receiver takes the first of the list without a look at its length.
extern "C" fn languages(_: This) -> List {
    List::of("en-US")
}
/// The one object is part of the library, so there is nothing to give back.
unsafe extern "C" fn keep(_: This) {}

static INFO: Table<Info> = Table {
    offset: 0,
    kind: 0,
    calls: Info {
        end,
        free: keep,
        build_type,
        release_channel: stable,
        serial_number: nothing,
        product_name: model,
        device_model: model,
        board_name: model,
        board_revision: nothing,
        manufacturer: maker,
        system_build: nothing,
        country: nothing,
        languages,
        wifi: nothing,
        access_point: nothing,
    },
};
static THE_INFO: Object<Info, ()> = Object {
    calls: &INFO.calls,
    data: (),
};

#[unsafe(export_name = "_ZN10chromecast16CastSysInfoShlib6CreateERKNSt3__16vectorINS1_12basic_stringIcNS1_11char_traitsIcEENS1_9allocatorIcEEEENS6_IS8_EEEE")]
extern "C" fn create(_: This) -> *const c_void {
    (&raw const THE_INFO).cast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_receiver_gets_the_same_real_model_without_a_device_identifier() {
        let info = THE_INFO.calls;
        let this = (&raw const THE_INFO).cast_mut().cast();
        for read in [info.product_name, info.device_model, info.board_name] {
            assert_eq!(read(this).short_bytes(), b"M60-D1");
        }
        assert!((info.serial_number)(this).short_bytes().is_empty());
    }
}
