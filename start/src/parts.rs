// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-start parts FILE`: put the TV's browser, its way to protected films, Cobalt and Netflix's
//! program back on a TV that no longer has them, such as one that was cleaned before `clean` kept them.
//!
//! FILE is made on a PC from the owner's own saved copy of this TV, see `tools/streaming_parts.py`.
//! It is never part of Git, a release or a download. Only names, sizes and SHA-256 sums are here,
//! of the files that `lumo_line::streaming` names and those for protected films, for firmware
//! 11.0.120.1-1. Nothing of them is in Lumo. Among them are signed programs of the maker for the
//! sealed part of the chip: three listed here, for Widevine, PlayReady and Netflix, and one inside the
//! browser's image, for Apple's protection, which Lumo never starts. So FILE goes only to the TV
//! that it came from and never into a guest. None of them is a certificate or a key of this TV. The
//! folder of Netflix's program had some of unknown origin, `data/credentials`. They are not listed.
//!
//! FILE is the line `HEADER` and then, for each part, a line `path size` and the bytes. The whole
//! file is checked before anything is written, and so is the free space. A path that is there
//! stays as it is, whatever is in it: nothing is overwritten or deleted, except this command's own
//! unfinished drafts. Only a program of the list that nobody may start gets that right. A part arrives under a draft name and gets its own name when it is complete.
use ring::digest::{Context, SHA256};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const HEADER: &str = "lumo-parts 1";
/// What a draft is called, beside its place.
const DRAFT: &str = ".lumo-part";
/// Kept free on a partition beyond the parts, in bytes.
const SPARE: u64 = 1 << 20;

#[derive(Clone, Debug)]
pub struct Part {
    /// Below `/`, beginning with `system/` or `data/`.
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// Netflix's program and the open libraries that it was built with, one per line: size, SHA-256 and path.
const NETFLIX: &str = include_str!("parts/netflix");

/// All the parts, `FILES` and those of `NETFLIX`. FILE may have any of them.
pub fn files() -> &'static [Part] {
    static ALL: OnceLock<Vec<Part>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = FILES.to_vec();
        all.extend(NETFLIX.lines().filter_map(Part::read));
        all
    })
}

impl Part {
    fn read(line: &'static str) -> Option<Self> {
        let (size, rest) = line.split_once(' ')?;
        let (sha256, path) = rest.split_once(' ')?;
        let size = size.parse().ok()?;
        Some(Self { path, size, sha256 })
    }

    /// Programs can be started, everything else only be read, whatever the caller's `umask` is: the
    /// users of the streaming apps are not the owner.
    fn mode(&self) -> u32 {
        let programs = ["system/bin/netflix/bin/", "system/bin/amazon/"];
        match programs.iter().any(|folder| self.path.starts_with(folder)) {
            true => 0o755,
            false => 0o644,
        }
    }
}

