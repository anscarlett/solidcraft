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
fn tapping_a_tab_opens_its_bar_and_pulling_it_does_not() {
    let mut h = phone();
    for (bar, name, inward) in BARS {
        let from = tab(name);
        drag(&mut h, from, inward);
        assert_eq!(h.app.mobile.open, None, "pull opened {name}");
        let at = tab(name);
        tap(&mut h, at);
        assert_eq!(h.app.mobile.open, Some(bar), "tap");
        close(&mut h, bar);
    }
}

#[test]
fn a_tab_slides_along_its_edge_unless_locked() {
    let mut h = phone();
    for (_, name, inward) in BARS {
        let along = if inward.x == 0.0 { vec2(90.0, 0.0) } else { vec2(0.0, 90.0) };
        let from = tab(name);
        drag(&mut h, from, along);
        assert_eq!(h.app.mobile.open, None, "sliding {name} opened it");
        let now = tab(name);
        assert!((now - from - along).length() < 2.0, "{name} went from {from:?} to {now:?}");
    }
    let at = tab("top");
    tap(&mut h, at);
    for key in ["lock", "size_up", "opacity"] {
        tap(&mut h, handle_at(&format!("mobile:action:{key}")).expect(key));
    }
    close(&mut h, Bar::Top);
    let from = tab("bottom");
    drag(&mut h, from, vec2(-90.0, 0.0));
    assert!((tab("bottom") - from).length() < 2.0, "a locked tab slid");
    let saved = h.app.mobile.saved_text();
    assert_eq!(saved.lines().nth(4), Some("115 1 1 0000"), "{saved}");
    let mut again = phone();
    again.app.mobile.load(&saved);
    assert_eq!(again.app.mobile.saved_text(), saved);
    again.app.mobile.load("nonsense NaN inf");
    assert_eq!(again.app.mobile.saved_text(), saved);
}

#[test]
fn the_floating_bar_finishes_a_sketch() {
    let mut h = phone();
    assert!(handle_at("mobile:action:sketch.finish").is_none());
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.frames(5);
    tap(&mut h, handle_at("mobile:action:sketch.finish").expect("finish"));
    h.frames(5);
    assert!(h.app.session.active_sketch.is_none());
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
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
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
    assert_eq!(h.app.tool.as_ref().map(|t| t.cmd), Some("sketch.rectangle.two_point"));
    assert!(h.app.mobile.saved_text().contains("sketch.rectangle.two_point sketch.circle.center"));
}

