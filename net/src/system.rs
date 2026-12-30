// SPDX-License-Identifier: GPL-2.0-or-later
//! The few calls to the kernel that Rust's own library does not have.
//!
//! All of the program's `unsafe` is here: sockets with the address types of netlink and
//! of whole packets, tables of the packet filter, rights, signals, requests to a driver and kernel
//! modules. Nothing here knows what the bytes mean.
use std::ffi::CStr;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::mem::{MaybeUninit, size_of, zeroed};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};

/// A type that the kernel reads and writes as plain bytes.
///
/// # Safety
///
/// Every pattern of bytes must be a valid value, and the type must have the layout that
/// the kernel expects.
pub unsafe trait Plain: Copy {}
// SAFETY: These are C structures of numbers, defined by the kernel, and plain numbers.
unsafe impl Plain for libc::sockaddr_nl {}
// SAFETY: As above.
unsafe impl Plain for libc::sockaddr_ll {}
// SAFETY: As above.
unsafe impl Plain for libc::timeval {}
// SAFETY: As above.
unsafe impl Plain for libc::cpu_set_t {}
// SAFETY: As above.
unsafe impl Plain for i32 {}
// SAFETY: As above.
unsafe impl Plain for u32 {}
// SAFETY: As above.
unsafe impl Plain for [u8; 16] {}

/// A value of zeros. The kernel's address types have padding that the program leaves so.
pub fn blank<T: Plain>() -> T {
    // SAFETY: `Plain` promises that zeros are a valid value.
    unsafe { zeroed() }
}

fn check(result: i32) -> Result<i32> {
    if result < 0 {
        return Err(Error::last_os_error());
    }
    Ok(result)
}

/// Turn "nothing there yet" into `None`.
fn waiting(length: isize) -> Result<Option<usize>> {
    if length >= 0 {
        return Ok(Some(length as usize));
    }
    match Error::last_os_error() {
        e if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(None),
        e => Err(e),
    }
}

pub fn socket(domain: i32, kind: i32, protocol: i32) -> Result<OwnedFd> {
    // SAFETY: The call takes no addresses.
    let fd = check(unsafe { libc::socket(domain, kind | libc::SOCK_CLOEXEC, protocol) })?;
    // SAFETY: `fd` is new and nobody else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub fn bind<T: Plain>(socket: impl AsFd, address: &T) -> Result<()> {
    let (fd, size) = (socket.as_fd().as_raw_fd(), size_of::<T>() as u32);
    let address = std::ptr::from_ref(address).cast();
    // SAFETY: The kernel reads `size` bytes of `address`, which lives long enough.
    check(unsafe { libc::bind(fd, address, size) }).map(drop)
}

pub fn set_option<T: Plain>(socket: impl AsFd, level: i32, name: i32, value: &T) -> Result<()> {
    let (fd, size) = (socket.as_fd().as_raw_fd(), size_of::<T>() as u32);
    let value = std::ptr::from_ref(value).cast();
    // SAFETY: The kernel reads `size` bytes of `value`, which lives long enough.
    check(unsafe { libc::setsockopt(fd, level, name, value, size) }).map(drop)
}

/// The kernel's public number for reading about a table of its packet filter (`ip_tables.h`), and
/// for replacing one. It is the same for both families of addresses.
const TABLE: i32 = 64;
/// How long its answer about a table is, and where the number of rules is in there.
const ABOUT_TABLE: usize = 84;
const RULES: usize = 76;
/// Where a new table has the number of the old rules, and the address for their counters.
const OLD_RULES: usize = 84;
const COUNTERS: usize = 88;
/// The two counters of a rule.
const COUNTER: usize = 16;

/// A socket for the packet filter, and the level of its options.
fn filter_socket(six: bool) -> Result<(OwnedFd, i32)> {
    let (domain, level) = match six {
        true => (libc::AF_INET6, libc::IPPROTO_IPV6),
        false => (libc::AF_INET, libc::IPPROTO_IP),
    };
    Ok((socket(domain, libc::SOCK_RAW, libc::IPPROTO_RAW)?, level))
}