/// The parts of firmware 11.0.120.1-1 for the browser, protected films and Cobalt.
const FILES: &[Part] = &[
    Part {
        path: "system/build.prop",
        size: 1189,
        sha256: "5742ec4d4e8943f875b6c3228fa022918dec325004bf7f0b0896fbf6608460e0",
    },
    Part {
        path: "system/lib/libMali.so",
        size: 1686860,
        sha256: "cb5bb5a2ac5a114aed07faff321b6bbddba293a27d28aecf52e3c0a2a66f336c",
    },
    Part {
        path: "system/lib/libfreebl3.so",
        size: 5876,
        sha256: "4e4445c0160df1ffa357d67567a341ed125e7d7943cb4f2524585908b45a8f2f",
    },
    Part {
        path: "system/lib/libfreeblpriv3.so",
        size: 321496,
        sha256: "900e746c99b12f065dc5f0593ce43fe9683af225ddba3b7af34976398af6bbf6",
    },
    Part {
        path: "system/lib/libnspr4.so",
        size: 154832,
        sha256: "0d3e7ae42f94d5c14030b10bfb17d764e34a94c6188eef65a9763d15b3a81b9a",
    },
    Part {
        path: "system/lib/libnss3.so",
        size: 765764,
        sha256: "3da944ecfefa89691aef8feb853650c2488f2f2d9936edb720a5a452061371aa",
    },
    Part {
        path: "system/lib/libnssckbi.so",
        size: 315648,
        sha256: "6c203f9fd7d7beedfb86b5f7770e36a98c8a0e86d03014fbcc3a984e49bc95e0",
    },
    Part {
        path: "system/lib/libnssutil3.so",
        size: 116652,
        sha256: "8800965d8384686f52bec116a1bcd3d0c6321352f5512854033a2cdb7a67274d",
    },
    Part {
        path: "system/lib/libplc4.so",
        size: 14136,
        sha256: "80630ec136ebbb607095fe6088b53ed85456df81a6118b2e602bcfd8de044d06",
    },
    Part {
        path: "system/lib/libplds4.so",
        size: 10056,
        sha256: "a9f61522161902fc8fcf1c5920901cde9655d8ea52633aa516f4b2077724ffb2",
    },
    Part {
        path: "system/lib/libsoftokn3.so",
        size: 158108,
        sha256: "95c633ffde9db9cb1da36c0558abf90df2d2ebeb5e40f7b0ef870a148ae37067",
    },
    Part {
        path: "system/lib/libsqlite3.so",
        size: 448160,
        sha256: "725d0e364d1f7ce7a174548b1fbbb9310b814a8621ad0e3839daa98ade7c6400",
    },
    // Protected films: the maker's libraries and the signed programs that the sealed part of the
    // chip runs, see `streaming/src/seal.rs`.
    Part {
        path: "system/lib/liboemcrypto_libtee.so",
        size: 51248,
        sha256: "e5f3b21ecf7a3806bd710c3fb7836816f3378a995759122d70398d780d1808df",
    },
    Part {
        path: "system/bin/amazon/amazonHawaiiServer",
        size: 13980,
        sha256: "d1df4ce4aa6527928007afedc66f15ff7e679c09e54052ab45bfbe0932dcc5d4",
    },
    Part {
        path: "system/misc/atsc_system.xml",
        size: 6894,
        sha256: "ff5bcf0160a5c1aed080e93c30246b78b1a5d605004a306a22f9c781f435bb65",
    },
    Part {
        path: "system/lib/libamazon_player.so",
        size: 1651224,
        sha256: "95cb3f4dd21932e2799f6e563a951ae60e31dc6211311c1fa7b25f5aef80338f",
    },
    Part {
        path: "system/lib/libSigmaMediaPipeline.so",
        size: 38540,
        sha256: "e683be02e94c50d0cbcfc9e6803ef0a2a507a506e67fe93b3cd2a5946781625b",
    },
    Part {
        path: "system/lib/libwebsockets.so.10",
        size: 108560,
        sha256: "6e0c24921ddd9b5910ae11d344d22208ac9efc843853d2daf8d23122811c7a56",
    },
    Part {
        path: "system/lib/libAmazonPlatform.so",
        size: 19264,
        sha256: "fa7a5a83a20e4bb1da3de852e3a15fb20251659189d17f7a5b3f00bace72cdd1",
    },
    Part {
        path: "system/lib/libTridXMLParser.so",
        size: 80004,
        sha256: "4666d2341d6648e0f3f2fe045361c2bcc07274bea8bc13bd045982c0493ea2b7",
    },
    Part {
        path: "system/lib/libcutils.so",
        size: 121916,
        sha256: "60afd6db9b9259050a60278ccdcee0e6435b7f06404bc9de0b0d781ca5f51413",
    },
    Part {
        path: "system/lib/libplayready2tee.so",
        size: 1513900,
        sha256: "745e494aae63fbc27f5481e4118a549077eac69d6ef7f041cfe9309e63c78f45",
    },
    Part {
        path: "system/lib/libarmorgate.so",
        size: 30656,
        sha256: "e52edabb897f371abd63bee8920966ec1822d17fa6712bd360dc3e07d02dfc91",
    },
    Part {
        path: "system/lib/libarmorutil.so",
        size: 10196,
        sha256: "889fa1f766894506c5c22a0bbeae48ef691bcd56c21436bbb8c18c609bb96a99",
    },
    Part {
        path: "system/lib/libgbus.so",
        size: 26560,
        sha256: "cd057dfa19c1ef66e6d6cbc4d04cdf2fdff36f46ccfe6535e8ecc33bece58423",
    },
    Part {
        path: "system/lib/libllad.so",
        size: 10176,
        sha256: "771e09059415e0ec8461272161886f38ab91f475f3897209fc1a2089f0055238",
    },
    Part {
        path: "system/lib/librmchannel.so",
        size: 10176,
        sha256: "3aea348d4443b49c86b7a2eff551e4946792dca56e95e5a03e6fbce33423c6fb",
    },
    Part {
        path: "system/misc/xtask/xtask_widevine.aload",
        size: 129368,
        sha256: "838719ae7fc3b73338658f8b0a7675f7aab3e7a0426a4178c5905f3791a3a797",
    },
    Part {
        path: "system/misc/xtask/xtask_playready.aload",
        size: 129524,
        sha256: "5b8fba055b1eb8e77430bd416d2226b4372bc94c9b2ac11397172b8ff8c55be9",
    },
    Part {
        path: "system/lib/libCPUComm.so",
        size: 51184,
        sha256: "c0e1d19201d5dba1b424323c8ea0fd5cc55d36240c146c33c2af82480a8e2406",
    },
    Part {
        path: "system/lib/libUtility.so",
        size: 168816,
        sha256: "b01b6ea44812816c99fd2681a77d4f314a8bab0e5dc8001513dcf9b04415472f",
    },
    Part {
        path: "system/misc/xtask/xtask_webcrypto_NativeNf.aload",
        size: 193492,
        sha256: "f649a4a47504f4e959b13dcb9463b73b83557090ae21661dc7eba742b5591d59",
    },
    Part {
        path: "data/Demo/apps/conjure.sx7.img",
        size: 54882304,
        sha256: "d11d5128fd4385ae9243e17d2c03b24b22d5e402c968a980d4e3e3946830238d",
    },
    Part {
        path: "data/Demo/apps/conjure.sx7.img.ver",
        size: 4096,
        sha256: "1f0f6a3086d8481a2dcc98b8475c7d55f2fe0c7d8ecef90922b1957a8659e1de",
    },
    Part {
        path: "data/apps/cobalt/cobalt.63bebd137ba35cb6ee80fbae39fee9d4bc29e218.img",
        size: 13869056,
        sha256: "fcf6b9e2e4216d2d083b82809e5bb5abf19467fa30f342dd3ff8805cee866be3",
    },
    Part {
        path: "data/apps/cobalt/cobalt.63bebd137ba35cb6ee80fbae39fee9d4bc29e218.ver",
        size: 4096,
        sha256: "a690912b107db8285904e4cd2d9fed12b8affd8e3d98ece8fab78fe2b709c1f6",
    },
];

