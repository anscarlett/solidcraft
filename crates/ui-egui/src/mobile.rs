//! The mobile interface (fork): the model fills the window, tools wait in bars that are swiped
//! in from an edge. Select, undo, redo, command search, the last tools used and a row of keys stay on screen.
//!
//! Each edge has a round thumb tab: tap it to open that edge's bar, and drag it along the edge
//! to put it where the thumb rests (unless the tabs are locked). A bar's pin keeps it open, smaller,
//! while the model stays in reach. Bottom: tools. Left: model tree and history.
//! Top: document and view actions. Right: looking and measuring.
//!
//! A phone has no Shift key, so a tap on geometry adds it to the selection or takes it out again
//! (constraints need two picks), and a tap on empty space clears.

use egui::{Color32, Id, Rect, Sense, Vec2, pos2, vec2};
use solidcraft_engine::CommandSpec;
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::sketch_state::SketchState;
use crate::toolbar::FileAction;
use crate::ui_kit::{self, Container, Surface};

/// How far the buttons that stay sit above the bottom edge: clear of the bottom tab.
const ESSENTIALS_LIFT: f32 = 56.0;
/// How much room a pinned bar takes: the bottom one a row of tools, the top one all it has, a
/// side one this wide.
const PINNED_BOTTOM: f32 = 180.0;
const TOP_BAR: f32 = 3.0 * TOUCH + 24.0;
/// The smallest a bar can be dragged to.
const MIN_EXTENT: f32 = 2.0 * TOUCH + 24.0;
const PINNED_SIDE: f32 = 200.0;
/// How many tools the recent drawer holds.
const RECENT: usize = 5;
/// How far a finger moves before a tab starts to slide.
const DECIDE: f32 = 8.0;
/// The room a tab keeps along its edge.
const TAB: f32 = 80.0;
/// A tab's diameter at the normal size.
const KNOB: f32 = 44.0;
/// The sizes the interface can be, in percent, and how solid the bars can be.
const SCALES: [u16; 10] = [25, 35, 50, 60, 70, 85, 100, 115, 130, 150];
const OPACITIES: [f32; 4] = [1.0, 0.75, 0.55, 0.35];
/// How far above the finger the crosshair aims, so the finger doesn't cover it.
const AIM_ABOVE: f32 = 80.0;
/// How soon, and how near, a second tap must land to start a selection box.
const DOUBLE_TAP_SECS: f64 = 0.35;
const DOUBLE_TAP_SLOP: f32 = 48.0;
/// A fingertip target.
const TOUCH: f32 = 48.0;
const CELL: Vec2 = Vec2::new(88.0, 68.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    Bottom,
    Left,
    Top,
    Right,
}

impl Bar {
    const ALL: [Bar; 4] = [Bar::Bottom, Bar::Left, Bar::Top, Bar::Right];

    fn name(self) -> &'static str {
        match self {
            Bar::Bottom => "bottom",
            Bar::Left => "left",
            Bar::Top => "top",
            Bar::Right => "right",
        }
    }

    /// How far `delta` moves along this bar's edge.
    fn along(self, delta: Vec2) -> f32 {
        match self {
            Bar::Bottom | Bar::Top => delta.x,
            Bar::Left | Bar::Right => delta.y,
        }
    }

    /// The edge's length, its middle, and where a tab's centre may sit on it: clear of the
    /// corners, the other tabs and the buttons that stay.
    fn track(self, window: Rect) -> (f32, f32, f32, f32) {
        let (length, middle, low, high) = match self {
            Bar::Bottom | Bar::Top => (window.width(), window.center().x, window.left() + TAB / 2.0, window.right() - TAB / 2.0),
            Bar::Left | Bar::Right => (window.height(), window.center().y, window.top() + 120.0, window.bottom() - 196.0),
        };
        (length, middle, low, high.max(low))
    }

    /// The tab, flush with its edge.
    fn tab(self, window: Rect, offset: f32, diameter: f32) -> Rect {
        let (length, middle, low, high) = self.track(window);
        let at = (middle + offset * length).clamp(low, high);
        let in_by = diameter / 2.0;
        let centre = match self {
            Bar::Bottom => pos2(at, window.bottom() - in_by),
            Bar::Top => pos2(at, window.top() + in_by),
            Bar::Left => pos2(window.left() + in_by, at),
            Bar::Right => pos2(window.right() - in_by, at),
        };
        Rect::from_center_size(centre, Vec2::splat(diameter))
    }

    /// What the tab's bar holds, drawn: tools, the model tree, the document menu, looking.
    fn glyph(self, painter: &egui::Painter, centre: egui::Pos2, size: f32, colour: Color32) {
        let at = |x: f32, y: f32| centre + vec2(x, y) * size;
        let line = egui::Stroke::new(2.0, colour);
        match self {
            Bar::Bottom => {
                for (x, y) in [(-0.14, -0.14), (0.14, -0.14), (-0.14, 0.14), (0.14, 0.14)] {
                    painter.rect_filled(Rect::from_center_size(at(x, y), Vec2::splat(0.2 * size)), 2.0, colour);
                }
            }
            Bar::Left => {
                for (x, y) in [(-0.22, -0.18), (-0.06, 0.0), (-0.06, 0.18)] {
                    painter.circle_filled(at(x, y), 2.5, colour);
                    painter.line_segment([at(x + 0.1, y), at(0.25, y)], line);
                }
            }
            Bar::Top => {
                for y in [-0.16, 0.0, 0.16] {
                    painter.line_segment([at(-0.22, y), at(0.22, y)], line);
                }
            }
            Bar::Right => {
                painter.circle_stroke(at(-0.05, -0.05), 0.17 * size, line);
                painter.line_segment([at(0.07, 0.07), at(0.23, 0.23)], line);
            }
        }
    }
}

