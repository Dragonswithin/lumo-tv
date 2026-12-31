// SPDX-License-Identifier: GPL-2.0-or-later
//! A page of an app over a film: what can be seen through it, and what lies above it. Also an app on
//! the layer below, which has no page here.
use super::*;
use lumo_line::web::{Frame, HEIGHT, MAGIC, Message, WIDTH};

const HOLE: u32 = 0;
/// White, half of it, with its colors multiplied as WebKit paints them.
const VEIL: u32 = 0x8080_8080;
const TEXT: u32 = 0xffee_eeee;

/// A page in which every row has these pixels first and is opaque after them.
fn app(first: [u32; 3]) -> Frame {
    let mut row = vec![0xff10_2030_u32; WIDTH];
    row[..3].copy_from_slice(&first);
    let rows = row.repeat(HEIGHT);
    let bytes: Vec<u8> = rows.iter().flat_map(|pixel| pixel.to_le_bytes()).collect();
    Frame::read(&[MAGIC, bytes.as_slice()].concat()[..]).unwrap()
}

/// The next page: this one with a small patch.
fn patched(page: &Frame, [x, y, w, h]: [u16; 4], pixel: u32) -> Frame {
    let mut data = b"LWR1".to_vec();
    for n in [x, y, w, h] {
        data.extend_from_slice(&n.to_le_bytes());
    }
    data.extend_from_slice(&pixel.to_le_bytes().repeat(usize::from(w * h)));
    match Message::following(&data[..], Some(page)).unwrap() {
        Message::Picture(frame) => frame,
        _ => panic!("expected a picture"),
    }
}

fn hub(page: &Frame, film: bool, covered: bool) -> Scene {
    Scene {
        hub: Some(Box::new(Hub {
            player: None,
            photo: None,
            covers: Vec::new(),
            web: Some(WebView::Ready(page.clone())),
            ticket: 1,
            covered,
            film,
            pending: false,
            name: "apps".into(),
            depth: 2,
            page: Default::default(),
            focus: None,
            clock: String::new(),
            art: None,
        })),
        ..Scene::default()
    }
}

#[test]
fn only_a_film_can_be_seen_through_the_page() {
    let page = app([HOLE, VEIL, TEXT]);
    let mut tv = Tv::new();
    let start = Area::new(0, 500, 3, 1);
    for _ in 0..2 {
        tv.draw(&hub(&page, false, false));
        assert_eq!(tv.part(start), [0xff00_0000, 0xff80_8080, TEXT]);
        tv.draw(&hub(&page, true, false));
        assert_eq!(tv.part(start), [HOLE, 0x80ff_ffff, TEXT]);
        // A picture of the renderer has no holes, so nobody may ask it for one.
        assert!(tv.view.graphics().is_none());
    }
    tv.draw(&hub(&page, false, false));
    assert!(tv.view.graphics().is_some());
}

#[test]
fn controls_over_a_film_cost_only_their_place() {
    let page = app([HOLE, HOLE, HOLE]);
    for covered in [false, true] {
        let mut tv = Tv::new();
        tv.draw(&hub(&page, true, covered));
        tv.changed();
        let next = patched(&page, [0, 700, 2, 30], VEIL);
        tv.draw(&hub(&next, true, covered));
        assert_eq!(tv.changed(), Area::new(0, 700, 2, 30));
        assert_eq!(
            tv.part(Area::new(0, 729, 3, 1)),
            [0x80ff_ffff, 0x80ff_ffff, HOLE]
        );
        assert_eq!(tv.part(Area::new(0, 730, 3, 1)), [HOLE; 3]);
    }
}

#[test]
fn a_notice_over_the_film_lets_it_through_as_without_an_app() {
    let page = [&MAGIC[..], &vec![0; 4 * WIDTH * HEIGHT]].concat();
    let film = hub(&Frame::read(&page[..]).unwrap(), true, false);
    let says = notice("The TV stays on.");
    let [mut tv, mut alone] = [(); 2].map(|()| Tv::new());
    alone.rest(&says);
    tv.rest(&film);
    assert!(tv.canvas.pixels().iter().all(|pixel| *pixel == HOLE));
    tv.rest(&Scene {
        notice: says.notice.clone(),
        ..film.clone()
    });
    assert!(tv.canvas.pixels() == alone.canvas.pixels());
    tv.rest(&film);
    assert!(tv.canvas.pixels().iter().all(|pixel| *pixel == HOLE));
}

#[test]
fn a_menu_lies_over_the_film_but_hides_the_page_without_one() {
    let page = app([HOLE, VEIL, TEXT]);
    let corner = Area::new(0, 0, 3, 1);
    let mut tv = Tv::new();
    tv.draw(&hub(&page, true, false));
    tv.draw(&hub(&page, true, true));
    assert_eq!(tv.part(corner), [HOLE, 0x80ff_ffff, TEXT]);
    tv.draw(&hub(&page, false, true));
    let covered = tv.part(corner);
    assert!(covered.iter().all(|pixel| pixel >> 24 == 255) && covered[2] != TEXT);
}

#[test]
fn an_app_on_the_layer_below_is_seen_beside_everything_above_it() {
    let below = |web, covered| {
        let mut scene = hub(&app([TEXT; 3]), false, covered);
        scene.hub.as_mut().unwrap().web = Some(web);
        scene
    };
    let is_clear = |tv: &Tv| tv.canvas.pixels().iter().all(|pixel| *pixel == HOLE);
    let says = notice("The TV stays on.");
    let [mut tv, mut alone] = [(); 2].map(|()| Tv::new());
    alone.rest(&says);
    tv.rest(&below(WebView::Opening, false));
    let opening = tv.canvas.pixels();
    assert!(opening.iter().all(|pixel| pixel >> 24 == 255));
    for covered in [false, true] {
        tv.rest(&below(WebView::Below, covered));
        assert!(is_clear(&tv));
        // The renderer has nothing to do for it.
        assert!(tv.view.graphics().is_none());
        tv.rest(&Scene {
            notice: says.notice.clone(),
            ..below(WebView::Below, covered)
        });
        assert!(tv.canvas.pixels() == alone.canvas.pixels());
    }
    tv.rest(&below(WebView::Below, false));
    assert!(is_clear(&tv));
}
