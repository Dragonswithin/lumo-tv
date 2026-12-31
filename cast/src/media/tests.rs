// SPDX-License-Identifier: GPL-2.0-or-later
//! Stand-ins for the receiver's task queue, delegate and one borrowed buffer.
//! Use the same function tables as the receiver, including task destruction.
mod codes;
#[cfg(not(chrome_72))]
mod decryptor;
mod frames;
#[cfg(chrome_72)]
mod older;
#[cfg(not(chrome_72))]
mod protected;
#[cfg(chrome_72)]
mod threads;

use super::output::Shared;
use super::*;
use lumo_line::cast::media::{Kind, Link, Message};
use lumo_line::cast::video::Code;
use std::collections::VecDeque;
use std::os::unix::net::UnixStream;

fn ptr<T>(value: &mut T) -> This {
    std::ptr::from_mut(value).cast()
}

type Queue = Object<Runner, VecDeque<This>>;

unsafe extern "C" fn post(this: This, task: This, _: u64) -> bool {
    unsafe { (*this.cast::<Queue>()).data.push_back(task) };
    true
}
static QUEUE: Runner = Runner { post };

fn tick(tasks: &mut Queue) {
    let task = tasks.data.pop_front().unwrap();
    unsafe {
        let calls = &**task.cast::<*const Task>();
        (calls.run)(task);
        (calls.free)(task);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Complete(i32),
    Eos,
    Error,
    Size([i32; 2]),
    Key(Vec<u8>, i32),
}

#[derive(Default)]
struct Listener {
    events: Vec<Event>,
    stop_on_callback: This,
}
type Callback = Object<Delegate, Listener>;

unsafe fn listener<'a>(this: This) -> &'a mut Listener {
    unsafe { &mut (*this.cast::<Callback>()).data }
}

unsafe extern "C" fn complete(this: This, status: i32) {
    let callback = unsafe { listener(this) };
    callback.events.push(Event::Complete(status));
    if !callback.stop_on_callback.is_null() {
        unsafe { stop(callback.stop_on_callback) };
    }
}
unsafe extern "C" fn ended(this: This) {
    unsafe { listener(this) }.events.push(Event::Eos)
}
unsafe extern "C" fn error(this: This) {
    unsafe { listener(this) }.events.push(Event::Error)
}
unsafe extern "C" fn dimensions(this: This, size: *const [i32; 2]) {
    unsafe { listener(this) }
        .events
        .push(Event::Size(unsafe { *size }))
}
unsafe extern "C" fn key_status(this: This, name: *const Text, state: i32, result: u32) {
    assert_eq!(result, Opened::EXPIRED);
    let name = unsafe { (*name).read(32) }.unwrap().to_vec();
    unsafe { listener(this) }
        .events
        .push(Event::Key(name, state));
}
static LISTENER: Delegate = Delegate {
    complete,
    ended,
    error,
    key_status,
    size: dimensions,
};

#[repr(C)]
struct Packet<'a> {
    calls: &'static Buffer,
    bytes: &'a [u8],
    pts: i64,
    protected: bool,
    eos: bool,
    reads: usize,
}

impl<'a> Packet<'a> {
    fn new(pts: i64, bytes: &'a [u8]) -> Self {
        Self {
            calls: &PACKET,
            bytes,
            pts,
            protected: false,
            eos: false,
            reads: 0,
        }
    }
}

unsafe extern "C" fn stream(_: This) -> i32 {
    0
}
unsafe extern "C" fn time(this: This) -> i64 {
    unsafe { (*this.cast::<Packet>()).pts }
}
unsafe extern "C" fn data(this: This) -> *const u8 {
    let p = unsafe { &mut *this.cast::<Packet>() };
    p.reads += 1;
    p.bytes.as_ptr()
}
unsafe extern "C" fn size(this: This) -> usize {
    let p = unsafe { &*this.cast::<Packet>() };
    p.bytes.len()
}
unsafe extern "C" fn encryption(this: This) -> This {
    if unsafe { (*this.cast::<Packet>()).protected } {
        this
    } else {
        null_mut()
    }
}
unsafe extern "C" fn context(_: This) -> This {
    null_mut()
}
unsafe extern "C" fn eos(this: This) -> bool {
    unsafe { (*this.cast::<Packet>()).eos }
}
static PACKET: Buffer = Buffer {
    end,
    free: crate::keep,
    stream,
    time,
    data,
    size,
    encryption,
    context,
    eos,
};

struct Trial {
    backend: This,
    audio: This,
    video: This,
    tasks: Box<Queue>,
    sound: Box<Callback>,
    picture: Box<Callback>,
    base: Link,
    output: Shared,
    shapes: Vec<Option<[u16; 2]>>,
}

impl Trial {
    fn new() -> Self {
        Self::with_content(0)
    }

