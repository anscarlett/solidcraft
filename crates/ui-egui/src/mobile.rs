//! The mobile interface (fork): the model fills the window, tools wait in bars that are swiped
//! in from an edge, and only undo, redo and command search stay on screen.
//!
//! Bottom: tools. Left: model tree and history. Top: document and view actions. Right: looking and
//! measuring. Android's own edge gestures sit at the window's very edges, so every swipe may start
//! a little way in, where a handle shows.

use egui::{Color32, Id, Rect, Sense, Vec2, pos2, vec2};
use solidcraft_engine::CommandSpec;
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::toolbar::FileAction;
use crate::ui_kit::{self, Container, Surface};

/// How far in from each edge a swipe may start: past what Android keeps for its status bar, home
/// gesture and Back swipe.
const SIDE_STRIP: f32 = 56.0;
const TOP_STRIP: f32 = 72.0;
const BOTTOM_STRIP: f32 = 88.0;
/// How far the buttons that stay sit above the bottom edge, clear of the home gesture.
const ESSENTIALS_LIFT: f32 = 48.0;
/// How far inward a finger must travel before the bar opens (or closes).
const SWIPE: f32 = 32.0;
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

    fn strip(self, window: Rect) -> Rect {
        // The side strips stop short of the top and bottom ones.
        let (top, bottom) = (window.top() + TOP_STRIP, window.bottom() - BOTTOM_STRIP);
        match self {
            Bar::Bottom => Rect::from_min_max(pos2(window.left(), bottom), window.max),
            Bar::Top => Rect::from_min_max(window.min, pos2(window.right(), top)),
            Bar::Left => Rect::from_min_max(pos2(window.left(), top), pos2(window.left() + SIDE_STRIP, bottom)),
            Bar::Right => Rect::from_min_max(pos2(window.right() - SIDE_STRIP, top), pos2(window.right(), bottom)),
        }
    }

    /// Where to draw the handle that shows a swipe can start here, clear of Android's gestures.
    fn handle(self, window: Rect) -> Rect {
        let (flat, upright) = (vec2(40.0, 4.0), vec2(4.0, 40.0));
        let middle = window.center();
        match self {
            Bar::Bottom => Rect::from_center_size(pos2(middle.x, window.bottom() - 64.0), flat),
            Bar::Top => Rect::from_center_size(pos2(middle.x, window.top() + 48.0), flat),
            Bar::Left => Rect::from_center_size(pos2(window.left() + 32.0, middle.y), upright),
            Bar::Right => Rect::from_center_size(pos2(window.right() - 32.0, middle.y), upright),
        }
    }
}

#[derive(Default)]
pub struct State {
    /// Whether this interface replaces the desktop one.
    pub on: bool,
    pub open: Option<Bar>,
    /// The tool group shown in the bottom bar.
    group: usize,
}

impl State {
    /// On for Android, and on a desktop with `SOLIDCRAFT_MOBILE` set, to try layouts there.
    pub(crate) fn detect() -> Self {
        let on = cfg!(target_os = "android") || std::env::var_os("SOLIDCRAFT_MOBILE").is_some();
        Self { on, ..Self::default() }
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

/// The edge strips, the open bar and the buttons that stay.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let window = ctx.content_rect();
    if !window.is_positive() || !window.is_finite() {
        return;
    }
    match app.mobile.open {
        None => {
            for bar in Bar::ALL {
                if swiped(ctx, ("sc_mobile_strip", bar.name()), bar.strip(window), bar.handle(window), |delta| bar.inward(delta)) {
                    app.mobile.open = Some(bar);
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

/// Whether a drag from `strip` has travelled far enough in the direction `along` measures.
fn swiped(ctx: &egui::Context, id: (&str, &str), strip: Rect, handle: Rect, along: impl Fn(Vec2) -> f32) -> bool {
    let mut done = false;
    Container::new(ctx, Surface::Navigation).area(Id::unique(id)).order(egui::Order::Middle).fixed_pos(strip.min).fade_in(false).show(ctx, |ui| {
        let (rect, response) = ui.allocate_exact_size(strip.size(), Sense::drag());
        crate::scenario::publish_target(&format!("mobile:strip:{}", id.1), rect);
        ui.painter().rect_filled(handle, 2.0, ui.visuals().weak_text_color());
        // Measured while the finger is down: egui has forgotten where it started once it lifts.
        done = response.total_drag_delta().is_some_and(|delta| along(delta) >= SWIPE);
    });
    done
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
            if icon(ui, "home", "Home", "home") {
                app.home.show(app.session.revision);
                done = true;
            }
            for (name, art, id) in [("Fit", "fit", "view.fit"), ("Home View", "view_home", "view.home")] {
                if icon(ui, art, name, id) {
                    app.start(id);
                    done = true;
                }
            }
            if icon(ui, "settings", "Preferences", "settings") {
                crate::prefs::open_at(app, 0);
                done = true;
            }
        });
    });
    if done {
        app.mobile.open = None;
    }
}

fn icon(ui: &mut egui::Ui, art: &str, name: &str, key: &str) -> bool {
    let t = Tokens::get();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(TOUCH), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, t.radius_sm, t.hover);
    }
    let art = find_icon(art);
    crate::icons::paint_icon(ui.painter(), rect.shrink(t.space_12), art, 1.0);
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

/// Undo, redo and command search: what stays on screen.
fn essentials(app: &mut SolveApp, ctx: &egui::Context, window: Rect) {
    if app.home.open {
        return;
    }
    let t = Tokens::get();
    let size = vec2(3.0 * TOUCH + 2.0 * t.space_4 + 2.0 * t.space_4, TOUCH + 2.0 * t.space_4);
    let rect = Rect::from_min_size(pos2(window.left() + Tokens::get().space_12, window.bottom() - ESSENTIALS_LIFT - size.y), size);
    let container = Container::new(ctx, Surface::Navigation);
    let frame = container.frame(ctx, t.overlay, crate::frame::Side::Right);
    container.area(Id::unique("sc_mobile_essentials")).order(egui::Order::Foreground).fixed_pos(rect.min).fade_in(false).show(ctx, |ui| {
        let (outer, _) = ui.allocate_exact_size(size, Sense::hover());
        Container::paint_frame(ui.painter(), frame, outer);
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(outer.shrink(t.space_4)).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row.spacing_mut().item_spacing.x = t.space_4;
        if icon(&mut row, "undo", "Undo", "undo") {
            FileAction::Undo.run(app);
        }
        if icon(&mut row, "redo", "Redo", "redo") {
            FileAction::Redo.run(app);
        }
        if icon(&mut row, "search", "Search commands", "search") {
            app.start("ui.palette");
        }
    });
}
