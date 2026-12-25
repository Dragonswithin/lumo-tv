// SPDX-License-Identifier: GPL-2.0-or-later
//! What Lumo's elements look like, as picture files for a PC.
//!
//! `look DIRECTORY` draws scenes over a landscape, over black and over a bright picture,
//! and writes PPM files. It also writes the pictures of a few movements, 33 ms apart. The
//! mixing with the picture below is the one of the emulator: the color is not multiplied
//! with its alpha. With `look DIRECTORY multiplied` it is the other way, to see that the
//! elements also look right on such a screen.
//!
//! `look DIRECTORY SCENE...` draws only these scenes, each over all three grounds, and
//! `SCENE,SCENE` the movement from one to the other, a picture for each one of the TV.
mod scenes;

use lumo_base::canvas::Canvas;
use lumo_base::color::mix;
use lumo_base::keyboard::Keyboard;
use lumo_base::view::{Scene, View};
use lumo_base::{HEIGHT, WIDTH};
use std::io::{Error, Result};
use std::path::Path;
use std::time::{Duration, Instant};

/// The numbers of the grounds: a landscape, black, and a bright one.
const STILL: [(&str, &[usize]); 19] = [
    ("welcome", &[1]),
    ("volume-0", &[0]),
    ("volume-35", &[0, 1, 2]),
    ("volume-87", &[0]),
    ("volume-100", &[0]),
    ("muted-35", &[0, 2]),
    ("choice-1-1", &[0]),
    ("choice-1-5", &[0, 1, 2]),
    ("names-1-2", &[0]),
    ("label-2", &[0, 1, 2]),
    ("named-1", &[0]),
    ("named-2", &[0]),
    ("empty-2", &[1]),
    ("asleep-3", &[1]),
    ("refused-4", &[1]),
    ("notice", &[0, 2]),
    ("long-notice", &[0]),
    ("pin-1234", &[0, 2]),
    ("names-2-4+label-2+volume-62+long-notice", &[0, 2]),
];

/// Movements from one scene to another, and how many pictures they need.
const MOVING: [(&str, &str, u64); 6] = [
    ("nothing", "welcome", 18),
    ("nothing", "volume-35", 8),
    ("volume-35", "volume-60", 6),
    ("nothing", "choice-1-1", 8),
    ("choice-1-1", "choice-1-2", 8),
    ("label-2", "nothing", 8),
];

/// A hash of a place, 0 to 1.
fn grain(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    n = (n ^ n >> 15).wrapping_mul(0x2c1b_3c6d);
    ((n ^ n >> 13) & 0xffff) as f32 / 65535.0
}

/// Smooth random hills of the size `scale`.
fn hills(x: f32, y: f32, scale: f32) -> f32 {
    let (x, y) = (x / scale, y / scale);
    let (left, top) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (right, down) = (ease(x - left), ease(y - top));
    let at = |i: i32, j: i32| grain(left as i32 + i, top as i32 + j);
    let upper = at(0, 0) + (at(1, 0) - at(0, 0)) * right;
    let lower = at(0, 1) + (at(1, 1) - at(0, 1)) * right;
    upper + (lower - upper) * down
}

/// A landscape at sunset with bright, dark and restless places.
fn landscape(x: usize, y: usize) -> u32 {
    let (x, y) = (x as f32, y as f32);
    let share = |t: f32| (t.clamp(0.0, 1.0) * 256.0) as u32;
    let ridge = |scale: f32, height: f32, seed: f32| {
        hills(x + seed, seed, scale) * height + hills(x, seed * 3.0, scale / 5.0) * height / 5.0
    };
    if y > 800.0 - ridge(300.0, 90.0, 900.0) {
        let blade = hills(x * 3.0, y * 0.6, 14.0) * 0.6 + hills(x, y, 90.0) * 0.5;
        return mix(0x12_240c, 0xc8_c860, share(blade * blade));
    }
    if y > 640.0 - ridge(420.0, 190.0, 5000.0) {
        return mix(0x2c_3a4c, 0x54_6478, share(hills(x, y, 60.0)));
    }
    if y > 520.0 - ridge(520.0, 260.0, 9000.0) {
        let snow = hills(x * 1.4, y * 2.2, 46.0) + (520.0 - y) / 420.0;
        return mix(0x6a_7890, 0xf4_f6fa, share((snow - 0.55) * 4.0));
    }
    let sun = ((x - 1500.0).powi(2) + (y - 330.0).powi(2)).sqrt();
    let sky = mix(0x3c_74b8, 0xff_c890, share(y / 560.0));
    let cloud = hills(x, y * 3.0, 260.0) * 0.6 + hills(x, y * 3.0, 70.0) * 0.4;
    let sky = mix(sky, 0xff_f0e4, share((cloud - 0.5) * 2.4));
    mix(sky, 0xff_fff4, share(1.4 - sun / 260.0))
}

