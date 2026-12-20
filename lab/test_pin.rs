// SPDX-License-Identifier: GPL-2.0-or-later
//! Only copied into a disposable test source tree. No switch, fixed
//! PIN or test endpoint exists in the interactive build.
pub fn generate() -> crate::Result<u16> {
    println!("LUMO disposable pairing fixture");
    env!("LAB_TEST_DIGITS").parse().map_err(|_| "BUSY")
}

// Let the disposable UI test type its own on-screen Quick Connect code.
// Never log the digits or expose the underlying server secret or token.
pub fn link_screen(code: Option<&str>) -> crate::Result<()> {
    let page = crate::uio::Device::open("virtual-media")?.map(0, 4096)?;
    let value = match code {
        Some(digits) => digits.parse::<u32>().map_err(|_| "invalid test code")? + 1,
        None => 0,
    };
    page.put_word(20, value);
    Ok(())
}
