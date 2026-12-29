// SPDX-License-Identifier: GPL-2.0-or-later
//! Files from another program, libjpeg-turbo, in each form that `read` knows. `color` is the formula of
//! every point, so no picture has to be stored beside the file.
use super::*;

const SIZE: [u16; 2] = [29, 21];
const SCREEN: [u16; 2] = [1920, 1080];
/// Color in fewer points and a mark after each group.
const PLAIN: &str = "\
    ffd8ffe000104a46494600010100000100010000ffdb00430003020202020203020202030303030406040404\
    0404080606050609080a0a090809090a0c0f0c0a0b0e0b09090d110d0e0f101011100a0c12131210130f1010\
    10ffdb00430103030304030408040408100b090b101010101010101010101010101010101010101010101010\
    1010101010101010101010101010101010101010101010101010ffc00011080015001d030122000211010311\
    01ffc40017000003010000000000000000000000000000060708ffc400201000000504030100000000000000\
    00000000010506a10411212313313303ffc4001801000203000000000000000000000000000708020506ffc4\
    0020110001040201050000000000000000000006000104220332071213233141ffdd00040001ffda000c0301\
    0002110311003f00cac9ac922b6980d49ac933b6981544d64dada6034a6b2bad300e653c97b5d63428cf5b2f\
    ffd094a6b248ada6032d2b24f8fc605653592456d3019695947c7e302989392efba60c40cfc6d6f8bfffd1a3\
    a6b7a8b1880d29cdfa2c15a00002f289d22d774a40549cd5b3afffd2d329adea2c6203352b7e88be7d400012\
    4249d23af775110939bb6d67f4bfffd9";
/// The same in ten passes.
const PASSES: &str = "\
    ffd8ffe000104a46494600010100000100010000ffdb00430003020202020203020202030303030406040404\
    0404080606050609080a0a090809090a0c0f0c0a0b0e0b09090d110d0e0f101011100a0c12131210130f1010\
    10ffdb00430103030304030408040408100b090b101010101010101010101010101010101010101010101010\
    1010101010101010101010101010101010101010101010101010ffc20011080015001d030121000211010311\
    01ffc400160001010100000000000000000000000000050207ffc40018010100030100000000000000000000\
    00000702030804ffda000c03010002100310000001ca955a82a91cad5ab66795523a5a857ab3e2899cad7fff\
    c400191000030101010000000000000000000000000304022111ffda00080101000105025c42e2171198b8b8\
    85c42e23317173e05cf8173e0ccf8f3fffc4001c110002020203000000000000000000000000050204223103\
    1221ffda0008010301013f014b73428bb8896ee85173112d897828e79753ffc4001a11000203010100000000\
    0000000000000000050221310411ffda0008010201013f0168c864caf468cb464caf469d73b1975cfd3fffc4\
    00161001010100000000000000000000000000310020ffda0008010100063f02222222233fffc40014100100\
    000000000000000000000000000030ffda0008010100013f214ffefbe6091fffda000c030100020003000000\
    10f7a4afffc4001a110002020300000000000000000000000000214151101171ffda0008010301013f10bc28\
    e0b82ce315aee1ffc4001811000203000000000000000000000000001020213151ffda0008010201013f10be\
    436e4663ffc4001b100002030101010000000000000000000000011121c1a131e1ffda0008010100013f1042\
    8c0c71810a3033e041183c70214606fc0a75c2aa8e14eb823e387fffd9";