#[derive(Default)]
pub struct State {
    /// Whether this interface replaces the desktop one.
    pub on: bool,
    pub open: Option<Bar>,
    /// Where each tab sits, in the order of `Bar::ALL`: how far from the middle of its edge, as a
    /// part of the edge's length.
    tabs: [f32; 4],
    /// The tab being slid, and the offset it started from.
    grip: Option<(Bar, f32)>,
    /// The interface's size in percent, unset for 100, and which of `OPACITIES` the bars are.
    percent: Option<u16>,
    opacity: usize,
    /// How far each bar reaches into the window, in the order of `Bar::ALL`, where resized.
    sizes: [Option<f32>; 4],
    /// Where the floating bar's top left corner was dragged to; unset, it sits above the bottom tab.
    strip_at: Option<egui::Pos2>,
    /// Tabs stay where they are.
    pub locked: bool,
    /// The bars kept open, in the order of `Bar::ALL`.
    pinned: [bool; 4],
    /// Whether a number pad is docked at the top; unset while none shows.
    pub(crate) pad_top: Option<bool>,
    /// Where the number pad's top left corner was dragged to; unset, it docks.
    pub(crate) pad_at: Option<egui::Pos2>,
    /// A sketch box a pad button asked for, and how many more frames to keep asking.
    pub(crate) focus_box: Option<(&'static str, u8)>,
    /// The field Next left to stop on the rectangle's angle switch.
    switch_from: Option<Id>,
    /// The field whose unit is known, and whether it is an angle's.
    unit_of: Option<(Id, bool)>,
    /// Frames since a pad last showed: moving to the next field takes one or two without it.
    pub(crate) pad_gap: u8,
    /// A move's card is up, for typed values.
    pub(crate) move_values: bool,
    /// The tool group shown in the bottom bar.
    group: usize,
    /// The last tools used, newest first: in the model, then in a sketch.
    recent: [Vec<String>; 2],
    /// The row open above the buttons that stay.
    drawer: Option<Drawer>,
    /// Shift and Ctrl held down from the key row, and what the input was last told.
    held: egui::Modifiers,
    told: egui::Modifiers,
    /// A finger held still draws a selection box, as on the desktop, instead of aiming.
    pub hold_box: bool,
    /// Where the crosshair is, while a finger aims it.
    pub(crate) aim: Option<egui::Pos2>,
    /// The press now held is the second of a double tap: dragged, it draws a selection box.
    pub(crate) boxing: bool,
    /// When and where the last short tap lifted.
    last_tap: Option<(f64, egui::Pos2)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drawer {
    Recent,
    Keys,
}

impl State {
    /// On for Android, and on a desktop with `SOLIDCRAFT_MOBILE` set, to try layouts there.
    pub(crate) fn detect() -> Self {
        let on = cfg!(target_os = "android") || std::env::var_os("SOLIDCRAFT_MOBILE").is_some();
        Self { on, ..Self::default() }
    }

    pub fn pinned(&self, bar: Bar) -> bool {
        Bar::ALL.into_iter().zip(self.pinned).any(|(at, pinned)| at == bar && pinned)
    }

    fn set_pinned(&mut self, bar: Bar, on: bool) {
        for (at, pinned) in Bar::ALL.into_iter().zip(self.pinned.iter_mut()) {
            if at == bar {
                *pinned = on;
            }
        }
    }

    /// How far `bar` reaches into `window`: its height, or a side bar's width.
    fn extent(&self, bar: Bar, window: Rect) -> f32 {
        let pinned = self.pinned(bar);
        let across = match bar {
            Bar::Bottom | Bar::Top => window.height(),
            Bar::Left | Bar::Right => window.width(),
        };
        let usual = match bar {
            Bar::Bottom if pinned => PINNED_BOTTOM,
            Bar::Bottom => (across * 0.5).min(300.0),
            Bar::Top => TOP_BAR,
            Bar::Left | Bar::Right if pinned => (across * 0.45).min(PINNED_SIDE),
            Bar::Left | Bar::Right => (across * 0.85).min(340.0),
        };
        let asked = Bar::ALL.into_iter().zip(self.sizes).find_map(|(at, size)| (at == bar).then_some(size).flatten());
        asked.map_or(usual, |size| size.clamp(MIN_EXTENT, (across * 0.9).max(MIN_EXTENT)))
    }

    fn resize(&mut self, bar: Bar, size: f32) {
        for (at, saved) in Bar::ALL.into_iter().zip(self.sizes.iter_mut()) {
            if at == bar {
                *saved = Some(size);
            }
        }
    }

    /// `window` less the pinned bars along its top and bottom.
    pub(crate) fn room(&self, window: Rect) -> Rect {
        let mut room = window;
        if self.pinned(Bar::Top) {
            room.min.y += self.extent(Bar::Top, window);
        }
        if self.pinned(Bar::Bottom) {
            room.max.y -= self.extent(Bar::Bottom, window);
        }
        room
    }

    /// Where a number pad docks: [`Self::room`], and on a tall window clear of the floating bar,
    /// so that Select and Finish Sketch stay in reach.
    pub(crate) fn pad_room(&self, window: Rect) -> Rect {
        let mut room = self.room(window);
        if tall(window) {
            let height = TOUCH + 2.0 * Tokens::get().space_4;
            match self.strip_at {
                None => room.max.y = window.max.y - self.lift(window) - height - 8.0,
                Some(at) if at.y > window.center().y => room.max.y = room.max.y.min(at.y - 8.0),
                Some(at) => room.min.y = room.min.y.max(at.y + height + 8.0),
            }
        }
        room
    }

    /// How far the floating bar sits above the window's bottom until it is moved.
    fn lift(&self, window: Rect) -> f32 {
        if self.pinned(Bar::Bottom) { self.extent(Bar::Bottom, window) + Tokens::get().space_4 } else { ESSENTIALS_LIFT }
    }

    /// The whole interface's scale.
    pub(crate) fn zoom(&self) -> f32 {
        f32::from(self.percent()) / 100.0
    }

    fn percent(&self) -> u16 {
        self.percent.unwrap_or(100)
    }

    /// The next size up or down from the one set.
    fn step_size(&mut self, up: bool) {
        let now = self.percent();
        let next = if up { SCALES.into_iter().find(|s| *s > now) } else { SCALES.into_iter().rev().find(|s| *s < now) };
        self.percent = Some(next.unwrap_or(now));
    }

    fn opacity(&self) -> f32 {
        OPACITIES.get(self.opacity).copied().unwrap_or(1.0)
    }

    /// Whether a finger held still aims the crosshair.
    pub(crate) fn aims(&self) -> bool {
        self.on && !self.hold_box && !self.boxing
    }

    /// A short tap lifted at `at`.
    pub(crate) fn tapped(&mut self, now: f64, at: egui::Pos2) {
        self.last_tap = Some((now, at));
    }

    /// Whether a press at `at` is the second of a double tap.
    pub(crate) fn taps_again(&self, now: f64, at: egui::Pos2) -> bool {
        self.on && self.last_tap.is_some_and(|(then, last)| now - then <= DOUBLE_TAP_SECS && at.distance(last) <= DOUBLE_TAP_SLOP)
    }

    /// Where the tabs sit, the recent tools and what a hold does, for the host to save.
    pub fn saved_text(&self) -> String {
        let tabs = self.tabs.map(|offset| offset.to_string()).join(" ");
        let [model, sketch] = &self.recent;
        let hold = if self.hold_box { "box" } else { "aim" };
        let lock = u8::from(self.locked);
        let pins: String = self.pinned.iter().map(|pinned| if *pinned { '1' } else { '0' }).collect();
        let sizes = self.sizes.map(|size| size.map_or_else(|| "-".to_owned(), |size| size.to_string())).join(" ");
        let place = |at: Option<egui::Pos2>| at.map_or_else(|| "-".to_owned(), |at| format!("{} {}", at.x, at.y));
        format!(
            "{tabs}\n{}\n{}\n{hold}\n{} {} {lock} {pins}\n{sizes}\n{}\n{}",
            model.join(" "),
            sketch.join(" "),
            self.percent(),
            self.opacity,
            place(self.strip_at),
            place(self.pad_at)
        )
    }

    /// Restore what [`State::saved_text`] had. Anything unreadable is left out.
    pub fn load(&mut self, text: &str) {
        let mut lines = text.lines();
        for (tab, saved) in self.tabs.iter_mut().zip(lines.next().unwrap_or_default().split_whitespace()) {
            if let Ok(offset) = saved.parse::<f32>()
                && offset.is_finite()
            {
                *tab = offset.clamp(-0.5, 0.5);
            }
        }
        for (recent, line) in self.recent.iter_mut().zip(lines.by_ref()) {
            *recent = line.split_whitespace().filter(|id| solidcraft_engine::find_command(id).is_some()).take(RECENT).map(str::to_owned).collect();
        }
        if let Some(hold) = lines.next() {
            self.hold_box = hold == "box";
        }
        let look_line = lines.next().unwrap_or_default();
        if let Some(pins) = look_line.split_whitespace().nth(3) {
            for (pinned, saved) in self.pinned.iter_mut().zip(pins.chars()) {
                *pinned = saved == '1';
            }
        }
        let mut look = look_line.split_whitespace().take(3).map_while(|word| word.parse::<usize>().ok());
        if let (Some(percent), Some(opacity), Some(lock)) = (look.next(), look.next(), look.next()) {
            self.percent = SCALES.into_iter().find(|s| usize::from(*s) == percent);
            (self.opacity, self.locked) = (opacity % OPACITIES.len(), lock == 1);
        }
        if let Some(sizes) = lines.next() {
            for (size, saved) in self.sizes.iter_mut().zip(sizes.split_whitespace()) {
                *size = saved.parse::<f32>().ok().filter(|size| size.is_finite());
            }
        }
        let place = |line: &str| {
            let (x, y) = line.split_once(' ')?;
            let at = pos2(x.parse().ok()?, y.parse().ok()?);
            at.is_finite().then_some(at)
        };
        if let Some(line) = lines.next() {
            self.strip_at = place(line);
        }
        if let Some(line) = lines.next() {
            self.pad_at = place(line);
        }
    }
}

/// Note that the tool `id` was started, for the recent drawer. Views, files and the interface's own
/// commands aren't tools.
pub(crate) fn used(app: &mut SolveApp, id: &str) {
    if ["ui.", "view.", "file.", "edit.", "doc.", "select."].iter().any(|prefix| id.starts_with(prefix))
        || solidcraft_engine::find_command(id).is_none()
    {
        return;
    }
    let [model, sketch] = &mut app.mobile.recent;
    let recent = if app.session.active_sketch.is_some() { sketch } else { model };
    recent.retain(|seen| seen != id);
    recent.insert(0, id.to_owned());
    recent.truncate(RECENT);
}

/// Where the crosshair is for a finger at `finger`.
pub(crate) fn aim_from(finger: egui::Pos2) -> egui::Pos2 {
    finger - vec2(0.0, AIM_ABOVE)
}

/// Tap at `at` next frame, as a finger would there: whatever a tap does, the crosshair does.
pub(crate) fn tap_at(app: &mut SolveApp, at: egui::Pos2) {
    let modifiers = app.mobile.held;
    app.synthetic.push(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        app.synthetic.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers });
    }
}

