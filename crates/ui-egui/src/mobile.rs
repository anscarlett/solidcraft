//! The mobile interface (fork): the model fills the window, tools wait in bars that are swiped
//! in from an edge. Select, undo, redo, command search, the last tools used and a row of keys stay on screen.
//!
//! Each edge has a thumb tab: pull it inward, or tap it, to open that edge's bar, and slide it
//! along the edge to put it where the thumb rests. Bottom: tools. Left: model tree and history.
//! Top: document and view actions. Right: looking and measuring.
//!
//! A phone has no Shift key, so a tap on geometry adds it to the selection or takes it out again
//! (constraints need two picks), and a tap on empty space clears.

use egui::{Color32, Id, Rect, Sense, Vec2, pos2, vec2};
use solidcraft_engine::CommandSpec;
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::toolbar::FileAction;
use crate::ui_kit::{self, Container, Surface};

/// How far the buttons that stay sit above the bottom edge: clear of the bottom tab.
const ESSENTIALS_LIFT: f32 = 56.0;
/// How many tools the recent drawer holds.
const RECENT: usize = 5;
/// How far inward a finger must pull a tab before its bar opens.
const SWIPE: f32 = 32.0;
/// How far a finger moves before a tab decides whether it is being pulled or slid.
const DECIDE: f32 = 8.0;
/// A tab's length along its edge.
const TAB: f32 = 80.0;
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

    /// How far `delta` moves into the window from this bar's edge.
    fn inward(self, delta: Vec2) -> f32 {
        match self {
            Bar::Bottom => -delta.y,
            Bar::Left => delta.x,
            Bar::Top => delta.y,
            Bar::Right => -delta.x,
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

    /// The part of the window that takes the finger, against its edge.
    fn tab(self, window: Rect, offset: f32) -> Rect {
        let (length, middle, low, high) = self.track(window);
        let at = (middle + offset * length).clamp(low, high);
        let (flat, upright) = (vec2(TAB, TOUCH), vec2(40.0, TAB));
        match self {
            Bar::Bottom => Rect::from_center_size(pos2(at, window.bottom() - TOUCH / 2.0), flat),
            Bar::Top => Rect::from_center_size(pos2(at, window.top() + TOUCH / 2.0), flat),
            Bar::Left => Rect::from_center_size(pos2(window.left() + 20.0, at), upright),
            Bar::Right => Rect::from_center_size(pos2(window.right() - 20.0, at), upright),
        }
    }

    /// The tab as drawn, inside the part that takes the finger.
    fn face(self, tab: Rect) -> Rect {
        match self {
            Bar::Bottom => Rect::from_min_size(pos2(tab.center().x - 36.0, tab.bottom() - 20.0), vec2(72.0, 20.0)),
            Bar::Top => Rect::from_min_size(pos2(tab.center().x - 36.0, tab.top()), vec2(72.0, 20.0)),
            Bar::Left => Rect::from_min_size(pos2(tab.left(), tab.center().y - 36.0), vec2(20.0, 72.0)),
            Bar::Right => Rect::from_min_size(pos2(tab.right() - 20.0, tab.center().y - 36.0), vec2(20.0, 72.0)),
        }
    }
}

/// A finger on a tab.
#[derive(Clone, Copy)]
enum Grip {
    Pull,
    /// Sliding along the edge, from this offset.
    Slide(f32),
}

#[derive(Default)]
pub struct State {
    /// Whether this interface replaces the desktop one.
    pub on: bool,
    pub open: Option<Bar>,
    /// Where each tab sits, in the order of `Bar::ALL`: how far from the middle of its edge, as a
    /// part of the edge's length.
    tabs: [f32; 4],
    grip: Option<(Bar, Grip)>,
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
        format!("{tabs}\n{}\n{}\n{hold}", model.join(" "), sketch.join(" "))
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

/// What a phone adds under a number pad: Next, to the following value box, and Constraints,
/// which enters the value and opens the sketch's constraint tools. Returns the room they took.
pub(crate) fn pad_extras(app: &mut SolveApp, ui: &mut egui::Ui) -> Rect {
    let sketching = app.session.active_sketch.is_some();
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = TOUCH;
        let next = ui_kit::button(ui, solidcraft_ui_text::tr_label("Next"), ui_kit::Button::Normal);
        crate::scenario::publish_target("mobile:pad:next", next.rect);
        if next.clicked() {
            crate::touch_keyboard::keep_for_next(ui.ctx());
            press(app, egui::Key::Tab);
        }
        if sketching {
            let constrain = ui_kit::button(ui, solidcraft_ui_text::tr_label("Constraints"), ui_kit::Button::Normal);
            crate::scenario::publish_target("mobile:pad:constraints", constrain.rect);
            if constrain.clicked() {
                press(app, egui::Key::Enter);
                app.mobile.group =
                    groups(app).iter().position(|group| group.commands.iter().any(|c| c.id.starts_with("sketch.constraint."))).unwrap_or_default();
                app.mobile.open = Some(Bar::Bottom);
            }
        }
    });
    row.response.rect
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
    let window = ctx.content_rect();
    if !window.is_positive() || !window.is_finite() {
        return;
    }
    if let Some(at) = app.mobile.aim {
        crosshair(ctx, at);
    }
    match app.mobile.open {
        None => {
            for (index, bar) in Bar::ALL.into_iter().enumerate() {
                if tab(app, ctx, window, index, bar) {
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
}

/// Draw `bar`'s tab and follow the finger on it. Whether its bar should open.
fn tab(app: &mut SolveApp, ctx: &egui::Context, window: Rect, index: usize, bar: Bar) -> bool {
    let t = Tokens::get();
    let offset = app.mobile.tabs.get(index).copied().unwrap_or_default();
    let rect = bar.tab(window, offset);
    let mut open = false;
    let container = Container::new(ctx, Surface::Navigation);
    let frame = container.frame(ctx, t.overlay, crate::frame::Side::Right);
    container.area(Id::unique(("sc_mobile_tab", bar.name()))).order(egui::Order::Middle).fixed_pos(rect.min).fade_in(false).show(ctx, |ui| {
        let (touch, response) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
        crate::scenario::publish_target(&format!("mobile:tab:{}", bar.name()), touch);
        let face = bar.face(touch);
        Container::paint_frame(ui.painter(), frame, face);
        let grip = if face.width() > face.height() { vec2(32.0, 4.0) } else { vec2(4.0, 32.0) };
        ui.painter().rect_filled(Rect::from_center_size(face.center(), grip), 2.0, ui.visuals().weak_text_color());

        open = response.clicked();
        // Read while the finger is down: egui has forgotten where it started once it lifts.
        let Some(delta) = response.total_drag_delta() else {
            if app.mobile.grip.is_some_and(|(held, _)| held == bar) {
                app.mobile.grip = None;
            }
            return;
        };
        let (length, middle, low, high) = bar.track(window);
        let held = app.mobile.grip.filter(|(held, _)| *held == bar).map(|(_, grip)| grip);
        let grip = held.or_else(|| {
            (delta.length() >= DECIDE).then(|| {
                if bar.along(delta).abs() > bar.inward(delta).abs() {
                    Grip::Slide(((middle + offset * length).clamp(low, high) - middle) / length)
                } else {
                    Grip::Pull
                }
            })
        });
        app.mobile.grip = grip.map(|grip| (bar, grip));
        match grip {
            Some(Grip::Pull) => open = bar.inward(delta) >= SWIPE,
            Some(Grip::Slide(from)) => {
                let at = (middle + from * length + bar.along(delta)).clamp(low, high);
                if let Some(tab) = app.mobile.tabs.get_mut(index) {
                    *tab = (at - middle) / length;
                }
            }
            None => {}
        }
    });
    open
}

fn open_bar(app: &mut SolveApp, ctx: &egui::Context, window: Rect, bar: Bar) {
    let t = Tokens::get();
    let side = (window.width() * 0.85).min(340.0);
    let rect = match bar {
        Bar::Bottom => Rect::from_min_max(pos2(window.left(), window.bottom() - (window.height() * 0.5).min(300.0)), window.max),
        Bar::Left => Rect::from_min_size(window.min, vec2(side, window.height())),
        Bar::Right => Rect::from_min_max(pos2(window.right() - side, window.top()), window.max),
        Bar::Top => Rect::from_min_size(window.min, vec2(window.width(), TOUCH + 2.0 * t.space_12)),
    };
    let container = Container::new(ctx, Surface::Navigation);
    let frame = container.frame(ctx, t.panel, crate::frame::Side::Right);
    container.area(Id::unique("sc_mobile_bar")).order(egui::Order::Foreground).fixed_pos(rect.min).fade_in(false).show(ctx, |ui| {
        // Take presses between the buttons, so they don't close the bar.
        ui.interact(rect, ui.scope_id().with("back"), Sense::click_and_drag());
        Container::paint_frame(ui.painter(), frame, rect);
        crate::scenario::publish_rect(&format!("mobile:bar:{}", bar.name()), rect);
        let inner = rect.shrink(t.space_12);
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
    let galley = ui.painter().layout(label.to_owned(), font, colour, CELL.x - 4.0);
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
            if icon(ui, "home", "Home", "home", false) {
                app.home.show(app.session.revision);
                done = true;
            }
            for (name, art, id) in [("Fit", "fit", "view.fit"), ("Home View", "view_home", "view.home")] {
                if icon(ui, art, name, id, false) {
                    app.start(id);
                    done = true;
                }
            }
            let hold = if app.mobile.hold_box { "Hold: box" } else { "Hold: aim" };
            ui.spacing_mut().interact_size.y = TOUCH;
            let toggle = ui_kit::button(ui, solidcraft_ui_text::tr_label(hold), ui_kit::Button::Normal);
            crate::scenario::publish_target("mobile:action:hold", toggle.rect);
            if toggle.clicked() {
                app.mobile.hold_box = !app.mobile.hold_box;
            }
            if icon(ui, "settings", "Preferences", "settings", false) {
                crate::prefs::open_at(app, 0);
                done = true;
            }
        });
    });
    if done {
        app.mobile.open = None;
    }
}

fn icon(ui: &mut egui::Ui, art: &str, name: &str, key: &str, lit: bool) -> bool {
    let t = Tokens::get();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(TOUCH), Sense::click());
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
        crate::icons::paint_icon(ui.painter(), rect.shrink(t.space_12), find_icon(art), 1.0);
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
    if app.home.open {
        return;
    }
    let t = Tokens::get();
    let size = strip_size(6);
    let rect = Rect::from_min_size(pos2(window.left() + t.space_12, window.bottom() - ESSENTIALS_LIFT - size.y), size);
    let recent: Vec<&'static CommandSpec> = app
        .mobile
        .recent
        .get(usize::from(app.session.active_sketch.is_some()))
        .into_iter()
        .flatten()
        .filter_map(|id| solidcraft_engine::find_command(id))
        .collect();
    strip(ctx, "sc_mobile_essentials", rect, |row| {
        if icon(row, "select", "Select", "select", app.tool.is_none()) {
            select(app);
        }
        if icon(row, "undo", "Undo", "undo", false) {
            FileAction::Undo.run(app);
        }
        if icon(row, "redo", "Redo", "redo", false) {
            FileAction::Redo.run(app);
        }
        if icon(row, "search", "Search commands", "search", false) {
            app.start("ui.palette");
        }
        for (drawer, art, name) in [(Drawer::Recent, "recent", "Recent tools"), (Drawer::Keys, "keys", "Keys")] {
            let out = app.mobile.drawer == Some(drawer);
            if icon(row, art, name, art, out) {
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
    let t = Tokens::get();
    let size = strip_size(recent.len());
    let drawer = Rect::from_min_size(pos2(below.left(), below.top() - t.space_4 - size.y), size);
    strip(ctx, "sc_mobile_recent", drawer, |row| {
        for command in recent {
            let running = app.tool.as_ref().is_some_and(|tool| tool.cmd == command.id);
            if icon(row, command.icon, command.label, command.id, running) {
                app.mobile.drawer = None;
                app.start(command.id);
            }
        }
    });
}

/// Esc, Delete and Enter, and Shift and Ctrl to latch.
fn key_row(app: &mut SolveApp, ctx: &egui::Context, below: Rect) {
    let t = Tokens::get();
    let size = strip_size(5);
    let rect = Rect::from_min_size(pos2(below.left(), below.top() - t.space_4 - size.y), size);
    strip(ctx, "sc_mobile_keys", rect, |row| {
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
fn strip_size(buttons: usize) -> Vec2 {
    let t = Tokens::get();
    let count = buttons as f32;
    vec2(count * TOUCH + (count - 1.0) * t.space_4 + 2.0 * t.space_4, TOUCH + 2.0 * t.space_4)
}

/// A floating row of buttons at `rect`.
fn strip(ctx: &egui::Context, id: &str, rect: Rect, add: impl FnOnce(&mut egui::Ui)) {
    let t = Tokens::get();
    let container = Container::new(ctx, Surface::Navigation);
    let frame = container.frame(ctx, t.overlay, crate::frame::Side::Right);
    container.area(Id::unique(id)).order(egui::Order::Foreground).fixed_pos(rect.min).fade_in(false).show(ctx, |ui| {
        let (outer, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
        Container::paint_frame(ui.painter(), frame, outer);
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(outer.shrink(t.space_4)).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row.spacing_mut().item_spacing.x = t.space_4;
        add(&mut row);
    });
}
