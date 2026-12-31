// SPDX-License-Identifier: GPL-2.0-or-later
//! The program's calls and Base's questions against `lumo-playready`'s answers, with stand-ins for the
//! maker's functions.
use super::sessions::*;
use super::*;
use lumo_line::cast::seal::{Open, OpenNamed, Opened, Opener};
use playready_lumo::licence::{Calls, Licences, Policy as Hear, Right, Usual};
use playready_lumo::{maker, serve::serve};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};

#[path = "tests/sessions.rs"]
mod maker_sessions;
use maker_sessions::{SESSIONS, TOO_SMALL};

const LIBRARY_SAYS: i32 = -42;

unsafe extern "C" fn reinitialize(_: *mut c_void) -> i32 {
    0
}

unsafe extern "C" fn property(_: *mut c_void, id: u32, data: *const u8, length: u32) -> i32 {
    // SAFETY: the data has so many bytes.
    let data = unsafe { std::slice::from_raw_parts(data, length as usize) };
    if (id, data) == (7, b"data") { 0 } else { -1 }
}

unsafe extern "C" fn challenge(
    _: *mut c_void,
    rights: *const *const Right,
    count: u32,
    _: *const c_void,
    _: *const c_void,
    _: u32,
    _: *mut u8,
    _: *mut u32,
    _: *mut u8,
    _: *mut u32,
    buffer: *mut u8,
    size: *mut u32,
    key: *const u8,
    short: u32,
) -> i32 {
    // SAFETY: the sizes are those of the caller.
    unsafe {
        assert_eq!((count, short, *key.add(15)), (1, 1, 16));
        let right = &**rights;
        let letters = std::slice::from_raw_parts(right.letters, right.length as usize);
        assert_eq!(String::from_utf16_lossy(letters), "Play");
        let room = *size;
        *size = 9;
        if buffer.is_null() || room < 9 {
            return TOO_SMALL;
        }
        buffer.copy_from_nonoverlapping(b"challenge".as_ptr(), 9);
    }
    0
}

unsafe extern "C" fn response(
    _: *mut c_void,
    _: *const c_void,
    _: *const c_void,
    _: *const c_void,
    licence: *const u8,
    length: u32,
    stop: *mut u8,
    out: *mut u8,
) -> i32 {
    // SAFETY: the sizes are those of the caller.
    unsafe {
        assert_eq!(
            std::slice::from_raw_parts(licence, length as usize),
            b"licence"
        );
        stop.write_bytes(3, wire::STOP_ID);
        out.write_bytes(4, wire::RESPONSE);
    }
    0
}

/// Says the levels of a playback, as a licence with a demand does.
unsafe fn say(hear: Option<Hear>, pv: *const c_void) -> i32 {
    let data: [u8; 20] = std::array::from_fn(|i| i as u8);
    // SAFETY: the data is longer than the levels.
    hear.map_or(0, |hear| unsafe { hear(data.as_ptr().cast(), 1, pv) })
}

unsafe extern "C" fn bind(
    _: *mut c_void,
    _: *const *const Right,
    _: u32,
    hear: Option<Hear>,
    pv: *const c_void,
    _: *const u8,
    context: *mut c_void,
) -> i32 {
    // SAFETY: the context is longer than the program's.
    unsafe {
        context.cast::<u8>().write_bytes(5, 608);
        say(hear, pv)
    }
}

unsafe extern "C" fn commit(_: *mut c_void, hear: Option<Hear>, pv: *const c_void) -> i32 {
    // SAFETY: as `bind`.
    unsafe { say(hear, pv) }
}

unsafe extern "C" fn query(context: *mut *mut c_void, name: *const u8, length: u32) -> i32 {
    // SAFETY: the name has so many bytes.
    let name = unsafe { std::slice::from_raw_parts(name, length as usize) };
    if name != b"bound" {
        return LIBRARY_SAYS;
    }
    // SAFETY: the caller's place.
    unsafe { context.write(std::ptr::dangling_mut()) };
    0
}

unsafe extern "C" fn unbind(_: *mut c_void, context: *mut c_void) -> i32 {
    // SAFETY: the context that `bind` filled.
    assert_eq!(unsafe { *context.cast::<u8>() }, 5);
    0
}

/// What the program's callback heard: the kind and the first of the levels.
static HEARD: Mutex<Vec<(u32, [u8; LEVELS + 2])>> = Mutex::new(Vec::new());
static VERDICT: AtomicI32 = AtomicI32::new(0);

unsafe extern "C" fn policy(data: *const c_void, kind: u32, _: *const c_void) -> i32 {
    // SAFETY: the stand-in's data is this long.
    let data = unsafe { *data.cast::<[u8; LEVELS + 2]>() };
    HEARD.lock().unwrap().push((kind, data));
    VERDICT.load(Relaxed)
}