fn crosshair(ctx: &egui::Context, at: egui::Pos2) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("sc_mobile_aim")));
    let stroke = ctx.global_style().visuals.selection.stroke;
    painter.circle_stroke(at, 14.0, stroke);
    for arm in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
        painter.line_segment([at + arm * 4.0, at + arm * 28.0], stroke);
    }
    crate::scenario::publish_target("mobile:aim", Rect::from_center_size(at, Vec2::splat(28.0)));
}

/// Where a number pad sits while it shows: across the window from what is being typed into, and
/// still, however the box it types into moves.
pub(crate) fn dock(window: Rect, top: bool) -> (egui::Pos2, egui::Align2) {
    if top {
        (window.center_top() + vec2(0.0, 8.0), egui::Align2::CENTER_TOP)
    } else {
        (window.center_bottom() - vec2(0.0, 8.0), egui::Align2::CENTER_BOTTOM)
    }
}

/// Whether a window has the height for a number pad above the floating bar.
fn tall(window: Rect) -> bool {
    window.height() > window.width()
}

/// The dots that say "drag here".
fn grip_dots(ui: &egui::Ui, centre: egui::Pos2, across: bool) {
    for long in [-10.0, 0.0, 10.0] {
        for short in [-3.0, 3.0] {
            let at = if across { vec2(long, short) } else { vec2(short, long) };
            ui.painter().circle_filled(centre + at, 2.0, ui.visuals().weak_text_color());
        }
    }
}

/// Under the top tab while a sketch is open: whether it is fully constrained. A tap selects the
/// constraints at fault.
fn sketch_status(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(sid) = app.session.active_sketch else { return };
    let world = app.session.model.state();
    let Some(ss) = world.sketch(sid) else { return };
    let (state, failing, redundant) = (SketchState::of(ss), ss.report.failing.clone(), ss.report.redundant.clone());
    let t = Tokens::get();
    let text = solidcraft_ui_text::tr_label;
    let (words, ink) = match state {
        SketchState::Conflict => (format!("{}: {}", text("Over-constrained"), failing.len().max(1)), t.sketch_conflict),
        SketchState::Empty => return,
        _ if !redundant.is_empty() => (format!("{}: {}", text("Redundant constraints"), redundant.len()), t.warning),
        SketchState::Full => (state.text(), t.sketch_locked),
        SketchState::Under(_) => (state.text(), t.sketch),
    };
    let window = ctx.content_rect();
    let room = app.mobile.room(window);
    egui::Area::new(Id::unique("sc_mobile_sketch_status"))
        .order(egui::Order::Middle)
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(pos2(window.center().x, room.top() + KNOB + t.space_4))
        .show(ctx, |ui| {
            let button = egui::Button::new(egui::RichText::new(words).color(ink))
                .fill(t.overlay)
                .stroke(egui::Stroke::new(1.5, ink))
                .min_size(vec2(0.0, TOUCH * 0.75));
            let response = ui.add(button);
            crate::scenario::publish_target("mobile:sketch_status", response.rect);
            if response.clicked() {
                let faults = if failing.is_empty() { &redundant } else { &failing };
                if !faults.is_empty() {
                    app.session.selection = faults.iter().map(|id| solidcraft_engine::Sel::SketchConstraint { id: id.clone() }).collect();
                }
            }
        });
}