/// What is on the screen: a scene, and the keyboard over it.
type Shown = (Scene, Option<Keyboard>);

fn draw(view: &mut View, canvas: &mut Canvas, (scene, keyboard): &Shown, now: Instant) {
    view.draw_with(canvas, scene, keyboard.as_ref(), now);
}

/// The picture behind the elements, and how the screen mixes both.
struct Stage<'a> {
    folder: &'a Path,
    grounds: [(&'static str, Vec<u32>); 3],
    multiplied: bool,
}

impl Stage<'_> {
    fn write(&self, name: &str, ground: usize, canvas: &Canvas) -> Result<()> {
        let (ground, below) = &self.grounds[ground];
        let mut file = format!("P6 {WIDTH} {HEIGHT} 255\n").into_bytes();
        for (pixel, below) in canvas.pixels().iter().zip(below) {
            let alpha = pixel >> 24;
            for shift in [16, 8, 0] {
                let [above, below] = [pixel, below].map(|c| c >> shift & 255);
                let above = if self.multiplied {
                    above * 255
                } else {
                    above * alpha
                };
                file.push(((above + below * (255 - alpha)) / 255).min(255) as u8);
            }
        }
        std::fs::write(self.folder.join(format!("{name}-{ground}.ppm")), file)
    }

    /// A view and its canvas after a scene has come to rest.
    fn rest(scene: &Shown) -> (View, Canvas, Instant) {
        let (mut view, mut canvas) = (View::new(), Canvas::new());
        let start = Instant::now();
        for ms in (0..1000).step_by(16) {
            let now = start + Duration::from_millis(ms);
            draw(&mut view, &mut canvas, scene, now);
        }
        (view, canvas, start + Duration::from_secs(1))
    }
}

/// The time from one picture of the TV to the next.
const PICTURE: Duration = Duration::from_micros(16_683);

impl Stage<'_> {
    /// Write the pictures of a scene, or of the way from one scene to another.
    fn show(&self, name: &str) -> Result<()> {
        let Some((before, after)) = name.split_once(',') else {
            let (_, canvas, _) = Self::rest(&find(name)?);
            return (0..self.grounds.len()).try_for_each(|i| self.write(name, i, &canvas));
        };
        let (mut view, mut canvas, start) = Self::rest(&find(before)?);
        let after = find(after)?;
        for i in 0..18 {
            draw(&mut view, &mut canvas, &after, start + PICTURE * i);
            self.write(&format!("{name}-{i:02}"), 0, &canvas)?;
        }
        Ok(())
    }
}

fn find(name: &str) -> Result<Shown> {
    scenes::scene(name).ok_or_else(|| Error::other(format!("no scene {name}")))
}

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let folder = arguments
        .next()
        .ok_or(Error::other("look DIRECTORY [multiplied]"))?;
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder)?;
    let picture = |color: fn(usize, usize) -> u32| {
        let pixel = |i: usize| color(i % WIDTH, i / WIDTH);
        (0..WIDTH * HEIGHT).map(pixel).collect::<Vec<_>>()
    };
    let grounds = [
        ("photo", picture(landscape)),
        ("black", picture(|_, _| 0)),
        (
            "bright",
            picture(|_, y| {
                if y / 60 % 2 == 0 {
                    0xff_ffff
                } else {
                    0xf0_f0f0
                }
            }),
        ),
    ];
    let mut wanted: Vec<_> = arguments.collect();
    let multiplied = wanted.first().is_some_and(|word| word == "multiplied");
    wanted.drain(..usize::from(multiplied));
    let stage = Stage {
        folder,
        grounds,
        multiplied,
    };
    if !wanted.is_empty() {
        return wanted.iter().try_for_each(|name| stage.show(name));
    }

    for (name, grounds) in STILL {
        let (_, canvas, _) = Stage::rest(&find(name)?);
        for ground in grounds {
            stage.write(name, *ground, &canvas)?;
        }
    }
    for (before, after, count) in MOVING {
        let (mut view, mut canvas, start) = Stage::rest(&find(before)?);
        for i in 0..count {
            let now = start + Duration::from_millis(i * 33);
            draw(&mut view, &mut canvas, &find(after)?, now);
            stage.write(&format!("{before}-to-{after}-{i:02}"), 0, &canvas)?;
        }
    }
    Ok(())
}