/// The names under which the graphics driver is loaded. The command makes each that is missing
/// once what it leads to is there.
pub const LINKS: &[(&str, &str)] = &[
    ("system/lib/libEGL.so.1.4", "libMali.so"),
    ("system/lib/libEGL.so.1", "libEGL.so.1.4"),
    ("system/lib/libEGL.so", "libEGL.so.1"),
    ("system/lib/libGLESv1_CM.so.1.1", "libMali.so"),
    ("system/lib/libGLESv1_CM.so.1", "libGLESv1_CM.so.1.1"),
    ("system/lib/libGLESv1_CM.so", "libGLESv1_CM.so.1"),
    ("system/lib/libGLESv2.so.2.0", "libMali.so"),
    ("system/lib/libGLESv2.so.2", "libGLESv2.so.2.0"),
    ("system/lib/libGLESv2.so", "libGLESv2.so.2"),
    // The open libraries of Netflix's program.
    ("system/lib/libcurl.so.4", "libcurl.so.4.4.0"),
    ("system/lib/libcares.so.2", "libcares.so.2.2.0"),
    ("system/lib/libnghttp2.so.14", "libnghttp2.so.14.7.0"),
    ("system/lib/libpng16.so.16", "libpng16.so.16.23.0"),
    ("system/lib/libjpeg.so.9", "libjpeg.so.9.2.0"),
    ("system/lib/libwebp.so.5", "libwebp.so.5.0.3"),
    ("system/lib/libmng.so.1", "libmng.so.1.1.0.9"),
    ("system/lib/libfreetype.so.6", "libfreetype.so.6.12.3"),
    ("system/lib/libexpat.so.1", "libexpat.so.1.5.2"),
    ("system/lib/libz.so.1", "libz.so.1.2.8"),
    ("system/lib/libogg.so.0", "libogg.so.0.7.0"),
    ("system/lib/libvorbisidec.so.1", "libvorbisidec.so.1.0.3"),
    ("system/lib/libicudata.so.54", "libicudata.so.54.1"),
    ("system/lib/libicui18n.so.54", "libicui18n.so.54.1"),
    ("system/lib/libicuuc.so.54", "libicuuc.so.54.1"),
];