    fn with_content(content: i32) -> Self {
        let mut tasks = Box::new(Queue {
            calls: &QUEUE,
            data: VecDeque::new(),
        });
        let mut params = Params {
            sync: 0,
            stream: 0,
            #[cfg(not(chrome_72))]
            pass_through: false,
            runner: ptr(&mut *tasks),
            connector: null_mut(),
            content,
        };
        let callback = || {
            Box::new(Callback {
                calls: &LISTENER,
                data: Listener::default(),
            })
        };
        let (mut sound, mut picture) = (callback(), callback());
        let (socket, peer) = UnixStream::pair().unwrap();
        unsafe {
            let backend = create(ptr(&mut params));
            let calls = &**backend.cast::<*const Backend>();
            let link = Link::new(socket).unwrap();
            let output = owner(backend).session.borrow_mut().connect(link);
            let audio = (calls.audio)(backend);
            let video = (calls.video)(backend);
            let a = &**audio.cast::<*const Audio>();
            let v = &**video.cast::<*const Video>();
            assert!((calls.audio)(backend).is_null());
            assert!((calls.video)(backend).is_null());
            let mut config = audio::Config {
                id: 0,
                codec: 6,
                #[cfg(not(chrome_72))]
                layout: 2,
                format: 4,
                width: 4,
                channels: 2,
                rate: 48000,
                extra: Bytes::default(),
                encryption: 0,
            };
            assert!(!(a.set_config)(audio, ptr(&mut config)));
            config.codec = 3;
            // The software decoder changes the format and leaves width at 4.
            config.format = 2;
            // Chrome 72 may not decode what was refused. Plain samples of a page are something else.
            #[cfg(chrome_72)]
            assert!(!(a.set_config)(audio, ptr(&mut config)));
            assert!((a.set_config)(audio, ptr(&mut config)));
            let mut config = video::Config {
                id: 0,
                codec: 1,
                profile: 4,
                additional: null_mut(),
                extra: Bytes::default(),
                encryption: 2,
            };
            assert!(!(v.set_config)(video, ptr(&mut config)));
            config.encryption = 0;
            assert!((v.set_config)(video, ptr(&mut config)));
            (a.set_delegate)(audio, ptr(&mut *sound));
            (v.set_delegate)(video, ptr(&mut *picture));
            assert!(!(calls.start)(backend, 0));
            assert!((calls.initialize)(backend));
            assert!((calls.start)(backend, 0));
            let mut base = Link::new(peer).unwrap();
            assert_eq!(base.take().unwrap(), Some(Message::new(1, Kind::Start, 0)));
            Self {
                backend,
                audio,
                video,
                tasks,
                sound,
                picture,
                base,
                output,
                shapes: Vec::new(),
            }
        }
    }
    /// The next message about anything but the shape of the pictures.
    fn take(&mut self) -> Message {
        loop {
            let message = self.base.take().unwrap().unwrap();
            if message.kind != Kind::VideoShape {
                return message;
            }
            self.shapes.push(message.shape());
        }
    }
    fn takes_nothing(&mut self) -> bool {
        while let Some(message) = self.base.take().unwrap() {
            if message.kind != Kind::VideoShape {
                return false;
            }
            self.shapes.push(message.shape());
        }
        true
    }
    fn pair(&mut self, samples: [i16; 2]) -> [i16; 2] {
        self.last_of(1, samples)
    }
    /// What the base gets of a pair that comes 50 ms after a change of the volume.
    fn settled(&mut self, samples: [i16; 2]) -> [i16; 2] {
        self.last_of(2400, samples)
    }
    fn last_of(&mut self, count: usize, samples: [i16; 2]) -> [i16; 2] {
        let bytes = samples.map(i16::to_le_bytes).as_flattened().repeat(count);
        let mut packet = Packet::new(i64::MIN, &bytes);
        assert_eq!(unsafe { push(self.audio, ptr(&mut packet)) }, SUCCESS);
        let m = self.take();
        assert_eq!((m.kind, m.data.len()), (Kind::Sound, 4 * count));
        let (values, _) = m.data.as_chunks::<2>();
        values.last_chunk().unwrap().map(i16::from_le_bytes)
    }
    fn tell(&mut self, number: u32, kind: Kind, pts: i64) {
        assert!(self.base.send(&Message::new(number, kind, pts)).unwrap());
    }
    fn wait_for_both(&mut self) {
        let mut a = Packet::new(400_000, &[0; 3840]);
        let mut v = Packet::new(550_000, &[0, 0, 0, 1, 101, 12]);
        unsafe {
            assert_eq!(push(self.audio, ptr(&mut a)), PENDING);
            assert_eq!(self.take().kind, Kind::Sound);
            for pts in [0, 100_000, 200_000, 300_000, 400_000] {
                let mut first = Packet::new(pts, &[0, 0, 0, 1, 101, 12]);
                assert_eq!(push(self.video, ptr(&mut first)), SUCCESS);
                assert_eq!(self.take().kind, Kind::Picture);
            }
            assert_eq!(push(self.video, ptr(&mut v)), PENDING);
        }
        assert_eq!(self.take().kind, Kind::Picture);
        assert_eq!(self.tasks.data.len(), 1);
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        if !self.backend.is_null() {
            unsafe { (BACKEND.calls.free)(self.backend) };
        }
        while !self.tasks.data.is_empty() {
            tick(&mut self.tasks);
        }
    }
}

#[test]
fn a_seek_skips_whole_audio_packets_and_the_front_of_the_next_one() {
    let mut t = Trial::new();
    unsafe {
        stop(t.backend);
        assert_eq!(t.take().kind, Kind::Stop);
        assert!(start(t.backend, 3_000_000));
        assert_eq!(t.take(), Message::new(2, Kind::Start, 3_000_000));
        let mut earlier = Packet::new(2_901_000, &[0; 3840]);
        assert_eq!(push(t.audio, ptr(&mut earlier)), SUCCESS);
        assert!(t.takes_nothing());
        let mut samples = [0; 3840];
        samples[19 * 48 * 4..].fill(63);
        let mut spanning = Packet::new(2_981_000, &samples);
        assert_eq!(push(t.audio, ptr(&mut spanning)), SUCCESS);
        let m = t.take();
        assert_eq!(
            (m.kind, m.pts, m.data.len()),
            (Kind::Sound, 3_000_000, 48 * 4)
        );
        assert!(m.data.iter().any(|&b| b != 0));
    }
}