/// Without brightness, as red, green and blue.
const RGB: &str = "\
    ffd8ffee000e41646f626500640000000000ffdb004300030202020202030202020303030304060404040404\
    080606050609080a0a090809090a0c0f0c0a0b0e0b09090d110d0e0f101011100a0c12131210130f101010ff\
    c00011080015001d03521100471100421100ffc40017000101010100000000000000000000000008000709ff\
    c4002a10000101050606030100000000000000000006050781a1a204172332436401162122355214243331ff\
    da000c03520047004200003f0007bb6d28030b9bda5235d4aaecf8b3156edb4a05737b4a4ca54aaecf8b3154\
    edb4a05737b4a4ca94aaecf8b313693f1bc205737b4a4cc9acaefb3facce07bb6d280ebb9bda522354aaecf8\
    b3156edb4a05737b4a4ca94aaecf8b3154edb4a05737b4a4ca54aaecf8b313693f1bc205737b4a4cc9acaefb\
    3facce07bb6d280d5e43637ad225d4adbb5f7f598ab76da502e43637ad2654a56ddafbfacc553b6d281721b1\
    bd6932a52b6ed7dfd6626d27e37840b90d8deb4998b59b76bf93fd99ffd9";
const GRAY: &str = "\
    ffd8ffe000104a46494600010100000100010000ffdb00430003020202020203020202030303030406040404\
    0404080606050609080a0a090809090a0c0f0c0a0b0e0b09090d110d0e0f101011100a0c12131210130f1010\
    10ffc0000b080015001d01011100ffc400160001010100000000000000000000000000060308ffc400201000\
    00050403010000000000000000000000010506a10411212313313303ffda0008010100003f00cac9ac922b69\
    80a93592676d3014a6b248ada6025a5649f1f8c0b26b26d6d3014a6b2bad301526b248ada6025a5651f1f8c0\
    8a6b7a8b1880a539bf4582b40529adea2c62026a56fd117cfa81ffd9";

fn color([x, y]: [usize; 2]) -> [i32; 3] {
    let [x, y] = [x as i32, y as i32];
    [8 * x + 10, 11 * y + 12, 240 - 4 * x - 5 * y]
}

fn bytes(hex: &str) -> Vec<u8> {
    let digit = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
    (0..hex.len()).step_by(2).map(digit).collect()
}

/// How far the picture is away from the formula, at most. `of` is a point of it in the file.
fn away(image: &Image, should: impl Fn([usize; 2]) -> [i32; 3]) -> i32 {
    let wide = usize::from(image.size[0]);
    let points = image.colors.as_chunks::<3>().0.iter().enumerate();
    let away = points.map(|(at, point)| {
        let should = should([at % wide, at / wide]);
        let parts = point.iter().zip(should);
        parts
            .map(|(is, should)| (i32::from(*is) - should).abs())
            .max()
    });
    away.max().flatten().unwrap()
}

fn gray(point: [usize; 2]) -> [i32; 3] {
    let [red, green, blue] = color(point);
    [(299 * red + 587 * green + 114 * blue + 500) / 1000; 3]
}

#[test]
fn every_form_has_its_colors() {
    for (name, hex, most) in [
        ("plain", PLAIN, 14),
        ("passes", PASSES, 12),
        ("rgb", RGB, 6),
    ] {
        let image = read(&bytes(hex), SCREEN).expect(name);
        assert_eq!(image.size, SIZE, "{name}");
        let away = away(&image, color);
        assert!(away <= most, "{name}: {away}");
    }
    let image = read(&bytes(GRAY), SCREEN).unwrap();
    assert!(away(&image, gray) <= 4);
}

#[test]
fn a_smaller_picture_has_the_same_colors() {
    assert_eq!(fit([1920, 1440], SCREEN), [1440, 1080]);
    assert_eq!(fit([6000, 1000], SCREEN), [1920, 320]);
    assert_eq!(fit([300, 1080], SCREEN), [300, 1080]);
    assert_eq!(fit([65000, 1], SCREEN), [1920, 1]);
    for hex in [PLAIN, PASSES, RGB] {
        for room in [[28, 100], [100, 15], [12, 9], [5, 5]] {
            let image = read(&bytes(hex), room.map(|way| way as u16)).unwrap();
            let size = image.size.map(usize::from);
            assert!(size.into_iter().zip(room).any(|(is, most)| is == most));
            // The middle of a point is between those of the file.
            let near = |point: [usize; 2]| {
                let place = |way: usize| {
                    let part = (point[way] as f32 + 0.5) / size[way] as f32;
                    part * f32::from(SIZE[way]) - 0.5
                };
                let [x, y] = [place(0), place(1)];
                [8.0 * x + 10.0, 11.0 * y + 12.0, 240.0 - 4.0 * x - 5.0 * y].map(|part| part as i32)
            };
            let away = away(&image, near);
            assert!(away <= 24, "{room:?}: {away}");
        }
    }
}

