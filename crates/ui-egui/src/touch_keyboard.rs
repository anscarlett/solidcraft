//! The on-screen keyboard on a tablet or a phone (#24022). A field that takes the keyboard by
//! itself (a sketch tool's value box, a dialog's first value) asks the platform for text input,
//! and on a touch screen that brings up the system keyboard over half the screen. While the app
//! is used with a finger or a pen, a focused field asks for nothing until you tap it; then a
//! value field gets the number pad under it, and any other text field the system keyboard. The
//! pad's Keyboard key hands that field over to the system keyboard. A mouse keeps today's
//! behaviour, and so does a hardware keyboard (its keys still reach the focused field).
//!
//! The pad's keys reach the field as the keys they stand for, next frame, so every field edits
//! as if they were typed. The sketch dimension box draws its own pad (`dim_view`).

use egui::{Event, Key, Modifiers, Pos2, Rect, vec2};

use crate::SolveApp;
use crate::input_sources::Source;
use crate::ui_kit::{Container, PadKey, Surface};
use solidcraft_theme::Tokens;

/// How wide the pad is: four keys a fingertip can hit.
const PAD_WIDTH: f32 = 220.0;

#[derive(Clone, Copy, Default)]
struct State {
    /// The focused field tapped with a finger or a pen: it may have its pad or the keyboard.
    tapped: Option<egui::Id>,
    /// The value field whose pad gave way to the system keyboard.
    keyboard: Option<egui::Id>,
    /// egui's focus rule from before the pad showed: a tap on the pad keeps the field's keyboard.
    surrender_before: Option<egui::SurrenderFocusOn>,
}

/// Frames a phone's pad can be away and come back where it was.
const PAD_GAP: u8 = 4;

fn state_id() -> egui::Id {
    egui::Id::unique("sc_touch_keyboard")
}

/// Let the focused field `id` have the system keyboard, as if it had been tapped (the dimension
/// box's own pad handing over).
pub(crate) fn allow(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<State>(state_id()).tapped = Some(id));
}

fn hide_id() -> egui::Id {
    egui::Id::unique("sc_touch_keyboard_hide")
}

/// The pad's Hide key was tapped: it stays away until the field is tapped again.
pub(crate) fn hide(ctx: &egui::Context) {
    if let Some(field) = ctx.memory(|memory| memory.focused()) {
        ctx.data_mut(|data| data.insert_temp(hide_id(), field));
    }
}

/// The field a pad's Next key left: the one it lands on has the pad too, without a tap.
fn next_id() -> egui::Id {
    egui::Id::unique("sc_touch_keyboard_next")
}

/// The pad's Next key was tapped.
pub(crate) fn keep_for_next(ctx: &egui::Context) {
    if let Some(from) = ctx.memory(|memory| memory.focused()) {
        ctx.data_mut(|data| data.insert_temp(next_id(), from));
    }
}

