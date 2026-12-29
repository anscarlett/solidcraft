//! The mobile interface: bars swiped in from the edges, and what stays on screen.
use egui::{pos2, vec2};
use serde_json::json;

use solidcraft_ui_egui::{
    mobile::Bar,
    scenario::{Harness, handle_at},
};

fn phone() -> Harness {
    let mut h = Harness::new();
    h.app.mobile.on = true;
    h.app.home.open = false;
    h.step(&json!({"call": "ui.resize", "params": {"width": 412, "height": 892}})).unwrap();
    h.frames(3);
    h
}

fn drag(h: &mut Harness, from: egui::Pos2, by: egui::Vec2) {
    h.step(&json!({"drag": [[from.x, from.y], [from.x + by.x, from.y + by.y]]})).unwrap();
    h.frames(3);
}

#[test]
fn swipes_from_all_four_edges_open_their_bars_and_a_tap_closes_them() {
    let mut h = phone();
    for (bar, from, by) in [
        (Bar::Bottom, pos2(206.0, 870.0), vec2(0.0, -150.0)),
        (Bar::Left, pos2(8.0, 400.0), vec2(150.0, 0.0)),
        (Bar::Top, pos2(206.0, 8.0), vec2(0.0, 150.0)),
        (Bar::Right, pos2(404.0, 400.0), vec2(-150.0, 0.0)),
    ] {
        assert_eq!(h.app.mobile.open, None);
        drag(&mut h, from, by);
        assert_eq!(h.app.mobile.open, Some(bar));
        let tap = match bar {
            Bar::Bottom => pos2(206.0, 150.0),
            Bar::Right => pos2(20.0, 700.0),
            Bar::Left | Bar::Top => pos2(390.0, 700.0),
        };
        h.step(&json!({"click": [tap.x, tap.y]})).unwrap();
        h.frames(3);
        assert_eq!(h.app.mobile.open, None, "{bar:?} stayed open");
    }
}

/// Android takes swipes that start at the very edge, so ones further in count too.
#[test]
fn a_swipe_that_starts_clear_of_androids_gestures_opens_the_bar() {
    for (bar, from, by) in [
        (Bar::Bottom, pos2(206.0, 828.0), vec2(0.0, -150.0)),
        (Bar::Top, pos2(206.0, 56.0), vec2(0.0, 150.0)),
        (Bar::Left, pos2(40.0, 400.0), vec2(150.0, 0.0)),
        (Bar::Right, pos2(372.0, 400.0), vec2(-150.0, 0.0)),
    ] {
        let mut h = phone();
        drag(&mut h, from, by);
        assert_eq!(h.app.mobile.open, Some(bar));
    }
}

#[test]
fn a_drag_from_the_middle_opens_nothing() {
    let mut h = phone();
    drag(&mut h, pos2(206.0, 446.0), vec2(0.0, -200.0));
    assert_eq!(h.app.mobile.open, None);
}

#[test]
fn only_undo_redo_and_search_stay_on_screen() {
    let mut h = phone();
    for key in ["undo", "redo", "search"] {
        assert!(handle_at(&format!("mobile:action:{key}")).is_some(), "{key}");
    }
    // They lie over the bottom strip, and must still take a tap.
    let search = handle_at("mobile:action:search").expect("search button");
    h.step(&json!({"click": [search.x, search.y]})).unwrap();
    h.frames(3);
    assert!(h.app.ui.palette_open, "search did not open");
    assert!(handle_at("mobile:action:home").is_none());
}