/// Above the selection in the model: take hold of it, to move or to turn it. A drag anywhere
/// else still turns the view.
fn manipulate(app: &mut SolveApp, ctx: &egui::Context) {
    use crate::dialogs_move::{FREE, TRANSLATE};
    use solidcraft_engine::Sel;
    if app.session.active_sketch.is_some() {
        return;
    }
    let mode = match app.dialog.as_ref().map(|d| &d.kind) {
        Some(crate::dialogs::Kind::Move { mode, .. }) => Some(*mode),
        Some(_) => return,
        None => None,
    };
    let movable = |s: &Sel| matches!(s, Sel::Body { .. } | Sel::Face { .. } | Sel::Edge { .. } | Sel::Vertex { .. } | Sel::Occurrence { .. });
    app.mobile.move_values &= mode.is_some();
    if app.tool.is_some() || (mode.is_none() && !app.session.selection.iter().any(movable)) {
        return;
    }
    let window = ctx.content_rect();
    // The selection's middle; a move in progress has emptied the selection into its own picks.
    let middle = crate::viewport::selection_bounds(app).map(|b| b.center());
    let at = middle.and_then(|p| crate::select_other::projection_now(app)?.to_screen(p)).unwrap_or(window.center());
    let t = Tokens::get();
    let text = solidcraft_ui_text::tr_label;
    let size = vec2(if mode.is_some() { 5.0 } else { 2.0 } * 68.0, TOUCH);
    let room = app.mobile.room(window).shrink(t.space_4);
    // Clear of the arrows and rings, which are around the middle.
    let corner = pos2(at.x - size.x / 2.0, at.y - 110.0 - size.y).clamp(room.min, (room.max - size).max(room.min));
    let mut picked = None;
    egui::Area::new(Id::unique("sc_mobile_manipulate")).order(egui::Order::Foreground).fixed_pos(corner).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size = vec2(60.0, TOUCH);
            let button = |ui: &mut egui::Ui, key: &str, label: String, lit: bool| {
                let style = if lit { ui_kit::Button::Primary } else { ui_kit::Button::Normal };
                let response = ui_kit::button(ui, &label, style);
                crate::scenario::publish_target(&format!("mobile:manipulate:{key}"), response.rect);
                response.clicked()
            };
            if button(ui, "move", text("Move").to_string(), mode == Some(TRANSLATE)) {
                picked = Some(Ok(TRANSLATE));
            }
            if button(ui, "rotate", text("Rotate").to_string(), mode == Some(FREE)) {
                picked = Some(Ok(FREE));
            }
            if mode.is_some() {
                if button(ui, "values", text("Values").to_string(), app.mobile.move_values) {
                    app.mobile.move_values = !app.mobile.move_values;
                }
                if button(ui, "done", text("Done").to_string(), false) {
                    picked = Some(Err(egui::Key::Enter));
                }
                if button(ui, "cancel", text("Cancel").to_string(), false) {
                    picked = Some(Err(egui::Key::Escape));
                }
            }
        });
    });
    match picked {
        Some(Ok(wanted)) => {
            if app.dialog.is_none() {
                app.start("solid.move");
            }
            if let Some(mut d) = app.dialog.take() {
                if matches!(d.kind, crate::dialogs::Kind::Move { mode, .. } if mode != wanted) {
                    crate::dialogs_move::switch_type(app, &mut d, wanted);
                }
                app.dialog = Some(d);
            }
            ctx.request_repaint();
        }
        Some(Err(key)) => {
            ctx.memory_mut(|m| m.stop_text_input());
            press(app, key);
            ctx.request_repaint();
        }
        None => {}
    }
}

/// Put the running tool down, keeping what it drew; with none running, clear the selection.
fn select(app: &mut SolveApp) {
    if app.tool.is_some() {
        crate::toolbar::finish_tool(app);
    } else if let Err(why) = app.run("select.clear", serde_json::json!({})) {
        app.set_status(why, true);
    }
}

/// Hold down what the key row has latched: a finger's taps and drags carry it, as a mouse's would.
pub(crate) fn hold_keys(app: &mut SolveApp, raw: &mut egui::RawInput) {
    let held = app.mobile.held;
    if !app.mobile.on || (held.is_none() && app.mobile.told.is_none()) {
        return;
    }
    app.mobile.told = held;
    for event in &mut raw.events {
        if let egui::Event::PointerButton { modifiers, .. } = event {
            *modifiers = *modifiers | held;
        }
    }
    raw.events.insert(0, egui::Event::ModifiersChanged(held));
}

/// A key from the row, pressed and let go as a keyboard's would be.
fn press(app: &mut SolveApp, key: egui::Key) {
    let modifiers = app.mobile.held;
    for pressed in [true, false] {
        app.synthetic.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
}

const LENGTH_UNITS: [&str; 3] = ["mm", "cm", "in"];
const ANGLE_UNITS: [&str; 2] = ["deg", "rad"];

/// `text` as a plain number and the unit written after it, if it is that and nothing more.
fn number_and_unit(text: &str) -> Option<(&str, Option<&'static str>)> {
    let text = text.trim();
    let (number, unit) = match text.rsplit_once(' ') {
        Some((number, unit)) => (number.trim(), Some(LENGTH_UNITS.into_iter().chain(ANGLE_UNITS).find(|known| *known == unit)?)),
        None => (text, None),
    };
    number.parse::<f64>().is_ok_and(f64::is_finite).then_some((number, unit))
}

/// Retype the focused field as `number` and `unit`, leaving the number selected, so that typing
/// replaces it and keeps the unit.
fn retype(app: &mut SolveApp, number: &str, unit: Option<&str>) {
    let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    let text = unit.map_or_else(|| number.to_owned(), |unit| format!("{number} {unit}"));
    app.synthetic.push(key(egui::Key::A, egui::Modifiers::COMMAND));
    app.synthetic.push(egui::Event::Text(text));
    app.synthetic.push(key(egui::Key::Home, egui::Modifiers::NONE));
    app.synthetic.extend(number.chars().map(|_| key(egui::Key::ArrowRight, egui::Modifiers::SHIFT)));
}

/// The unit button: what the focused value is in, stepped through by tapping. A sketch box says
/// what kind it is; a dialog's field is known by the unit it opened with, which moves off its
/// text onto the button.
fn unit_button(app: &mut SolveApp, ui: &mut egui::Ui) {
    let (Some(id), Some(text)) = (crate::ui_kit::focused_value_field(ui.ctx()), crate::ui_kit::focused_value_text(ui.ctx())) else { return };
    let boxed = app.tool.as_ref().and_then(|t| t.dims.iter().enumerate().find(|(i, _)| crate::sketch_dims::box_id(*i) == id).map(|(_, b)| b.kind));
    let design = crate::length_input::unit(&app.session.doc).to_owned();
    let parsed = number_and_unit(&text);
    let angle = match boxed {
        Some(solidcraft_engine::doc::expr::Kind::Angle) => true,
        Some(solidcraft_engine::doc::expr::Kind::Length) => false,
        Some(_) => return,
        None => match app.mobile.unit_of {
            Some((known, angle)) if known == id => angle,
            _ => {
                let Some((number, Some(unit))) = parsed else { return };
                let angle = ANGLE_UNITS.contains(&unit);
                app.mobile.unit_of = Some((id, angle));
                if unit == design || unit == "deg" {
                    retype(app, number, None);
                }
                angle
            }
        },
    };
    let units: &[&'static str] = if angle { &ANGLE_UNITS } else { &LENGTH_UNITS };
    let plain = if angle { "deg" } else { design.as_str() };
    let current = parsed.and_then(|(_, unit)| unit).unwrap_or(plain);
    let button = ui_kit::button(ui, current, ui_kit::Button::Normal);
    crate::scenario::publish_target("mobile:pad:unit", button.rect);
    if button.clicked()
        && let Some((number, _)) = parsed
    {
        let at = units.iter().position(|unit| *unit == current);
        let next = units.get(at.map_or(0, |at| (at + 1) % units.len())).copied().unwrap_or(current);
        retype(app, number, (next != plain).then_some(next));
    }
}

/// The rectangle tool whose angle can be turned on, with its width or height box holding `focus`.
fn angle_switch(app: &SolveApp, focus: Option<Id>) -> Option<(bool, bool)> {
    let tool = app.tool.as_ref().filter(|t| matches!(t.cmd, "sketch.rectangle.two_point" | "sketch.rectangle.center"))?;
    let (_, held) = tool.dims.iter().enumerate().find(|(i, _)| Some(crate::sketch_dims::box_id(*i)) == focus)?;
    Some((tool.rotatable, held.label == "Height"))
}

/// What a phone adds under a number pad: a handle to move it, the unit, Next (through the value
/// boxes and a rectangle's angle switch), Constraints, which enters the value and opens the
/// sketch's constraint tools, and Hide. Returns the room they took.
pub(crate) fn pad_extras(app: &mut SolveApp, ui: &mut egui::Ui) -> Rect {
    let sketching = app.session.active_sketch.is_some();
    let text = solidcraft_ui_text::tr_label;
    let focus = ui.ctx().memory(|memory| memory.focused());
    let row = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = TOUCH;
        move_handle(app, ui);
        unit_button(app, ui);
        let switch = angle_switch(app, focus);
        // Next stops here once, after Height, before moving on.
        let on_switch = switch.is_some() && focus.is_some() && app.mobile.switch_from == focus;
        let next = ui_kit::button(ui, text("Next"), ui_kit::Button::Normal);
        crate::scenario::publish_target("mobile:pad:next", next.rect);
        if next.clicked() {
            if switch.is_some_and(|(_, last)| last) && !on_switch {
                app.mobile.switch_from = focus;
            } else {
                app.mobile.switch_from = None;
                crate::touch_keyboard::keep_for_next(ui.ctx());
                press(app, egui::Key::Tab);
            }
        }
        if let Some((turns, _)) = switch {
            let style = if on_switch { ui_kit::Button::Primary } else { ui_kit::Button::Normal };
            let toggle = ui_kit::button(ui, text(if turns { "Angle: on" } else { "Angle: off" }), style);
            crate::scenario::publish_target("mobile:pad:angle", toggle.rect);
            if toggle.clicked()
                && let Some(tool) = app.tool.as_mut()
            {
                crate::sketch_dims::set_rotatable(tool, !turns);
                app.mobile.switch_from = None;
                app.mobile.focus_box = Some((if turns { "Width" } else { "Angle" }, 3));
            }
        }
        if sketching {
            let constrain = ui_kit::button(ui, text("Constraints"), ui_kit::Button::Normal);
            crate::scenario::publish_target("mobile:pad:constraints", constrain.rect);
            if constrain.clicked() {
                press(app, egui::Key::Enter);
                app.mobile.group =
                    groups(app).iter().position(|group| group.commands.iter().any(|c| c.id.starts_with("sketch.constraint."))).unwrap_or_default();
                app.mobile.open = Some(Bar::Bottom);
            }
        }
        let hide = ui_kit::button(ui, text("Hide"), ui_kit::Button::Ghost);
        crate::scenario::publish_target("mobile:pad:hide", hide.rect);
        if hide.clicked() {
            crate::touch_keyboard::hide(ui.ctx());
        }
    });
    row.response.rect
}