#[test]
fn a_damaged_file_is_no_picture() {
    for hex in [PLAIN, PASSES, GRAY] {
        let file = bytes(hex);
        for end in 0..file.len() - 2 {
            assert!(read(&file[..end], SCREEN).is_none(), "{end}");
        }
        // Whatever a byte becomes, it only costs the picture.
        for at in 0..file.len() {
            for by in [1, 0x10, 0x80, 0xff] {
                let mut file = file.clone();
                file[at] ^= by;
                let _ = read(&file, [20, 20]);
            }
        }
    }
    // Larger than anybody has a camera for, and many passes over nothing.
    let mut file = bytes(PASSES);
    let frame = file.windows(2).position(|two| two == b"\xff\xc2").unwrap();
    file[frame + 5..frame + 9].fill(0xff);
    assert!(read(&file, SCREEN).is_none());
    let file = bytes(PASSES);
    let scan = file.windows(2).rposition(|two| two == b"\xff\xda").unwrap();
    let (before, last) = file.split_at(scan);
    let passes = [
        before,
        &last[..last.len() - 2].repeat(MOST_SCANS),
        b"\xff\xd9",
    ]
    .concat();
    assert!(read(&passes, SCREEN).is_none());
}

/// A profile with only the three tags that `gamut` reads.
fn profile(primaries: [[f32; 3]; 3]) -> Vec<u8> {
    let mut data = b"ICC_PROFILE\0\x01\x01".to_vec();
    let start = data.len();
    data.resize(start + 128, 0);
    data.extend(3_u32.to_be_bytes());
    for (number, tag) in [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().enumerate() {
        data.extend(tag);
        data.extend((168 + 20 * number as u32).to_be_bytes());
        data.extend(20_u32.to_be_bytes());
    }
    for color in primaries {
        data.extend(b"XYZ \0\0\0\0");
        data.extend(
            color
                .iter()
                .flat_map(|part| ((part * 65536.0) as i32).to_be_bytes()),
        );
    }
    data
}

#[test]
fn a_phone_with_more_colors_does_not_look_pale() {
    let show = |profile: &[u8], color: [u8; 3]| {
        let mut gamut = Gamut::default();
        gamut.read(profile);
        let mut colors = color;
        gamut.apply(&mut colors);
        colors
    };
    let p3 = profile([
        [0.51512, 0.24120, -0.00105],
        [0.29198, 0.69225, 0.04189],
        [0.15710, 0.06657, 0.78407],
    ]);
    // What has no color stays as it is.
    for gray in [0, 1, 40, 128, 254, 255] {
        let shown = show(&p3, [gray; 3]);
        assert!(
            shown.iter().all(|part| part.abs_diff(gray) <= 1),
            "{gray}: {shown:?}"
        );
    }
    let [red, green, blue] = show(&p3, [200, 100, 100]);
    assert!((210..=216).contains(&red) && (90..=96).contains(&green) && (94..=100).contains(&blue));
    // The screen has no stronger red than its own.
    assert_eq!(show(&p3, [255, 0, 0]), [255, 0, 0]);
    let srgb = profile([
        [0.4361, 0.2225, 0.0139],
        [0.3851, 0.7169, 0.0971],
        [0.1431, 0.0606, 0.7141],
    ]);
    for other in [
        &srgb[..],
        &p3[..200],
        &p3[..14],
        b"ICC_PROFILE\0\x02\x02",
        b"",
    ] {
        assert_eq!(show(other, [200, 100, 100]), [200, 100, 100]);
    }
}