#[test]
fn sound_without_samples_is_no_error_but_an_empty_picture_is() {
    let mut t = Trial::new();
    let mut none = Packet::new(0, &[]);
    assert_eq!(unsafe { push(t.audio, ptr(&mut none)) }, SUCCESS);
    assert_eq!(none.reads, 0);
    assert!(t.takes_nothing());
    assert_eq!(t.pair([5, -5]), [5, -5]);
    assert_eq!(unsafe { push(t.video, ptr(&mut none)) }, FAILED);
}

#[test]
fn a_long_packet_of_sound_goes_out_in_quarters_of_a_second() {
    let mut t = Trial::new();
    let pairs = i32::MIN.to_le_bytes().repeat(25_000);
    let mut packet = Packet::new(40_000, &pairs);
    assert_eq!(unsafe { push(t.audio, ptr(&mut packet)) }, PENDING);
    assert_eq!(packet.reads, 1);
    for (pts, bytes) in [(40_000, 48_000), (290_000, 48_000), (540_000, 4_000)] {
        let m = t.take();
        assert_eq!((m.kind, m.pts, m.data.len()), (Kind::Sound, pts, bytes));
        assert!(m.data == pairs[..bytes]);
    }
    assert!(t.takes_nothing());
}

#[test]
fn a_seek_counts_unmarked_audio_from_the_discarded_packet() {
    let mut t = Trial::new();
    unsafe {
        stop(t.backend);
        assert_eq!(t.take().kind, Kind::Stop);
        assert!(start(t.backend, 3_000_000));
        assert_eq!(t.take(), Message::new(2, Kind::Start, 3_000_000));
        let mut earlier = Packet::new(2_961_000, &[0; 3840]);
        assert_eq!(push(t.audio, ptr(&mut earlier)), SUCCESS);
        assert!(t.takes_nothing());
        let mut samples = [0; 3840];
        samples[19 * 48 * 4..].fill(63);
        let mut spanning = Packet::new(i64::MIN, &samples);
        assert_eq!(push(t.audio, ptr(&mut spanning)), SUCCESS);
        let m = t.take();
        assert_eq!((m.kind, m.pts, m.data.len()), (Kind::Sound, 3_000_000, 192));
        assert!(!m.data.as_chunks::<2>().0.contains(&[0, 0]));
        let mut next = Packet::new(i64::MIN, &[0; 3840]);
        assert_eq!(push(t.audio, ptr(&mut next)), SUCCESS);
        assert_eq!(t.take().pts, 3_001_000);
        stop(t.backend);
        assert_eq!(t.take().kind, Kind::Stop);
        assert!(start(t.backend, 42_000));
        assert_eq!(t.take(), Message::new(3, Kind::Start, 42_000));
        let mut first = Packet::new(i64::MIN, &[0; 3840]);
        assert_eq!(push(t.audio, ptr(&mut first)), SUCCESS);
        assert_eq!(t.take().pts, 42_000);
    }
}

#[test]
fn a_held_clock_needs_only_occasional_checks() {
    let mut t = Trial::new();
    let session = unsafe { owner(t.backend) }.session.clone();
    assert_eq!(session.borrow().interval_ms(), 20);
    t.tell(1, Kind::Clock, 500);
    t.tell(1, Kind::Clock, 500);
    assert_eq!(unsafe { now(t.backend) }, 500);
    assert_eq!(session.borrow().interval_ms(), 20);
    t.tell(1, Kind::Held, 500);
    assert_eq!(unsafe { now(t.backend) }, 500);
    assert_eq!(session.borrow().interval_ms(), 100);
    t.tell(1, Kind::Clock, 1000);
    assert_eq!(unsafe { now(t.backend) }, 1000);
    assert_eq!(session.borrow().interval_ms(), 20);
    assert!(unsafe { pause(t.backend) });
    assert_eq!(session.borrow().interval_ms(), 100);
    assert!(unsafe { resume(t.backend) });
    assert_eq!(session.borrow().interval_ms(), 20);
}

#[test]
fn empty_tracks_finish_on_resume_without_another_clock() {
    let mut t = Trial::new();
    unsafe {
        assert!(pause(t.backend));
        assert_eq!(t.take().kind, Kind::Pause);
        t.tell(1, Kind::Held, 0);
        let mut last = Packet {
            eos: true,
            ..Packet::new(0, &[])
        };
        assert_eq!(push(t.audio, ptr(&mut last)), SUCCESS);
        assert_eq!(push(t.video, ptr(&mut last)), SUCCESS);
        tick(&mut t.tasks);
        assert!(t.sound.data.events.is_empty());
        assert!(t.picture.data.events.is_empty());
        assert!(resume(t.backend));
        assert_eq!(t.take().kind, Kind::Resume);
        tick(&mut t.tasks);
        assert_eq!(t.sound.data.events, [Event::Eos]);
        assert_eq!(t.picture.data.events, [Event::Eos]);
        assert!(t.tasks.data.is_empty());
    }
}