/// What FILE has that the TV does not, and where.
#[derive(Debug)]
pub struct Plan {
    /// Each missing part and where its bytes begin in FILE.
    add: Vec<(&'static Part, u64)>,
    /// Each program that is there as listed, but that not every user may start.
    allow: Vec<&'static Part>,
    /// What the command says before it changes anything.
    pub found: Vec<String>,
}

/// Where the two partitions are.
pub struct Places<'a> {
    pub system: &'a Path,
    pub data: &'a Path,
}

impl Places<'_> {
    fn of(&self, path: &str) -> Result<PathBuf> {
        match path.split_once('/') {
            Some(("system", rest)) => Ok(self.system.join(rest)),
            Some(("data", rest)) => Ok(self.data.join(rest)),
            _ => Err(ErrorKind::InvalidInput.into()),
        }
    }
}

fn wrong(text: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidData, text.into())
}

/// Read the whole of FILE and change nothing. An error if it is not exactly parts of `files`.
pub fn plan(file: &Path, places: &Places, files: &'static [Part]) -> Result<Plan> {
    let mut input = BufReader::new(File::open(file)?);
    let mut line = String::new();
    (&mut input).take(256).read_line(&mut line)?;
    if line.trim_end_matches('\n') != HEADER {
        return Err(wrong("this is no file of parts"));
    }
    let mut seen = BTreeSet::new();
    let (mut add, mut allow, mut found) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        line.clear();
        if (&mut input).take(256).read_line(&mut line)? == 0 {
            break;
        }
        let named = line
            .strip_suffix('\n')
            .and_then(|line| line.split_once(' '));
        let part = named.and_then(|(path, size)| {
            let size: u64 = size.parse().ok()?;
            files.iter().find(|it| it.path == path && it.size == size)
        });
        let part = part.ok_or_else(|| wrong("the file has a part that is not on the list"))?;
        if !seen.insert(part.path) {
            return Err(wrong(format!("{} is twice in the file", part.path)));
        }
        let at = input.stream_position()?;
        if sum_of(&mut (&mut input).take(part.size), &mut std::io::sink())? != part.sha256 {
            return Err(wrong(format!("{} is not the file of the list", part.path)));
        }
        let place = places.of(part.path)?;
        if fs::symlink_metadata(&place).is_err() {
            add.push((part, at));
        } else if is_as_listed(&place, part) {
            found.push(format!("is there: /{}", part.path));
            if part.mode() & !fs::metadata(&place)?.permissions().mode() & 0o111 != 0 {
                allow.push(part);
            }
        } else {
            let text = format!("is there but differs, left alone: /{}", part.path);
            found.push(text);
        }
    }
    Ok(Plan { add, allow, found })
}

fn is_as_listed(place: &Path, part: &Part) -> bool {
    let about = fs::metadata(place);
    if !about.is_ok_and(|about| about.is_file() && about.len() == part.size) {
        return false;
    }
    let sum = File::open(place).and_then(|mut file| sum_of(&mut file, &mut std::io::sink()));
    sum.is_ok_and(|sum| sum == part.sha256)
}

/// Copy all of `from` to `to` and say its SHA-256 sum.
fn sum_of(from: &mut impl Read, to: &mut impl Write) -> Result<String> {
    let mut sum = Context::new(&SHA256);
    let mut bytes = vec![0; 64 << 10];
    loop {
        let count = from.read(&mut bytes)?;
        if count == 0 {
            break;
        }
        sum.update(&bytes[..count]);
        to.write_all(&bytes[..count])?;
    }
    let digits = sum
        .finish()
        .as_ref()
        .iter()
        .map(|it| format!("{it:02x}"))
        .collect();
    Ok(digits)
}

