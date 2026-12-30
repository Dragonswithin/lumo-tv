// SPDX-License-Identifier: GPL-2.0-or-later
//! Files from another program, zlib 1.3 in Python, with each kind of block, of filter and of color.
//! The tests know the formula of every point, so no picture has to be stored beside the file.
use super::*;

fn inflate(packed: &[u8], length: usize) -> Option<Vec<u8>> {
    let mut result = Vec::new();
    super::inflate::rows(packed, 1, length, |row| {
        result.extend_from_slice(row);
        Some(())
    })?;
    Some(result)
}

const SIZE: [u16; 2] = [23, 17];
const COLORS: &str = "\
    89504e470d0a1a0a0000000d4948445200000017000000110802000000b911a0ea000001e24944415478daad\
    d04f84d47118c7f1cf6f9edfcc3333bf79e65f3373d8a55a9a4329bb34d45acab34312b3ec922deda155ea30\
    d48a8d22abafb245dad84394ed1095285a3ac4448747c51efa4787a188a2a54314458734f3abdb1eaa9dfd7a\
    1dbe97e7f178038c805162f4303632b630061935c61ec601c611c609c619c60ce30ae306e31ea3c178c278c9\
    78c3f8c8f8c2f08825f0d0a10841c8138a0891902f14158a496b35c585124249a1402825244269a18c505628\
    2794175a2554102a0a955a237e17479829e487a2a158e8f78b8712a1642808a542c27e780b28022290bf4cc8\
    b076a5b49cd3be920e74eb8eb53a5cd6b10d7ab8578f55f454bf9edba6b355bdb6536fd7f4fe883e1ad58531\
    7d3daeef0ee9a7ba7e9b506f52bd3c0f0531746885eaa6fd8165e46c4b87323c9d595a370a8a8118140725fe\
    49900056b35b9f73956eb7bdec76f5baddfd6e7fd5d56beef8a83b3dee2ed4dde549777dcadd3def1ecc3a9b\
    73cf6eb9e6bcfbd0709f1fbb1fcf5db4e9b2ef9dd7c33341800ead50dda2bfef7f73b665dba673cc2df9bfd6\
    4d8202500a24a0f412853f1f6c62db5ab26ad9862ab6b76a0747ece8b89d9cb0b35376e9a25d9db39b776cbe\
    610f17ec69d35e2ddadbefb618b3af45fbb9ce129bad30686b86cdebe31741161dfa05c1e08603f6451a4800\
    00000049454e44ae426082";
const ALPHA: &str = "\
    89504e470d0a1a0a0000000d4948445200000017000000110806000000367337bd0000012c49444154780163\
    60606768e06667f82f06c48a40b60e903607622720db174847007132909d07a42b81b805c8ee07d2b3807829\
    90bd0148ef06e26340f645207d07889f03d99f803423333bef7f6e460606206e04e27a6ab299981978199819\
    791b999978eb9999816c16209b15c86603b2d9816c0e209b13c8e602b2b9816c1e209b17c8e603b2f9816c01\
    205b10c81602b285816c11205b14c81603b2d958a418d999d8ebd999d91980b8919d05c86601b259816c5620\
    9b0dc86603b2d9816c76209b03c8e600b239816c4e209b0bc8e602b2b9816c6e209b07c8e601b279d9eb5980\
    2eaf67067a819989a1919999a19e9905c86601b259286733f0b33bfe97e2716c501574fc6f20e6f8df5adab1\
    c14dc1f17fa0aae3ff182dc786747dc7ff45268eff6b2d1d1b3aec1cff4f7676fc491a0b0d0000012c494441\
    543fcfc3b161a5afe3ff2d418efff7873b369c8a71fc7f35d1f1ff8334c786d7d98effbf1538fe672c756c60\
    1462f76be0660346001b3032d880914145361324588011c0048c0066209b05c86605450690cd0e647300d99c\
    40361790cd0d64f300d9bc40361f90cd0f640b00d98240b610902d0c648b00d9a240b618480d8b750335220f\
    8819d8f9806c3e209b9f9da19d9fbd1114a18dc008ad0746280330422191c10a6403bd064c40f5cc1c403627\
    90cd09647312cfe606b219e4d89bfe6b0a36fd37916e6ab0576dfaefa5dff43fd4b2a921c1b9e97fb66fd3ff\
    b2f0a686c6c4a6ff3dd94dffa79736352caa6ffabfb6b3e9ff8ec94d0d87e736fd3fb7bce9ffcd8d4d0d4f76\
    37fd7f7fb4e9ffaff34d0dac379bfe0b3c6efacfa8c8deff9f9b1b6813373032b881914145582dc6e5000001\
    0649444154361324588011c0048c0066209b05c86605b2d9806c76209b03c8e604b2b9806c6e209b07c8e605\
    b2f9806c7e205b00c81604b285806c61205b04c81605b2c5403995257a3fa59107c48dec0240b60030220581\
    6c41205b889d810552b6002383091819ccd01cc60a6403d32b304281650b3492b8806ca0979979806c5e209b\
    0fc8e603b2f9d0d8220836832efbe1060bb1c3ff9d550ffff73339dc10e97cf87f4ad0e1fff989871baa0a0e\
    ff6fad3ffc7f42dfe186d9730fff5fb6e6f0ff8dbb0f37ec3975f8fff19b87ff5f7a71b8e1eef7c3ff5fb01d\
    feff59f470c33f95c3ff398d0fff17713adc201f78f83fa301fb85ffdc02c00810004686003032a8c80600d6\
    5c3812db2382de0000000049454e44ae426082";
