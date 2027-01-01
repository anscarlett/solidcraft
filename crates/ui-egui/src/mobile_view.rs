//! The view cube on a phone, in the top right corner: a small cube turning with the camera, its
//! axes named and coloured. A tap opens a column of views and the perspective switch; a long
//! press locks the view against turning (pan and zoom still work), and another unlocks it.

use egui::{Id, Rect, Sense, Shape, Stroke, vec2};

use crate::SolveApp;
use crate::mobile::TOUCH;
use crate::ui_kit::{self, Container, Surface};
use solidcraft_theme::Tokens;

/// The cube's square, and half the cube's edge in it.
const SIZE: f32 = 76.0;
const HALF: f32 = 15.0;
/// How far an axis reaches from the cube's middle, and where its name sits, in half edges.
const TIP: f64 = 1.75;
const NAME: f64 = 2.2;

const VIEWS: [(&str, &str, &str); 4] =
    [("Front", "view.front", "front"), ("Top", "view.top", "top"), ("Right", "view.right", "right"), ("Iso", "view.isometric", "iso")];

#[derive(Default)]
pub struct State {
    menu: bool,
    /// Whether turning the view is off.
    pub(crate) locked: bool,
}

/// The cube and its column, inside `room`.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context, room: Rect) {
    let t = Tokens::get();
    let at = egui::pos2(room.right() - SIZE - t.space_4, room.top() + t.space_4);
    let cube = Container::new(ctx, Surface::Navigation)
        .area(Id::unique("sc_mobile_view_cube"))
        .order(egui::Order::Middle)
        .fixed_pos(at)
        .fade_in(false)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(SIZE, SIZE), Sense::click());
            crate::scenario::publish_target("mobile:view:cube", rect);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, solidcraft_ui_text::tr_label("View")));
            paint(app, ui.painter(), rect);
            // A long press also counts as a click: ask for it first.
            if response.long_touched() || response.secondary_clicked() {
                app.mobile.view.locked = !app.mobile.view.locked;
                app.mobile.view.menu = false;
            } else if response.clicked() {
                app.mobile.view.menu = !app.mobile.view.menu;
            }
            rect
        })
        .inner;
    if !app.mobile.view.menu {
        return;
    }
    let column = Container::new(ctx, Surface::Navigation)
        .area(Id::unique("sc_mobile_view_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(cube.right() - SIZE, cube.bottom() + t.space_4))
        .fade_in(false)
        .show(ctx, |ui| {
            let mut chosen = false;
            egui::Frame::new().fill(t.panel).stroke(Stroke::new(1.0, t.border)).corner_radius(t.radius_sm).inner_margin(t.space_4).show(ui, |ui| {
                ui.spacing_mut().interact_size = vec2(SIZE - 2.0 * t.space_4, TOUCH);
                let entry = |ui: &mut egui::Ui, label: &str, key: &str| {
                    let response = ui_kit::button(ui, solidcraft_ui_text::tr_label(label).to_string(), ui_kit::Button::Normal);
                    crate::scenario::publish_target(&format!("mobile:view:{key}"), response.rect);
                    response.clicked()
                };
                for (label, id, key) in VIEWS {
                    if entry(ui, label, key) {
                        app.start(id);
                        chosen = true;
                    }
                }
                // Names what the view is now; a sketch is always drawn orthographic.
                let projection = if app.perspective_view() { "Persp" } else { "Ortho" };
                ui.add_enabled_ui(!crate::navigation_bar_view::projection_locked(app), |ui| {
                    if entry(ui, projection, "projection") {
                        crate::navigation_bar_view::toggle_projection(app);
                    }
                });
            });
            chosen
        });
    // A view chosen closes the column, and so does a press anywhere else.
    let outside =
        ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !cube.contains(p) && !column.response.rect.contains(p)));
    if column.inner || outside {
        app.mobile.view.menu = false;
    }
}

fn paint(app: &SolveApp, painter: &egui::Painter, rect: Rect) {
    let t = Tokens::get();
    let (right, up, back) = app.cam.basis();
    let (right, up, back): ([f64; 3], [f64; 3], [f64; 3]) = (right.into(), up.into(), back.into());
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let project = |p: [f64; 3]| rect.center() + vec2(dot(p, right) as f32, -dot(p, up) as f32) * HALF;
    let locked = app.mobile.view.locked;
    let edge = if locked { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.border) };
    painter.circle(rect.center(), SIZE / 2.0, t.panel.gamma_multiply(0.6), edge);

    let axis = |k: usize, reach: f64| std::array::from_fn::<f64, 3, _>(|i| if i == k { reach } else { 0.0 });
    let draw_axis = |k: usize| {
        let colour = t.axes()[k];
        painter.line_segment([project(axis(k, 1.0)), project(axis(k, TIP))], Stroke::new(3.0, colour));
        painter.text(project(axis(k, NAME)), egui::Align2::CENTER_CENTER, ["X", "Y", "Z"][k], egui::FontId::proportional(13.0), colour);
    };
    // Axes pointing away go behind the cube, the rest in front of it.
    for k in (0..3).filter(|k| back[*k] < 0.0) {
        draw_axis(k);
    }
    for (k, side) in (0..3).flat_map(|k| [(k, -1.0), (k, 1.0)]) {
        let facing = back[k] * side;
        if facing <= 1e-6 {
            continue;
        }
        let corner = |a: f64, b: f64| {
            let mut p = [0.0; 3];
            p[k] = side;
            p[(k + 1) % 3] = a;
            p[(k + 2) % 3] = b;
            project(p)
        };
        // The face's axis colour, stronger as it turns toward you.
        let fill = t.panel.lerp_to_gamma(t.axes()[k], 0.15 + 0.3 * facing as f32);
        painter.add(Shape::convex_polygon(
            vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)],
            fill,
            Stroke::new(1.0, t.text_dim),
        ));
    }
    for k in (0..3).filter(|k| back[*k] >= 0.0) {
        draw_axis(k);
    }
    if locked {
        // A padlock at the cube's lower right.
        let at = rect.right_bottom() - vec2(14.0, 14.0);
        painter.circle_filled(at, 11.0, t.accent);
        painter.circle_stroke(at - vec2(0.0, 3.0), 3.5, Stroke::new(1.5, t.on_accent));
        painter.rect_filled(Rect::from_center_size(at + vec2(0.0, 2.0), vec2(11.0, 8.0)), 1.0, t.on_accent);
    }
}
