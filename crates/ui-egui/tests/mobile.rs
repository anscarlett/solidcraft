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

const BARS: [(Bar, &str, egui::Vec2); 4] = [
    (Bar::Bottom, "bottom", vec2(0.0, -100.0)),
    (Bar::Left, "left", vec2(100.0, 0.0)),
    (Bar::Top, "top", vec2(0.0, 100.0)),
    (Bar::Right, "right", vec2(-100.0, 0.0)),
];

fn tab(name: &str) -> egui::Pos2 {
    handle_at(&format!("mobile:tab:{name}")).expect("tab")
}

fn close(h: &mut Harness, bar: Bar) {
    let outside = match bar {
        Bar::Bottom => pos2(206.0, 150.0),
        Bar::Right => pos2(20.0, 700.0),
        Bar::Left | Bar::Top => pos2(390.0, 700.0),
    };
    h.step(&json!({"click": [outside.x, outside.y]})).unwrap();
    h.frames(3);
    assert_eq!(h.app.mobile.open, None, "{bar:?} stayed open");
}

#[test]
fn pulling_or_tapping_a_tab_opens_its_bar() {
    let mut h = phone();
    for (bar, name, inward) in BARS {
        assert_eq!(h.app.mobile.open, None);
        let from = tab(name);
        drag(&mut h, from, inward);
        assert_eq!(h.app.mobile.open, Some(bar), "pull");
        close(&mut h, bar);
        let at = tab(name);
        h.step(&json!({"click": [at.x, at.y]})).unwrap();
        h.frames(3);
        assert_eq!(h.app.mobile.open, Some(bar), "tap");
        close(&mut h, bar);
    }
}

#[test]
fn a_tab_slides_along_its_edge_and_stays() {
    let mut h = phone();
    for (bar, name, inward) in BARS {
        let along = if inward.x == 0.0 { vec2(90.0, 0.0) } else { vec2(0.0, 90.0) };
        let from = tab(name);
        drag(&mut h, from, along);
        assert_eq!(h.app.mobile.open, None, "sliding {name} opened it");
        let now = tab(name);
        assert!((now - from - along).length() < 2.0, "{name} went from {from:?} to {now:?}");
        drag(&mut h, now, inward);
        assert_eq!(h.app.mobile.open, Some(bar));
        close(&mut h, bar);
    }
    let saved = h.app.mobile.saved_text();
    let mut again = phone();
    again.app.mobile.load(&saved);
    assert_eq!(again.app.mobile.saved_text(), saved);
    again.app.mobile.load("nonsense NaN inf");
    assert_eq!(again.app.mobile.saved_text(), saved);
}

/// Only the tabs take the finger, so the rest of each edge still turns the model.
#[test]
fn a_drag_away_from_the_tabs_opens_nothing() {
    let mut h = phone();
    for (from, by) in [(pos2(206.0, 446.0), vec2(0.0, -200.0)), (pos2(8.0, 200.0), vec2(150.0, 0.0)), (pos2(40.0, 8.0), vec2(0.0, 150.0))] {
        drag(&mut h, from, by);
        assert_eq!(h.app.mobile.open, None);
    }
}

#[test]
fn only_the_essentials_stay_on_screen() {
    let mut h = phone();
    for key in ["select", "undo", "redo", "search", "recent", "keys"] {
        assert!(handle_at(&format!("mobile:action:{key}")).is_some(), "{key}");
    }
    // They lie over the bottom strip, and must still take a tap.
    let search = handle_at("mobile:action:search").expect("search button");
    h.step(&json!({"click": [search.x, search.y]})).unwrap();
    h.frames(3);
    assert!(h.app.ui.palette_open, "search did not open");
    assert!(handle_at("mobile:action:home").is_none());
}

fn tap(h: &mut Harness, at: egui::Pos2) {
    h.step(&json!({"click": [at.x, at.y]})).unwrap();
    h.frames(3);
}