fn read_table(socket: &OwnedFd, level: i32, option: i32, bytes: &mut [u8]) -> Result<()> {
    let mut size = bytes.len() as u32;
    let to = bytes.as_mut_ptr().cast();
    // SAFETY: The kernel reads the request and writes at most `size` bytes into the same buffer.
    check(unsafe { libc::getsockopt(socket.as_raw_fd(), level, option, to, &raw mut size) })?;
    if size as usize != bytes.len() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn table_info(socket: &OwnedFd, level: i32, name: &[u8; 32]) -> Result<[u8; ABOUT_TABLE]> {
    let mut about = [0; ABOUT_TABLE];
    about[..name.len()].copy_from_slice(name);
    read_table(socket, level, TABLE, &mut about)?;
    Ok(about)
}

/// How many rules the table with this name has now, for IPv6 or for IPv4.
pub fn table_size(six: bool, name: &[u8; 32]) -> Result<u32> {
    let (socket, level) = filter_socket(six)?;
    let about = table_info(&socket, level, name)?;
    let rules = about[RULES..RULES + 4].try_into();
    Ok(u32::from_ne_bytes(
        rules.map_err(|_| ErrorKind::InvalidData)?,
    ))
}

/// Read the filter without replacing it or clearing counters. GET_ENTRIES follows GET_INFO
/// for both families. Its 32-byte name and 4-byte size precede the aligned rules.
pub fn table_entries(six: bool, name: &[u8; 32]) -> Result<([u8; ABOUT_TABLE], Vec<u8>)> {
    let (socket, level) = filter_socket(six)?;
    let about = table_info(&socket, level, name)?;
    let length = &about[RULES + 4..];
    let bytes = u32::from_ne_bytes(length.try_into().unwrap()) as usize;
    // Our tables take only a few KiB. Never let a foreign table exhaust the network service.
    if !(1..=256 * 1024).contains(&bytes) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut entries = vec![0; 40 + bytes];
    entries[..32].copy_from_slice(name);
    entries[32..36].copy_from_slice(length);
    read_table(&socket, level, TABLE + 1, &mut entries)?;
    Ok((about, entries))
}

/// Give the kernel a whole table in the form of `ipt_replace`. `old` is the number of rules that
/// the present one has. If that is not true any more, the kernel refuses.
pub fn replace_table(six: bool, mut table: Vec<u8>, old: u32) -> Result<()> {
    let (socket, level) = filter_socket(six)?;
    let mut counters = vec![0u8; old as usize * COUNTER];
    let place = (counters.as_mut_ptr() as usize).to_ne_bytes();
    let numbers = table.get_mut(OLD_RULES..COUNTERS + place.len());
    let numbers = numbers.ok_or(ErrorKind::InvalidInput)?;
    numbers[..4].copy_from_slice(&old.to_ne_bytes());
    numbers[4..].copy_from_slice(&place);
    let (from, size) = (table.as_ptr().cast(), table.len() as u32);
    // SAFETY: The kernel reads `size` bytes of `table`. It writes the counters of the `old` rules
    // into `counters`, which has room for exactly those and lives until the call is over.
    check(unsafe { libc::setsockopt(socket.as_raw_fd(), level, TABLE, from, size) }).map(drop)
}

/// The third version of the kernel's structures for rights, with room for 64 of them.
const RIGHTS_VERSION: u32 = 0x2008_0522;

/// Do something that changes the user, and have only these rights of root afterwards. No program
/// that this one starts can have more. Rights belong to a thread, so there must be only one.
pub fn keep_rights(rights: &[u32], change: impl FnOnce() -> Result<()>) -> Result<()> {
    // SAFETY: These calls take only numbers.
    unsafe {
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
        // Without this the change of the user takes all of them.
        check(libc::prctl(libc::PR_SET_KEEPCAPS, 1, 0, 0, 0))?;
    }
    change()?;
    let kept = rights.iter().fold(0u64, |all, right| all | 1 << right);
    // The version, and 0 for this thread. Then the rights in use, the possible ones, and those for
    // other programs, once for the lower 32 numbers and once for the upper ones.
    let head = [RIGHTS_VERSION, 0];
    let [low, high] = [kept as u32, (kept >> 32) as u32];
    let content = [low, low, 0, high, high, 0];
    // SAFETY: The kernel reads two and six numbers of 32 bits, as this version has them.
    let done = unsafe { libc::syscall(libc::SYS_capset, head.as_ptr(), content.as_ptr()) };
    check(done as i32).map(drop)
}

/// One step of a packet filter: the kernel's `sock_filter`.
pub type Step = (u16, u8, u8, u32);

/// Let the kernel drop every packet for which the filter returns 0.
pub fn set_filter(socket: impl AsFd, steps: &[Step]) -> Result<()> {
    let step = |s: &Step| libc::sock_filter {
        code: s.0,
        jt: s.1,
        jf: s.2,
        k: s.3,
    };
    let mut steps: Vec<libc::sock_filter> = steps.iter().map(step).collect();
    let program = libc::sock_fprog {
        len: steps.len() as u16,
        filter: steps.as_mut_ptr(),
    };
    let (fd, size) = (
        socket.as_fd().as_raw_fd(),
        size_of::<libc::sock_fprog>() as u32,
    );
    let (level, name) = (libc::SOL_SOCKET, libc::SO_ATTACH_FILTER);
    // SAFETY: The kernel copies `program` and its `len` steps during the call.
    check(unsafe { libc::setsockopt(fd, level, name, (&raw const program).cast(), size) }).map(drop)
}

pub fn send_to<T: Plain>(socket: impl AsFd, bytes: &[u8], to: &T) -> Result<()> {
    let (fd, size) = (socket.as_fd().as_raw_fd(), size_of::<T>() as u32);
    let to = std::ptr::from_ref(to).cast();
    // SAFETY: The kernel reads `bytes` and `to` within their sizes during the call.
    let sent = unsafe { libc::sendto(fd, bytes.as_ptr().cast(), bytes.len(), 0, to, size) };
    match waiting(sent)? {
        Some(length) if length == bytes.len() => Ok(()),
        _ => Err(ErrorKind::WriteZero.into()),
    }
}

/// Receive one packet. `None` means that none has arrived, either at the moment or, with
/// `wait`, within the time that the socket allows. A packet that does not fit is an error.
pub fn receive<T: Plain>(
    socket: impl AsFd,
    buffer: &mut [u8],
    wait: bool,
) -> Result<Option<(usize, T)>> {
    let mut from: T = blank();
    let mut size = size_of::<T>() as u32;
    let flags = libc::MSG_TRUNC | if wait { 0 } else { libc::MSG_DONTWAIT };
    // SAFETY: The kernel writes at most the given sizes into `buffer` and `from`.
    let length = unsafe {
        libc::recvfrom(
            socket.as_fd().as_raw_fd(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            flags,
            (&raw mut from).cast(),
            &raw mut size,
        )
    };
    match waiting(length)? {
        Some(length) if length > buffer.len() => Err(ErrorKind::FileTooLarge.into()),
        length => Ok(length.map(|length| (length, from))),
    }
}

/// A file that becomes readable when somebody asks the program to end (`SIGTERM` or
/// `SIGINT`). To be called before any other thread starts.
pub fn end_signal() -> Result<OwnedFd> {
    let mut set = MaybeUninit::uninit();
    // SAFETY: `sigemptyset` fills `set`, and the other calls only read or change it.
    let fd = unsafe {
        libc::sigemptyset(set.as_mut_ptr());
        libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM);
        libc::sigaddset(set.as_mut_ptr(), libc::SIGINT);
        libc::sigprocmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut());
        check(libc::signalfd(-1, set.as_ptr(), libc::SFD_CLOEXEC))?
    };
    // SAFETY: `fd` is new and nobody else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// What the kernel takes for a request about a network interface. It always copies as much
/// as its largest `content` needs, so there is a `rest`.
#[repr(C)]
struct Request<T> {
    interface: [u8; libc::IFNAMSIZ],
    content: T,
    rest: [usize; 3],
}
const _: () = assert!(size_of::<Request<[u16; 4]>>() >= size_of::<libc::ifreq>());
const _: () = assert!(size_of::<Request<*mut Pause>>() >= size_of::<libc::ifreq>());

impl<T> Request<T> {
    fn new(interface: &str, content: T) -> Result<Self> {
        let mut name = [0; libc::IFNAMSIZ];
        // The name ends with a zero.
        let place = name[..libc::IFNAMSIZ - 1].get_mut(..interface.len());
        let place = place.ok_or(ErrorKind::InvalidInput)?;
        place.copy_from_slice(interface.as_bytes());
        Ok(Self {
            interface: name,
            content,
            rest: [0; 3],
        })
    }
}

/// Read a register of the chip at the end of an interface's cable.
pub fn cable_register(interface: &str, register: u16) -> Result<u16> {
    // The number of the chip, the register, a value to write and the value read. A TV has
    // only one such chip, so its driver does not look at the number.
    let mut request = Request::new(interface, [0, register, 0, 0])?;
    let socket = socket(libc::AF_INET, libc::SOCK_DGRAM, 0)?;
    let (fd, number) = (socket.as_raw_fd(), libc::SIOCGMIIREG);
    // SAFETY: The kernel reads and writes no more than `request` during the call.
    check(unsafe { libc::ioctl(fd, number as _, &raw mut request) })?;
    Ok(request.content[3])
}

/// How a driver deals with pause frames, by which the two ends of a cable slow each other
/// down.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pause {
    command: u32,
    negotiate: u32,
    receive: u32,
    send: u32,
}