const PALETTE: &str = "\
    89504e470d0a1a0a0000000d494844520000001700000011080300000001adc78f00000015504c54450000ff\
    285ae150b4c3780ea5a06887c8c269f01c4b5aa3ea760000004e4944415478da7590390e00310c020df6e6ff\
    ef4d95bdaa64ec066924042642cebac62effcd5dcc5869c42ac68a33f2158d89c966ac6c7a56d333e8d95b1e\
    034598b1b2b85083d5ccec6fd0d3b400fb6a2c3d6bea1d520000000049454e44ae426082";
const GRAY: &str = "\
    89504e470d0a1a0a0000000d494844520000001700000011080000000013186861000001a349444154780101\
    980167fe000009121b242d363f48515a636c757e879099a2abb4bdc601050909090909090909090909090909\
    0909090909090909020505050505050505050505050505050505050505050505030a07070707070707070707\
    0707070707070707070707070405050505050505050505050505050505050505050505050019222b343d464f\
    58616a737c858e97a0a9b2bbc4cdd6df011e0909090909090909090909090909090909090909090902050505\
    0505050505050505050505050505050505050505031707070707070707070707070707070707070707070707\
    04050505050505050505050505050505050505050505050500323b444d565f68717a838c959ea7b0b9c2cbd4\
    dde6eff801370909090909090909090909090909090909090909090902050505050505050505050505050505\
    0505050505050505032307070707070707070707070707070707070707070787040505050505050505050505\
    050505050505050505050509004b545d666f78818a939ca5aeb7c0c9d2dbe4edf6ff08110150090909090909\
    0909090909090909090909090909090900b93838e93bd0fa0000000049454e44ae426082";
const GRAY_ALPHA: &str = "\
    89504e470d0a1a0a0000000d49484452000000170000001108040000009c7aff360000013a49444154780162\
    6068e0fc2ff45fba41e5bfee7fb306fbff1eff031ba2fe27ffcf6928fd5ff7bfbd61c2ff99ff1735acfebfe5\
    ffde8663ff1959ff7332703672d6134732b132b036b2d6134b327331b2d7b333b0371247b2106f32482583e4\
    7fa506edff26ff6d1bdcfefbff8f6848fc9ff5bfb8a1e67febffbe86e9ff17fc5fd9b0e9ffeeff471acefebf\
    f6ff7e03a35c03b1de04050813c80ae23dcb2cde40ac374101c242bcc920950c46ffadffbb34f8fe0ffb1fdf\
    90f1bff07f5543f3ff9eff531be6fd5ffe7f43c3ceff87fe9f6eb8f2ffeeff670deffffff8cf68fe1fe405e2\
    e21430ce46269015c4c6296b3db3f27e9017888bd3760616e24d6665e06c64f06e08f91ffb3fad21ff7fc5ff\
    c686aeff93ffcf6958fa7fddffed0d07fe9ffc7fa9e1f6ff27ffdf367cfbffff3f4783e07fc60092123000e7\
    24ea3870fb7cf80000000049454e44ae426082";
