// SPDX-License-Identifier: GPL-2.0-or-later
//! Gives the radio chip its firmware. The chip is a BCM43569 on USB.
//!
//! After power-on the chip knows only how to receive a program. It shows this by its
//! product number. The program and the settings of the board, a list of names and
//! values, go to it as one image. Then the chip starts the program, leaves the bus and
//! comes back with another product number. From then on the kernel's driver can use it.
//!
//! The image and the conversation do not depend on real hardware, so the tests play the
//! chip. Both files belong to the chip's maker. They hold the limits of the transmitter
//! for each channel, so nothing in them is changed here.
use crate::system::{ask_device, claim_interface, send_to_device};
use std::fs::{File, OpenOptions, read_dir, read_to_string};
use std::io::{Error, ErrorKind, Read, Result};
use std::path::Path;
use std::time::{Duration, Instant};

const MAKER: &str = "0a5c";
/// The chip without and with its firmware.
const EMPTY: &str = "bd27";
const RUNNING: &str = "0bdc";
const DEVICES: &str = "/sys/bus/usb/devices";

/// How long the chip can take to store a piece, and to come back with its firmware.
const PATIENCE: Duration = Duration::from_secs(2);
const RESTART: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(100);

/// The questions to the program in the chip that receives the firmware.
const GET_STATE: u8 = 0;
const START_RUN: u8 = 2;
const START_DOWNLOAD: u8 = 3;
const GET_VERSION: u8 = 5;
/// The chip's number of itself when its firmware runs already.
const FIRMWARE_RUNS: u32 = 0xa123;

/// What the chip answers about the download.
const WAITING: u32 = 0;
const DAMAGED: [u32; 2] = [2, 3];
const RUNNABLE: u32 = 4;

/// The largest piece of the image. A piece must not end at a full packet of USB,
/// because the chip would then wait for the rest.
const PIECE: usize = 1500;
const PACKET: usize = 64;
/// How often the image is sent before that counts as a fault. Damage is rare on the short
/// way to the chip, and after a fault the program begins again later anyway.
const TRIES: u32 = 3;

/// The class of an interface that only the maker's own program understands, and the kind
/// of an endpoint for large pieces.
const OWN_CLASS: u8 = 0xff;
const BULK: u8 = 2;

/// The parts of the image's header, all numbers with the lowest byte first.
const MAGIC: &[u8; 4] = b"HDR0";
const LENGTH: usize = 4;
const SUM: usize = 8;
const VERSION: usize = 14;
const FIRMWARE_SIZE: usize = 16;
const SETTINGS_SIZE: usize = 24;
const SIGNATURE_SIZE: usize = 28;
const HEADER: usize = 0x24;

fn wrong(text: &str) -> Error {
    Error::new(ErrorKind::InvalidData, format!("radio firmware: {text}"))
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let value = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes(value.try_into().ok()?))
}

/// The checksum of the image (CRC-32 without the usual last step).
fn sum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            sum >> 1 ^ if sum & 1 != 0 { 0xedb8_8320 } else { 0 }
        })
    })
}

/// Turn the text with the board's settings into the form for the chip: each `name=value`
/// ends with a zero, without comments and empty lines, and zeros fill the last four bytes.
fn settings(text: &[u8]) -> Vec<u8> {
    let mut list = Vec::new();
    for line in text.split(|byte| *byte == b'\n') {
        let comment = line.iter().position(|byte| *byte == b'#');
        let line = &line[..comment.unwrap_or(line.len())];
        let before = list.len();
        list.extend(line.iter().filter(|byte| **byte != b'\r'));
        if list.len() > before {
            list.push(0);
        }
    }
    list.resize(list.len().next_multiple_of(4), 0);
    list
}

/// Put the settings into the firmware's image.
pub fn image(firmware: &[u8], text: &[u8]) -> Result<Vec<u8>> {
    let head = |at| number(firmware, at).ok_or_else(|| wrong("too short"));
    if !firmware.starts_with(MAGIC) {
        return Err(wrong("not an image"));
    }
    let length = head(LENGTH)? as usize;
    let whole = firmware.get(..length).ok_or_else(|| wrong("too short"))?;
    if head(SUM)? != sum(whole.get(SUM + 4..).unwrap_or(&[])) {
        return Err(wrong("wrong checksum"));
    }
    let version = u16::from_le_bytes([firmware[VERSION], firmware[VERSION + 1]]);
    if version != 2 {
        return Err(wrong("unknown version"));
    }
    if head(SIGNATURE_SIZE)? != 0 {
        return Err(wrong("signed, so the settings cannot be added"));
    }
    let settings = settings(text);
    let end = HEADER.saturating_add(head(FIRMWARE_SIZE)? as usize);
    let mut image = whole.get(..end).ok_or_else(|| wrong("too short"))?.to_vec();
    image.extend(&settings);
    let mut set = |at: usize, value: u32| image[at..at + 4].copy_from_slice(&value.to_le_bytes());
    set(SETTINGS_SIZE, settings.len() as u32);
    set(LENGTH, (end + settings.len()) as u32);
    let sum = sum(&image[SUM + 4..]);
    image[SUM..SUM + 4].copy_from_slice(&sum.to_le_bytes());
    Ok(image)
}

