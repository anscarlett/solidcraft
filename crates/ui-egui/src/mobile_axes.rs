//! Axes and protractors over the selection on a phone: drag an axis to move along it, drag a
//! protractor to turn in its plane, or type the figure into the box either brings up.

use cad_values::Vec3;
use egui::{Color32, Id, Pos2, Sense, Shape, Stroke, pos2, vec2};
use serde_json::json;
use solidcraft_engine::Sel;
use solidcraft_engine::geom::prelude::*;
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::ui_kit;
use crate::viewport::Proj;

/// Lengths on the screen, in points.
const AXIS: f32 = 92.0;
const PROTRACTOR: f32 = 58.0;
const GRIP: f32 = 44.0;

/// The move in hand: three distances (mm) and three turns (degrees).
#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    /// What the values are about: the selection they started on.
    picked: Vec<Sel>,
    /// The selection's middle before the move.
    origin: Option<[f64; 3]>,
    /// As dragged, before rounding.
    raw: [f64; 6],
    values: [f64; 6],
    /// The axis (0..3) or protractor (3..6) last taken hold of: the one the box shows.
    active: Option<usize>,
    /// The design's revision after this move was last made in a sketch: while it stands, a
    /// changed value replaces that move and doesn't add to it.
    made: Option<u64>,
}

/// What is to be moved.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Sketch(u64),
    Model,
}

/// The directions the axes and protractors are laid on, and where their middle is now.
struct Frame {
    center: Vec3,
    dirs: [Vec3; 3],
}

fn add(a: Vec3, b: Vec3, k: f64) -> Vec3 {
    Vec3::new(a.x + b.x * k, a.y + b.y * k, a.z + b.z * k)
}

fn target(app: &SolveApp) -> Option<Target> {
    if app.tool.is_some() {
        return None;
    }
    if let Some(sketch) = app.session.active_sketch {
        let drawn = app.session.selection.iter().any(|s| matches!(s, Sel::SketchCurve { .. } | Sel::SketchPoint { .. }));
        return (app.dialog.is_none() && (drawn || app.mobile.axes.made.is_some())).then_some(Target::Sketch(sketch));
    }
    let movable = |s: &Sel| matches!(s, Sel::Body { .. } | Sel::Face { .. } | Sel::Edge { .. } | Sel::Vertex { .. } | Sel::Occurrence { .. });
    match app.dialog.as_ref().map(|d| &d.kind) {
        Some(Kind::Move { .. }) => Some(Target::Model),
        Some(_) => None,
        None => app.session.selection.iter().any(movable).then_some(Target::Model),
    }
}

/// The ids of what a sketch selection moves, and the middle of its points in the sketch.
fn picked_in_sketch(app: &SolveApp, sketch: u64, picked: &[Sel]) -> Option<(Vec<String>, [f64; 2])> {
    let state = app.session.model.state();
    let drawn = &state.sketch(sketch)?.sketch;
    let mut ids = Vec::new();
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut take = |x: f64, y: f64| {
        low = [low[0].min(x), low[1].min(y)];
        high = [high[0].max(x), high[1].max(y)];
    };
    for s in picked {
        match s {
            Sel::SketchPoint { id } => {
                if let Some(p) = drawn.points.iter().find(|p| p.id == *id) {
                    take(p.pos.x, p.pos.y);
                    ids.push(id.clone());
                }
            }
            Sel::SketchCurve { id, .. } => {
                if let Some(curve) = drawn.curves.iter().find(|c| c.id == *id) {
                    for (_, p) in drawn.points.iter().enumerate().filter(|(i, _)| curve.kind.uses(*i)) {
                        take(p.pos.x, p.pos.y);
                    }
                    ids.push(id.clone());
                }
            }
            _ => {}
        }
    }
    (!ids.is_empty() && low[0].is_finite()).then(|| (ids, [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0]))
}