#[test]
fn select_puts_the_tool_down_and_the_drawer_brings_it_back() {
    let mut h = phone();
    h.step(&json!({"call": "sketch.create", "params": {"plane": "XY"}})).unwrap();
    h.frames(3);
    h.app.start("sketch.rectangle.two_point");
    h.app.start("sketch.circle.center");
    h.frames(3);
    assert!(h.app.tool.is_some());
    tap(&mut h, handle_at("mobile:action:select").expect("select"));
    assert!(h.app.tool.is_none(), "select left the tool running");
    tap(&mut h, handle_at("mobile:action:recent").expect("recent"));
    assert!(handle_at("mobile:action:sketch.circle.center").is_some());
    tap(&mut h, handle_at("mobile:action:sketch.rectangle.two_point").expect("rectangle"));
    assert_eq!(h.app.tool.as_ref().map(|t| t.cmd.as_str()), Some("sketch.rectangle.two_point"));
    assert!(h.app.mobile.saved_text().ends_with("sketch.rectangle.two_point sketch.circle.center"));
}

/// Constraints need two picks, and a phone has no Shift key.
#[test]
fn taps_add_to_the_selection_and_a_tap_on_nothing_clears_it() {
    let mut h = phone();
    h.step(&json!({"call": "sketch.create", "params": {"plane": "XY"}})).unwrap();
    h.step(&json!({"call": "sketch.line", "params": {"points": [[-10.0, 10.0], [10.0, 10.0]]}})).unwrap();
    h.step(&json!({"call": "sketch.line", "params": {"points": [[-10.0, -10.0], [10.0, -10.0]]}})).unwrap();
    h.step(&json!({"call": "view.fit"})).unwrap();
    h.frames(30);
    for y in [10.0, -10.0] {
        h.step(&json!({"click": {"sketch": [4.0, y]}})).unwrap();
        h.frames(30);
    }
    assert_eq!(h.app.session.selection.len(), 2);
    tap(&mut h, pos2(206.0, 150.0));
    assert!(h.app.session.selection.is_empty());
}

#[test]
fn the_key_row_latches_shift_and_deletes_the_selection() {
    let mut h = phone();
    h.step(&json!({"call": "sketch.create", "params": {"plane": "XY"}})).unwrap();
    h.step(&json!({"call": "sketch.line", "params": {"points": [[-10.0, 10.0], [10.0, 10.0]]}})).unwrap();
    h.step(&json!({"call": "view.fit"})).unwrap();
    h.frames(30);
    tap(&mut h, handle_at("mobile:action:keys").expect("keys"));
    tap(&mut h, handle_at("mobile:action:shift").expect("shift"));
    assert!(h.ctx.input(|i| i.modifiers.shift), "shift did not latch");
    tap(&mut h, handle_at("mobile:action:shift").expect("shift"));
    assert!(!h.ctx.input(|i| i.modifiers.shift), "shift stayed down");
    h.step(&json!({"click": {"sketch": [4.0, 10.0]}})).unwrap();
    h.frames(30);
    assert_eq!(h.app.session.selection.len(), 1);
    tap(&mut h, handle_at("mobile:action:delete").expect("delete"));
    h.frames(10);
    assert!(h.app.session.selection.is_empty(), "delete left it selected");
}

#[test]
fn a_tapped_value_field_types_on_the_number_pad() {
    let pad_key = |label: &str| {
        let suffix = format!(":{label}");
        solidcraft_ui_registry::handles("dialog:button:").into_iter().find(|(key, _)| key.ends_with(&suffix)).map(|(_, at)| at)
    };
    let mut h = phone();
    h.step(&json!({"call": "sketch.create", "params": {"plane": "XY"}})).unwrap();
    h.step(&json!({"call": "sketch.rectangle.two_point", "params": {"p0": [0, 0], "p1": [50, 30]}})).unwrap();
    h.step(&json!({"call": "sketch.finish"})).unwrap();
    h.step(&json!({"call": "view.fit"})).unwrap();
    h.frames(10);
    h.app.start("solid.extrude");
    h.frames(8);
    tap(&mut h, handle_at("dialog:Distance").expect("Distance"));
    assert!(handle_at("mobile:pad:next").is_some(), "no Next under the pad");
    for label in ["Clear", "1", "2"] {
        tap(&mut h, pad_key(label).unwrap_or_else(|| panic!("the pad's {label} key")));
    }
    let typed = h.app.dialog.as_ref().is_some_and(|d| format!("{:?}", d.kind).contains("\"12\""));
    assert!(typed, "the pad did not type");
}