impl Plan {
    /// Whether the system partition has to be writable for `apply`.
    pub fn changes_system(&self, places: &Places, links: &[(&str, &str)]) -> bool {
        let is_system = |path: &str| path.starts_with("system/");
        let missing = |path: &str| {
            places
                .of(path)
                .is_ok_and(|place| fs::symlink_metadata(place).is_err())
        };
        let added = self.add.iter().map(|(part, _)| part);
        added.chain(&self.allow).any(|part| is_system(part.path))
            || links
                .iter()
                .any(|(path, _)| is_system(path) && missing(path))
    }

    /// An error if a partition has no room for what comes to it.
    pub fn check_space(&self, places: &Places, free: impl Fn(&Path) -> Result<u64>) -> Result<()> {
        for (name, place) in [("system/", places.system), ("data/", places.data)] {
            let parts = self
                .add
                .iter()
                .filter(|(part, _)| part.path.starts_with(name));
            let needed: u64 = parts.map(|(part, _)| part.size).sum();
            if needed > 0 && free(place)? < needed + SPARE {
                let text = format!("there is no room for {needed} bytes on {}", place.display());
                return Err(Error::new(ErrorKind::StorageFull, text));
            }
        }
        Ok(())
    }

    /// Write what is missing, and say each thing that was done.
    pub fn apply(
        &self,
        file: &Path,
        places: &Places,
        links: &[(&str, &str)],
        mut say: impl FnMut(String),
    ) -> Result<()> {
        let mut input = File::open(file)?;
        for (part, at) in &self.add {
            let place = places.of(part.path)?;
            make_folders(&place)?;
            let mut draft = place.clone().into_os_string();
            draft.push(DRAFT);
            let draft = PathBuf::from(draft);
            // Only ever a draft of this command, from a time that it did not finish.
            match fs::remove_file(&draft) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let mut new = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&draft)?;
            new.set_permissions(Permissions::from_mode(part.mode()))?;
            input.seek(SeekFrom::Start(*at))?;
            let sum = sum_of(&mut (&mut input).take(part.size), &mut new)?;
            new.sync_all()?;
            if sum != part.sha256 {
                fs::remove_file(&draft)?;
                return Err(wrong("the file has changed while it was read"));
            }
            // Unlike a rename, a second name never takes the place of a file.
            let done = fs::hard_link(&draft, &place);
            fs::remove_file(&draft)?;
            done?;
            say(format!("added: /{}", part.path));
        }
        for part in &self.allow {
            let rights = Permissions::from_mode(part.mode());
            fs::set_permissions(places.of(part.path)?, rights)?;
            say(format!("can be started now: /{}", part.path));
        }
        for (path, target) in links {
            let place = places.of(path)?;
            let there = place
                .parent()
                .is_some_and(|folder| folder.join(target).exists());
            if there && fs::symlink_metadata(&place).is_err() {
                symlink(target, &place)?;
                say(format!("added: /{path}"));
            }
        }
        Ok(())
    }
}

/// Make the folders that `place` needs, open for all to read.
fn make_folders(place: &Path) -> Result<()> {
    let folder = place.parent().ok_or(ErrorKind::InvalidInput)?;
    let missing: Vec<_> = folder.ancestors().take_while(|it| !it.exists()).collect();
    for folder in missing.iter().rev() {
        DirBuilder::new().create(folder)?;
        fs::set_permissions(folder, Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// The bytes that a new file may still take on the file system of `place`.
pub fn free(place: &Path) -> Result<u64> {
    let place = CString::new(place.as_os_str().as_bytes())?;
    // SAFETY: the name ends with a 0, and the kernel fills the whole description.
    let about = unsafe {
        let mut about: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(place.as_ptr(), &raw mut about) < 0 {
            return Err(Error::last_os_error());
        }
        about
    };
    // Their types differ from one system to another.
    #[allow(clippy::unnecessary_cast)]
    Ok(about.f_bavail as u64 * about.f_frsize as u64)
}

#[cfg(test)]
mod tests;