#[test]
fn a_pending_push_completes_once_then_eos_waits_for_playout() {
    let mut t = Trial::new();
    unsafe {
        assert!(rate(t.backend, 1.0));
        assert!(!rate(t.backend, 2.0));
        assert!(multiplier(t.audio, 0.5));
        assert!(!multiplier(t.audio, f32::NAN));
        assert_eq!(now(t.backend), i64::MIN);
        assert_eq!(delay(t.audio).at, i64::MIN);
        t.wait_for_both();
        tick(&mut t.tasks);
        assert!(t.sound.data.events.is_empty());
        t.tell(1, Kind::VideoCredit, 8);
        t.tell(1, Kind::Clock, 250_000);
        tick(&mut t.tasks);
        assert_eq!(t.sound.data.events, [Event::Complete(SUCCESS)]);
        assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
        assert!(t.tasks.data.is_empty());
        assert_eq!(now(t.backend), 250_000);
        assert_eq!(delay(t.audio).delay, 170_000);
        assert!(delay(t.audio).at > 0);
        let mut stats = [0; 3];
        statistics(t.video, stats.as_mut_ptr());
        assert_eq!(stats, [36, 6, 0]);
        // A slow decoder. The number is that of all pictures until then.
        for count in [1, 2, 0] {
            t.tell(1, Kind::LeftOut, count);
        }
        assert_eq!(now(t.backend), 250_000);
        statistics(t.video, stats.as_mut_ptr());
        assert_eq!(stats, [36, 6, 2]);
        // Audio owns a single counter. The two video counters stay untouched.
        statistics(t.audio, stats.as_mut_ptr());
        assert_eq!(stats, [3840, 6, 2]);
        assert!(pause(t.backend));
        assert_eq!(t.take().kind, Kind::Pause);
        let mut last = Packet {
            eos: true,
            ..Packet::new(0, &[])
        };
        assert_eq!(push(t.audio, ptr(&mut last)), SUCCESS);
        assert_eq!(push(t.video, ptr(&mut last)), SUCCESS);
        assert_eq!(last.reads, 0);
        assert_eq!(t.take().kind, Kind::Sound);
        // Without this, the base would wait for more sound shortly before the end of the last one.
        assert_eq!(t.take().kind, Kind::SoundEnd);
        let flush = t.take();
        assert_eq!(flush.kind, Kind::VideoEnd);
        assert!(flush.data.is_empty());
        // Four 100 ms intervals followed by one 150 ms gap.
        assert_eq!(flush.pts, 650_000);
        t.tell(1, Kind::Clock, 700_000);
        tick(&mut t.tasks);
        assert_eq!(t.sound.data.events.len(), 1);
        assert!(resume(t.backend));
        assert_eq!(t.take().kind, Kind::Resume);
        tick(&mut t.tasks);
        assert_eq!(t.sound.data.events, [Event::Complete(SUCCESS), Event::Eos]);
        assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
        t.tell(2, Kind::VideoDrained, 0);
        tick(&mut t.tasks);
        assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
        t.tell(1, Kind::VideoDrained, 0);
        tick(&mut t.tasks);
        assert_eq!(t.picture.data.events, t.sound.data.events);
        assert!(t.tasks.data.is_empty());
    }
}

#[test]
fn callbacks_do_not_cross_a_seek_or_backend_destruction() {
    let mut t = Trial::new();
    t.wait_for_both();
    unsafe {
        stop(t.backend);
        assert_eq!(t.take().kind, Kind::Stop);
        assert!(start(t.backend, 6_000_000));
        assert_eq!(t.take(), Message::new(2, Kind::Start, 6_000_000));
        let mut a = Packet::new(6_400_000, &[0; 4]);
        assert_eq!(push(t.audio, ptr(&mut a)), PENDING);
        assert_eq!(t.take().number, 2);
        t.tell(1, Kind::Clock, 7_000_000);
        tick(&mut t.tasks);
        tick(&mut t.tasks);
        assert_eq!(now(t.backend), i64::MIN);
        assert_eq!(t.tasks.data.len(), 1);
        (BACKEND.calls.free)(t.backend);
        t.backend = null_mut();
        tick(&mut t.tasks);
    }
    assert!(t.sound.data.events.is_empty());
    assert!(t.picture.data.events.is_empty());
    assert!(t.tasks.data.is_empty());
}

#[test]
fn a_delegate_can_stop_in_the_first_of_two_callbacks() {
    let mut t = Trial::new();
    t.wait_for_both();
    t.sound.data.stop_on_callback = t.backend;
    t.tell(1, Kind::VideoCredit, 8);
    t.tell(1, Kind::Clock, 400_000);
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events, [Event::Complete(SUCCESS)]);
    assert!(t.picture.data.events.is_empty());
    assert_eq!(t.take().kind, Kind::Stop);
    assert!(t.tasks.data.is_empty());
}