/// The kernel's numbers for reading and setting that.
const GET_PAUSE: u32 = 0x12;
const SET_PAUSE: u32 = 0x13;

fn ask_about_pause(interface: &str, pause: &mut Pause) -> Result<()> {
    let mut request = Request::new(interface, std::ptr::from_mut(pause))?;
    let socket = socket(libc::AF_INET, libc::SOCK_DGRAM, 0)?;
    let (fd, number) = (socket.as_raw_fd(), libc::SIOCETHTOOL);
    // SAFETY: As above. Both commands read and write one `Pause`, which `request` points to.
    check(unsafe { libc::ioctl(fd, number as _, &raw mut request) }).map(drop)
}

pub fn pause(interface: &str) -> Result<Pause> {
    let mut pause = Pause {
        command: GET_PAUSE,
        negotiate: 0,
        receive: 0,
        send: 0,
    };
    ask_about_pause(interface, &mut pause)?;
    Ok(pause)
}

pub fn set_pause(interface: &str, mut pause: Pause) -> Result<()> {
    pause.command = SET_PAUSE;
    ask_about_pause(interface, &mut pause)
}

/// Do something on the first processor. On the TV all interrupts arrive there, so none of
/// them is being handled in the meantime.
pub fn on_first_processor<T>(work: impl FnOnce() -> T) -> Result<T> {
    let size = size_of::<libc::cpu_set_t>();
    let (mut before, mut first) = (blank(), blank());
    // SAFETY: The kernel writes at most `size` bytes into `before`.
    check(unsafe { libc::sched_getaffinity(0, size, &raw mut before) })?;
    // SAFETY: The number is within the size of the set.
    unsafe { libc::CPU_SET(0, &mut first) };
    // SAFETY: The kernel reads `size` bytes of the set. This thread has moved afterwards.
    check(unsafe { libc::sched_setaffinity(0, size, &raw const first) })?;
    let result = work();
    // SAFETY: As above.
    check(unsafe { libc::sched_setaffinity(0, size, &raw const before) })?;
    Ok(result)
}

