// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-cast pictures`: puts the frames of Google's receiver on the screen, and does nothing else.
//!
//! The picture processor has one layer between the picture and Lumo's menu. This program shows the
//! receiver's frames there. So the menu and the volume stay above them, and `lumo-base` does not
//! have to know. Normally the graphics chip has written the frames already. During software
//! playback we put the receiver's controls over the movie on that same layer.
//!
//! The layer would also cover the picture of HDMI-1 to HDMI-4. So `main` says over the standard
//! output, which is a connection, when the TV shows Chromecast: one byte, 1 or 0. The same byte again
//! means that somebody has started an app. Behind a hidden layer the frames go on, but soon only one
//! per second, see `unseen`.
//!
//! `helper` starts this program with the screen device as its only one. The connection to the
//! receiver is the standard input, see `frames`. When the receiver is gone, it hides the layer and
//! ends. It must get to that, so nobody may kill it before.
use crate::frames::{COUNT, FRAME, HEIGHT, MEMORY, OFFSET, ROW, SHOWN, WIDTH};
#[cfg(feature = "software-video")]
use crate::{paint::Movie, pictures::Channel, timing::Display};
use std::fs::{File, OpenOptions};
use std::io::{Error, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use unseen::Unseen;

/// What makes `lumo-cast` this program.
pub const ARGUMENT: &str = "pictures";
/// After `ARGUMENT`: send one byte over the standard output when the layer is first shown. The
/// launcher of the streaming apps shares this program and wants to know.
pub const TELL: &str = "tell";
/// After `ARGUMENT`: the file at `PICTURE_FILE` gets the page each time `TAKE` comes over the
/// standard output's connection, see `picture`.
pub const LOOK: &str = "look";
pub const PICTURE_FILE: i32 = 9;
pub const TAKE: u8 = 2;
const DEVICE: &str = "/dev/hidtv2dge";
/// The layer above the picture and below the menu.
const LAYER: u32 = 1;
const DEPTH: u32 = 32;
/// Exchange the frames between two pictures, and wait for that.
const IN_STEP: u32 = 1;

/// Where the picture begins in what the mixer puts out: so many columns and rows after its start.
/// The layer has to begin at the same place. The chip has no register that tells it. These numbers
/// come from watching a TV, and a frame around the whole picture shows whether they are right.
const START: u32 = 256 | 12 << 16;
/// The driver keeps such a start for 16 kinds of picture and, in each, for its 4 layers.
const LAYERS: usize = 4;

/// The driver's calls, and how many words each of them reads.
const STARTS: (u32, usize) = (0x4670, 16 * LAYERS);
const DESCRIBE: (u32, usize) = (0x4631, 16);
const SHOW: (u32, usize) = (0x4632, 2);
const EXCHANGE: (u32, usize) = (0x4633, 8);

#[cfg(feature = "gpu-video")]
mod exchange;
mod picture;
mod unseen;

struct Layer {
    device: File,
    /// Remember the finished page even when a movie covers it.
    page: Option<Page>,
    #[cfg(feature = "software-video")]
    movie: Option<Playback>,
    is_wanted: bool,
    is_shown: bool,
    unseen: Unseen,
}

#[cfg(feature = "software-video")]
struct Playback {
    channel: Channel,
    movie: Movie,
    #[cfg(feature = "gpu-video")]
    gpu: Option<(crate::gpu::Movie, exchange::Exchange)>,
    last: Receipt,
    timing: Display,
}

/// A page flip may arrive before or after the drain request. The layer
/// may also be hidden. Only the completed exchange matters here.
#[cfg(feature = "software-video")]
#[derive(Clone, Copy)]
enum Receipt {
    Empty,
    Copied,
    Requested,
    Submitted,
}

#[cfg(feature = "software-video")]
impl Playback {
    fn new(channel: Channel) -> Self {
        Self {
            channel,
            movie: Movie::default(),
            #[cfg(feature = "gpu-video")]
            gpu: None,
            last: Receipt::Empty,
            timing: Display::default(),
        }
    }

    #[cfg(feature = "gpu-video")]
    fn graphics(&mut self, device: &File) {
        if crate::gpu::Pipes::provided() {
            let prepared = crate::gpu::Movie::open(device, &self.channel).and_then(|movie| {
                exchange::Exchange::start(device, Layer::exchange).map(|worker| (movie, worker))
            });
            match prepared {
                Ok(pair) => self.gpu = Some(pair),
                Err(error) => {
                    eprintln!("lumo-cast: using software display: {error}");
                }
            }
        }
    }

    fn finish(&mut self, _preparation: Option<Instant>) -> Result<()> {
        #[cfg(feature = "gpu-video")]
        if let Some((_, worker)) = &mut self.gpu {
            worker.complete(&mut self.timing, _preparation)?;
        }
        Ok(())
    }

    fn drain(&mut self) -> Result<()> {
        self.finish(None)?;
        #[cfg(feature = "gpu-video")]
        if let Some((gpu, _)) = &mut self.gpu {
            gpu.collect()?;
        }
        self.channel.exchanged()?;
        self.report();
        Ok(())
    }

    fn report(&mut self) {
        #[cfg(feature = "gpu-video")]
        if let Some((gpu, worker)) = &mut self.gpu {
            if worker.overlapped > 0 {
                let line = format!("video: gpu overlap {}\n", worker.overlapped);
                let _ = std::io::stderr().write_all(line.as_bytes());
                worker.overlapped = 0;
            }
            gpu.totals();
        }
        self.timing.report();
    }

    /// Return true for a picture or clear that needs a redraw. A request
    /// arriving after the exchange needs only its receipt.
    fn receive(&mut self) -> Result<bool> {
        if self.channel.drain_requested()? {
            self.last = match self.last {
                Receipt::Copied => Receipt::Requested,
                Receipt::Submitted => {
                    self.drain()?;
                    Receipt::Empty
                }
                _ => return Err(std::io::ErrorKind::InvalidData.into()),
            };
            // If the very first page and a queued stop or seek arrive
            // together, consume its clear before exchanging that page.
            if !matches!(self.last, Receipt::Requested)
                || !lumo_line::wait(&[self.channel.control.as_fd()], Duration::ZERO)?[0]
            {
                return Ok(false);
            }
        }
        let start = Instant::now();
        #[cfg(feature = "gpu-video")]
        if let Some((gpu, _)) = &mut self.gpu {
            gpu.receive(&mut self.channel)?;
        } else {
            self.movie.receive(&mut self.channel)?;
        }
        #[cfg(not(feature = "gpu-video"))]
        self.movie.receive(&mut self.channel)?;
        self.timing.receive.record(start.elapsed());
        self.last = Receipt::Copied;
        Ok(true)
    }

    fn present(
        &mut self,
        device: &File,
        page: Page,
        changed: bool,
        exchange: impl FnOnce(&File, u32) -> Result<()>,
    ) -> Result<bool> {
        let start = Instant::now();
        #[cfg(feature = "gpu-video")]
        let prepared = match &mut self.gpu {
            Some((gpu, _)) => gpu.prepare(page, changed)?,
            None => self.movie.prepare(device, page, changed)?,
        };
        #[cfg(not(feature = "gpu-video"))]
        let prepared = self.movie.prepare(device, page, changed)?;
        let Some(offset) = prepared else {
            self.finish(None)?;
            self.report();
            self.last = Receipt::Empty;
            return Ok(false);
        };
        let ready = Instant::now();
        self.timing.prepare.record(ready - start);
        // While the driver was exchanging A for B, only C could be
        // prepared. Require B to be complete before allowing another draw.
        self.finish(Some(start))?;
        let fresh = matches!(self.last, Receipt::Copied | Receipt::Requested);
        if fresh {
            self.channel.wait_before_exchange();
        }
        #[cfg(feature = "gpu-video")]
        if let Some((gpu, worker)) = &mut self.gpu {
            worker.push(offset, fresh)?;
            // A page acknowledgement releases the receiver's slot.
            if changed {
                worker.complete(&mut self.timing, None)?;
            }
            gpu.presented();
        } else {
            self.direct(device, offset, fresh, exchange)?;
        }
        #[cfg(not(feature = "gpu-video"))]
        self.direct(device, offset, fresh, exchange)?;
        self.last = match self.last {
            Receipt::Requested => {
                self.drain()?;
                Receipt::Empty
            }
            Receipt::Copied => Receipt::Submitted,
            state => state,
        };
        Ok(true)
    }

    fn direct(
        &mut self,
        device: &File,
        offset: u32,
        fresh: bool,
        exchange: impl FnOnce(&File, u32) -> Result<()>,
    ) -> Result<()> {
        let submit = Instant::now();
        exchange(device, offset)?;
        let done = Instant::now();
        self.timing.exchange.record(done - submit);
        if fresh {
            self.timing.exchanged(done);
        }
        self.movie.presented();
        Ok(())
    }
}

/// Only a completed frame in the receiver's three slots can become a page.
#[derive(Clone, Copy)]
pub struct Page(u32);

impl Page {
    pub fn new(index: u8) -> Result<Self> {
        let index = u32::from(index);
        if index >= COUNT {
            return Err(Error::from_raw_os_error(libc::EINVAL));
        }
        Ok(Self(OFFSET + index * FRAME))
    }

    pub fn offset(self) -> u32 {
        self.0
    }
}

pub fn run() -> Result<()> {
    let mut receiver = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let words = File::from(std::io::stdout().as_fd().try_clone_to_owned()?);
    let mut layer = Layer::open()?;
    let has = |word| std::env::args().any(|argument| argument == word);
    let tell = has(TELL);
    // SAFETY: the launcher has put the file there, and nothing else in this process uses it.
    let look = has(LOOK).then(|| unsafe { File::from_raw_fd(PICTURE_FILE) });
    let result = listen(&mut layer, &mut receiver, Some(words), tell, look);
    result.and(layer.drain_display()).and(layer.show(false))
}

fn listen(
    layer: &mut Layer,
    receiver: &mut File,
    mut words: Option<File>,
    mut tell: bool,
    look: Option<File>,
) -> Result<()> {
    let mut said = false;
    let (mut frame, mut wanted) = ([0], [0]);
    // Withhold the page acknowledgement while its slot is being read.
    // Keep listening for video, visibility and receiver exit throughout.
    let mut pending: Option<Page> = None;
    // A paused picture can delay at most one control update.
    #[cfg(feature = "gpu-video")]
    let mut new_picture = false;
    // The answer for a page that nobody sees, and when the receiver gets it.
    let mut late: Option<(u8, Instant)> = None;
    loop {
        if tell && layer.is_shown {
            // A launcher that has gone needs no word.
            let _ = words.as_mut().map(|words| words.write_all(&[1]));
            tell = false;
        }
        let reading = layer.reading();
        let left = |(_, due): (u8, Instant)| due.saturating_duration_since(Instant::now());
        let timeout = reading
            .map_or(Duration::MAX, |(_, time)| time)
            .min(late.map_or(Duration::MAX, left));
        let files: Vec<_> = [
            Some(&*receiver),
            words.as_ref(),
            reading.map(|(socket, _)| socket),
            #[cfg(feature = "software-video")]
            layer.movie.as_ref().map(|movie| &movie.channel.control),
        ]
        .into_iter()
        .flatten()
        .map(AsFd::as_fd)
        .collect();
        let ready = lumo_line::wait(&files, timeout)?;
        let page_index = 1 + usize::from(words.is_some());
        let finished = reading.is_some() && ready[page_index];
        #[cfg(feature = "gpu-video")]
        let ready = if finished
            && new_picture
            && layer.is_wanted
            && let Some((_, left)) = layer.reading()
        {
            exchange::together(files, ready, page_index, left)?
        } else {
            ready
        };
        let mut is_told = false;
        if words.is_some() && ready[1] {
            // Without `main` the layer stays as it is, until the receiver ends, too.
            match words.as_mut().map(|words| words.read(&mut wanted)) {
                Some(Ok(1)) if wanted == [TAKE] => layer.take(look.as_ref()),
                Some(Ok(1)) => {
                    layer.want(wanted == [1])?;
                    is_told = true;
                }
                _ => words = None,
            }
        }
        // Whoever chooses Chromecast sees the last page at once, and the next one follows. A new app
        // does not wait for the one before it either.
        if let Some((answer, _)) = late.take_if(|(_, due)| is_told || *due <= Instant::now())
            && receiver.write_all(&[answer]).is_err()
        {
            break;
        }
        // The connection answers with no byte at all when the receiver is gone.
        if ready[0] {
            if !matches!(receiver.read(&mut frame), Ok(1)) {
                break;
            }
            if pending.is_some() || late.is_some() {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
        }
        // Combine simultaneous completions in one exchange. A pause can
        // still repaint the controls over the most recent decoded frame.
        #[cfg(feature = "software-video")]
        let picture = if let Some(movie) = &mut layer.movie
            && ready.last() == Some(&true)
        {
            match movie.receive() {
                Ok(redraw) => redraw,
                Err(error) => {
                    layer.end_movie(error);
                    true
                }
            }
        } else {
            false
        };
        #[cfg(not(feature = "software-video"))]
        let picture = false;
        let mut update = if ready[0] {
            Some(Page::new(frame[0]))
        } else if finished || layer.reading().is_none_or(|(_, left)| left.is_zero()) {
            // A drain or clear can also finish or retire a pending read.
            pending.take().map(Ok)
        } else {
            None
        };
        if ready[0]
            && let Some(Ok(page)) = &update
        {
            match layer.defer(*page) {
                Ok(true) => {
                    pending = Some(*page);
                    update = None;
                }
                Err(error) => update = Some(Err(error)),
                Ok(false) => {}
            }
        }
        if update.is_none() && !picture {
            layer.follow()?;
            continue;
        }
        let reply = update.is_some();
        let shown = update.transpose().and_then(|page| layer.present(page));
        if let Err(error) = &shown
            && !said
        {
            eprintln!("lumo-cast: no picture: {error}");
            said = true;
        }
        #[cfg(feature = "gpu-video")]
        {
            new_picture = picture && shown.is_ok();
        }
        let answer = if shown.is_ok() { SHOWN } else { !SHOWN };
        if reply {
            let now = Instant::now();
            let rest = layer.unseen.rest(now, layer.is_wanted);
            if !rest.is_zero() {
                late = Some((answer, now + rest));
            } else if receiver.write_all(&[answer]).is_err() {
                break;
            }
        }
    }
    Ok(())
}

impl Layer {
    /// Take the layer, with empty frames. It stays hidden until the first picture.
    fn open() -> Result<Self> {
        let device = OpenOptions::new().read(true).write(true).open(DEVICE)?;
        let empty = [0; ROW as usize];
        for row in 0..COUNT * HEIGHT {
            device.write_all_at(&empty, u64::from(OFFSET + row * ROW))?;
        }
        #[cfg(feature = "software-video")]
        let movie = Channel::receive()?.map(Playback::new);
        #[cfg(feature = "gpu-video")]
        let mut movie = movie;
        #[cfg(feature = "gpu-video")]
        if let Some(playback) = &mut movie {
            playback.graphics(&device);
        }
        let layer = Self {
            device,
            page: None,
            #[cfg(feature = "software-video")]
            movie,
            is_wanted: false,
            is_shown: false,
            unseen: Unseen::default(),
        };
        // The menu's layer goes to the converter by itself and begins at 0.
        let starts: [u32; STARTS.1] = std::array::from_fn(|i| {
            if i % LAYERS == LAYER as usize {
                START
            } else {
                0
            }
        });
        Self::send(&layer.device, STARTS.0, starts)?;
        let mut form = [0; DESCRIBE.1];
        let place = MEMORY + OFFSET;
        form[..7].copy_from_slice(&[LAYER, 0, place, ROW, DEPTH, WIDTH, HEIGHT]);
        form[9] = u32::MAX;
        form[14] = place;
        Self::send(&layer.device, DESCRIBE.0, form)?;
        Ok(layer)
    }

    #[cfg(feature = "software-video")]
    fn end_movie(&mut self, error: Error) {
        let _ = self.drain_display();
        self.movie = None;
        if error.kind() != std::io::ErrorKind::UnexpectedEof {
            eprintln!("lumo-cast: movie display stopped: {error}");
        }
    }

    #[cfg(feature = "software-video")]
    fn present_movie(&mut self, page: Page, changed: bool) -> Result<bool> {
        let Some(movie) = &mut self.movie else {
            return Ok(false);
        };
        movie.present(&self.device, page, changed, Self::exchange)
    }

    fn present(&mut self, update: Option<Page>) -> Result<()> {
        let Some(page) = update.or(self.page) else {
            // A movie could arrive before the receiver's first flip.
            return Ok(());
        };
        #[cfg(feature = "software-video")]
        let composite = match self.present_movie(page, update.is_some()) {
            Ok(visible) => visible,
            Err(error) => {
                self.end_movie(error);
                false
            }
        };
        #[cfg(not(feature = "software-video"))]
        let composite = false;
        // Keep the receiver and its escape controls available even after
        // the decoder goes away or a composite cannot be displayed.
        if !composite {
            Self::exchange(&self.device, page.offset())?;
        }
        self.page = Some(page);
        self.follow()
    }

    fn exchange(device: &File, offset: u32) -> Result<()> {
        let place = MEMORY + offset;
        let words: [u32; EXCHANGE.1] = [LAYER, place, IN_STEP, WIDTH, HEIGHT, DEPTH, ROW, place];
        Self::send(device, EXCHANGE.0, words)
    }

    /// Write the page into the file, if there is both. A picture that fails changes nothing else.
    fn take(&self, to: Option<&File>) {
        if let Some((page, to)) = self.page.zip(to)
            && let Err(error) = picture::write(&self.device, page.offset(), to)
        {
            eprintln!("lumo-cast: no picture of the page: {error}");
        }
    }

    fn want(&mut self, on: bool) -> Result<()> {
        self.is_wanted = on;
        self.unseen = Unseen::default();
        // Hide immediately. Show only after this poll's page, clear or
        // receiver EOF, so an old movie cannot flash on a returning input.
        if !on {
            self.follow()?;
        }
        Ok(())
    }

    fn reading(&self) -> Option<(&File, Duration)> {
        #[cfg(feature = "gpu-video")]
        if let Some((gpu, _)) = &self.movie.as_ref()?.gpu {
            return gpu.waiting();
        }
        None
    }

    fn defer(&mut self, _page: Page) -> Result<bool> {
        #[cfg(feature = "gpu-video")]
        if let Some(playback) = &mut self.movie
            && let Some((gpu, _)) = &mut playback.gpu
        {
            return gpu.queue(_page);
        }
        Ok(false)
    }

    fn drain_display(&mut self) -> Result<()> {
        #[cfg(feature = "software-video")]
        if let Some(playback) = &mut self.movie {
            playback.finish(None)?;
        }
        Ok(())
    }

    fn follow(&mut self) -> Result<()> {
        let on = self.page.is_some() && self.is_wanted;
        if on != self.is_shown {
            self.drain_display()?;
            self.show(on)?;
            self.is_shown = on;
            #[cfg(feature = "gpu-video")]
            if !on
                && let Some(playback) = &mut self.movie
                && let Some((gpu, _)) = &mut playback.gpu
                && gpu.waiting().is_some()
            {
                gpu.discard()?;
            }
        }
        Ok(())
    }

    fn show(&self, on: bool) -> Result<()> {
        let words: [u32; SHOW.1] = [LAYER, on.into()];
        Self::send(&self.device, SHOW.0, words)
    }

    fn send<const WORDS: usize>(device: &File, call: u32, mut words: [u32; WORDS]) -> Result<()> {
        // SAFETY: each call reads as many words as its constant says, and the types above make sure
        // of that. The driver stores the places in them and does not use them as addresses here.
        let result = unsafe { libc::ioctl(device.as_raw_fd(), call as _, words.as_mut_ptr()) };
        match result {
            0.. => Ok(()),
            -1 => Err(Error::last_os_error()),
            // The driver has some answers of its own, which the system does not know.
            own => Err(Error::other(format!("{call:04x} answers {own}"))),
        }
    }
}

#[cfg(all(test, feature = "software-video"))]
mod tests {
    use super::*;
    use crate::{helper, pictures::Shape};
    use std::fs;
    use std::os::fd::OwnedFd;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// An unlinked sparse file stands in for the screen. Exchange closures
    /// below never send a driver command.
    fn screen() -> Result<File> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "lumo-display-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        fs::remove_file(path)?;
        file.set_len(u64::from(OFFSET + COUNT * FRAME))?;
        Ok(file)
    }

    fn copied() -> Result<(Channel, Playback)> {
        let (mut player, screen) = Channel::test_pair()?;
        let mut movie = Playback::new(screen);
        let shape = Shape::new([32, 18, 0, 0]).unwrap();
        player.send(Some((shape, &vec![128; shape.bytes()])))?;
        assert!(movie.receive()?);
        assert!(player.ready()?);
        Ok((player, movie))
    }

    #[test]
    fn a_movie_before_the_first_page_waits_for_the_exchange_even_if_hidden() -> Result<()> {
        let device = screen()?;
        let (mut player, mut movie) = copied()?;
        player.drain()?;
        assert!(!movie.receive()?);
        assert!(!player.ready()?);
        // No visibility request. A completed exchange is sufficient.
        assert!(movie.present(&device, Page::new(0)?, true, |_, _| {
            assert!(!player.ready()?);
            Ok(())
        })?);
        assert!(player.ready()?);
        Ok(())
    }

    #[test]
    fn a_failed_exchange_never_confirms_the_final_frame() -> Result<()> {
        let device = screen()?;
        let (mut player, mut movie) = copied()?;
        player.drain()?;
        assert!(!movie.receive()?);
        let failed = movie.present(&device, Page::new(1)?, true, |_, _| {
            Err(Error::other("exchange"))
        });
        assert!(failed.is_err());
        assert!(!player.ready()?);
        drop(movie);
        assert!(player.ready().is_err());
        Ok(())
    }

    #[test]
    fn a_late_drain_after_a_successful_exchange_needs_no_redraw() -> Result<()> {
        let (mut player, mut movie) = copied()?;
        assert!(movie.present(&screen()?, Page::new(2)?, true, |_, _| Ok(()))?);
        player.drain()?;
        assert!(!movie.receive()?);
        assert!(player.ready()?);
        Ok(())
    }

    #[test]
    fn a_clear_can_cancel_a_drain_before_the_first_page() -> Result<()> {
        for queued in [false, true] {
            let (mut player, mut movie) = copied()?;
            player.drain()?;
            if !queued {
                assert!(!movie.receive()?);
            }
            assert!(player.cancel_drain()?);
            assert!(!player.ready()?);
            assert!(movie.receive()?);
            assert!(player.ready()?);
            let exchanged = movie.present(&screen()?, Page::new(0)?, true, |_, _| {
                panic!("The old movie must remain hidden")
            })?;
            assert!(!exchanged);
        }
        Ok(())
    }

    #[test]
    fn simultaneous_show_and_receiver_exit_leave_the_old_layer_hidden() -> Result<()> {
        let mut layer = Layer {
            device: screen()?,
            page: Some(Page::new(2)?),
            movie: None,
            is_wanted: false,
            is_shown: false,
            unseen: Unseen::default(),
        };
        let (receiver, other) = helper::connection()?;
        let (words, launcher) = helper::connection()?;
        File::from(launcher).write_all(&[1])?;
        // A child forked by a parallel test can hold the descriptor
        // until exec. Signal EOF even if that copy is still open.
        std::os::unix::net::UnixStream::from(other).shutdown(std::net::Shutdown::Write)?;
        // Both descriptors are ready. Showing even once would attempt
        // an ioctl on the sparse file and fail this check.
        listen(
            &mut layer,
            &mut File::from(receiver),
            Some(words.into()),
            false,
        )?;
        assert!(layer.is_wanted && !layer.is_shown);
        Ok(())
    }

    /// How long the receiver waits for three answers while its page moves and nobody sees it. During
    /// the second one `main` says this word, after 100 ms.
    fn waits(word: u8) -> Result<[Duration; 3]> {
        let mut layer = Layer {
            device: screen()?,
            page: None,
            movie: None,
            is_wanted: false,
            is_shown: false,
            unseen: Unseen::default(),
        };
        // The page has moved for half a minute.
        let now = Instant::now();
        for second in (0..=30).rev() {
            let then = now.checked_sub(Duration::from_secs(second)).unwrap();
            layer.unseen.rest(then, false);
        }
        let (receiver, other) = helper::connection()?;
        let (words, launcher) = helper::connection()?;
        let (mut other, mut launcher) = (File::from(other), File::from(launcher));
        let far = std::thread::spawn(move || -> Result<[Duration; 3]> {
            let mut picture = |is_told: bool| -> Result<Duration> {
                let start = Instant::now();
                other.write_all(&[0])?;
                if is_told {
                    std::thread::sleep(Duration::from_millis(100));
                    launcher.write_all(&[word])?;
                }
                other.read_exact(&mut [0])?;
                Ok(start.elapsed())
            };
            let times = [picture(false)?, picture(true)?, picture(false)?];
            // A child forked by a parallel test can hold the descriptor, see above.
            std::os::unix::net::UnixStream::from(OwnedFd::from(other))
                .shutdown(std::net::Shutdown::Write)?;
            Ok(times)
        });
        // The sparse file refuses the exchange. That is an answer, too, and the layer stays hidden.
        listen(
            &mut layer,
            &mut File::from(receiver),
            Some(words.into()),
            false,
        )?;
        far.join().unwrap()
    }

    #[test]
    fn an_unseen_page_waits_until_somebody_chooses_chromecast_or_starts_an_app() -> Result<()> {
        for word in [1, 0] {
            let [alone, told, next] = waits(word)?;
            assert!(alone >= Duration::from_secs(1), "{word}: {alone:?}");
            assert!((100..600).contains(&told.as_millis()), "{word}: {told:?}");
            assert!(next < Duration::from_millis(500), "{word}: {next:?}");
        }
        Ok(())
    }
}