#[test]
fn after_a_seek_the_base_hears_again_where_the_movie_is() {
    let mut t = Trial::new();
    let calls = unsafe { &**t.backend.cast::<*const Backend>() };
    let area = [192, 216, 768, 432];
    assert!(t.output.borrow_mut().move_to(area));
    assert_eq!(t.take(), Message::of_area(1, area));
    unsafe { (calls.stop)(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    assert!(unsafe { (calls.start)(t.backend, 3_000_000) });
    assert_eq!(t.take(), Message::new(2, Kind::Start, 3_000_000));
    assert_eq!(t.take(), Message::of_area(2, area));
}

#[test]
fn a_movie_that_ends_right_after_a_seek_leaves_the_pages_their_colors() {
    let mut t = Trial::new();
    let mut picture = Packet::new(0, &[0, 0, 0, 1, 101, 12]);
    assert_eq!(unsafe { push(t.video, ptr(&mut picture)) }, SUCCESS);
    t.tell(1, Kind::VideoRefused, 0);
    assert_eq!(unsafe { now(t.backend) }, i64::MIN);
    assert_eq!(t.output.borrow().composed, 1);
    unsafe {
        stop(t.backend);
        assert!(start(t.backend, 6_000_000));
        // The controls are still over the movie, but it ends before its next picture has come.
        assert_eq!(t.output.borrow().composed, 1);
        stop(t.backend);
        (BACKEND.calls.free)(t.backend);
    }
    t.backend = null_mut();
    assert_eq!(t.output.borrow().composed, 0);
}

#[test]
fn a_sound_that_was_on_its_way_at_a_seek_is_no_error_and_not_heard() {
    let mut t = Trial::new();
    let calls = unsafe { &**t.backend.cast::<*const Backend>() };
    let sound = |t: &mut Trial, pts| {
        let mut packet = Packet::new(pts, &[1; 3840]);
        let status = unsafe { push(t.audio, ptr(&mut packet)) };
        (status, t.base.take().unwrap().map(|m| (m.kind, m.pts)))
    };
    let played = |pts| (SUCCESS, Some((Kind::Sound, pts)));
    let lost = (PENDING, None);
    let seek = |t: &mut Trial, pts| {
        assert!(unsafe { (calls.start)(t.backend, pts) });
        assert_eq!(t.take().kind, Kind::Start);
        assert_eq!(t.base.take().unwrap().unwrap().kind, Kind::VideoShape);
    };
    let stop = |t: &mut Trial| {
        unsafe { (calls.stop)(t.backend) };
        assert_eq!(t.take().kind, Kind::Stop);
    };
    t.shapes.clear();
    while t.base.take().unwrap().is_some() {}
    assert_eq!(sound(&mut t, 0), played(0));
    stop(&mut t);
    assert_eq!(sound(&mut t, 20_000), lost);
    assert!(t.tasks.data.is_empty());
    // This one comes after the next start, before the sound that belongs to it.
    seek(&mut t, 5_000_000);
    assert_eq!(sound(&mut t, 5_000_000), played(5_000_000));
    stop(&mut t);
    seek(&mut t, 0);
    assert_eq!(sound(&mut t, 5_020_000), lost);
    assert_eq!(sound(&mut t, 0), played(0));
    // A stream can also have no sound at its beginning.
    stop(&mut t);
    seek(&mut t, 0);
    assert_eq!(sound(&mut t, 700_000).1, played(700_000).1);
    assert!(t.sound.data.events.is_empty());
}

#[test]
fn a_jump_forward_keeps_sound_that_begins_close_to_the_last_one() {
    let mut t = Trial::new();
    let calls = unsafe { &**t.backend.cast::<*const Backend>() };
    let sound = |t: &mut Trial, pts| {
        let mut packet = Packet::new(pts, &[1; 3840]);
        unsafe { push(t.audio, ptr(&mut packet)) }
    };
    for pts in [0, 20_000, 40_000] {
        assert_eq!(sound(&mut t, pts), SUCCESS);
    }
    unsafe { (calls.stop)(t.backend) };
    // The latest key picture before that place is in the second that has just played. In a file, the
    // sound begins there as well, and the receiver waits for an answer to each of its packets.
    assert!(unsafe { (calls.start)(t.backend, 5_000_000) });
    while t.base.take().unwrap().is_some() {}
    for pts in [100_000, 120_000, 140_000] {
        assert_eq!(sound(&mut t, pts), SUCCESS, "{pts}");
    }
    assert!(t.takes_nothing());
    assert_eq!(sound(&mut t, 5_000_000), SUCCESS);
    assert_eq!(
        t.take(),
        Message {
            data: vec![1; 3840],
            ..Message::new(2, Kind::Sound, 5_000_000)
        }
    );
}

/// No sample was handed over between these two jumps. The position requested
/// by the first one is not a timestamp from the audio decoder.
#[test]
fn a_second_seek_preserves_only_the_last_actual_sound_position() {
    let mut t = Trial::new();
    let push_sound = |t: &mut Trial, pts| {
        let mut packet = Packet::new(pts, &[1; 3840]);
        unsafe { push(t.audio, ptr(&mut packet)) }
    };
    let jump = |t: &mut Trial, pts| {
        unsafe {
            stop(t.backend);
            assert!(start(t.backend, pts));
        }
        while t.base.take().unwrap().is_some() {}
    };
    // An immediate jump before the first packet must allow preroll from zero.
    jump(&mut t, 3_000_000);
    assert_eq!(push_sound(&mut t, 0), SUCCESS);
    assert!(t.takes_nothing());
    assert_eq!(push_sound(&mut t, 3_000_000), SUCCESS);
    assert_eq!(t.take().pts, 3_000_000);
    jump(&mut t, 6_000_000);
    jump(&mut t, 1_000_000);
    assert_eq!(push_sound(&mut t, 3_020_000), PENDING);
    assert!(t.takes_nothing());
    assert_eq!(push_sound(&mut t, 1_000_000), SUCCESS);
    assert_eq!(t.take().pts, 1_000_000);
    assert!(t.sound.data.events.is_empty());
}

#[test]
fn an_empty_decoder_result_also_uses_up_the_outstanding_packet() {
    for stopped in [true, false] {
        let mut t = Trial::new();
        let mut before = Packet::new(0, &[1; 3840]);
        let mut empty = Packet::new(i64::MIN, &[]);
        let mut preroll = Packet::new(20_000, &[2; 3840]);
        unsafe {
            assert_eq!(push(t.audio, ptr(&mut before)), SUCCESS);
            stop(t.backend);
            if stopped {
                assert_eq!(push(t.audio, ptr(&mut empty)), PENDING);
            }
            assert!(start(t.backend, 2_000_000));
            if !stopped {
                assert_eq!(push(t.audio, ptr(&mut empty)), SUCCESS);
            }
            while t.base.take().unwrap().is_some() {}
            assert_eq!(push(t.audio, ptr(&mut preroll)), SUCCESS);
        }
        assert!(t.takes_nothing());
        assert!(t.sound.data.events.is_empty());
    }
}

#[test]
fn a_clock_query_does_not_swallow_a_decoder_failure() {
    let mut t = Trial::new();
    t.wait_for_both();
    t.tell(1, Kind::Failed, 0);
    assert_eq!(unsafe { now(t.backend) }, i64::MIN);
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events, [Event::Complete(FAILED)]);
    assert_eq!(t.picture.data.events, [Event::Complete(FAILED)]);
    assert!(t.tasks.data.is_empty());
}

#[test]
fn no_data_access_for_protected_buffers() {
    let mut t = Trial::new();
    let mut packet = Packet {
        protected: true,
        ..Packet::new(0, &[0; 4])
    };
    assert_eq!(unsafe { push(t.video, ptr(&mut packet)) }, FAILED);
    assert_eq!(unsafe { push(t.audio, ptr(&mut packet)) }, FAILED);
    assert_eq!(packet.reads, 0);
    assert!(t.takes_nothing());
}

#[test]
fn the_receiver_hears_about_each_size_once_on_its_own_thread() {
    use video::size::tests::{FULL, HD};
    let mut t = Trial::new();
    for (i, bytes) in [HD, HD, FULL].into_iter().enumerate() {
        let mut packet = Packet::new(i as i64 * 33_333, bytes);
        assert_eq!(unsafe { push(t.video, ptr(&mut packet)) }, SUCCESS);
        assert_eq!(t.take().kind, Kind::Picture);
        assert_eq!(t.tasks.data.len(), usize::from(i != 1));
        if i != 1 {
            tick(&mut t.tasks);
        }
    }
    assert_eq!(
        t.picture.data.events,
        [Event::Size([1280, 720]), Event::Size([1920, 1080])]
    );
    // The base hears that there will be pictures, and then the same sizes.
    let shapes = [None, Some([1280, 720]), Some([1920, 1080])];
    assert_eq!(t.shapes, shapes);
    assert!(t.sound.data.events.is_empty());
}

#[test]
fn sparse_pictures_can_fill_the_decoder_before_the_clock_starts() {
    let mut t = Trial::new();
    for frame in 0..6 {
        let mut v = Packet::new(frame * 1_000_000, &[0, 0, 0, 1, 101, 12]);
        let expected = if frame == 5 { PENDING } else { SUCCESS };
        assert_eq!(unsafe { push(t.video, ptr(&mut v)) }, expected);
        assert_eq!(t.take().kind, Kind::Picture);
    }
    assert_eq!(t.tasks.data.len(), 1);
    t.tell(1, Kind::VideoCredit, 8);
    t.tell(1, Kind::Clock, 10_000);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
    let mut next = Packet::new(6_000_000, &[0, 0, 0, 1, 101, 12]);
    assert_eq!(unsafe { push(t.video, ptr(&mut next)) }, PENDING);
    assert_eq!(t.take().kind, Kind::Picture);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events.len(), 1);
    t.tell(1, Kind::Clock, 1_010_000);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events.len(), 2);
}

