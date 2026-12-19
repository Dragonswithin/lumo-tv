// SPDX-License-Identifier: GPL-2.0-or-later
//! Only copied into a disposable test source tree. No switch, fixed
//! PIN or test endpoint exists in the interactive build.
pub fn generate() -> crate::Result<u16> {
    println!("LUMO disposable pairing fixture");
    env!("LAB_TEST_DIGITS").parse().map_err(|_| "BUSY")
}