/// Drag to move the pad. The value being typed keeps the keyboard.
fn move_handle(app: &mut SolveApp, ui: &mut egui::Ui) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(TOUCH), Sense::drag());
    grip_dots(ui, rect.center(), false);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, solidcraft_ui_text::tr_label("Move")));
    crate::scenario::publish_target("mobile:pad:move", rect);
    if response.dragged()
        && let Some(area) = ui.ctx().memory(|memory| memory.area_rect(ui.layer_id().id))
    {
        let window = ui.ctx().content_rect();
        let room = (window.max - area.size()).max(window.min);
        app.mobile.pad_at = Some((app.mobile.pad_at.unwrap_or(area.min) + response.drag_delta()).clamp(window.min, room));
        ui.ctx().request_repaint();
    }
}

/// The model over the whole window, without the desktop's panels, ribbon or status bar.
pub(crate) fn workspace(app: &mut SolveApp, ui: &mut egui::Ui) {
    let domain = ui.available_rect_before_wrap();
    app.viewport.host_confirm = None;
    Container::begin_host_windows(ui.ctx());
    app.viewport.host_windows.get_or_insert_with(Vec::new);
    app.viewport.palette_rect = None;
    if app.dialog.is_none() {
        app.viewport.dialog_rect = None;
    }
    app.ui.show_navigation_bar = false;
    crate::panel_runtime::hide_app_host(app);
    app.shell.browser = None;
    app.shell.history = None;
    app.shell.workspace_panels.clear();
    app.shell.cards.clear();
    app.shell.status_bar = None;
    crate::timeline::follow_view_pick(app);
    crate::dialogs::sync_feature_edit(app);
    app.shell.content = Some(domain);
    if domain.is_positive() && domain.is_finite() {
        crate::preview::update(app, ui.ctx());
        let mut scene = ui.new_child(egui::UiBuilder::new().id_salt("mobile_viewport").max_rect(domain));
        scene.set_clip_rect(scene.clip_rect().intersect(domain));
        app.show_workspace(&mut scene);
    }
}

/// The tabs, the open bar and the buttons that stay.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    if !app.home.open {
        sketch_status(app, ctx);
        manipulate(app, ctx);
    }
    let window = ctx.content_rect();
    if !window.is_positive() || !window.is_finite() {
        return;
    }
    if let Some(at) = app.mobile.aim {
        crosshair(ctx, at);
    }
    // A pinned bar is open already (the number pad's Constraints button asks for the tools).
    if app.mobile.open.is_some_and(|bar| app.mobile.pinned(bar)) {
        app.mobile.open = None;
    }
    let open = app.mobile.open;
    match open {
        None => {
            for (index, bar) in Bar::ALL.into_iter().enumerate() {
                if !app.mobile.pinned(bar) && tab(app, ctx, window, index, bar) {
                    app.mobile.open = Some(bar);
                    app.mobile.grip = None;
                }
            }
            essentials(app, ctx, window);
        }
        Some(bar) => {
            // A tap or a drag on the model closes the bar, and doesn't reach the model.
            let mut close = false;
            Container::new(ctx, Surface::Navigation).area(Id::unique("sc_mobile_scrim")).fixed_pos(window.min).fade_in(false).show(ctx, |ui| {
                let (_, response) = ui.allocate_exact_size(window.size(), Sense::click_and_drag());
                close = response.clicked() || response.drag_stopped();
            });
            open_bar(app, ctx, window, bar);
            if close || ctx.input(|i| i.key_pressed(egui::Key::BrowserBack)) {
                app.mobile.open = None;
            }
        }
    }
    for bar in Bar::ALL {
        // Not one already drawn this frame: the tap that pinned it would unpin it again.
        if open != Some(bar) && app.mobile.pinned(bar) {
            open_bar(app, ctx, window, bar);
        }
    }
}

/// Draw `bar`'s tab and follow the finger on it. Whether its bar should open.
fn tab(app: &mut SolveApp, ctx: &egui::Context, window: Rect, index: usize, bar: Bar) -> bool {
    let t = Tokens::get();
    let offset = app.mobile.tabs.get(index).copied().unwrap_or_default();
    let rect = bar.tab(window, offset, KNOB);
    let mut open = false;
    Container::new(ctx, Surface::Navigation)
        .area(Id::unique(("sc_mobile_tab", bar.name())))
        .order(egui::Order::Middle)
        .fixed_pos(rect.min)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_opacity(app.mobile.opacity());
            let (touch, response) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
            crate::scenario::publish_target(&format!("mobile:tab:{}", bar.name()), touch);
            // Square against the edge, a half circle on the side that faces in.
            let round = (touch.width() / 2.0) as u8;
            let mut corners = egui::CornerRadius::ZERO;
            match bar {
                Bar::Bottom => (corners.nw, corners.ne) = (round, round),
                Bar::Top => (corners.sw, corners.se) = (round, round),
                Bar::Left => (corners.ne, corners.se) = (round, round),
                Bar::Right => (corners.nw, corners.sw) = (round, round),
            }
            let edge = egui::Stroke::new(1.0, ui.visuals().weak_text_color());
            ui.painter().rect(touch, corners, t.overlay, edge, egui::StrokeKind::Inside);
            bar.glyph(ui.painter(), touch.center(), touch.width(), ui.visuals().text_color());

            open = response.clicked();
            // Read while the finger is down: egui has forgotten where it started once it lifts.
            let Some(delta) = response.total_drag_delta() else {
                if app.mobile.grip.is_some_and(|(held, _)| held == bar) {
                    app.mobile.grip = None;
                }
                return;
            };
            if app.mobile.locked || delta.length() < DECIDE {
                return;
            }
            let (length, middle, low, high) = bar.track(window);
            let from = app
                .mobile
                .grip
                .filter(|(held, _)| *held == bar)
                .map_or_else(|| ((middle + offset * length).clamp(low, high) - middle) / length, |(_, from)| from);
            app.mobile.grip = Some((bar, from));
            let at = (middle + from * length + bar.along(delta)).clamp(low, high);
            if let Some(tab) = app.mobile.tabs.get_mut(index) {
                *tab = (at - middle) / length;
            }
        });
    open
}