/// `text` in a block with codes of its own, and in one with the usual codes.
const PACKED: [&str; 2] = [
    "\
    78da9d944b0ec2300c44f79cc247a81de7779c48a450a98445b380db53c409783b6f46e3cff3ecdbe8b2c873\
    9526b3bfa6cc7b9b72b4f77156fd2c1e5ddaad6d43dab8feaacbfed528d038d054d25b02228b401488939399\
    12595e2157d205f160c8cb1ddd1751511116880b8bc8ab90b9823922177d3062c31d7915325734b2c398c9bd\
    12622321af8ce6ca688705ddab22366a621985a0d7057d982a7a6765d9a186824a034b4567111cffcdfb0f1f\
    ded703",
    "\
    7801cbc9cc4b553050c84f5348542849ad285128c9482c51284eac2c06b252818cdc5485c4f4c4cc3c85c4bc\
    14088b2b07a4c7900c3d2664e8b124c76d66646832322543933139369990e327337202cf829c583234202b3d\
    18916597890959f14b56aab0242b5990952e8c4cc9b2cb821c7f191b99909572c9cac164a50d1313b2ecb220\
    c75fa646e484a1a93939f1654656da3023cb2e73b2fc654e56185a90155f9664a50d4b33f2ca28b212bda101\
    5939ccd090acec6c485ed9616844564165684c5ea968425e116c4a6a790f001fded703",
];

fn bytes(hex: &str) -> Vec<u8> {
    let (digits, _) = hex.as_bytes().as_chunks::<2>();
    let digits = digits.iter().map(|two| std::str::from_utf8(two).unwrap());
    digits
        .map(|two| u8::from_str_radix(two, 16).unwrap())
        .collect()
}

fn text() -> Vec<u8> {
    let line = |i| {
        format!(
            "line {} of a text that says the same again and again\n",
            i * i
        )
    };
    (0..40).map(line).collect::<String>().into_bytes()
}

/// Red, green, blue, gray and alpha of a point.
fn point(x: u32, y: u32) -> ([u32; 3], u32, u32) {
    let colors = [x * 11 + y * 3, x * y + 7, y * 13].map(|part| part & 255);
    let alpha = if (x + y).is_multiple_of(3) { 128 } else { 255 };
    (colors, (x * 9 + y * 5) & 255, alpha)
}

fn expected(color: impl Fn(u32, u32) -> [u32; 3]) -> Option<Image> {
    let [width, height] = SIZE.map(u32::from);
    let points = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let colors = points.flat_map(|(x, y)| color(x, y).map(|part| part as u8));
    Some(Image {
        size: SIZE,
        colors: colors.collect(),
    })
}

fn open(file: &str) -> Option<Image> {
    read(&bytes(file), SIZE)
}

#[test]
fn every_kind_of_color_comes_out_as_it_was() {
    let before_black = |part: u32, alpha: u32| (part * alpha + 127) / 255;
    assert_eq!(open(COLORS), expected(|x, y| point(x, y).0));
    let alpha = expected(|x, y| {
        let (colors, _, alpha) = point(x, y);
        colors.map(|part| before_black(part, alpha))
    });
    assert_eq!(open(ALPHA), alpha);
    let palette = expected(|x, y| {
        let i = (x + y) % 7;
        [(i * 40) & 255, (i * 90) & 255, 255 - i * 30]
    });
    assert_eq!(open(PALETTE), palette);
    assert_eq!(open(GRAY), expected(|x, y| [point(x, y).1; 3]));
    let alpha = expected(|x, y| {
        let (_, gray, alpha) = point(x, y);
        [before_black(gray, alpha); 3]
    });
    assert_eq!(open(GRAY_ALPHA), alpha);
}

#[test]
fn packed_text_has_exactly_the_length_that_it_should() {
    let text = text();
    for packed in PACKED.map(bytes) {
        assert_eq!(inflate(&packed, text.len()).as_ref(), Some(&text));
        for wrong in [0, 1, text.len() - 1, text.len() + 1] {
            assert_eq!(inflate(&packed, wrong), None);
        }
        // The four bytes at the end are the checksum.
        for end in 0..packed.len() - 4 {
            assert_eq!(inflate(&packed[..end], text.len()), None, "{end}");
        }
    }
}