// The usual calls are those of Amazon's player, see `amazon/src/playready_tests.rs`.
unsafe extern "C" fn not_key(_: *mut c_void, _: u32, _: *mut u8, _: *mut u32) -> i32 {
    unreachable!()
}
unsafe extern "C" fn not_challenge(
    _: *mut c_void,
    _: *const *const Right,
    _: u32,
    _: *const c_void,
    _: *const u16,
    _: u32,
    _: *mut u8,
    _: *mut u32,
    _: *mut u16,
    _: *mut u32,
    _: *mut u8,
    _: *mut u32,
) -> i32 {
    unreachable!()
}
unsafe extern "C" fn not_response(
    _: *mut c_void,
    _: u32,
    _: *const c_void,
    _: *const c_void,
    _: *const u8,
    _: u32,
    _: *mut u8,
) -> i32 {
    unreachable!()
}
unsafe extern "C" fn not_bind(
    _: *mut c_void,
    _: *const *const Right,
    _: u32,
    _: Option<Hear>,
    _: *const c_void,
    _: *mut c_void,
) -> i32 {
    unreachable!()
}

const CALLS: Calls = Calls {
    reinitialize,
    property,
    challenge,
    response,
    bind,
    commit,
    query,
    unbind,
    usual: Usual {
        key: not_key,
        challenge: not_challenge,
        response: not_response,
        bind: not_bind,
    },
    sessions: SESSIONS,
};

/// What the stand-in was asked to open: the context, the list and the word.
static ASKED: Mutex<Vec<(usize, u32, u32)>> = Mutex::new(Vec::new());

unsafe extern "C" fn decrypt(
    context: *mut c_void,
    counter: *mut u8,
    list: *const u32,
    block: *mut u32,
    last: u32,
) -> i32 {
    // SAFETY: the sizes are those of `maker::Reader::open`.
    unsafe {
        assert_eq!(std::slice::from_raw_parts(counter, 24), [0; 24]);
        assert_eq!(last, 0);
        ASKED
            .lock()
            .unwrap()
            .push((context as usize, *list, *block));
        // A success can be above zero.
        if *list == 1 { 1 } else { -5 }
    }
}

/// `lumo-playready` as far as it answers, until one side is gone. The result is its log.
fn answering(base: OwnedFd, program: OwnedFd) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        let said = Mutex::new(Vec::new());
        let log = |line: &str| said.lock().unwrap().push(line.to_string());
        let reader = maker::Reader { query, decrypt };
        // SAFETY: the stand-ins keep the contract.
        unsafe {
            let mut licences = Licences::new(&CALLS, std::ptr::null_mut(), &log);
            serve(base.as_fd(), program.as_fd(), &reader, &mut licences).unwrap();
        }
        said.into_inner().unwrap()
    })
}

/// Two ends of a connection like the program's.
fn pair() -> (OwnedFd, OwnedFd) {
    let mut ends = [0; 2];
    let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
    // SAFETY: the kernel writes two new numbers.
    unsafe {
        assert_eq!(
            libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()),
            0
        );
        (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
    }
}

fn answer_of(opener: &mut Opener) -> Opened {
    loop {
        if let Some(answer) = opener.answer().unwrap() {
            return answer;
        }
        std::thread::yield_now();
    }
}

/// Part of the test below, which has the connection.
unsafe fn the_calls_about_sessions_are_the_library_s() {
    let null = std::ptr::null_mut::<c_void>();
    let id: [u8; 16] = std::array::from_fn(|i| i as u8 + 1);
    // SAFETY, for all calls: the arguments have the sizes that the library would read.
    unsafe {
        let mut number = 0;
        let limit = Drm_LicenseAcq_GetLdlSessionsLimit_Netflix(null, &mut number);
        assert_eq!((limit, number), (0, 4));
        assert_eq!(
            Drm_LicenseAcq_CancelChallenge_Netflix(null, id.as_ptr()),
            16
        );
        assert_eq!(Drm_StoreMgmt_DeleteLicenses(null, null, &mut number), 0);
        assert_eq!(number, 2);
        assert_eq!(Drm_StoreMgmt_CleanupStore(null, 3, null, 0, null), 3);
        assert_eq!((Drm_SupportSecureStop(), Drm_TurnSecureStop(1)), (1, 1));

        let mut ids = [0u8; 16 * wire::STOPS];
        assert_eq!(Drm_GetSecureStopIds(null, ids.as_mut_ptr(), &mut number), 0);
        assert_eq!((number, ids[15], ids[16], ids[32]), (2, 6, 7, 0));
        let (mut stop, mut length) = ([0u8; 8], 0u16);
        let mut get =
            |length: &mut u16| Drm_GetSecureStop(null, id.as_ptr(), stop.as_mut_ptr(), length);
        assert_eq!((get(&mut length), length), (TOO_SMALL, 6));
        assert_eq!((get(&mut length), length), (1, 6));
        assert_eq!(&stop, b"signed\0\0");
        assert_eq!(Drm_CommitSecureStop(null, id.as_ptr()), -1);
        let mut forgotten = 0u16;
        assert_eq!(
            (Drm_ResetSecureStops(null, &mut forgotten), forgotten),
            (0, 3)
        );

        let version = (&raw const g_dstrReqTagPlayReadyClientVersionData).cast::<Text>();
        let mut letters = [9u8; 64];
        assert_eq!((*version).length, 3);
        DRM_UTL_DemoteUNICODEtoASCII((*version).letters, letters.as_mut_ptr(), 64);
        assert_eq!(&letters[..5], b"2.5\0\x09");
        DRM_UTL_DemoteUNICODEtoASCII((*version).letters, letters.as_mut_ptr().add(4), 2);
        assert_eq!(&letters[4..7], b"2.\x09");
    }
}