fn open_bar(app: &mut SolveApp, ctx: &egui::Context, window: Rect, bar: Bar) {
    let t = Tokens::get();
    let pinned = app.mobile.pinned(bar);
    let extent = app.mobile.extent(bar, window);
    let opacity = app.mobile.opacity();
    // A side bar stops short of the pinned bars above and below it.
    let room = app.mobile.room(window);
    let rect = match bar {
        Bar::Bottom => Rect::from_min_max(pos2(window.left(), window.bottom() - extent), window.max),
        Bar::Left => Rect::from_min_size(room.min, vec2(extent, room.height())),
        Bar::Right => Rect::from_min_max(pos2(room.right() - extent, room.top()), room.max),
        Bar::Top => Rect::from_min_size(window.min, vec2(window.width(), extent)),
    };
    let container = Container::new(ctx, Surface::Navigation);
    let frame = container.frame(ctx, t.panel, crate::frame::Side::Right);
    container.area(Id::unique(("sc_mobile_bar", bar.name()))).order(egui::Order::Foreground).fixed_pos(rect.min).fade_in(false).show(ctx, |ui| {
        ui.set_opacity(opacity);
        // Take presses between the buttons, so they don't close the bar.
        ui.interact(rect, ui.scope_id().with("back"), Sense::click_and_drag());
        Container::paint_frame(ui.painter(), frame, rect);
        crate::scenario::publish_rect(&format!("mobile:bar:{}", bar.name()), rect);
        // The pin takes a column of a bar across the window, and a row of one down a side.
        let mut inner = rect.shrink(t.space_12);
        // The handle on the edge that faces the model, to drag the bar larger or smaller.
        let (thick, long) = (TOUCH / 2.0, 2.0 * TOUCH);
        let (handle, across) = match bar {
            Bar::Bottom => (Rect::from_center_size(pos2(rect.center().x, rect.top() + thick / 2.0), vec2(long, thick)), true),
            Bar::Top => (Rect::from_center_size(pos2(rect.center().x, rect.bottom() - thick / 2.0), vec2(long, thick)), true),
            Bar::Left => (Rect::from_center_size(pos2(rect.right() - thick / 2.0, rect.center().y), vec2(thick, long)), false),
            Bar::Right => (Rect::from_center_size(pos2(rect.left() + thick / 2.0, rect.center().y), vec2(thick, long)), false),
        };
        match bar {
            Bar::Bottom => inner.min.y = inner.min.y.max(handle.bottom()),
            Bar::Top => inner.max.y = inner.max.y.min(handle.top()),
            Bar::Left => inner.max.x = inner.max.x.min(handle.left()),
            Bar::Right => inner.min.x = inner.min.x.max(handle.right()),
        }
        let drag = ui.interact(handle, ui.scope_id().with("resize"), Sense::drag());
        grip_dots(ui, handle.center(), across);
        drag.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, solidcraft_ui_text::tr_label("Resize")));
        crate::scenario::publish_target(&format!("mobile:resize:{}", bar.name()), handle);
        if drag.dragged() {
            let by = drag.drag_delta();
            let grown = match bar {
                Bar::Bottom => -by.y,
                Bar::Top => by.y,
                Bar::Left => by.x,
                Bar::Right => -by.x,
            };
            app.mobile.resize(bar, extent + grown);
            ui.ctx().request_repaint();
        }
        let pin = Rect::from_min_size(pos2(inner.right() - TOUCH, inner.top()), Vec2::splat(TOUCH));
        match bar {
            Bar::Bottom | Bar::Top => inner.max.x -= TOUCH + t.space_4,
            Bar::Left | Bar::Right => inner.min.y += TOUCH + t.space_4,
        }
        let mut corner = ui.new_child(egui::UiBuilder::new().id_salt("mobile_pin").max_rect(pin));
        if icon(&mut corner, TOUCH, "pin", "Keep open", &format!("pin:{}", bar.name()), pinned) {
            app.mobile.set_pinned(bar, !pinned);
            app.mobile.open = None;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        child.set_clip_rect(inner);
        match bar {
            Bar::Bottom => tools(app, &mut child),
            Bar::Left => tree(app, &mut child),
            Bar::Top => actions(app, &mut child),
            Bar::Right => inspect(app, &mut child),
        }
    });
}

/// The tool groups for what is open: the panels of the desktop ribbon's tabs.
fn tabs(app: &SolveApp) -> &'static [&'static str] {
    if app.session.active_sketch.is_some() {
        &["SKETCH"]
    } else {
        &["MODEL", "ASSEMBLE", "INSERT", "INSPECT", "ANNOTATE", "MANAGE", "SURFACE", "SHEET METAL", "WELDMENTS"]
    }
}

struct Group {
    label: String,
    commands: Vec<&'static CommandSpec>,
}

fn groups(app: &SolveApp) -> Vec<Group> {
    let mut out = Vec::new();
    for tab in tabs(app) {
        let panels = crate::toolbar::ribbon_panels(app, tab);
        // The design and sketch tabs give a group per panel; every other tab is one group.
        if matches!(*tab, "MODEL" | "SKETCH") {
            out.extend(
                panels
                    .into_iter()
                    .filter(|(_, commands, _)| !commands.is_empty())
                    .map(|(panel, commands, _)| Group { label: crate::toolbar::ribbon_label(app, panel), commands }),
            );
        } else {
            let mut commands: Vec<&'static CommandSpec> = Vec::new();
            for command in panels.into_iter().flat_map(|(_, commands, _)| commands) {
                if !commands.iter().any(|seen| seen.id == command.id) {
                    commands.push(command);
                }
            }
            if !commands.is_empty() {
                out.push(Group { label: crate::toolbar::ribbon_label(app, tab), commands });
            }
        }
    }
    out
}

fn tools(app: &mut SolveApp, ui: &mut egui::Ui) {
    let groups = groups(app);
    let current = app.mobile.group.min(groups.len().saturating_sub(1));
    egui::ScrollArea::horizontal().id_salt("mobile_groups").show(ui, |ui| {
        ui.horizontal(|ui| {
            for (index, group) in groups.iter().enumerate() {
                let style = if index == current { ui_kit::Button::SmallSelected } else { ui_kit::Button::Ghost };
                ui.spacing_mut().interact_size.y = TOUCH;
                if ui_kit::button(ui, group.label.as_str(), style).clicked() {
                    app.mobile.group = index;
                }
            }
        });
    });
    let Some(group) = groups.get(current) else { return };
    let mut chosen = None;
    egui::ScrollArea::vertical().id_salt(("mobile_tools", current)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for command in &group.commands {
                let enabled = crate::toolbar::can_start(app, &command.info(&app.session));
                if tile(ui, app.tr_label(command.label), command.icon, command.id, enabled) {
                    chosen = Some(command.id);
                }
            }
        });
    });
    if let Some(id) = chosen {
        app.mobile.open = None;
        app.start(id);
    }
}

