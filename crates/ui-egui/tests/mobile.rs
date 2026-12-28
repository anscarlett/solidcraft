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
    h.step(&json!({"drag": {"from": [from.x, from.y], "to": [from.x + by.x, from.y + by.y]}})).unwrap();
    h.frames(3);
}

#[test]
fn swipes_from_three_edges_open_their_bars_and_a_tap_closes_them() {
    let mut h = phone();
    for (bar, from, by) in [
        (Bar::Bottom, pos2(206.0, 870.0), vec2(0.0, -150.0)),
        (Bar::Left, pos2(8.0, 400.0), vec2(150.0, 0.0)),
        (Bar::Top, pos2(206.0, 8.0), vec2(0.0, 150.0)),
    ] {
        assert_eq!(h.app.mobile.open, None);
        drag(&mut h, from, by);
        assert_eq!(h.app.mobile.open, Some(bar));
        let tap = if bar == Bar::Bottom { pos2(206.0, 150.0) } else { pos2(390.0, 700.0) };
        h.step(&json!({"click": {"at": [tap.x, tap.y]}})).unwrap();
        h.frames(3);
        assert_eq!(h.app.mobile.open, None, "{bar:?} stayed open");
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
    let _h = phone();
    for key in ["undo", "redo", "search"] {
        assert!(handle_at(&format!("mobile:action:{key}")).is_some(), "{key}");
    }
    assert!(handle_at("mobile:action:home").is_none());
}