#[test]
fn the_program_gets_what_the_library_says() {
    let (mine, other) = pair();
    let (mut opener, base) = Opener::pair().unwrap();
    let answering = answering(base, other);
    FILE.store(mine.as_raw_fd(), Relaxed);
    let null = std::ptr::null_mut::<c_void>();
    let letters: Vec<u16> = "Play".encode_utf16().collect();
    let right = Text {
        letters: letters.as_ptr(),
        length: 4,
    };
    let rights = [&raw const right];
    let key: [u8; 16] = std::array::from_fn(|i| i as u8 + 1);
    let mut context = [0u8; 608];
    let context = context.as_mut_ptr().cast::<c_void>();

    // SAFETY, for all calls: the arguments have the sizes that the library would read.
    unsafe {
        assert_eq!(Drm_Platform_Initialize(null), 0);
        assert_eq!(Drm_Content_SetProperty(null, 7, b"data".as_ptr(), 4), 0);
        assert_eq!(
            Drm_Content_SetProperty(null, 8, b"data".as_ptr(), 4),
            FAILED
        );

        let mut size = 0;
        let mut made = [0u8; 32];
        for (buffer, expected) in [(std::ptr::null_mut(), TOO_SMALL), (made.as_mut_ptr(), 0)] {
            let none = std::ptr::null_mut::<u8>();
            let count = std::ptr::null_mut::<u32>();
            let result = Drm_LicenseAcq_GenerateChallenge_Netflix(
                null,
                rights.as_ptr(),
                1,
                null,
                null,
                0,
                none,
                count,
                none,
                count,
                buffer,
                &mut size,
                key.as_ptr(),
                1,
            );
            assert_eq!((result, size), (expected, 9));
        }
        assert_eq!(&made[..10], b"challenge\0");

        let (mut stop, mut answer) = ([0u8; 17], [0u8; 925]);
        let result = Drm_LicenseAcq_ProcessResponse_Netflix(
            null,
            null,
            null,
            null,
            b"licence".as_ptr(),
            7,
            stop.as_mut_ptr(),
            answer.as_mut_ptr(),
        );
        assert_eq!(result, 0);
        assert!(stop[..16] == [3; 16] && stop[16] == 0);
        assert!(answer[..924] == [4; 924] && answer[924] == 0);

        let bind = || {
            Drm_Reader_Bind_Netflix(
                null,
                rights.as_ptr(),
                1,
                Some(policy),
                null,
                key.as_ptr(),
                context,
            )
        };
        assert_eq!(bind(), 0);
        assert_eq!(Drm_Reader_Commit(null, Some(policy), null), 0);
        assert_eq!(Drm_Reader_Commit(null, None, null), 0);
        // The levels as the library said them, and zeros behind them.
        let levels: [u8; LEVELS + 2] =
            std::array::from_fn(|i| if i < LEVELS { i as u8 } else { 0 });
        assert_eq!(*HEARD.lock().unwrap(), [(1, levels), (1, levels)]);

        let mut found = std::ptr::null();
        assert_eq!(
            Drm_Reader_QueryDecryptContext(&mut found, b"bound".as_ptr(), 5),
            0
        );
        assert!(!found.is_null());
        // Base's questions come in between, each with its own key.
        for (list, name, expected) in [
            (1, &b"bound"[..], Opened::All),
            (2, b"bound", Opened::Failed(-5i32 as u32)),
            (1, b"other", Opened::Failed(LIBRARY_SAYS as u32)),
        ] {
            let open = Open { list, end: 0 };
            opener.ask_named(OpenNamed { open, name }).unwrap();
            assert_eq!(answer_of(&mut opener), expected);
        }
        assert_eq!(*ASKED.lock().unwrap(), [(1, 1, 30), (1, 2, 30)]);
        let result = Drm_Reader_QueryDecryptContext(&mut found, b"other".as_ptr(), 5);
        assert!(result == LIBRARY_SAYS && found.is_null());
        assert_eq!(Drm_Reader_Unbind(null, context), 0);

        // A policy that the program refuses is not bound.
        VERDICT.store(-9, Relaxed);
        assert_eq!(bind(), -9);
        assert_eq!(Drm_Reader_Unbind(null, context), 0);

        assert_eq!(Drm_Reader_Decrypt(), FAILED);
        assert_eq!(Drm_Reader_Decrypt(), FAILED);
        the_calls_about_sessions_are_the_library_s();
        Drm_Uninitialize(null);
    }
    drop(mine);
    let said = answering.join().unwrap();
    assert_eq!(
        said,
        [
            "refused: a property that is not set",
            "refused: Drm_Reader_Decrypt",
        ]
    );
}