/// Looking at the model and measuring it.
fn inspect(app: &mut SolveApp, ui: &mut egui::Ui) {
    const COMMANDS: [&str; 9] = [
        "view.fit",
        "view.home",
        "view.top",
        "view.normal_to",
        "inspect.measure",
        "inspect.section",
        "inspect.center_of_mass",
        "inspect.interference",
        "ui.properties",
    ];
    let mut chosen = None;
    egui::ScrollArea::vertical().id_salt("mobile_inspect").show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for command in COMMANDS.iter().filter_map(|id| solidcraft_engine::find_command(id)) {
                let enabled = crate::toolbar::can_start(app, &command.info(&app.session));
                if tile(ui, app.tr_label(command.label), command.icon, command.id, enabled) {
                    chosen = Some(command.id);
                }
            }
        });
    });
    if let Some(id) = chosen {
        app.mobile.open = None;
        app.start(id);
    }
}

/// An icon with its name under it.
fn tile(ui: &mut egui::Ui, label: &str, icon: &str, key: &str, enabled: bool) -> bool {
    let t = Tokens::get();
    let (rect, response) = ui.allocate_exact_size(CELL, if enabled { Sense::click() } else { Sense::hover() });
    if !ui.is_rect_visible(rect) {
        return false;
    }
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, t.radius_sm, t.hover);
    }
    let art = Rect::from_center_size(pos2(rect.center().x, rect.top() + 20.0), Vec2::splat(30.0));
    crate::icons::paint_icon(ui.painter(), art, icon, if enabled { 1.0 } else { 0.35 });
    let colour: Color32 = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    let font = egui::TextStyle::Small.resolve(ui.style());
    let galley = ui.painter().layout(label.to_owned(), font, colour, rect.width() - 4.0);
    let text = Rect::from_min_max(pos2(rect.left(), art.bottom() + 2.0), rect.max);
    ui.painter().with_clip_rect(text.intersect(ui.clip_rect())).galley(pos2(rect.center().x - galley.size().x / 2.0, text.top()), galley, colour);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    crate::scenario::publish_target(&format!("mobile:tool:{key}"), rect);
    response.clicked() && enabled
}

fn tree(app: &mut SolveApp, ui: &mut egui::Ui) {
    let half = ui.available_height() * 0.6;
    ui.allocate_ui(vec2(ui.available_width(), half), |ui| {
        egui::ScrollArea::both().id_salt("mobile_browser").show(ui, |ui| crate::browser::panel_contents(app, ui));
    });
    ui.separator();
    egui::ScrollArea::both().id_salt("mobile_history").show(ui, |ui| crate::timeline_left::panel_contents(app, ui));
}

fn actions(app: &mut SolveApp, ui: &mut egui::Ui) {
    let mut done = false;
    egui::ScrollArea::horizontal().id_salt("mobile_actions").show(ui, |ui| {
        ui.horizontal(|ui| {
            if icon(ui, TOUCH, "home", "Home", "home", false) {
                app.home.show(app.session.revision);
                done = true;
            }
            for (name, art, id) in [("Fit", "fit", "view.fit"), ("Home View", "view_home", "view.home")] {
                if icon(ui, TOUCH, art, name, id, false) {
                    app.start(id);
                    done = true;
                }
            }
            if icon(ui, TOUCH, "settings", "Preferences", "settings", false) {
                crate::prefs::open_at(app, 0);
                done = true;
            }
        });
    });
    look(app, ui);
    if done {
        app.mobile.open = None;
    }
}

/// The interface's own settings, each stepped through by tapping.
fn look(app: &mut SolveApp, ui: &mut egui::Ui) {
    let text = solidcraft_ui_text::tr_label;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = TOUCH;
        let state = &mut app.mobile;
        let setting = |ui: &mut egui::Ui, key: &str, label: String| {
            let response = ui_kit::button(ui, label, ui_kit::Button::Normal);
            crate::scenario::publish_target(&format!("mobile:action:{key}"), response.rect);
            response.clicked()
        };
        if setting(ui, "size_down", "−".to_owned()) {
            state.step_size(false);
        }
        ui.label(format!("{}: {}%", text("Size"), state.percent()));
        if setting(ui, "size_up", "+".to_owned()) {
            state.step_size(true);
        }
        if setting(ui, "opacity", format!("{}: {}%", text("Opacity"), (state.opacity() * 100.0).round())) {
            state.opacity = (state.opacity + 1) % OPACITIES.len();
        }
        if setting(ui, "lock", text(if state.locked { "Tabs: locked" } else { "Tabs: free" }).to_string()) {
            state.locked = !state.locked;
        }
        if setting(ui, "hold", text(if state.hold_box { "Hold: box" } else { "Hold: aim" }).to_string()) {
            state.hold_box = !state.hold_box;
        }
    });
}