/// Load a kernel module from an open file. A module that is already there is no error.
pub fn load_module(file: &File, parameters: &CStr) -> Result<()> {
    let (number, fd) = (libc::SYS_finit_module, file.as_raw_fd());
    // SAFETY: The kernel reads `parameters` up to its end during the call.
    let done = unsafe { libc::syscall(number, fd, parameters.as_ptr(), 0) };
    match check(done as i32) {
        Err(e) if e.raw_os_error() == Some(libc::EEXIST) => Ok(()),
        done => done.map(drop),
    }
}

/// What the kernel's USB files take for a question to a device.
#[repr(C)]
struct Question {
    kind: u8,
    number: u8,
    value: u16,
    index: u16,
    length: u16,
    milliseconds: u32,
    data: *mut u8,
}

/// The same for a piece of data.
#[repr(C)]
struct Piece {
    endpoint: u32,
    length: u32,
    milliseconds: u32,
    data: *const u8,
}

/// The number of a request to a USB file: its direction, the size of its structure, the
/// letter of all USB requests and its own number.
const fn usb_request(direction: u32, size: usize, number: u32) -> u32 {
    direction << 30 | (size as u32) << 16 | (b'U' as u32) << 8 | number
}
const ASK: u32 = usb_request(3, size_of::<Question>(), 0);
const SEND: u32 = usb_request(3, size_of::<Piece>(), 2);
const CLAIM: u32 = usb_request(2, size_of::<u32>(), 15);
/// How long a USB device can take for a request, in milliseconds. That is the limit of the
/// standard for USB 2.0.
const USB_PATIENCE: u32 = 5000;