/// After the frame: the number pad under a tapped value field, and no system keyboard for a
/// field that hasn't been tapped, while the app is used with a finger or a pen.
pub(crate) fn hold(app: &mut SolveApp, ctx: &egui::Context) {
    let mut s = ctx.data(|data| data.get_temp::<State>(state_id())).unwrap_or_default();
    // A phone's host reports no pointer sources, and everything there is by hand.
    let by_hand = app.mobile.on || matches!(app.pointers.latest(), Some((Source::Touch | Source::Pen, _)));
    let focused = ctx.memory(|memory| memory.focused());
    s.tapped = s.tapped.filter(|id| Some(*id) == focused);
    s.keyboard = s.keyboard.filter(|id| Some(*id) == focused);
    let from = ctx.data(|data| data.get_temp::<egui::Id>(next_id()));
    if let (Some(from), Some(to)) = (from, focused)
        && from != to
    {
        s.tapped = Some(to);
        ctx.data_mut(|data| data.remove::<egui::Id>(next_id()));
    }
    let mut pad = None;
    if let Some(id) = focused.filter(|_| by_hand) {
        // Not `read_response`: working out a response gives up the field's keyboard on a press
        // elsewhere, a press on the pad included.
        let field = ctx.viewport(|v| v.this_pass.widgets.get(id).or_else(|| v.prev_pass.widgets.get(id)).map(|w| w.rect));
        let tap = ctx.input(|i| (i.pointer.any_pressed() || i.pointer.any_released()).then(|| i.pointer.interact_pos()).flatten());
        if tap.zip(field).is_some_and(|(p, r)| r.contains(p)) {
            s.tapped = Some(id);
            ctx.data_mut(|data| data.remove::<egui::Id>(hide_id()));
        }
        // A phone's pad opens by itself on a value field, but not for a move: the finger is for
        // its arrows and rings, which the pad would cover.
        let moving = matches!(app.dialog.as_ref().map(|d| &d.kind), Some(crate::dialogs::Kind::Move { .. }));
        let by_itself = app.mobile.on && !moving && ctx.data(|data| data.get_temp::<egui::Id>(hide_id())) != Some(id);
        let asked = s.tapped == Some(id) || by_itself;
        let wants_pad = asked && s.keyboard != Some(id) && crate::ui_kit::focused_value_field(ctx) == Some(id);
        if let Some(field) = field.filter(|_| wants_pad) {
            let (key, rect) = show_pad(app, ctx, field);
            pad = Some((rect, field));
            if key == Some(PadKey::Keyboard) {
                s.keyboard = Some(id);
            }
            app.synthetic.extend(key.map(pad_events).unwrap_or_default());
        }
        // On a phone a value field keeps to the pad (its Keyboard key, or none while hidden);
        // any other field takes the system keyboard.
        let padded = app.mobile.on && crate::ui_kit::focused_value_field(ctx) == Some(id) && s.keyboard != Some(id);
        if (s.tapped != Some(id) && !app.mobile.on) || pad.is_some() || padded {
            ctx.output_mut(|o| o.ime = None);
        }
    }
    app.mobile.pad_gap = if pad.is_some() { 0 } else { app.mobile.pad_gap.saturating_add(1) };
    if app.mobile.pad_gap > PAD_GAP {
        app.mobile.pad_top = None;
    } else if app.mobile.pad_top.is_some() && pad.is_none() {
        ctx.request_repaint();
    }
    // While the pad shows, a press on it doesn't take the keyboard from the field; a press
    // anywhere else does, as egui's own rule would.
    match (pad.is_some(), s.surrender_before) {
        (true, None) => {
            s.surrender_before = Some(ctx.options(|o| o.input_options.surrender_focus_on));
            ctx.options_mut(|o| o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Never);
        }
        (false, Some(before)) => {
            s.surrender_before = None;
            ctx.options_mut(|o| o.input_options.surrender_focus_on = before);
        }
        _ => {}
    }
    if let (Some((rect, field)), Some(id)) = (pad.filter(|_| !(app.mobile.on && app.tool.is_some())), focused)
        && let Some(p) = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten())
        && !rect.contains(p)
        && !field.contains(p)
    {
        ctx.memory_mut(|memory| memory.surrender_focus(id));
    }
    ctx.data_mut(|data| data.insert_temp(state_id(), s));
}

/// The pad under `field` (above it when there's no room below), kept on screen; the key tapped,
/// and where the pad is.
fn show_pad(app: &mut SolveApp, ctx: &egui::Context, field: Rect) -> (Option<PadKey>, Rect) {
    let area = egui::Id::unique("sc_number_pad_area");
    let t = Tokens::get();
    let size = ctx.memory(|m| m.area_rect(area)).map_or(vec2(PAD_WIDTH, 8.0 * 44.0), |r| r.size());
    let screen = ctx.content_rect();
    let gap = t.space_4;
    let below = field.bottom() + gap;
    let y = if below + size.y <= screen.bottom() { below } else { (field.top() - gap - size.y).max(screen.top()) };
    let x = field.left().min(screen.right() - size.x).max(screen.left());
    let (at, pivot) = if let Some(at) = app.mobile.pad_at.filter(|_| app.mobile.on) {
        (at, egui::Align2::LEFT_TOP)
    } else if app.mobile.on {
        // A phone's pad stays put: the boxes it types into move as their values change.
        let top = *app.mobile.pad_top.get_or_insert(field.center().y > screen.center().y);
        crate::mobile::dock(app.mobile.pad_room(screen), top)
    } else {
        (Pos2::new(x, y), egui::Align2::LEFT_TOP)
    };
    let shown = Container::new(ctx, Surface::Popup).area(area).pivot(pivot).fixed_pos(at).order(egui::Order::Foreground).show(ctx, |ui| {
        let frame = Container::popup_frame(ui.style()).fill(t.dialog_body).inner_margin(t.space_4);
        Container::show_backing(ui, frame, |ui| {
            ui.set_width(PAD_WIDTH);
            let key = if app.mobile.on { crate::ui_kit::number_pad_without_units(ui).0 } else { crate::ui_kit::number_pad(ui).0 };
            if app.mobile.on {
                crate::mobile::pad_extras(app, ui);
            }
            key
        })
        .inner
    });
    (shown.inner, shown.response.rect)
}