#[test]
fn a_file_with_other_limits_is_no_picture() {
    let file = bytes(COLORS);
    let [width, height] = SIZE;
    assert!(read(&file, [width - 1, height]).is_none());
    assert!(read(&file, [width, height - 1]).is_none());
    // Sixteen bits, an unknown kind of color, seven passes, no width.
    for (place, value) in [(24, 16), (25, 5), (28, 1), (19, 0)] {
        let mut file = file.clone();
        file[place] = value;
        assert!(read(&file, SIZE).is_none(), "{place}");
    }
    for end in 0..file.len() {
        assert!(read(&file[..end], SIZE).is_none());
    }
    // A color that its palette does not have.
    let short = bytes(PALETTE);
    let mut none = short.clone();
    let palette = short.windows(4).position(|kind| kind == b"PLTE").unwrap();
    none[palette..palette + 4].copy_from_slice(b"none");
    assert!(read(&short, SIZE).is_some() && read(&none, SIZE).is_none());
}

#[test]
fn damage_never_stops_the_program() {
    // The same numbers each time.
    let mut state = 0x2545_f491_u32;
    let mut random = move |most: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % most
    };
    let files = [COLORS, ALPHA, PALETTE, GRAY, GRAY_ALPHA].map(bytes);
    let mut read_again = 0;
    for round in 0..20_000 {
        let mut file = files[round % files.len()].clone();
        for _ in 0..=random(3) {
            let place = random(file.len());
            file[place] = random(256) as u8;
        }
        if let Some(image) = read(&file, SIZE) {
            let [width, height] = image.size.map(usize::from);
            assert_eq!(image.colors.len(), 3 * width * height);
            read_again += 1;
        }
    }
    // Many changes only make another color. If none did, the test would show nothing.
    assert!((1_000..19_000).contains(&read_again), "{read_again}");
}

#[test]
fn fitting_an_odd_size_includes_every_pixel_in_the_average() {
    let [width, height] = SIZE.map(usize::from);
    let [w, h] = [7, 5];
    let file = bytes(COLORS);
    let full = read(&file, SIZE).unwrap();
    let small = fitted(&file, [w as u16, h as u16]).unwrap();
    let [out_w, out_h] = small.size.map(usize::from);
    assert_eq!([out_w, out_h], [w, h]);
    for y in 0..h {
        for x in 0..w {
            let mut mean = [0u32; 3];
            let mut n = 0u32;
            for v in y * height / h..(y + 1) * height / h {
                for u in x * width / w..(x + 1) * width / w {
                    let first = (v * width + u) * 3;
                    for (c, total) in mean.iter_mut().enumerate() {
                        *total += u32::from(full.colors[first + c]);
                    }
                    n += 1;
                }
            }
            let at = (y * w + x) * 3;
            assert_eq!(
                small.colors[at..at + 3],
                mean.map(|sum| ((sum + n / 2) / n) as u8)
            );
        }
    }
    assert_eq!(fitted(&file, SIZE).unwrap(), full);
    assert!(fitted(&file, [0, 10]).is_none());
}

#[test]
fn stored_blocks_and_rows_can_end_at_different_places() {
    // Largest stored blocks. Their ends cut through the rows.
    let (stride, height) = (403, 700);
    let length = stride * height;
    let bytes: Vec<_> = (0..length).map(|i| (i * 13) as u8).collect();
    let mut packed = vec![0x78, 0x01];
    let mut blocks = bytes.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        let len = block.len() as u16;
        packed.push(u8::from(blocks.peek().is_none()));
        packed.extend(len.to_le_bytes());
        packed.extend((!len).to_le_bytes());
        packed.extend_from_slice(block);
    }
    let mut seen = 0;
    super::inflate::rows(&packed, stride, height, |row| {
        assert_eq!(row, &bytes[seen..seen + stride]);
        seen += stride;
        row.fill(0);
        Some(())
    })
    .unwrap();
    assert_eq!(seen, length);
    for wrong in [height - 1, height + 1] {
        assert!(super::inflate::rows(&packed, stride, wrong, |_| Some(())).is_none());
    }
}