fn icon(ui: &mut egui::Ui, side: f32, art: &str, name: &str, key: &str, lit: bool) -> bool {
    let t = Tokens::get();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    if lit || response.hovered() {
        ui.painter().rect_filled(rect, t.radius_sm, t.hover);
    }
    if lit {
        ui.painter().rect_stroke(rect, t.radius_sm, ui.visuals().selection.stroke, egui::StrokeKind::Inside);
    }
    if art == "recent" {
        // No drawing of its own: three dots.
        for x in [-10.0, 0.0, 10.0] {
            ui.painter().circle_filled(rect.center() + vec2(x, 0.0), 3.0, ui.visuals().text_color());
        }
    } else if art == "pin" {
        // Nor this: a drawing pin.
        let colour = ui.visuals().text_color();
        ui.painter().circle_filled(rect.center() - vec2(0.0, 5.0), 7.0, colour);
        ui.painter().line_segment([rect.center() + vec2(0.0, 2.0), rect.center() + vec2(0.0, 13.0)], egui::Stroke::new(2.0, colour));
    } else if art == "keys" {
        // Nor this: a keyboard.
        let colour = ui.visuals().text_color();
        let board = Rect::from_center_size(rect.center(), vec2(30.0, 20.0));
        ui.painter().rect_stroke(board, 3.0, egui::Stroke::new(1.5, colour), egui::StrokeKind::Inside);
        for (x, y) in [(-8.0, -4.0), (0.0, -4.0), (8.0, -4.0)] {
            ui.painter().circle_filled(rect.center() + vec2(x, y), 1.5, colour);
        }
        ui.painter().rect_filled(Rect::from_center_size(rect.center() + vec2(0.0, 4.0), vec2(16.0, 3.0)), 1.0, colour);
    } else {
        crate::icons::paint_icon(ui.painter(), rect.shrink(side / 4.0), find_icon(art), 1.0);
    }
    let label = solidcraft_ui_text::tr_label(name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    crate::scenario::publish_target(&format!("mobile:action:{key}"), rect);
    response.clicked()
}

/// A command's own icon where `name` is a command id's, else `name` itself.
fn find_icon(name: &str) -> &str {
    match name {
        "fit" => solidcraft_engine::find_command("view.fit").map_or(name, |c| c.icon),
        "view_home" => solidcraft_engine::find_command("view.home").map_or(name, |c| c.icon),
        _ => name,
    }
}

/// Select, undo, redo, command search and the recent tools: what stays on screen.
fn essentials(app: &mut SolveApp, ctx: &egui::Context, window: Rect) {
    // On a short window a pad docked at the bottom takes this room.
    let docked = app.mobile.pad_at.is_none() && app.mobile.strip_at.is_none();
    if app.home.open || (!tall(window) && docked && app.mobile.pad_top == Some(false)) {
        return;
    }
    let t = Tokens::get();
    let sketching = app.session.active_sketch.is_some();
    let count = 6 + usize::from(sketching);
    // As large as asked, and never wider than the window.
    let grip = TOUCH / 2.0;
    let fits = (window.width() - 2.0 * t.space_12 - 2.0 * t.space_4 - count as f32 * t.space_4 - grip) / count as f32;
    let side = TOUCH.min(fits);
    let opacity = app.mobile.opacity();
    let size = strip_size(count, side) + vec2(grip + t.space_4, 0.0);
    let usual = pos2(window.left() + t.space_12, window.bottom() - app.mobile.lift(window) - size.y);
    let room = (window.max - size).max(window.min);
    let rect = Rect::from_min_size(app.mobile.strip_at.unwrap_or(usual).clamp(window.min, room), size);
    let recent: Vec<&'static CommandSpec> = app
        .mobile
        .recent
        .get(usize::from(app.session.active_sketch.is_some()))
        .into_iter()
        .flatten()
        .filter_map(|id| solidcraft_engine::find_command(id))
        .collect();
    strip(ctx, "sc_mobile_essentials", rect, opacity, |row| {
        let (handle, drag) = row.allocate_exact_size(vec2(grip, side), Sense::drag());
        grip_dots(row, handle.center(), false);
        drag.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, solidcraft_ui_text::tr_label("Move")));
        crate::scenario::publish_target("mobile:strip:move", handle);
        if drag.dragged() {
            app.mobile.strip_at = Some((rect.min + drag.drag_delta()).clamp(window.min, room));
            row.ctx().request_repaint();
        }
        if sketching
            && let Some(finish) = solidcraft_engine::find_command("sketch.finish")
            && icon(row, side, finish.icon, finish.label, finish.id, true)
        {
            app.start(finish.id);
        }
        if icon(row, side, "select", "Select", "select", app.tool.is_none()) {
            select(app);
        }
        if icon(row, side, "undo", "Undo", "undo", false) {
            FileAction::Undo.run(app);
        }
        if icon(row, side, "redo", "Redo", "redo", false) {
            FileAction::Redo.run(app);
        }
        if icon(row, side, "search", "Search commands", "search", false) {
            app.start("ui.palette");
        }
        for (drawer, art, name) in [(Drawer::Recent, "recent", "Recent tools"), (Drawer::Keys, "keys", "Keys")] {
            let out = app.mobile.drawer == Some(drawer);
            if icon(row, side, art, name, art, out) {
                app.mobile.drawer = (!out).then_some(drawer);
            }
        }
    });
    match app.mobile.drawer {
        Some(Drawer::Recent) if !recent.is_empty() => recent_row(app, ctx, rect, recent),
        Some(Drawer::Keys) => key_row(app, ctx, rect),
        _ => {}
    }
}

fn recent_row(app: &mut SolveApp, ctx: &egui::Context, below: Rect, recent: Vec<&'static CommandSpec>) {
    let size = strip_size(recent.len(), TOUCH);
    let opacity = app.mobile.opacity();
    let drawer = beside(ctx, below, size);
    strip(ctx, "sc_mobile_recent", drawer, opacity, |row| {
        for command in recent {
            let running = app.tool.as_ref().is_some_and(|tool| tool.cmd == command.id);
            if icon(row, TOUCH, command.icon, command.label, command.id, running) {
                app.mobile.drawer = None;
                app.start(command.id);
            }
        }
    });
}

/// Where a drawer of `size` opens from the floating bar at `bar`: above it, else below, and
/// inside the window.
fn beside(ctx: &egui::Context, bar: Rect, size: Vec2) -> Rect {
    let window = ctx.content_rect();
    let gap = Tokens::get().space_4;
    let above = bar.top() - gap - size.y;
    let top = if above >= window.top() { above } else { bar.bottom() + gap };
    Rect::from_min_size(pos2(bar.left().min(window.right() - size.x).max(window.left()), top), size)
}

/// Esc, Delete and Enter, and Shift and Ctrl to latch.
fn key_row(app: &mut SolveApp, ctx: &egui::Context, below: Rect) {
    let size = strip_size(5, TOUCH);
    let opacity = app.mobile.opacity();
    let rect = beside(ctx, below, size);
    strip(ctx, "sc_mobile_keys", rect, opacity, |row| {
        if key(row, "Esc", "esc", false) {
            press(app, egui::Key::Escape);
        }
        if key(row, "Shift", "shift", app.mobile.held.shift) {
            app.mobile.held.shift = !app.mobile.held.shift;
        }
        if key(row, "Ctrl", "ctrl", app.mobile.held.ctrl) {
            let on = !app.mobile.held.ctrl;
            // Ctrl is the command key everywhere a phone runs.
            (app.mobile.held.ctrl, app.mobile.held.command) = (on, on);
        }
        if key(row, "Del", "delete", false) {
            press(app, egui::Key::Delete);
        }
        if key(row, "Enter", "enter", false) {
            press(app, egui::Key::Enter);
        }
    });
}

/// A key with its name on it, lit while latched.
fn key(ui: &mut egui::Ui, name: &str, id: &str, lit: bool) -> bool {
    let style = if lit { ui_kit::Button::SmallSelected } else { ui_kit::Button::Ghost };
    ui.spacing_mut().interact_size = Vec2::splat(TOUCH);
    let response = ui.allocate_ui(Vec2::splat(TOUCH), |ui| ui_kit::button(ui, name, style)).inner;
    crate::scenario::publish_target(&format!("mobile:action:{id}"), response.rect);
    response.clicked()
}

/// The room a floating row of `buttons` takes.
fn strip_size(buttons: usize, side: f32) -> Vec2 {
    let t = Tokens::get();
    let count = buttons as f32;
    vec2(count * side + (count - 1.0) * t.space_4 + 2.0 * t.space_4, side + 2.0 * t.space_4)
}

/// A floating row of buttons at `rect`.
fn strip(ctx: &egui::Context, id: &str, rect: Rect, opacity: f32, add: impl FnOnce(&mut egui::Ui)) {
    let t = Tokens::get();
    let container = Container::new(ctx, Surface::Navigation);
    let frame = container.frame(ctx, t.overlay, crate::frame::Side::Right);
    container.area(Id::unique(id)).order(egui::Order::Foreground).fixed_pos(rect.min).fade_in(false).show(ctx, |ui| {
        ui.set_opacity(opacity);
        let (outer, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
        Container::paint_frame(ui.painter(), frame, outer);
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(outer.shrink(t.space_4)).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row.spacing_mut().item_spacing.x = t.space_4;
        add(&mut row);
    });
}
