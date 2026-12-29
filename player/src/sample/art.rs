// SPDX-License-Identifier: GPL-2.0-or-later
//! Posters, covers and photos for the sample library, worked out from the number of the entry.
//!
//! Films, shows, albums and books have one, and a few films have none, as in a real library. Songs
//! show the cover of their album, and seasons and episodes the poster of their show. Each is a sky in
//! two colors with a sun, so two of them never look alike and no artist has to be asked.
use super::*;
use crate::library::Pictures;
use lumo_line::player::art::{Art, MOST, WHOLE};
use std::collections::HashMap;
use std::sync::Arc;

/// The size of every picture that somebody can ask for.
struct Drawn(HashMap<String, [u16; 2]>);

impl Sample {
    /// Give all entries their picture. Every entry comes after the one that it is in.
    pub(super) fn hang(&mut self) {
        for number in 1..self.entries.len() {
            let Entry { item, parent, .. } = &self.entries[number];
            let art = match item.kind {
                Kind::Film if number % 9 == 4 => None,
                Kind::Film | Kind::Show | Kind::Album | Kind::Book => Some(item.id.clone()),
                Kind::Season | Kind::Episode | Kind::Song => self.entries[*parent].item.art.clone(),
                Kind::Folder | Kind::Artist | Kind::Chapter => None,
                // They come later, with a name for the small one.
                Kind::Photo | Kind::Video => None,
            };
            self.entries[number].item.art = art;
        }
    }

    pub(super) fn drawn(&self) -> Arc<dyn Pictures> {
        let items = self.entries.iter().map(|entry| &entry.item);
        let own = items
            .clone()
            .filter(|item| item.art.as_ref() == Some(&item.id));
        let size = |item: &Item| match item.kind {
            Kind::Album | Kind::Book => [MOST[1]; 2],
            _ => [MOST[1] * 2 / 3, MOST[1]],
        };
        let own = own.map(|item| (item.id.clone(), size(item)));
        // Every fourth one is upright.
        let photos = items.filter(|item| item.kind == Kind::Photo).enumerate();
        let photos = photos.flat_map(|(number, item)| {
            let is_upright = number % 4 == 3;
            let size = |[width, height]: [u16; 2]| match is_upright {
                true => [height * 3 / 4, height],
                false => [height * 3 / 2, height].map(|way| way.min(width)),
            };
            let small = item.art.clone().unwrap_or_default();
            [(item.id.clone(), size(WHOLE)), (small, size(MOST))]
        });
        Arc::new(Drawn(own.chain(photos).collect()))
    }
}

/// A strong color for each number, with neighbors far apart.
fn color(number: u32) -> [f32; 3] {
    let turn = number as f32 * 0.618;
    [0.0, 1.0 / 3.0, 2.0 / 3.0].map(|part| {
        let wave = ((turn + part) * std::f32::consts::TAU).sin();
        120.0 + 90.0 * wave
    })
}

impl Pictures for Drawn {
    fn picture(&self, name: &str) -> Option<Art> {
        let size = *self.0.get(name)?;
        let number = u32::from_str_radix(name.split('-').next()?, 16).ok()?;
        let [top, bottom] = [number, number + 1].map(color);
        let [width, height] = size.map(f32::from);
        let place = |by: u32| 0.25 + (number * by % 11) as f32 / 20.0;
        let sun = [width * place(3), height * place(5), width / 6.0];
        let mut colors = Vec::with_capacity(usize::from(size[0]) * usize::from(size[1]) * 3);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let [x, y] = [x, y].map(f32::from);
                let is_sun = (x - sun[0]).hypot(y - sun[1]) < sun[2];
                let share = y / height;
                colors.extend([0, 1, 2].map(|part| {
                    let sky = top[part] * (1.0 - share) + bottom[part] * share * 0.4;
                    if is_sun { 240 } else { sky as u8 }
                }));
            }
        }
        Some(Art {
            name: name.into(),
            size,
            colors,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_and_what_has_none_says_so() {
        let mut sample = Sample::default();
        let pictures = sample.pictures().unwrap();
        let mut art = |words: &str| sample.search(words).unwrap().remove(0).art;
        let [show, album] = ["Low Tide Radio", "Low Water"].map(|name| art(name).unwrap());
        assert_eq!(pictures.picture(&show).unwrap().size, [293, 440]);
        let cover = pictures.picture(&album).unwrap();
        assert_eq!((cover.size, cover.colors.len()), ([440; 2], 440 * 440 * 3));
        assert_eq!(art("Harbor Wall"), Some(album));
        assert_eq!(art("Street Recording"), None);
        assert!(pictures.picture("none").is_none());
        let films = sample.home().unwrap().folders.remove(0).id;
        let films = sample.list(&films).unwrap();
        let bare = films.iter().filter(|film| film.art.is_none()).count();
        assert!(bare > 0 && bare < films.len() / 4);
    }
}