#[test]
fn the_extra_picture_lead_ends_as_soon_as_playback_advances() {
    let mut t = Trial::new();
    for pts in [100_000, 200_000, 280_000, 360_000, 400_000, 420_000] {
        if pts == 420_000 {
            t.tell(1, Kind::VideoCredit, 7);
            assert_eq!(unsafe { now(t.backend) }, i64::MIN);
        }
        let mut v = Packet::new(pts, &[0, 0, 0, 1, 101, 12]);
        assert_eq!(unsafe { push(t.video, ptr(&mut v)) }, SUCCESS);
        assert_eq!(t.take().kind, Kind::Picture);
    }
    t.tell(1, Kind::Clock, 50_000);
    assert_eq!(unsafe { now(t.backend) }, 50_000);
    let mut v = Packet::new(440_000, &[0, 0, 0, 1, 101, 13]);
    assert_eq!(unsafe { push(t.video, ptr(&mut v)) }, PENDING);
    assert_eq!(t.take().kind, Kind::Picture);
    t.tell(1, Kind::VideoCredit, 9);
    t.tell(1, Kind::Clock, 260_000);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
}

#[test]
fn a_pending_picture_leaves_audio_and_explicit_controls_independent() {
    let mut t = Trial::new();
    t.wait_for_both();
    t.tell(1, Kind::Clock, 250_000);
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events, [Event::Complete(SUCCESS)]);
    assert!(t.picture.data.events.is_empty());
    assert_eq!(t.pair([201, -84]), [201, -84]);
    assert!(unsafe { pause(t.backend) });
    assert_eq!(t.take().kind, Kind::Pause);
    assert!(unsafe { resume(t.backend) });
    assert_eq!(t.take().kind, Kind::Resume);
    t.tell(1, Kind::VideoCredit, 8);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
    assert_eq!(unsafe { now(t.backend) }, 250_000);
    assert!(t.tasks.data.is_empty());
    for (pts, expected) in [(560_000, SUCCESS), (570_000, PENDING)] {
        let mut v = Packet::new(pts, &[0, 0, 0, 1, 101, 12]);
        assert_eq!(unsafe { push(t.video, ptr(&mut v)) }, expected);
        assert_eq!(t.take().kind, Kind::Picture);
    }
    assert!(unsafe { pause(t.backend) });
    assert_eq!(t.take().kind, Kind::Pause);
    unsafe { stop(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
}

fn fill_picture_window(t: &mut Trial) {
    for frame in 0..6 {
        let mut v = Packet::new(frame * 16_667, &[0, 0, 0, 1, 101, 12]);
        let expected = if frame == 5 { PENDING } else { SUCCESS };
        assert_eq!(unsafe { push(t.video, ptr(&mut v)) }, expected);
        assert_eq!(t.take().kind, Kind::Picture);
    }
}

#[test]
fn seek_preroll_waits_for_its_own_worker_even_before_the_first_clock() {
    let mut t = Trial::new();
    fill_picture_window(&mut t);
    unsafe { stop(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    assert!(unsafe { start(t.backend, 9_000_000) });
    assert_eq!(t.take().number, 2);
    fill_picture_window(&mut t);
    t.tell(1, Kind::VideoCredit, 8);
    tick(&mut t.tasks); // cancelled task
    tick(&mut t.tasks);
    assert!(t.picture.data.events.is_empty());
    t.tell(2, Kind::VideoCredit, 7);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
    assert_eq!(unsafe { now(t.backend) }, i64::MIN);
    assert!(t.tasks.data.is_empty());
}

#[test]
fn a_credit_must_advance_and_cannot_cover_more_than_two_new_inputs() {
    for count in [i64::MIN, 0, 6, 7, 9, i64::MAX] {
        let mut t = Trial::new();
        fill_picture_window(&mut t);
        if count == 7 {
            t.tell(1, Kind::VideoCredit, 7);
        }
        t.tell(1, Kind::VideoCredit, count);
        tick(&mut t.tasks);
        assert_eq!(t.picture.data.events, [Event::Complete(FAILED)]);
        assert!(t.tasks.data.is_empty());
    }
}

#[test]
fn a_stuck_decoder_expires_with_or_without_a_running_clock() {
    for clock in [false, true] {
        let mut t = Trial::new();
        fill_picture_window(&mut t);
        if clock {
            t.tell(1, Kind::Clock, 40_000);
            tick(&mut t.tasks);
            t.tell(1, Kind::Clock, 80_000);
        }
        unsafe { owner(t.backend) }
            .session
            .borrow_mut()
            .expire_credit();
        tick(&mut t.tasks);
        assert_eq!(t.picture.data.events, [Event::Complete(FAILED)]);
        assert!(t.tasks.data.is_empty());
        t.tell(1, Kind::VideoCredit, 8);
        let mut v = Packet::new(100_000, &[0, 0, 0, 1, 101, 12]);
        assert_eq!(unsafe { push(t.video, ptr(&mut v)) }, FAILED);
    }
}

#[test]
fn held_and_paused_time_do_not_count_against_picture_credits() {
    let mut t = Trial::new();
    fill_picture_window(&mut t);
    unsafe { owner(t.backend) }
        .session
        .borrow_mut()
        .expire_credit();
    t.tell(1, Kind::Held, 0);
    tick(&mut t.tasks);
    t.tell(1, Kind::Clock, 0);
    tick(&mut t.tasks);
    unsafe { owner(t.backend) }
        .session
        .borrow_mut()
        .expire_credit();
    assert!(unsafe { pause(t.backend) });
    tick(&mut t.tasks);
    assert!(unsafe { resume(t.backend) });
    tick(&mut t.tasks);
    assert!(t.picture.data.events.is_empty());
    t.tell(1, Kind::VideoCredit, 7);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
}

#[cfg(not(chrome_72))]
#[test]
fn normal_media_preserves_the_source_until_the_stream_requests_less() {
    let mut t = Trial::new();
    let source = [i16::MIN, i16::MAX];
    assert_eq!(t.pair(source), source);
    assert_eq!(t.pair([-1, 1]), [-1, 1]);
    assert_eq!(crate::volume(0), 1.0);
    assert!(!crate::is_muted(0));
    assert!(unsafe { multiplier(t.audio, 0.5) });
    assert_eq!(t.settled([-10_000, 20_000]), [-5_000, 10_000]);
    assert_eq!(crate::volume(0), 1.0);
    assert!(unsafe { multiplier(t.audio, 0.0) });
    assert_eq!(t.settled(source), [0, 0]);
}

#[cfg(not(chrome_72))]
#[test]
fn cast_volume_limit_and_mute_are_independent_of_the_tv_controls() {
    // Only this test changes a global level. Keep it off the normal media
    // channel used by every other trial, including concurrent playback.
    let channel = 1;
    let saved = crate::volume(channel);
    assert_eq!(saved, 0.5);
    let mut t = Trial::with_content(channel);
    let source = [10_000, -10_000];
    crate::set_volume(0, channel, 0.9);
    assert_eq!(t.pair(source), [5_012, -5_012]); // 6 dB down
    unsafe {
        stop(t.backend);
        assert_eq!(t.take().kind, Kind::Stop);
        assert!(start(t.backend, 0));
        assert_eq!(t.take().kind, Kind::Start);
    }
    assert_eq!(t.pair(source), [5_012, -5_012]);
    crate::set_volume(0, channel, 1.0);
    assert_eq!(crate::gain(channel), 1.0);
    assert_eq!(t.settled(source), source);
    crate::set_limit(channel, 0.5);
    assert_eq!(crate::volume(channel), 1.0);
    assert!((crate::gain(channel) - 10.0f32.powf(-30.0 / 20.0)).abs() < 1e-6);
    assert_eq!(t.settled(source), [316, -316]);
    crate::set_muted(0, channel, true);
    assert_eq!(crate::gain(channel), 0.0);
    drop(t);
    let mut t = Trial::with_content(channel);
    assert!(crate::is_muted(channel));
    assert_eq!(t.pair(source), [0, 0]);
    crate::set_limit(channel, 1.0);
    assert_eq!(crate::gain(channel), 0.0);
    crate::set_muted(0, channel, false);
    crate::set_volume(0, channel, f32::NAN);
    assert_eq!(crate::gain(channel), 1.0);
    assert_eq!(t.settled(source), source);
    crate::set_volume(0, channel, 0.0);
    assert_eq!(crate::gain(channel), 0.0);
    assert_eq!(t.settled(source), [0, 0]);
    crate::set_volume(0, channel, saved);
}

#[test]
fn queued_controls_are_flushed_without_another_push_or_clock_query() {
    use std::io::{ErrorKind, Read, Write};
    let mut t = Trial::new();
    let (mut socket, mut peer) = UnixStream::pair().unwrap();
    unsafe {
        stop(t.backend);
        let link = Link::new(socket.try_clone().unwrap()).unwrap();
        owner(t.backend).session.borrow_mut().connect(link);
    }
    let mut incoming = Link::new(peer.try_clone().unwrap()).unwrap();
    for kind in [Kind::Start, Kind::Pause, Kind::Resume] {
        let mut filled = 0;
        loop {
            match socket.write(&[0; 4096]) {
                Ok(n) if n > 0 => filled += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                other => panic!("cannot fill test socket: {other:?}"),
            }
        }
        assert!(filled > 0);
        unsafe {
            assert!(match kind {
                Kind::Start => start(t.backend, 0),
                Kind::Pause => pause(t.backend),
                Kind::Resume => resume(t.backend),
                _ => unreachable!(),
            });
        }
        assert_eq!(t.tasks.data.len(), 1);
        peer.read_exact(&mut vec![0; filled]).unwrap();
        tick(&mut t.tasks);
        assert_eq!(incoming.take().unwrap().unwrap().kind, kind);
        if kind == Kind::Start {
            let shape = incoming.take().unwrap().unwrap();
            assert_eq!(shape, Message::of_code(shape.number, Code::H264));
        }
        assert!(t.tasks.data.is_empty());
    }
}

#[test]
fn missing_video_timestamps_advance_by_the_recent_display_interval() {
    let mut t = Trial::new();
    for (stamp, expected) in [
        (0, 0),
        (40_000, 40_000),
        (i64::MIN, 80_000),
        (i64::MIN, 120_000),
    ] {
        let mut packet = Packet::new(stamp, &[0, 0, 0, 1, 101, 12]);
        assert_eq!(unsafe { push(t.video, ptr(&mut packet)) }, SUCCESS);
        assert_eq!(t.take().pts, expected);
    }
}

#[test]
fn restarting_after_the_last_picture_needs_its_own_clock_and_drain() {
    let mut t = Trial::new();
    unsafe {
        for number in [1, 2] {
            let mut picture = Packet::new(0, &[0, 0, 0, 1, 101, 12]);
            let mut last = Packet {
                eos: true,
                ..Packet::new(0, &[])
            };
            assert_eq!(push(t.video, ptr(&mut picture)), SUCCESS);
            assert_eq!(t.take().kind, Kind::Picture);
            assert_eq!(push(t.video, ptr(&mut last)), SUCCESS);
            assert_eq!(t.take(), Message::new(number, Kind::VideoEnd, 16_667));
            tick(&mut t.tasks);
            assert_eq!(now(t.backend), i64::MIN);
            assert!(t.picture.data.events.is_empty());
            t.tell(number, Kind::Clock, 16_667);
            tick(&mut t.tasks);
            assert!(t.picture.data.events.is_empty());
            t.tell(number, Kind::VideoDrained, 0);
            tick(&mut t.tasks);
            assert_eq!(t.picture.data.events, [Event::Eos]);
            assert!(t.tasks.data.is_empty());
            if number == 1 {
                stop(t.backend);
                assert_eq!(t.take().kind, Kind::Stop);
                for stale in [Kind::Clock, Kind::Held, Kind::VideoDrained] {
                    t.tell(1, stale, 16_667);
                }
                t.picture.data.events.clear();
                assert!(start(t.backend, 0));
                assert_eq!(t.take(), Message::new(2, Kind::Start, 0));
            }
        }
    }
}

#[test]
fn missing_audio_timestamps_follow_pairs_and_restart_at_the_next_anchor() {
    let mut t = Trial::new();
    let absent = i64::MIN;
    for (stamp, expected) in [
        (0, 0),
        (absent, 2666),
        (absent, 5333),
        (absent, 8000),
        (10_000, 10_000),
        (absent, 12_666),
        (absent, 15_333),
        (absent, 18_000),
    ] {
        let mut packet = Packet::new(stamp, &[0; 128 * 4]);
        assert_eq!(unsafe { push(t.audio, ptr(&mut packet)) }, SUCCESS);
        assert_eq!(t.take().pts, expected);
    }
}
