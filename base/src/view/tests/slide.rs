// SPDX-License-Identifier: GPL-2.0-or-later
//! Compare a clipped, straight-alpha texture with the ordinary Settings canvas.
use super::pages::{alone, at, page, scene};
use super::*;
use crate::view::sheet::PANEL;

fn check(tv: &mut Tv) -> (Arc<Overlay>, i32) {
    let (texture, x, y) = tv.view.menu_slide().expect("moving panel");
    let (w, h) = (PANEL.width as usize, PANEL.height as usize);
    assert_eq!(texture.area, (0, 0, w, h));
    assert_eq!(texture.pixels.len(), w * h);
    assert_eq!(y, PANEL.y);
    let mut layer = Canvas::new();
    layer.paint(Area::new(x, y, PANEL.width, PANEL.height), |i, j| {
        texture.pixels[(j - y) as usize * w + (i - x) as usize]
    });
    assert!(layer.pixels() == tv.canvas.pixels(), "at ({x}, {y})");
    (texture, x)
}

#[test]
fn the_first_clipped_picture_contains_the_whole_panel_through_reversals() {
    let mut tv = Tv::new();
    let page = page(12, 1);
    let open = scene(page.clone());
    let closed = Scene::default();
    assert!(!tv.view.menu_visible() && tv.view.menu_slide().is_none());
    tv.draw(&open);
    let (first, mut x) = check(&mut tv);
    assert!(x < 0 && x + PANEL.width > 0);
    let mut whole = Canvas::sized(PANEL);
    let menu = menu::Menu::new(&page, tv.now);
    whole.moved(-PANEL.x, -PANEL.y, |c| menu.draw(c));
    assert!(first.pixels == whole.pixels());
    for (ms, entering) in [
        (18, true),
        (32, true),
        (15, false),
        (16, false),
        (20, true),
        (45, true),
    ] {
        tv.now += Duration::from_millis(ms);
        tv.draw(if entering { &open } else { &closed });
        assert!(tv.view.menu_visible());
        let (texture, next) = check(&mut tv);
        assert!(Arc::ptr_eq(&first, &texture));
        assert!(if entering { next > x } else { next < x });
        x = next;
    }
    tv.now += part::FADE;
    tv.draw(&open);
    assert!(tv.view.menu_visible() && tv.view.menu_slide().is_none());
    tv.now += PICTURE;
    tv.draw(&open);
    tv.now += PICTURE;
    tv.draw(&closed);
    let (leaving, _) = check(&mut tv);
    assert!(!Arc::ptr_eq(&first, &leaving));
    assert!(first.pixels == leaving.pixels);
    // It is fastest at the end, but its way ends behind the edge.
    tv.now += Duration::from_millis(155);
    tv.draw(&closed);
    assert!(tv.is_clear() && tv.view.menu_visible() && tv.view.menu_slide().is_none());
    tv.now += part::FADE;
    tv.draw(&closed);
    assert!(!tv.view.menu_visible() && tv.view.menu_slide().is_none());
}

#[test]
fn replacing_a_print_cannot_reuse_pixels_from_its_spare_canvas() {
    let mut tv = Tv::new();
    tv.draw(&scene(page(10, 0)));
    let (old, _) = check(&mut tv);
    let changed = scene(at("3:55 PM", page(10, 0)));
    tv.now += PICTURE;
    tv.draw(&changed);
    let (new, _) = check(&mut tv);
    assert!(!Arc::ptr_eq(&old, &new));
    assert!(old.pixels != new.pixels);
    tv.now += PICTURE * 4;
    tv.draw(&changed);
    assert!(Arc::ptr_eq(&check(&mut tv).0, &new));
}

#[test]
fn the_panel_can_never_replace_another_part_or_hub() {
    let open = scene(page(5, 2));
    for other in full() {
        let mut tv = Tv::new();
        tv.draw(&other);
        tv.now += part::FADE;
        tv.draw(&other);
        tv.now += PICTURE;
        tv.draw(&open);
        assert!(
            tv.view.menu_visible() && tv.view.menu_slide().is_none(),
            "{other:?}"
        );
    }

    // Keep an ordinary view which never prepares a texture. Its schedule
    // and canvas must agree through each handoff, including overlaps.
    let mut ordinary = Tv::new();
    let mut draw = |tv: &mut Tv, scene: &Scene| {
        ordinary.now = tv.now;
        ordinary.keyboard.clone_from(&tv.keyboard);
        assert_eq!(tv.draw(scene), ordinary.draw(scene));
        assert!(tv.canvas.pixels() == ordinary.canvas.pixels());
    };
    let mut tv = Tv::new();
    draw(&mut tv, &open);
    let (first, _) = check(&mut tv);
    let mut covered = open.clone();
    covered.hub = Some(Box::new(Hub {
        player: None,
        photo: None,
        covers: Vec::new(),
        web: None,
        ticket: 1,
        covered: true,
        film: false,
        pending: false,
        name: "tools".into(),
        depth: 1,
        page: Default::default(),
        focus: None,
        clock: String::new(),
        source: String::new(),
        signal: None,
        art: None,
    }));
    tv.now += PICTURE;
    draw(&mut tv, &covered);
    assert!(tv.view.menu_slide().is_none());
    tv.now += PICTURE;
    draw(&mut tv, &open);
    assert!(Arc::ptr_eq(&first, &check(&mut tv).0));
    tv.now += PICTURE;
    tv.keyboard = Some(boards::password(2));
    draw(&mut tv, &open);
    // It has gone with the last picture.
    assert!(!tv.view.menu_visible() && tv.view.menu_slide().is_none());

    for other in [
        Scene {
            terms: true,
            ..open
        },
        scene(alone(page(5, 2))),
    ] {
        let mut tv = Tv::new();
        tv.draw(&other);
        assert!(tv.view.menu_visible() && tv.view.menu_slide().is_none());
    }
}