/// The sketch's X, Y and normal directions, and a point of its plane in the world.
fn in_world(app: &SolveApp, sketch: u64, at: [f64; 2]) -> Option<(Vec3, [Vec3; 3])> {
    let plane = app.session.model.state().sketch(sketch)?.plane;
    let zero = plane.to_world(cad_values::Vec2::new(0.0, 0.0));
    let x = add(plane.to_world(cad_values::Vec2::new(1.0, 0.0)), zero, -1.0);
    let y = add(plane.to_world(cad_values::Vec2::new(0.0, 1.0)), zero, -1.0);
    let n = Vec3::new(x.y * y.z - x.z * y.y, x.z * y.x - x.x * y.z, x.x * y.y - x.y * y.x);
    Some((plane.to_world(cad_values::Vec2::new(at[0], at[1])), [x, y, n]))
}

fn frame(app: &SolveApp, target: Target) -> Option<Frame> {
    let state = &app.mobile.axes;
    let [tx, ty, tz, ..] = state.values;
    let (start, dirs) = match target {
        Target::Sketch(sketch) => {
            let middle = match state.origin {
                Some([x, y, _]) => [x, y],
                None => picked_in_sketch(app, sketch, &app.session.selection)?.1,
            };
            in_world(app, sketch, middle)?
        }
        Target::Model => {
            let start = match state.origin {
                Some([x, y, z]) => Vec3::new(x, y, z),
                None => crate::viewport::selection_bounds(app)?.center(),
            };
            (start, [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)])
        }
    };
    let [x, y, z] = dirs;
    Some(Frame { center: add(add(add(start, x, tx), y, ty), z, tz), dirs })
}

/// Millimetres that `points` on the screen cover at `at`.
fn reach(proj: &Proj, at: Vec3, points: f32) -> Option<f64> {
    Some(crate::gizmo::mm_per_px(proj, at)? * f64::from(points))
}

/// The two directions of protractor `k` (turning about axis `k`), right-handed.
fn arms(dirs: &[Vec3; 3], k: usize) -> (Vec3, Vec3) {
    let [x, y, z] = *dirs;
    match k {
        0 => (y, z),
        1 => (z, x),
        _ => (x, y),
    }
}

/// A point of protractor `k` at `turn` radians from its first arm, `r` out from the middle.
fn on_arc(frame: &Frame, k: usize, turn: f64, r: f64) -> Vec3 {
    let (a, b) = arms(&frame.dirs, k);
    add(add(frame.center, a, r * turn.cos()), b, r * turn.sin())
}

pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(target) = target(app) else {
        app.mobile.axes = State::default();
        return;
    };
    // Another selection starts afresh. A move card takes the selection for its own picks, so
    // an empty one while it is up is the same move.
    let same = app.session.selection == app.mobile.axes.picked || (app.dialog.is_some() && app.session.selection.is_empty());
    if !same {
        app.mobile.axes = State { picked: app.session.selection.clone(), ..State::default() };
    }
    let Some(proj) = crate::select_other::projection_now(app) else { return };
    let Some(frame) = frame(app, target) else { return };
    let Some(middle) = proj.to_screen(frame.center) else { return };
    let (Some(long), Some(short)) = (reach(&proj, frame.center, AXIS), reach(&proj, frame.center, PROTRACTOR)) else { return };
    let tk = Tokens::get();
    let (axes, turns): (&[usize], &[usize]) = match target {
        Target::Sketch(_) => (&[0, 1], &[2]),
        Target::Model => (&[0, 1, 2], &[0, 1, 2]),
    };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::unique("sc_mobile_axes")));
    let lit = |part: usize, colour: Color32| if app.mobile.axes.active == Some(part) { tk.accent } else { colour };
    let mut grips: Vec<(usize, &str, Pos2)> = Vec::new();
    for &k in turns {
        let colour = lit(k + 3, tk.axes()[k]);
        let quarter = std::f64::consts::FRAC_PI_2;
        let arc: Vec<Pos2> = (0..=18).filter_map(|i| proj.to_screen(on_arc(&frame, k, quarter * f64::from(i) / 18.0, short))).collect();
        let mut face = vec![middle];
        face.extend(&arc);
        painter.add(Shape::convex_polygon(face, colour.gamma_multiply(0.22), Stroke::new(1.0, colour)));
        painter.add(Shape::line(arc, Stroke::new(2.0, colour)));
        // A tick every 15 degrees, longer at 0, 45 and 90.
        for i in 0..=6 {
            let turn = quarter * f64::from(i) / 6.0;
            let inner = if i % 3 == 0 { 0.74 } else { 0.86 };
            if let (Some(a), Some(b)) = (proj.to_screen(on_arc(&frame, k, turn, short * inner)), proj.to_screen(on_arc(&frame, k, turn, short))) {
                painter.line_segment([a, b], Stroke::new(1.0, colour));
            }
        }
        if let Some(at) = proj.to_screen(on_arc(&frame, k, quarter / 2.0, short * 0.8)) {
            grips.push((k + 3, ["rx", "ry", "rz"][k.min(2)], at));
        }
    }
    for &k in axes {
        let colour = lit(k, tk.axes()[k]);
        let Some(tip) = proj.to_screen(add(frame.center, frame.dirs[k], long)) else { continue };
        let along = tip - middle;
        // An axis seen end on has no direction on the screen to drag along.
        if along.length() < 12.0 {
            continue;
        }
        painter.arrow(middle, along, Stroke::new(3.0, colour));
        painter.text(
            tip + along.normalized() * 14.0,
            egui::Align2::CENTER_CENTER,
            ["X", "Y", "Z"][k.min(2)],
            egui::FontId::proportional(14.0),
            colour,
        );
        grips.push((k, ["x", "y", "z"][k.min(2)], tip));
    }
    painter.circle_filled(middle, 4.0, tk.text);

    let mut change = None;
    for (part, name, at) in grips {
        let area = egui::Area::new(Id::unique(("sc_mobile_grip", part))).order(egui::Order::Foreground).fixed_pos(at - vec2(GRIP, GRIP) / 2.0);
        let held = area.show(ctx, |ui| ui.allocate_exact_size(vec2(GRIP, GRIP), Sense::click_and_drag()).1).inner;
        crate::scenario::publish_target(&format!("mobile:axes:{name}"), held.rect);
        if held.clicked() || held.drag_started() {
            app.mobile.axes.active = Some(part);
        }
        let by = held.drag_delta();
        let Some(now) = held.interact_pointer_pos().filter(|_| held.dragged() && by != egui::Vec2::ZERO) else { continue };
        let step = if part < 3 {
            proj.to_screen(add(frame.center, frame.dirs[part], long)).map(|tip| {
                let along = tip - middle;
                f64::from(by.dot(along) / along.length_sq().max(1.0)) * long
            })
        } else {
            let k = part - 3;
            let (a, b) = arms(&frame.dirs, k);
            let angle = |p: Pos2| {
                let q = add(crate::gizmo::on_plane(&proj, p, frame.center, frame.dirs[k])?, frame.center, -1.0);
                Some((q.x * b.x + q.y * b.y + q.z * b.z).atan2(q.x * a.x + q.y * a.y + q.z * a.z))
            };
            angle(now - by).zip(angle(now)).map(|(from, to)| {
                let turn = (to - from).to_degrees();
                turn - 360.0 * (turn / 360.0).round()
            })
        };
        if let Some(step) = step.filter(|s| s.is_finite()) {
            change = Some((part, app.mobile.axes.raw[part] + step));
        }
    }
    if let Some((part, raw)) = change {
        app.mobile.axes.raw[part] = raw;
        // Tenths of a millimetre and whole degrees under a finger; the box takes anything.
        let value = if part < 3 { (raw * 10.0).round() / 10.0 } else { raw.round() };
        if value != app.mobile.axes.values[part] {
            apply(app, target, part, value, frame.center);
        }
        ctx.request_repaint();
    }
    value_box(app, ctx, target, middle);
}