/// The two ways to speak with the chip.
pub trait Line {
    /// Ask a question. The answer fills `answer`, or the beginning of it.
    fn ask(&mut self, question: u8, answer: &mut [u8]) -> Result<()>;
    fn send(&mut self, piece: &[u8]) -> Result<()>;
}

/// The state of the download and how many bytes have arrived.
fn state(line: &mut impl Line, question: u8) -> Result<(u32, usize)> {
    let mut answer = [0; 8];
    line.ask(question, &mut answer)?;
    let part = |at| number(&answer, at).unwrap_or(0);
    Ok((part(0), part(4) as usize))
}

/// The length of the next piece of the image.
fn piece(rest: usize) -> usize {
    let length = rest.min(PIECE);
    if length.is_multiple_of(PACKET) {
        length - 4
    } else {
        length
    }
}

/// Ask for the state until it is the wanted one. The answer is `false` if the image has
/// arrived damaged or nothing more happens.
fn reach(line: &mut impl Line, wanted: impl Fn(u32, usize) -> bool) -> Result<bool> {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        let (now, arrived) = state(line, GET_STATE)?;
        if DAMAGED.contains(&now) {
            return Ok(false);
        }
        if now > RUNNABLE {
            return Err(wrong(&format!("the chip cannot use it ({now})")));
        }
        if wanted(now, arrived) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Send the image once. The answer is whether the chip can start it.
fn send(line: &mut impl Line, image: &[u8]) -> Result<bool> {
    if state(line, START_DOWNLOAD)?.0 != WAITING {
        return Ok(false);
    }
    let mut sent = 0;
    while sent < image.len() {
        let next = sent + piece(image.len() - sent);
        line.send(&image[sent..next])?;
        sent = next;
        if !reach(line, |_, arrived| arrived == sent)? {
            return Ok(false);
        }
    }
    // The chip checks the sum after the last piece.
    reach(line, |now, _| now == RUNNABLE)
}

/// Give the chip its firmware and start it. The answer is `false` if it runs already.
pub fn load(line: &mut impl Line, image: &[u8]) -> Result<bool> {
    let mut version = [0; 24];
    line.ask(GET_VERSION, &mut version)?;
    if number(&version, 0) == Some(FIRMWARE_RUNS) {
        return Ok(false);
    }
    for _ in 0..TRIES {
        if send(line, image)? {
            // The chip leaves the bus at once, so an answer may never come.
            let _ = line.ask(START_RUN, &mut [0; 8]);
            return Ok(true);
        }
    }
    Err(wrong("the chip did not take it"))
}

/// The way for the image: the number of the interface and of the endpoint. `descriptions`
/// is what the device says about itself. The chip also has interfaces for Bluetooth, and
/// the one for the radio is of the maker's own class.
fn endpoint(descriptions: &[u8]) -> Option<(u32, u8)> {
    let (mut rest, mut interface) = (descriptions, None);
    loop {
        // Each description has its length in the first byte and its kind in the second.
        let length = usize::from(*rest.first()?).max(2);
        match (rest.get(..length)?, interface) {
            ([_, 4, number, _, _, class, ..], _) => {
                interface = (*class == OWN_CLASS).then_some(u32::from(*number));
            }
            ([_, 5, endpoint, BULK, ..], Some(interface)) if endpoint & 0x80 == 0 => {
                return Some((interface, *endpoint));
            }
            _ => {}
        }
        rest = &rest[length..];
    }
}

/// The chip on the real bus.
struct Usb {
    device: File,
    endpoint: u8,
}

impl Usb {
    fn open(bus: u32, place: u32) -> Result<Self> {
        let path = format!("/dev/bus/usb/{bus:03}/{place:03}");
        let mut device = OpenOptions::new().read(true).write(true).open(path)?;
        let mut descriptions = vec![0; 4096];
        let length = device.read(&mut descriptions)?;
        let found = endpoint(&descriptions[..length]);
        let (interface, endpoint) = found.ok_or_else(|| wrong("the chip takes no data"))?;
        claim_interface(&device, interface)?;
        Ok(Self { device, endpoint })
    }
}

impl Line for Usb {
    fn ask(&mut self, question: u8, answer: &mut [u8]) -> Result<()> {
        ask_device(&self.device, question, 1, answer).map(drop)
    }

    fn send(&mut self, piece: &[u8]) -> Result<()> {
        send_to_device(&self.device, self.endpoint, piece)
    }
}

/// Find the chip. The answer says whether it has its firmware, and its number on the bus.
fn look() -> Result<Option<(bool, u32, u32)>> {
    for device in read_dir(DEVICES)?.flatten() {
        let text = |name: &str| read_to_string(device.path().join(name)).unwrap_or_default();
        let running = match text("idProduct").trim() {
            EMPTY => false,
            RUNNING => true,
            _ => continue,
        };
        let number = |name: &str| text(name).trim().parse().ok();
        if text("idVendor").trim() == MAKER
            && let (Some(bus), Some(place)) = (number("busnum"), number("devnum"))
        {
            return Ok(Some((running, bus, place)));
        }
    }
    Ok(None)
}

/// Make sure that the chip has its firmware. `folder` holds the two files of its maker.
/// `NotFound` means that there is no such chip.
pub fn prepare(folder: &Path) -> Result<()> {
    let missing = || Error::new(ErrorKind::NotFound, "there is no chip for it");
    let (running, bus, place) = look()?.ok_or_else(missing)?;
    if running {
        return Ok(());
    }
    let read = |name: &str| {
        let path = folder.join(name);
        std::fs::read(&path).map_err(|e| Error::new(e.kind(), format!("{}: {e}", path.display())))
    };
    let image = image(&read("bcm43569a2-firmware.bin")?, &read("bcm43569a2.nvm")?)?;
    load(&mut Usb::open(bus, place)?, &image)?;
    let start = Instant::now();
    while start.elapsed() < RESTART {
        if let Some((true, ..)) = look()? {
            return Ok(());
        }
        std::thread::sleep(PAUSE);
    }
    Err(Error::new(
        ErrorKind::TimedOut,
        "the radio did not come back",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &[u8] = b"# a comment\r\nccode=0\r\n\nregrev=0# another\nmaxp2ga0=74\n";
    const SETTINGS: &[u8] = b"ccode=0\0regrev=0\0maxp2ga0=74\0\0\0\0";

    fn firmware(size: usize) -> Vec<u8> {
        let mut bytes = vec![0; HEADER];
        bytes[..4].copy_from_slice(MAGIC);
        bytes[12..16].copy_from_slice(&[0x20, 0, 2, 0]);
        bytes[16..20].copy_from_slice(&(size as u32).to_le_bytes());
        bytes.extend((0..size).map(|i| (i * 7) as u8));
        // The maker's file has empty settings behind the firmware.
        bytes.extend([0xee; 12]);
        seal(&mut bytes);
        bytes
    }

    fn seal(bytes: &mut [u8]) {
        let length = bytes.len() as u32;
        bytes[LENGTH..LENGTH + 4].copy_from_slice(&length.to_le_bytes());
        let sum = sum(&bytes[SUM + 4..]);
        bytes[SUM..SUM + 4].copy_from_slice(&sum.to_le_bytes());
    }

    #[test]
    fn the_checksum_is_the_usual_one_without_the_last_step() {
        assert_eq!(!sum(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn the_settings_become_part_of_the_image() {
        assert_eq!(settings(TEXT), SETTINGS);
        assert_eq!(settings(b"a=1"), b"a=1\0");
        let image = image(&firmware(100), TEXT).unwrap();
        assert_eq!(&image[HEADER + 100..], SETTINGS);
        assert_eq!(
            image[HEADER..HEADER + 100],
            firmware(100)[HEADER..HEADER + 100]
        );
        assert_eq!(number(&image, LENGTH), Some(image.len() as u32));
        assert_eq!(number(&image, SETTINGS_SIZE), Some(SETTINGS.len() as u32));
        assert_eq!(number(&image, SUM), Some(sum(&image[SUM + 4..])));
    }

    #[test]
    fn other_files_are_refused() {
        let changed = |place: usize, value: u8, sealed: bool| {
            let mut bytes = firmware(100);
            bytes[place] = value;
            if sealed {
                seal(&mut bytes);
            }
            image(&bytes, TEXT).is_err()
        };
        assert!(!changed(50, 1, true));
        assert!(changed(50, 1, false), "a wrong checksum");
        assert!(changed(0, 1, true), "another kind");
        assert!(changed(VERSION, 1, true), "another version");
        assert!(changed(SIGNATURE_SIZE, 1, true), "a signature");
        assert!(changed(FIRMWARE_SIZE + 1, 1, true), "too much firmware");
        for length in 0..100 {
            assert!(image(&firmware(100)[..length], TEXT).is_err());
        }
    }

    /// The chip, as it behaves while it has no firmware.
    #[derive(Default)]
    struct Chip {
        runs: bool,
        started: bool,
        image: Vec<u8>,
        /// How many of the coming downloads arrive with an error.
        bad: u32,
        downloads: u32,
        /// How many questions have come since the last piece. The first answer counts
        /// without that piece, and the next ones come before its sum is checked.
        questions: u32,
    }

    impl Line for Chip {
        fn ask(&mut self, question: u8, answer: &mut [u8]) -> Result<()> {
            let state = match question {
                GET_VERSION => {
                    let number = if self.runs { FIRMWARE_RUNS } else { 43569 };
                    answer[..4].copy_from_slice(&number.to_le_bytes());
                    return Ok(());
                }
                START_DOWNLOAD => {
                    self.downloads += 1;
                    self.image.clear();
                    self.questions = 1;
                    WAITING
                }
                START_RUN => {
                    self.started = true;
                    return Err(ErrorKind::BrokenPipe.into());
                }
                _ if self.questions < 4 => 1,
                _ if number(&self.image, LENGTH) != Some(self.image.len() as u32) => 1,
                _ if self.bad >= self.downloads => DAMAGED[1],
                _ => RUNNABLE,
            };
            let arrived = self.image.len() - usize::from(self.questions == 0);
            self.questions += 1;
            answer[..4].copy_from_slice(&state.to_le_bytes());
            answer[4..].copy_from_slice(&(arrived as u32).to_le_bytes());
            Ok(())
        }

        fn send(&mut self, piece: &[u8]) -> Result<()> {
            assert!(!piece.is_empty() && piece.len() <= PIECE);
            assert!(!piece.len().is_multiple_of(PACKET), "the chip would wait");
            self.image.extend(piece);
            self.questions = 0;
            Ok(())
        }
    }

    #[test]
    fn the_whole_image_reaches_the_chip() {
        for size in [100, 1500 - HEADER - SETTINGS.len(), 1536, 20_000] {
            let image = image(&firmware(size), TEXT).unwrap();
            let mut chip = Chip::default();
            assert!(load(&mut chip, &image).unwrap());
            assert!(chip.started && chip.image == image, "size {size}");
        }
    }

    #[test]
    fn a_failed_download_is_repeated() {
        let image = image(&firmware(5000), TEXT).unwrap();
        let mut chip = Chip {
            bad: 2,
            ..Chip::default()
        };
        assert!(load(&mut chip, &image).unwrap());
        assert_eq!(chip.downloads, 3);
        let mut chip = Chip {
            bad: 100,
            ..Chip::default()
        };
        assert!(load(&mut chip, &image).is_err());
        assert!(chip.downloads == TRIES && !chip.started);
    }

    #[test]
    fn a_running_chip_is_left_alone() {
        let mut chip = Chip {
            runs: true,
            ..Chip::default()
        };
        assert!(!load(&mut chip, &[]).unwrap());
        assert!(chip.downloads == 0 && !chip.started);
    }

    #[test]
    fn the_endpoint_is_found_in_the_descriptions() {
        let device = [
            18, 1, 0, 2, 0, 0, 0, 64, 0x5c, 0x0a, 0x27, 0xbd, 0, 0, 0, 0, 0, 1,
        ];
        let interface = |number, class| [9, 4, number, 0, 2, class, 2, 0xff, 0];
        let endpoint = |address, kind| [7, 5, address, kind, 0, 2, 0];
        let all = [
            &device[..],
            &[9, 2, 50, 0, 2, 1, 0, 0xc0, 0],
            // Bluetooth.
            &interface(0, 0xe0),
            &endpoint(0x81, 3),
            &endpoint(0x02, 2),
            &interface(1, 0xff),
            &endpoint(0x83, 2),
            &endpoint(0x03, 3),
            &endpoint(0x04, 2),
        ];
        let all = all.concat();
        assert_eq!(super::endpoint(&all), Some((1, 4)));
        assert_eq!(super::endpoint(&all[..all.len() - 1]), None);
        assert_eq!(super::endpoint(&[0; 40]), None);
    }
}