/// Take a part of a USB device for this program.
pub fn claim_interface(device: &File, interface: u32) -> Result<()> {
    let value = &raw const interface;
    // SAFETY: The kernel reads one number from `value`.
    check(unsafe { libc::ioctl(device.as_raw_fd(), CLAIM as _, value) }).map(drop)
}

/// Ask a USB device a question of its maker about an interface. The answer is how many
/// bytes of `answer` are filled.
pub fn ask_device(device: &File, number: u8, value: u16, answer: &mut [u8]) -> Result<usize> {
    let mut question = Question {
        kind: 0xc1,
        number,
        value,
        index: 0,
        length: answer.len() as u16,
        milliseconds: USB_PATIENCE,
        data: answer.as_mut_ptr(),
    };
    // SAFETY: The kernel writes at most `length` bytes to `data`, which is `answer`.
    let done = unsafe { libc::ioctl(device.as_raw_fd(), ASK as _, &raw mut question) };
    check(done).map(|length| length as usize)
}

/// Send a piece of data to an endpoint of a USB device.
pub fn send_to_device(device: &File, endpoint: u8, data: &[u8]) -> Result<()> {
    let mut piece = Piece {
        endpoint: endpoint.into(),
        length: data.len() as u32,
        milliseconds: USB_PATIENCE,
        data: data.as_ptr(),
    };
    // SAFETY: The endpoint only takes data, so the kernel reads `length` bytes of it.
    let done = unsafe { libc::ioctl(device.as_raw_fd(), SEND as _, &raw mut piece) };
    match check(done)? as usize {
        length if length == data.len() => Ok(()),
        _ => Err(ErrorKind::WriteZero.into()),
    }
}

/// Random bytes, for example for numbers that must not repeat.
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_goes_back_to_its_own_processors() {
        let processors = || std::thread::available_parallelism().unwrap().get();
        let before = processors();
        assert_eq!(on_first_processor(processors).unwrap(), 1);
        assert_eq!(processors(), before);
    }
}
