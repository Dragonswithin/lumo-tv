// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::library::{Account, Library, Source};
use crate::pages::{Access, Visit};
use crate::{immich::Immich, jellyfin::Jellyfin, servers::Servers, subsonic::Subsonic};
use lumo_line::{
    page::{Order, Page, Value},
    player,
};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

struct Volume(PathBuf);
impl Volume {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("drive-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("0")).unwrap();
        Self(path)
    }
}
impl Drop for Volume {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn accountless_and_offline_pickers_never_need_a_server() {
    let roots = Arc::new(rustls::RootCertStore::empty());
    let mut servers = Servers::new(
        Jellyfin::new("a".repeat(32), roots.clone()),
        Subsonic::new(roots.clone()),
        Immich::new(roots),
    );
    for local in [false, true] {
        let mut visit = Visit::new(2).local_only(local);
        let read = |name: &str| Order::Page(player::address(2, name));
        let reply = visit
            .request(&mut servers, &read(player::ROOT), false)
            .unwrap();
        let page = Page::read(&reply.lines, &player::address(2, player::ROOT)).unwrap();
        assert_eq!(page.rows.len(), if local { 1 } else { 4 });
        let row = page.rows.last().unwrap();
        assert_eq!(row.id, "source-usb");
        assert!(matches!(&row.value, Value::Page {id, ..} if id == &row.id));
        for forbidden in [
            "list.u-dead",
            "title.u-dead",
            "settings",
            "source-immich",
            "access",
        ] {
            assert!(
                visit
                    .request(&mut servers, &read(forbidden), false)
                    .is_err()
            );
        }
        if local {
            for forbidden in ["photos", "music", "servers", "setup", "source-jellyfin"] {
                assert!(
                    visit
                        .request(&mut servers, &read(forbidden), false)
                        .is_err()
                );
            }
        }
        // No Base socket on the host. It still has Back and Check Again.
        let reply = visit
            .request(&mut servers, &read(Source::Usb.page()), false)
            .unwrap();
        let page = Page::read(&reply.lines, &player::address(2, Source::Usb.page())).unwrap();
        assert_eq!(page.rows[0].id, "retry");
        assert_eq!(page.rows[1].id, "back");
        assert_eq!(visit.access(), Access::Off);
        assert!(
            visit
                .request(&mut servers, &read("list.pm-albums"), false)
                .is_err()
        );
        assert!(
            visit
                .request(&mut servers, &read(player::ROOT), false)
                .is_ok()
        );
        assert_eq!(servers.identity(), Account::Nobody);
    }
}

#[test]
fn folders_filters_and_back_keep_only_real_media() {
    let room = Volume::new("folders");
    let root = room.0.join("0");
    fs::create_dir(root.join("Trip")).unwrap();
    fs::create_dir(root.join("System Volume Information")).unwrap();
    fs::create_dir(root.join("$RECYCLE.BIN")).unwrap();
    for name in [
        "one.JPEG",
        "two.mp4",
        "Apple.AAC",
        "update.bin",
        ".private.png",
        "none.txt",
        "Trip/video.mkv",
        "Trip/a\nphoto.png",
        "Trip/sketch.webm",
    ] {
        fs::write(root.join(name), b"empty").unwrap();
    }
    symlink("..", root.join("outside")).unwrap();
    symlink("one.JPEG", root.join("link.png")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(root.join("socket.mp4")).unwrap();
    let mut files = Catalog::default();
    let start = files.roots(&room.0, &[EXFAT]).unwrap();
    let ids: Vec<_> = start.folders.into_iter().map(|f| f.id).collect();
    assert_eq!(ids.len(), 4);
    let first = files.list(&ids[0]).unwrap();
    assert_eq!(
        first.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["Trip", "Apple.AAC", "one.JPEG", "two.mp4"]
    );
    assert!(
        first
            .iter()
            .all(|i| owns(&i.id) && lumo_line::hub::valid(&i.id))
    );
    assert_eq!(files.list(&first[0].id).unwrap().len(), 3);
    assert_eq!(files.list(&ids[0]).unwrap(), first);
    for (which, expected, nested) in [(1, Kind::Video, 2), (2, Kind::Photo, 1), (3, Kind::Song, 0)]
    {
        let row = files.list(&ids[which]).unwrap();
        assert_eq!(row.len(), 2);
        assert_eq!(row[1].kind, expected);
        let child = files.list(&row[0].id).unwrap();
        assert_eq!(child.len(), nested);
        assert!(
            child
                .iter()
                .all(|i| i.kind == expected && !i.name.contains('\n'))
        );
    }
    assert!(files.list("u-../0").is_err());
}

#[test]
fn numbered_folders_and_tracks_keep_their_order_on_back_and_in_the_queue() {
    let room = Volume::new("numbers");
    let root = room.0.join("0");
    for name in ["Disc 10", "Disc 2"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    let names = [
        "0.mp3",
        "00.mp3",
        "2 - 9.mp3",
        "2 - 10.mp3",
        "02 - 1.mp3",
        "10.mp3",
        "étude 3.mp3",
        "Étude 11.mp3",
        "Étude 18446744073709551616.mp3",
    ];
    for name in names.iter().rev() {
        fs::write(root.join(name), b"").unwrap();
    }
    let mut files = Catalog::default();
    let id = files.roots(&room.0, &[FAT]).unwrap().folders.remove(3).id;
    let songs = files.list(&id).unwrap();
    assert_eq!(songs[0].name, "Disc 2");
    assert_eq!(songs[1].name, "Disc 10");
    let queue = crate::pages::Queue::new(&songs, None).unwrap();
    assert!(queue.songs.iter().map(|item| item.name.as_str()).eq(names));
    assert!(files.list(&songs[0].id).unwrap().is_empty());
    assert_eq!(files.list(&id).unwrap(), songs);
}

#[test]
fn a_changed_file_or_a_new_stick_cannot_answer_an_old_row() {
    let room = Volume::new("replace");
    let file = room.0.join("0/clip.mp4");
    fs::write(&file, b"one").unwrap();
    let mut files = Catalog::default();
    let root = files.roots(&room.0, &[NTFS]).unwrap().folders.remove(0).id;
    let id = files.list(&root).unwrap().remove(0).id;
    assert!(files.open(&id, Kind::Video).is_ok());
    fs::remove_file(&file).unwrap();
    symlink("../another", &file).unwrap();
    fs::write(room.0.join("another"), b"hidden").unwrap();
    assert!(files.open(&id, Kind::Video).is_err());
    let mut replacement = Catalog::default();
    let next = replacement
        .roots(&room.0, &[FAT])
        .unwrap()
        .folders
        .remove(0);
    assert_ne!(root, next.id);
    assert!(replacement.list(&root).is_err());
    assert!(replacement.open(&id, Kind::Video).is_err());
}

#[test]
fn a_closed_drive_door_invalidates_the_selection() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let mut drive = Drive {
        control: Some(a),
        ..Drive::default()
    };
    b.write_all(&[1]).unwrap();
    assert!(drive.attached());
    drop(b);
    assert!(!drive.attached());
    drive.release();
    assert!(drive.pictures().is_none());
}

#[test]
#[ignore = "generated files in a disposable media directory"]
fn generated_usb_video_music_and_photos() {
    let root = PathBuf::from(std::env::var_os("LUMO_USB_FIXTURE").unwrap());
    let (a, mut b) = UnixStream::pair().unwrap();
    b.write_all(&[1; 30]).unwrap();
    let mut drive = Drive {
        control: Some(a),
        ..Drive::default()
    };
    let id = drive
        .files
        .roots(&root, &[FAT])
        .unwrap()
        .folders
        .remove(0)
        .id;
    let items = drive.list(&id).unwrap();
    let mut seen = [0; 3];
    for item in items {
        match item.kind {
            Kind::Photo => {
                let photos = drive.pictures().unwrap();
                let full = photos.picture(&item.id).unwrap();
                let thumb = photos.picture(item.art.as_deref().unwrap()).unwrap();
                assert_eq!(full.size, [1280, 720]);
                assert_eq!(thumb.size, [782, 440]);
                seen[0] += 1;
            }
            Kind::Video => {
                let title = drive.title(&item.id).unwrap();
                assert_eq!([title.picture.width, title.picture.height], [640, 360]);
                for video_only in [false, true] {
                    let wish = Wish {
                        video_only,
                        id: item.id.clone(),
                        from: Duration::ZERO,
                        sound: None,
                        drawn: None,
                    };
                    let data = drive.open(&wish).unwrap();
                    let has_sound = match data {
                        Data::Mp4(m) => m.tracks.sound.is_some(),
                        Data::Matroska(m) => m.tracks.sound.is_some(),
                        _ => panic!("unexpected server conversion"),
                    };
                    assert_ne!(has_sound, video_only);
                }
                seen[1] += 1;
            }
            Kind::Song => {
                let song = drive.song(&item.id, Duration::ZERO).unwrap();
                let mut reader = crate::feed::song::Song::new(song, Duration::ZERO, 1).unwrap();
                let mut count = 0;
                while reader.message().unwrap().is_some() {
                    count += 1;
                }
                assert!(count >= 40);
                seen[2] += 1;
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(seen, [2, 2, 1]);
}

/// Use a generated 4032 by 3024 JPEG, red/green above blue/yellow,
/// tagged with EXIF orientation 6. The original file stays on the drive.
#[test]
#[ignore = "generated camera JPEG in a disposable media directory"]
fn a_camera_photo_fits_both_the_tile_and_the_viewer() {
    let root = PathBuf::from(std::env::var_os("LUMO_USB_FIXTURE").unwrap());
    let mut files = Catalog::default();
    let photos = files.roots(&root, &[FAT]).unwrap().folders.remove(2);
    let item = files.list(&photos.id).unwrap().remove(0);
    for (id, size) in [
        (item.art.as_deref().unwrap(), [330, 440]),
        (item.id.as_str(), [810, 1080]),
    ] {
        let image = files.picture(id).unwrap();
        assert_eq!(image.size, size);
        let [width, height] = size.map(usize::from);
        let rgb = image.colors.as_chunks::<3>().0;
        assert_eq!(rgb.len(), width * height);
        let point = |x: usize, y: usize| rgb[y * width + x];
        for (x, y, expected) in [
            (0, 0, [0, 0, 255]),
            (width - 1, 0, [255, 0, 0]),
            (0, height - 1, [255, 255, 0]),
            (width - 1, height - 1, [0, 255, 0]),
        ] {
            let mut channels = point(x, y).into_iter().zip(expected);
            assert!(channels.all(|(got, need)| got.abs_diff(need) <= 12));
        }
    }
}

/// A five-second 24 fps AVC movie with AAC, the same video with no
/// sound, with rotation and with PCM, plus a lossless MP4 remux.
#[test]
#[ignore = "generated MOV files in a disposable media directory"]
fn generated_quicktime_home_videos() {
    let root = PathBuf::from(std::env::var_os("LUMO_USB_MOV").unwrap());
    let (a, mut b) = UnixStream::pair().unwrap();
    b.write_all(&[1; 30]).unwrap();
    let mut drive = Drive {
        control: Some(a),
        ..Drive::default()
    };
    let folder = drive
        .files
        .roots(&root, &[EXFAT])
        .unwrap()
        .folders
        .remove(1);
    let items = drive.list(&folder.id).unwrap();
    assert_eq!(items.len(), 4);
    let id = |name: &str| {
        items
            .iter()
            .find(|item| item.name == name)
            .unwrap()
            .id
            .clone()
    };
    let open = |drive: &mut Drive, name: &str, video_only| {
        drive.open(&Wish {
            video_only,
            id: id(name),
            from: Duration::ZERO,
            sound: None,
            drawn: None,
        })
    };
    assert_eq!(drive.title(&id("three.mov")).err(), Some(ROTATED));
    assert_eq!(open(&mut drive, "three.mov", true).err(), Some(ROTATED));
    for (name, only_picture) in [("one.mov", false), ("two.MOV", false), ("four.mov", true)] {
        let title = drive.title(&id(name)).unwrap();
        assert_eq!([title.picture.width, title.picture.height], [640, 360]);
        assert_eq!(title.only_picture, only_picture);
        for silent in [false, true] {
            let reply = open(&mut drive, name, silent);
            if only_picture && !silent {
                assert!(reply.is_err());
                continue;
            }
            let Data::Mp4(mut movie) = reply.unwrap() else {
                panic!()
            };
            let sound = !silent && name == "one.mov";
            assert_eq!(movie.tracks.sound.is_some(), sound);
            let original = File::open(root.join("control.mp4")).unwrap();
            let length = original.metadata().unwrap().len();
            let mut control =
                crate::mp4::Movie::open(Box::new(original), length, sound.then_some(1)).unwrap();
            for at in [0, 4] {
                if at != 0 {
                    let to = Duration::from_secs(at);
                    movie.seek(to).unwrap();
                    control.seek(to).unwrap();
                }
                let mut video = 0;
                let mut audio = 0;
                while let Some(sample) = control.packet().unwrap() {
                    let packet = movie.packet().unwrap().unwrap();
                    assert_eq!(
                        packet.bytes(),
                        sample.bytes(),
                        "packet in {name}, {video} video, {audio} audio"
                    );
                    assert_eq!(packet.pts, sample.pts);
                    assert_eq!(packet.key, sample.key);
                    assert_eq!(packet.format, sample.format);
                    match packet.format {
                        crate::matroska::Format::Video(..) => video += 1,
                        crate::matroska::Format::Sound(_) => audio += 1,
                    }
                }
                assert!(movie.packet().unwrap().is_none());
                println!(
                    "{name} silent={silent} at {at} s returned {video} pictures and {audio} audio packets"
                );
                assert_eq!(video, if at == 0 { 120 } else { 24 });
                assert_eq!(audio > 0, sound);
            }
        }
    }
}

/// Generate a 3840 by 2160 RGBA chart above five MiB. The top is
/// red and half-transparent green. The bottom is blue and yellow,
/// with every other column transparent.
#[test]
#[ignore = "generated UHD PNG in a disposable media directory"]
fn a_4k_png_keeps_one_pixel_lines_and_transparency() {
    let root = PathBuf::from(std::env::var_os("LUMO_USB_FIXTURE").unwrap());
    let mut files = Catalog::default();
    let photos = files.roots(&root, &[FAT]).unwrap().folders.remove(2);
    let item = files.list(&photos.id).unwrap().remove(0);
    for (id, size) in [
        (item.art.as_deref().unwrap(), [782, 440]),
        (item.id.as_str(), [1920, 1080]),
    ] {
        let image = files.picture(id).unwrap();
        assert_eq!(image.size, size);
        let [w, h] = size.map(usize::from);
        assert_eq!(image.colors.len(), 3 * w * h);
        for (y, line) in image.colors.chunks_exact(w * 3).enumerate() {
            for (x, rgb) in line.as_chunks::<3>().0.iter().enumerate() {
                let (start, end) = (x * 3840 / w, (x + 1) * 3840 / w);
                // Count just the solid columns, including the last one
                // when there are an odd number in this output pixel.
                let solid = end.div_ceil(2) - start.div_ceil(2);
                let value = ((255 * solid + (end - start) / 2) / (end - start)) as u8;
                let expected = match (x < w / 2, y < h / 2) {
                    (true, true) => [255, 0, 0],
                    (false, true) => [0, 128, 0],
                    (true, false) => [0, 0, value],
                    (false, false) => [value, value, 0],
                };
                assert_eq!(*rgb, expected, "{x},{y}");
            }
        }
    }
}
