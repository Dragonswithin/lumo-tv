// SPDX-License-Identifier: GPL-2.0-or-later
//! The start of the two picture chips after the TV was switched on.
//!
//! The loader has already started their firmware. `picture` calls `set_up_processor` at once
//! and the rest when `pulse` has waited for the converter: `set_up_converter` first and
//! `end_logo` when everything else is ready.
//!
//! The converter works with many panels. Its firmware has a list of what each of them
//! needs, such as the limits of the lamps, so Lumo has no such values. The converter only
//! has to know which panel it drives. It keeps that in a memory of its own, without power
//! and for years. Every write wears this memory a little, so `set_up_converter` only writes
//! there if it is empty.
use crate::chips::Chips;
use crate::edid;
use crate::format::Formats;
use crate::note;

/// Functions of the picture processor.
mod chip {
    use crate::chip::Call;
    /// Lets the processor watch the cables of its sockets. It shows the TV to each device that is
    /// plugged in.
    pub const PRESENT: Call = Call::picture("SetHDMI_ActiveHPD");
    /// Takes a source and how much its line has to be amplified.
    pub const EQUALIZER: Call = Call::picture("SetFixedEQ");
    /// Lets the output follow the rate of the source.
    pub const FOLLOW_RATE: Call = Call::picture("SyncLockEnable");
    pub const LOGO: Call = Call::picture("EnableOSD3");
}

/// Messages to the converter.
mod converter {
    pub const LOGO: u16 = 0x010e;
    pub const PROCESSOR: u16 = 0x0113;
    /// Saves four bytes that have no meaning for the converter, and with them everything
    /// else that it has heard so far.
    pub const LEAVE_MARK: u16 = 0x031b;
    pub const MARK: u16 = 0x031c;
    pub const PANEL: u16 = 0x0404;
    pub const SWAY: u16 = 0x0409;
    pub const CARD: u16 = 0x0514;
    pub const READ_CARD: u16 = 0x0515;
    /// Switches one part of the converter on or off.
    pub const PART: u16 = 0x051b;
    pub const SOCKET_ON: u16 = 0x051d;
}

/// The converter's number for the TV's main chip.
const MAIN_CHIP: u8 = 2;
/// The converter's number for its receiver behind HDMI-5, the same as for that source.
const RECEIVER: u8 = 6;
/// The mark in the converter's memory after Lumo has written there.
const LUMO: [u8; 4] = *b"Lumo";
/// The clock of the lines to the panel sways a little all the time. That spreads what
/// they radiate over many frequencies, so that they disturb no radio, such as the TV's
/// own Wi-Fi. This board needs it on, this far (0 to 7) and this fast (0 to 7). The last
/// value means at once.
const SWAY: [u8; 4] = [4, 5, 1, 1];
/// The picture processor's name for the HDMI-2 socket, whose line is not amplified.
const HDMI_2: u32 = 0x20;

/// Prepare the picture processor and its sockets.
pub fn set_up_processor(chips: &Chips) {
    chips.call(chip::FOLLOW_RATE, &[1]);
    chips.call(chip::EQUALIZER, &[HDMI_2, 0]);
    chips.call(chip::PRESENT, &[1]);
}

/// Prepare the converter, which has not heard any setting yet. `panel` is its number for the
/// panel.
pub fn set_up_converter(chips: &Chips, panel: Option<u8>) {
    remind(chips, panel);
    chips.tell(converter::SWAY, &SWAY);
}

/// Take the maker's logo away. The converter and the picture processor have one each.
pub fn end_logo(chips: &Chips) {
    chips.tell(converter::LOGO, &[0]);
    chips.call(chip::LOGO, &[0]);
}

/// Tell the converter what it drives if its memory is empty. It uses that from its next
/// start on.
fn remind(chips: &Chips, panel: Option<u8>) {
    match chips.converter.ask(converter::MARK, &[]) {
        Ok(mark) if mark == [0; 4] => {}
        Ok(_) => return,
        Err(error) => return note!("picture: the memory of the converter: {error}"),
    }
    let Some(panel) = panel else {
        return note!("picture: nobody knows the number of the panel");
    };
    note!("picture: the converter's memory is empty, it drives panel {panel}");
    chips.tell(converter::PROCESSOR, &[MAIN_CHIP]);
    chips.tell(converter::PANEL, &[panel]);
    chips.tell(converter::LEAVE_MARK, &LUMO);
}

/// Tell the devices on HDMI-5 what the TV can do. The converter only gets this if it has
/// something else, because a new card makes the device start again.
pub fn give_card(chips: &Chips, full_color: bool, sound: Formats) {
    let mut card = (edid::LENGTH as u32).to_le_bytes().to_vec();
    card.extend(edid::card(5, full_color, sound, false));
    let kept = chips.converter.ask(converter::READ_CARD, &[]);
    if kept.ok().as_ref() != Some(&card) {
        chips.tell(converter::CARD, &card);
    }
    plug_in(chips);
}

/// Show the device on HDMI-5 a TV that has just been plugged in: the plug is away for 0.8 seconds,
/// and then the socket answers. After five seconds the converter switches its receiver off, except if
/// it has got another source in the meantime, see `picture::resting`.
pub fn plug_in(chips: &Chips) {
    chips.tell(converter::SOCKET_ON, &[]);
}

/// Let the converter's receiver behind HDMI-5 answer its device while something else is on the
/// screen, or switch it off. The plug stays as it is.
pub fn keep_socket_on(chips: &Chips, on: bool) {
    chips.tell(converter::PART, &[RECEIVER, on.into()]);
}
