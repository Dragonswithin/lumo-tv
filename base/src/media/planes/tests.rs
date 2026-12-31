// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;

#[test]
fn only_a_clear_turned_player_movie_has_a_reader() {
    for angle in [90, 180, 270] {
        assert!(permitted(true, Code::H264, false, angle, [1440, 1088]));
    }
    for (player, code, sealed, angle) in [
        (true, Code::H264, true, 90),
        (false, Code::H264, false, 90),
        (true, Code::H264, false, 0),
        (true, Code::H264, false, 45),
        (true, Code::Hevc, false, 90),
        (true, Code::Vp9, false, 90),
    ] {
        assert!(!permitted(player, code, sealed, angle, [1920, 1080]));
    }
    assert!(!permitted(true, Code::H264, false, 90, [2224, 1088]));
    assert!(!permitted(true, Code::H264, false, 90, [720, 1280]));
}

#[test]
fn require_one_matching_readable_guard_interval() {
    let grant = "pman0: 0x12300000 0x1f0ff000 0x0178033e 0x00011101(-rwx)";
    assert!(readable(&format!("region low high\n{grant}\n")));
    assert!(!readable(""));
    assert!(!readable(&grant.replace("pman0:", "pman1:")));
    assert!(!readable(&grant.replace("178033e", "1780336")));
    assert!(!readable(&grant.replace("-rwx", "--wx")));
    assert!(!readable(&grant.replace("12300000", "122ff000")));
    assert!(!readable(&format!("{grant}\n{grant}")));
    assert!(!readable(&format!(
        "{grant}\npman0: 0x12400000 0x124ff000 0x8 0x00011001(--wx)"
    )));
}

fn mode([w, h]: [u16; 2], pitch: u32) -> [u32; MODE_WORDS] {
    let mut words = [0; MODE_WORDS];
    words[0] = 720;
    words[1] = 480;
    words[2] = u32::from(w);
    words[3] = u32::from(h);
    words[6] = pitch << 6;
    words
}

#[test]
fn reject_wrong_display_and_depth_before_getting_a_frame() {
    let size = [1920, 1080];
    let mut m = mode(size, 1920);
    assert!(Layout::read(size, m).is_ok());
    assert!(Layout::read([1920, 1088], m).is_err());
    assert!(Layout::read(size, mode(size, 1919)).is_err());
    assert!(Layout::read(size, mode(size, 2048)).is_err());
    m[6] |= 1 << 22;
    assert!(Layout::read(size, m).is_err());
    for bad in [[0, 0], [318, 173], [721, 402], [16, 1090]] {
        assert!(Layout::read(bad, mode(bad, 1920)).is_err());
    }
}

#[test]
fn reject_registers_queues_other_banks_and_overlapping_planes() {
    let [w, h] = [1920, 1080];
    let layout = Layout::read([w, h], mode([w, h], 1920)).unwrap();
    let stride = 1920;
    let delta = 1088 * stride;
    assert!(layout.spans(FIRST, FIRST + delta).is_ok());
    assert!(layout.spans(FIRST, FIRST + 1080 * stride).is_ok());
    for (y, uv) in [
        (FIRST, FIRST + 1079 * stride),
        (FIRST, FIRST + delta + stride),
        (FIRST, FIRST + delta - 32),
        (FIRST + delta, FIRST),
        (FIRST - PAGE, FIRST - PAGE + delta),
        (FIRST + 1, FIRST + delta + 1),
        (FIRST, 0x8160_0000),
        (0xf000_0000, 0xf000_0000 + delta),
        (END - PAGE - delta, END - PAGE),
        (u32::MAX - delta, u32::MAX),
    ] {
        assert!(layout.spans(y, uv).is_err());
    }
    assert!(Span::new(FIRST, usize::MAX).is_err());
    let span = Span::new(END - 32, 32).unwrap();
    assert_eq!(
        (span.page, span.offset, span.length),
        (END - PAGE, PAGE as usize - 32, PAGE as usize)
    );
}

#[test]
fn a_bad_copy_still_releases_the_exact_frame_once() {
    let mut stats = Stats::default();
    let mut calls = Vec::new();
    let acquire = [1, FIRST, FIRST + 2048, 0, 0, 17];
    let us = Duration::from_micros(250);
    for (copy_ok, released) in [(true, true), (false, true), (true, false), (false, false)] {
        let result = held(
            &acquire,
            &mut stats,
            us,
            |y, uv| {
                assert_eq!((y, uv), (FIRST, FIRST + 2048));
                copy_ok.then_some(()).ok_or_else(invalid)
            },
            |n| {
                calls.push(n);
                released.then_some(()).ok_or(ErrorKind::BrokenPipe.into())
            },
        );
        assert_eq!(result.is_ok(), copy_ok && released);
        if !released {
            assert_eq!(result.unwrap_err().kind(), ErrorKind::BrokenPipe);
        }
    }
    assert!(
        !held(
            &[0],
            &mut stats,
            us,
            |_, _| unreachable!(),
            |_| unreachable!()
        )
        .unwrap()
    );
    assert!(
        held(
            &[],
            &mut stats,
            us,
            |_, _| unreachable!(),
            |_| unreachable!()
        )
        .is_err()
    );
    assert_eq!(calls, [17; 4]);
    assert_eq!((stats.held, stats.get_us), (4, 1000));
}

/// Ordinary aligned bytes only, with distinctive filler between rows.
/// Also run under ARM user emulation to check the actual NEON shuffles.
#[test]
fn alternate_rows_and_both_colors_match_the_visible_picture() {
    for (width, rows, pitch) in [
        (318usize, 174usize, 384usize),
        (1280, 720, 1920),
        (1440, 1088, 1920),
        (1920, 1080, 1920),
        (1920, 1088, 1920),
    ] {
        let size = [width as u16, rows as u16];
        let layout = Layout::read(size, mode(size, pitch as u32)).unwrap();
        let padded = rows.next_multiple_of(16);
        let y = FIRST + 32;
        let uv = y + (padded * pitch) as u32;
        assert!(layout.spans(y, uv).is_ok());
        let mut source = vec![0xfe; (padded + rows / 2) * pitch + 32];
        let skip = source.as_ptr().align_offset(32);
        let (light, colors) = source[skip..].split_at_mut(padded * pitch);
        for row in 0..rows {
            for x in 0..width {
                light[row * pitch + x] = ((row * 5 + x) % 251) as u8;
                if row < rows / 2 {
                    colors[row * pitch + x] = ((row + 7 * x) % 251) as u8;
                }
            }
        }
        let mut packed = vec![0; layout.bytes()];
        // SAFETY: the ordinary test vectors have all the named rows,
        // aligned as for the decoder, and outlived every load.
        unsafe { layout.pack(light.as_ptr(), colors.as_ptr(), &mut packed) }.unwrap();
        let out_rows = usize::from(sampled(size)[1]);
        assert_eq!(packed.len(), width * out_rows * 3 / 2);
        let (luma, uv) = packed.split_at(width * out_rows);
        for (i, row) in luma.chunks_exact(width).enumerate() {
            let at = (2 * i).min(rows - 2) * pitch;
            assert!(row == &light[at..at + width]);
        }
        let (cb, cr) = uv.split_at(uv.len() / 2);
        for i in 0..cb.len() {
            let at = (i / (width / 2)) * 2 * pitch + (i % (width / 2)) * 2;
            assert_eq!((cb[i], cr[i]), (colors[at], colors[at + 1]));
        }
    }
}