/// The box for the figure of the axis or protractor in hand, with Done and Cancel for a move
/// of the model.
fn value_box(app: &mut SolveApp, ctx: &egui::Context, target: Target, middle: Pos2) {
    let moving = target == Target::Model && app.dialog.is_some();
    let active = app.mobile.axes.active;
    if active.is_none() && !moving {
        return;
    }
    let tk = Tokens::get();
    let text = solidcraft_ui_text::tr_label;
    let window = ctx.content_rect();
    let room = app.mobile.room(window).shrink(tk.space_4);
    let size = vec2(300.0, crate::mobile::TOUCH);
    // Above the axes, or below them where there is no room above.
    let above = middle.y - AXIS - 40.0 - size.y;
    let y = if above >= room.top() { above } else { middle.y + AXIS + 40.0 };
    let corner = pos2(middle.x - size.x / 2.0, y).clamp(room.min, (room.max - size).max(room.min));
    let mut typed = None;
    let mut key = None;
    egui::Area::new(Id::unique("sc_mobile_axes_box")).order(egui::Order::Foreground).fixed_pos(corner).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size = vec2(60.0, 36.0);
                if let Some(part) = active {
                    let names = ["Move X", "Move Y", "Move Z", "Turn about X", "Turn about Y", "Turn about Z"];
                    let name = match target {
                        Target::Sketch(_) if part == 5 => "Turn",
                        _ => names[part.min(5)],
                    };
                    ui.label(text(name).to_string());
                    let mut value = app.mobile.axes.values[part];
                    let response = if part < 3 { ui_kit::length_field(ui, &mut value, "mm", 2) } else { ui_kit::angle_field(ui, &mut value) };
                    crate::scenario::publish_target("mobile:axes:value", response.rect);
                    if response.changed() && value.is_finite() {
                        typed = Some((part, value));
                    }
                }
                if moving {
                    for (name, label, press) in [("done", "Done", egui::Key::Enter), ("cancel", "Cancel", egui::Key::Escape)] {
                        let response = ui_kit::button(ui, text(label), ui_kit::Button::Normal);
                        crate::scenario::publish_target(&format!("mobile:axes:{name}"), response.rect);
                        if response.clicked() {
                            key = Some(press);
                        }
                    }
                }
            });
        });
    });
    if let Some((part, value)) = typed
        && let Some(frame) = frame(app, target)
    {
        app.mobile.axes.raw[part] = value;
        apply(app, target, part, value, frame.center);
        ctx.request_repaint();
    }
    if let Some(key) = key {
        ctx.memory_mut(|m| m.stop_text_input());
        crate::mobile::press(app, key);
        app.mobile.axes = State::default();
        app.session.selection.clear();
        ctx.request_repaint();
    }
}

/// Make the move with `value` for `part`.
fn apply(app: &mut SolveApp, target: Target, part: usize, value: f64, center: Vec3) {
    // Fix the start before anything moves. In a sketch it is in sketch coordinates.
    if app.mobile.axes.origin.is_none() {
        app.mobile.axes.origin = match target {
            Target::Sketch(sketch) => picked_in_sketch(app, sketch, &app.session.selection).map(|(_, [x, y])| [x, y, 0.0]),
            Target::Model => Some([center.x, center.y, center.z]),
        };
    }
    let Some(origin) = app.mobile.axes.origin else { return };
    app.mobile.axes.values[part] = value;
    let [x, y, z, rx, ry, rz] = app.mobile.axes.values;
    match target {
        Target::Sketch(sketch) => {
            let picked = app.mobile.axes.picked.clone();
            if app.mobile.axes.made == Some(app.session.revision) && app.run("edit.undo", json!({})).is_err() {
                return;
            }
            app.mobile.axes.made = None;
            app.session.selection = picked.clone();
            let Some((ids, middle)) = picked_in_sketch(app, sketch, &picked) else { return };
            if [x, y, rz] == [0.0; 3] {
                return;
            }
            match app.run("sketch.move", json!({"entities": ids, "translate": [x, y], "angle": rz, "center": middle})) {
                Ok(_) => app.mobile.axes.made = Some(app.session.revision),
                Err(why) => app.set_status(why, true),
            }
            app.session.selection = picked;
        }
        Target::Model => {
            if app.dialog.is_none() {
                app.start("solid.move");
            }
            let Some(mut d) = app.dialog.take() else { return };
            if matches!(d.kind, Kind::Move { mode, .. } if mode != crate::dialogs_move::FREE) {
                crate::dialogs_move::switch_type(app, &mut d, crate::dialogs_move::FREE);
            }
            if let Kind::Move { x: fx, y: fy, z: fz, rx: frx, ry: fry, rz: frz, .. } = &mut d.kind {
                (*fx, *fy, *fz) = (format!("{x} mm"), format!("{y} mm"), format!("{z} mm"));
                (*frx, *fry, *frz) = (format!("{rx} deg"), format!("{ry} deg"), format!("{rz} deg"));
            }
            app.dialog = Some(d);
            // The card takes the selection into its picks: that is still this move.
            app.mobile.axes.origin = Some(origin);
        }
    }
}