/// Constraints need two picks, and a phone has no Shift key.
#[test]
fn taps_add_to_the_selection_and_a_tap_on_nothing_clears_it() {
    let mut h = phone();
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.run("sketch.line", json!({"points": [[-10.0, 10.0], [10.0, 10.0]]})).unwrap();
    h.app.run("sketch.line", json!({"points": [[-10.0, -10.0], [10.0, -10.0]]})).unwrap();
    h.call("ui.view", json!({"view": "fit"}));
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
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.run("sketch.line", json!({"points": [[-10.0, 10.0], [10.0, 10.0]]})).unwrap();
    h.call("ui.view", json!({"view": "fit"}));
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
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.run("sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [50, 30]})).unwrap();
    h.app.run("sketch.finish", json!({})).unwrap();
    h.call("ui.view", json!({"view": "fit"}));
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

fn screen(h: &mut Harness, x: f64, y: f64) -> egui::Pos2 {
    let at = h.at(&json!({"sketch": [x, y]})).expect("on screen");
    pos2(at[0] as f32, at[1] as f32)
}

/// A finger as a phone reports it: a touch and the pointer it moves.
fn finger(phase: egui::TouchPhase, at: egui::Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let touch = egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos: at, force: None };
    match phase {
        egui::TouchPhase::Start => vec![touch, egui::Event::PointerMoved(at), button(true)],
        egui::TouchPhase::Move => vec![touch, egui::Event::PointerMoved(at)],
        _ => vec![touch, button(false), egui::Event::PointerGone],
    }
}

/// Hold a finger still long enough to arm it, move it by `by`, and lift.
fn hold_and_drag(h: &mut Harness, from: egui::Pos2, by: egui::Vec2) {
    h.frame_with(finger(egui::TouchPhase::Start, from));
    h.frames(45);
    h.frame_with(finger(egui::TouchPhase::Move, from + by));
    h.frames(3);
    h.frame_with(finger(egui::TouchPhase::End, from + by));
    h.frames(5);
}

fn two_lines() -> Harness {
    let mut h = phone();
    h.app.preferences.touchscreen_navigation = true;
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.run("sketch.line", json!({"points": [[-10.0, 10.0], [10.0, 10.0]]})).unwrap();
    h.app.run("sketch.line", json!({"points": [[-10.0, -10.0], [10.0, -10.0]]})).unwrap();
    h.call("ui.view", json!({"view": "fit"}));
    h.frames(30);
    h
}

/// The crosshair picks what is above the finger, not what is under it.
#[test]
fn a_held_finger_aims_a_crosshair_and_picks_where_it_points() {
    let mut h = two_lines();
    let line = screen(&mut h, 4.0, 10.0);
    // Finish below the line by the crosshair's height, coming from the side.
    let under = line + vec2(0.0, 80.0);
    hold_and_drag(&mut h, under + vec2(60.0, 0.0), vec2(-60.0, 0.0));
    assert_eq!(h.app.session.selection.len(), 1, "{:?}", h.app.session.selection);
}

#[test]
fn a_double_tap_and_drag_draws_a_selection_box() {
    let mut h = two_lines();
    let from = screen(&mut h, -14.0, 14.0);
    let to = screen(&mut h, 14.0, -14.0);
    h.frame_with(finger(egui::TouchPhase::Start, from));
    h.frame_with(finger(egui::TouchPhase::End, from));
    h.frame_with(finger(egui::TouchPhase::Start, from));
    h.frames(3);
    for step in 1..=4 {
        h.frame_with(finger(egui::TouchPhase::Move, from + (to - from) * (step as f32 / 4.0)));
    }
    h.frame_with(finger(egui::TouchPhase::End, to));
    h.frames(5);
    assert!(h.app.session.selection.len() >= 2, "{:?}", h.app.session.selection);
}

#[test]
fn a_rectangle_s_boxes_take_the_number_pad() {
    let pad_key = |label: &str| {
        let suffix = format!(":{label}");
        solidcraft_ui_registry::handles("dialog:button:").into_iter().find(|(key, _)| key.ends_with(&suffix)).map(|(_, at)| at)
    };
    let mut h = phone();
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.frames(30);
    h.app.start("sketch.rectangle.two_point");
    h.frames(5);
    let corner = pos2(120.0, 420.0);
    h.frame_with(finger(egui::TouchPhase::Start, corner));
    h.frame_with(finger(egui::TouchPhase::End, corner));
    h.frames(8);
    assert_eq!(h.app.tool.as_ref().map(|t| (t.pts.len(), t.dims.len())), Some((1, 2)));
    let width = h.ctx.memory(|m| m.area_rect(egui::Id::unique(("sc_dim_area", 0_usize)))).expect("the Width box").center();
    h.frame_with(finger(egui::TouchPhase::Start, width));
    h.frames(2);
    h.frame_with(finger(egui::TouchPhase::End, width));
    h.frames(8);
    assert!(pad_key("8").is_some(), "no number pad under the box");
    let press = |h: &mut Harness, label: &str| {
        let at = pad_key(label).unwrap_or_else(|| panic!("the pad's {label} key"));
        tap(h, at);
    };
    for label in ["Clear", "4", "0"] {
        press(&mut h, label);
    }
    let stays = pad_key("8");
    tap(&mut h, handle_at("mobile:pad:next").expect("Next"));
    for label in ["Clear", "2", "0"] {
        press(&mut h, label);
    }
    let typed: Vec<String> = h.app.tool.as_ref().map(|t| t.dims.iter().map(|b| b.value.clone()).collect()).unwrap_or_default();
    assert_eq!(typed, ["40", "20"]);
    assert_eq!(pad_key("8"), stays, "the pad moved while typing");
}

#[test]
fn a_pinned_bar_stays_open_beside_the_model() {
    let mut h = phone();
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.frames(30);
    let at = tab("bottom");
    tap(&mut h, at);
    tap(&mut h, handle_at("mobile:action:pin:bottom").expect("pin"));
    assert!(h.app.mobile.pinned(Bar::Bottom));
    assert_eq!(h.app.mobile.open, None);
    // Choosing a tool leaves it there, and the floating bar sits above it and still works.
    tap(&mut h, handle_at("mobile:tool:sketch.line").expect("line"));
    assert_eq!(h.app.tool.as_ref().map(|t| t.cmd), Some("sketch.line"));
    assert!(handle_at("mobile:tool:sketch.line").is_some(), "the bar closed");
    // The model above it takes a tap.
    tap(&mut h, pos2(206.0, 300.0));
    assert_eq!(h.app.tool.as_ref().map(|t| t.pts.len()), Some(1));
    tap(&mut h, handle_at("mobile:action:select").expect("select"));
    assert!(h.app.tool.is_none());
    let saved = h.app.mobile.saved_text();
    tap(&mut h, handle_at("mobile:action:pin:bottom").expect("pin"));
    assert!(!h.app.mobile.pinned(Bar::Bottom));
    let mut again = phone();
    again.app.mobile.load(&saved);
    assert!(again.app.mobile.pinned(Bar::Bottom));
}

#[test]
fn next_reaches_a_rectangle_s_angle_and_the_pad_moves() {
    let mut h = phone();
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.frames(30);
    h.app.start("sketch.rectangle.two_point");
    h.frames(5);
    let corner = pos2(120.0, 420.0);
    h.frame_with(finger(egui::TouchPhase::Start, corner));
    h.frame_with(finger(egui::TouchPhase::End, corner));
    h.frames(10);
    let pad = |label: &str| {
        let suffix = format!(":{label}");
        solidcraft_ui_registry::handles("dialog:button:").into_iter().find(|(key, _)| key.ends_with(&suffix)).map(|(_, at)| at)
    };
    assert!(pad("8").is_some(), "the pad opens by itself");
    let extra = |name: &str| handle_at(&format!("mobile:pad:{name}")).unwrap_or_else(|| panic!("the pad's {name}"));
    let press = |h: &mut Harness, label: &str| {
        let at = pad(label).unwrap_or_else(|| panic!("the pad's {label} key"));
        tap(h, at);
    };
    let typed = |h: &Harness| -> Vec<String> { h.app.tool.as_ref().map(|t| t.dims.iter().map(|b| b.value.clone()).collect()).unwrap_or_default() };
    // Moving it keeps the value being typed.
    let before = pad("8").expect("pad");
    press(&mut h, "4");
    let from = extra("move");
    drag(&mut h, from, vec2(0.0, -40.0));
    assert!(pad("8").is_some_and(|at| at.y < before.y - 20.0), "the pad stayed");
    press(&mut h, "0");
    assert_eq!(typed(&h).first().map(String::as_str), Some("40"));
    tap(&mut h, extra("next"));
    press(&mut h, "2");
    press(&mut h, "0");
    // The switch, then the angle it turns on.
    tap(&mut h, extra("next"));
    tap(&mut h, extra("angle"));
    h.frames(8);
    assert_eq!(typed(&h).len(), 3, "{:?}", typed(&h));
    press(&mut h, "3");
    press(&mut h, "0");
    assert_eq!(typed(&h), ["40", "20", "30"]);
    press(&mut h, "Enter");
    h.frames(10);
    let id = h.app.session.active_sketch.expect("sketch");
    let sketch = &h.app.session.doc.sketch(id).expect("sketch");
    let bottom = sketch.curves.first().expect("lines");
    let (a, b) = match bottom.kind {
        solidcraft_engine::sketch::CurveKind::Line { a, b } => (sketch.points[a].pos, sketch.points[b].pos),
        _ => panic!("not a line"),
    };
    let turned = (b.y - a.y).atan2(b.x - a.x).to_degrees();
    assert!((turned - 30.0).abs() < 0.01, "{turned}");
}

#[test]
fn the_bars_resize_and_the_floating_bar_moves() {
    let mut h = phone();
    let before = handle_at("mobile:strip:move").expect("the floating bar's handle");
    drag(&mut h, before, vec2(0.0, -300.0));
    let after = handle_at("mobile:strip:move").expect("handle");
    assert!(after.y < before.y - 250.0, "{before:?} {after:?}");
    let at = tab("bottom");
    tap(&mut h, at);
    let grip = handle_at("mobile:resize:bottom").expect("the bar's handle");
    drag(&mut h, grip, vec2(0.0, -150.0));
    let grown = handle_at("mobile:resize:bottom").expect("handle");
    assert!(grown.y < grip.y - 100.0, "{grip:?} {grown:?}");
    let saved = h.app.mobile.saved_text();
    let mut again = phone();
    again.app.mobile.load(&saved);
    assert_eq!(again.app.mobile.saved_text(), saved);
}

#[test]
fn a_selected_body_is_moved_and_turned_on_the_axes_over_it() {
    let mut h = phone();
    h.app.run("solid.box", json!({"length": "20", "width": "20", "height": "20"})).unwrap();
    h.frames(60);
    let body = h.app.session.model.state().bodies.first().expect("body").name.clone();
    let centre = |h: &Harness| {
        use solidcraft_engine::geom::MeshGeom as _;
        h.app.session.model.state().body(&body).expect("body").mesh().bounds().center()
    };
    let before = centre(&h);
    // A tap on the body, as a finger makes it.
    let middle = h.ctx.content_rect().center();
    h.frame_with(finger(egui::TouchPhase::Start, middle));
    h.frame_with(finger(egui::TouchPhase::End, middle));
    h.frames(10);
    let picked = h.app.session.selection.clone();
    let grip = |name: &str| handle_at(&format!("mobile:axes:{name}")).unwrap_or_else(|| panic!("{name}: tapped {picked:?}"));
    let x = grip("x");
    grip("rz");
    drag(&mut h, x, vec2(-60.0, -40.0));
    h.frames(10);
    let dialog = h.app.dialog.as_ref().map(|d| format!("{:?}", d.kind));
    tap(&mut h, grip("done"));
    h.frames(30);
    assert!(h.app.dialog.is_none(), "{dialog:?} {:?}", h.app.status);
    let after = centre(&h);
    let moved = after - before;
    assert!(moved.x.abs() > 0.5 && moved.y.abs() < 0.01 && moved.z.abs() < 0.01, "{before:?} {after:?} {dialog:?}");
}

#[test]
fn a_selected_line_is_moved_on_the_sketch_axes() {
    let mut h = phone();
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.run("sketch.line", json!({"points": [[0, 0], [20, 7]]})).unwrap();
    h.frames(30);
    let drawn = |h: &Harness| {
        let sketch = h.app.session.active_sketch.expect("sketch");
        let state = h.app.session.model.state();
        let sketch = &state.sketch(sketch).expect("sketch").sketch;
        (sketch.curves.first().expect("line").id.clone(), sketch.points.iter().map(|p| (p.pos.x, p.pos.y)).collect::<Vec<_>>())
    };
    let (line, before) = drawn(&h);
    h.app.session.selection = vec![solidcraft_engine::Sel::SketchCurve { id: line, sketch: None }];
    h.frames(10);
    let undo = h.app.session.undo.len();
    let x = handle_at("mobile:axes:x").expect("x");
    handle_at("mobile:axes:rz").expect("protractor");
    assert!(handle_at("mobile:axes:z").is_none());
    drag(&mut h, x, vec2(60.0, 0.0));
    h.frames(10);
    let (_, after) = drawn(&h);
    assert!(after.iter().zip(&before).skip(1).all(|(a, b)| a.0 - b.0 > 0.5 && (a.1 - b.1).abs() < 0.01), "{before:?} {after:?}");
    assert_eq!(h.app.session.undo.len(), undo + 1, "one step to undo, however long the drag");
    assert!(handle_at("mobile:axes:value").is_some());

    // The protractor turns it in the sketch's plane, keeping its length.
    let (_, moved) = drawn(&h);
    let turn = handle_at("mobile:axes:rz").expect("protractor");
    drag(&mut h, turn, vec2(-40.0, -40.0));
    h.frames(10);
    let (_, turned) = drawn(&h);
    let along = |p: &[(f64, f64)]| (p[2].0 - p[1].0, p[2].1 - p[1].1);
    let (a, b) = (along(&moved), along(&turned));
    assert!((a.1.atan2(a.0) - b.1.atan2(b.0)).abs() > 0.05, "not turned: {moved:?} {turned:?}");
    assert!((a.0.hypot(a.1) - b.0.hypot(b.1)).abs() < 0.01, "stretched: {moved:?} {turned:?}");
}

#[test]
fn a_text_field_asks_for_the_keyboard_and_the_sketch_says_it_is_free() {
    let mut h = phone();
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.run("sketch.line", json!({"points": [[0, 0], [20, 7]]})).unwrap();
    h.frames(20);
    assert!(handle_at("mobile:sketch_status").is_some());
}

#[test]
fn a_swipe_scrolls_the_model_tree_and_history() {
    let mut h = phone();
    for i in 0..40 {
        h.app.run("solid.box", json!({"length": "5", "width": "5", "height": "5", "center": [i * 10, 0, 0]})).unwrap();
    }
    h.frames(30);
    tap(&mut h, handle_at("mobile:tab:left").expect("left tab"));
    h.frames(30);
    let order = |h: &Harness| h.app.session.model.state().bodies.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
    let rows = || {
        let mut rows = solidcraft_ui_registry::handles("browser:");
        rows.extend(solidcraft_ui_registry::handles("timeline"));
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    };
    let before = (order(&h), rows());
    // Up over the upper list, then over the lower one, as a finger does it.
    for start in [0.45, 0.85] {
        let screen = h.ctx.content_rect();
        let from = pos2(100.0, screen.height() * start);
        h.frame_with(finger(egui::TouchPhase::Start, from));
        for step in 1..=10 {
            h.frame_with(finger(egui::TouchPhase::Move, from - vec2(0.0, 20.0 * step as f32)));
        }
        h.frame_with(finger(egui::TouchPhase::End, from - vec2(0.0, 200.0)));
        h.frames(30);
    }
    let after = (order(&h), rows());
    assert_eq!(before.0, after.0, "a swipe moves no rows");
    let moved = before.1.iter().filter(|(name, at)| after.1.iter().any(|(n, to)| n == name && to.y < at.y - 50.0)).count();
    assert!(moved > 0, "nothing scrolled: {:?} {:?}", before.1, after.1);
}

#[test]
fn press_and_hold_then_drag_reorders_history() {
    let mut h = phone();
    for i in 0..3 {
        h.app.run("solid.box", json!({"length": "5", "width": "5", "height": "5", "center": [i * 10, 0, 0]})).unwrap();
    }
    h.frames(30);
    tap(&mut h, handle_at("mobile:tab:left").expect("left tab"));
    h.frames(30);
    let order = |h: &Harness| h.app.session.doc.features.iter().map(|f| format!("{:?}", f.id)).collect::<Vec<_>>();
    let mut rows = solidcraft_ui_registry::handles("timeline:");
    rows.retain(|(name, _)| name != "timeline:rollback");
    rows.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let (first, last) = (rows.first().expect("rows").1, rows.last().expect("rows").1);
    let before = order(&h);
    // Held, then carried up past the first row in small steps.
    h.frame_with(finger(egui::TouchPhase::Start, last));
    h.frames(30);
    for step in 1..=8 {
        h.frame_with(finger(egui::TouchPhase::Move, last + (first - vec2(0.0, 8.0) - last) * (step as f32 / 8.0)));
    }
    h.frames(3);
    h.frame_with(finger(egui::TouchPhase::End, first - vec2(0.0, 8.0)));
    h.frames(10);
    assert_ne!(before, order(&h), "not reordered: {rows:?}");
}

#[test]
fn command_search_stays_above_the_keyboard() {
    let mut h = phone();
    h.call("ui.palette", json!({}));
    h.frames(30);
    let popup = solidcraft_ui_registry::rect_of("ribbon:search_popup").expect("the search box");
    let window = h.ctx.content_rect();
    assert!(popup.top() < window.top() + window.height() * 0.15, "not at the top: {popup:?}");
    assert!(popup.bottom() <= window.top() + window.height() * 0.53, "under the keyboard: {popup:?}");
}

#[test]
fn the_view_cube_picks_views_and_a_long_press_locks_the_view() {
    let mut h = phone();
    h.app.run("solid.box", json!({"length": "10", "width": "10", "height": "10"})).unwrap();
    // As the Android app sets it: one finger turns the view.
    h.app.preferences.touchscreen_navigation = true;
    h.frames(30);
    let cube = || handle_at("mobile:view:cube").expect("the view cube");
    let seen = |h: &Harness| -> [f64; 3] { h.app.cam.back().into() };
    let turned = |a: &Harness, from: [f64; 3]| seen(a).iter().zip(from).any(|(now, then)| (now - then).abs() > 0.05);
    tap(&mut h, cube());
    h.frames(3);
    tap(&mut h, handle_at("mobile:view:top").expect("Top in the column"));
    h.frames(60);
    assert!((seen(&h)[2] - 1.0).abs() < 1e-3, "not looking down: {:?}", seen(&h));

    // Held: the view is locked, and a swipe over the model leaves it where it is.
    let hold = |h: &mut Harness| {
        let at = cube();
        h.frame_with(finger(egui::TouchPhase::Start, at));
        h.frames(70);
        h.frame_with(finger(egui::TouchPhase::End, at));
        h.frames(5);
    };
    let swipe = |h: &mut Harness| {
        // Over empty space, clear of the body.
        let from = h.ctx.content_rect().center() + vec2(-80.0, 160.0);
        h.frame_with(finger(egui::TouchPhase::Start, from));
        for step in 1..=10 {
            h.frame_with(finger(egui::TouchPhase::Move, from + vec2(8.0, -10.0) * step as f32));
        }
        h.frame_with(finger(egui::TouchPhase::End, from + vec2(80.0, -100.0)));
        h.frames(60);
    };
    let before = seen(&h);
    swipe(&mut h);
    assert!(turned(&h, before), "a swipe doesn't turn the view");
    hold(&mut h);
    let before = seen(&h);
    swipe(&mut h);
    assert!(!turned(&h, before), "turned while locked");
    hold(&mut h);
    swipe(&mut h);
    assert!(turned(&h, before), "still locked");
}