/// The keys a pad key stands for.
fn pad_events(key: PadKey) -> Vec<Event> {
    let press =
        |key: Key, modifiers: Modifiers| [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    match key {
        PadKey::Insert(text) => vec![Event::Text(text.to_owned())],
        PadKey::Backspace => press(Key::Backspace, Modifiers::NONE).to_vec(),
        PadKey::Clear => [press(Key::A, Modifiers::COMMAND), press(Key::Backspace, Modifiers::NONE)].concat(),
        PadKey::Enter => press(Key::Enter, Modifiers::NONE).to_vec(),
        PadKey::Cancel => press(Key::Escape, Modifiers::NONE).to_vec(),
        PadKey::Keyboard => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use crate::dialogs::Kind;
    use crate::input_sources::{Phase, PointerEvent, PointerFrame, Source};
    use crate::scenario::Harness;
    use serde_json::json;

    /// A finger lands on the screen (only the platform's pointer stream says so).
    fn finger(h: &mut Harness) {
        let mut frame = PointerFrame::default();
        for phase in [Phase::Down, Phase::Up] {
            frame.push(PointerEvent::new(Source::Touch, 7, phase, egui::pos2(4.0, 4.0), 0.0));
        }
        h.frame_with_input(vec![], frame);
    }

    fn pad_key(label: &str) -> Option<[f32; 2]> {
        let suffix = format!(":{label}");
        solidcraft_ui_registry::handles("dialog:button:").into_iter().find(|(k, _)| k.ends_with(&suffix)).map(|(_, at)| [at.x, at.y])
    }

    fn distance(h: &Harness) -> Option<String> {
        match &h.app.dialog.as_ref()?.kind {
            Kind::Extrude { distance, .. } => Some(distance.clone()),
            _ => None,
        }
    }

    /// With a finger, a dialog's value field asks for no system keyboard until it is tapped;
    /// tapped, it gets the number pad, whose keys type into it as typing would, and Keyboard hands
    /// it to the system keyboard. With a mouse the field asks for the keyboard as before.
    #[test]
    fn a_tapped_value_field_types_on_the_number_pad_and_asks_for_no_keyboard_before() {
        crate::dim_view::cancel();
        let mut h = Harness::new();
        h.app.home.open = false;
        h.app.run("sketch.create", json!({"plane":"XY"})).unwrap();
        h.app.run("sketch.rectangle.two_point", json!({"p0":[0,0],"p1":[50,30]})).unwrap();
        h.app.run("sketch.finish", json!({})).unwrap();
        h.call("ui.prefs", json!({"value_boxes_in_view": false}));
        h.call("ui.view", json!({"view":"top"}));
        h.call("ui.view", json!({"view":"fit"}));
        h.step(&json!({"start":"solid.extrude"})).unwrap();
        h.frames(8);
        if h.app.dialog.as_ref().is_some_and(|d| d.items().is_empty()) {
            h.step(&json!({"click": {"world": [15, 10, 0]}})).unwrap();
        }
        crate::test_support::click(&mut h, "dialog:Distance");
        h.frames(2);
        assert!(h.output.ime.is_some() && pad_key("8").is_none(), "a mouse: the keyboard, no pad");
        finger(&mut h);
        h.frames(2);
        assert!(h.output.ime.is_none() && pad_key("8").is_none(), "a finger: nothing until the field is tapped");
        crate::test_support::click(&mut h, "dialog:Distance");
        h.frames(2);
        assert!(h.output.ime.is_none() && pad_key("8").is_some(), "tapped: the pad, still no system keyboard");
        for label in ["Clear", "1", "2"] {
            let at = pad_key(label).unwrap_or_else(|| panic!("the pad's {label} key"));
            h.step(&json!({"click": at})).unwrap();
            h.frames(1);
        }
        assert_eq!(distance(&h).as_deref(), Some("12"));
        let at = pad_key("Keyboard").expect("the pad's Keyboard key");
        h.step(&json!({"click": at})).unwrap();
        h.frames(2);
        assert!(h.output.ime.is_some() && pad_key("8").is_none(), "Keyboard: the system keyboard instead of the pad");
        assert_eq!(distance(&h).as_deref(), Some("12"), "the field kept its value and the keyboard");
    }
}
