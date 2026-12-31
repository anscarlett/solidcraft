//! SolidCraft on Android: the desktop UI in a `NativeActivity`. A starting point for a mobile UI,
//! which would replace the `ui` call in [`Shell`].
#![cfg(target_os = "android")]

mod crash_report;
mod exit_info;
mod keyboard;
mod picker;
mod tombstone;

use crash_report::CrashReport;
use eframe::egui;
use solidcraft_engine::Session;
use solidcraft_ui_egui::{Services, SolveApp};

/// The 3D view's depth buffer, as the browser build has it.
const DEPTH_BITS: u8 = 24;

struct Shell {
    app: SolveApp,
    crash: CrashReport,
    /// Where the thumb tabs' places and the recent tools are saved, and what was last written there.
    saved_file: Option<std::path::PathBuf>,
    saved: String,
    android: android_activity::AndroidApp,
    /// Whether the system keyboard was last asked to show.
    typing: bool,
    picker: picker::Picker,
}

impl Shell {
    fn save_mobile(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.saved_file else { return };
        // Not while a finger is still sliding a tab.
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let text = self.app.mobile.saved_text();
        if text != self.saved {
            if let Err(e) = std::fs::write(path, &text) {
                log::warn!("could not save the mobile layout: {e}");
            }
            self.saved = text;
        }
    }
}

impl Shell {
    /// Ask for the keyboard as a text field takes input, and again on a tap, for one the user
    /// has put away.
    fn keyboard(&mut self, ctx: &egui::Context) {
        let typing = ctx.output(|o| o.ime.is_some());
        let tapped = ctx.input(|i| i.pointer.any_click());
        if typing != self.typing || (typing && tapped) {
            // SAFETY: the process's own JVM and activity, which outlive the app.
            if let Err(e) = unsafe { keyboard::set(self.android.vm_as_ptr(), self.android.activity_as_ptr(), typing) } {
                log::warn!("could not set the keyboard: {e}");
            }
            self.typing = typing;
        }
    }
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.app.logic(ctx);
        self.save_mobile(ctx);
    }

    /// The keys the number pad and the key row press reach the app here, as on the desktop.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.app.raw_input_hook(raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.ui(ui);
        self.crash.show(ui.ctx());
        self.keyboard(ui.ctx());
        self.picker.run(ui.ctx(), &self.android);
    }
}

fn install_viewport(app: &mut SolveApp, rs: &eframe::egui_wgpu::RenderState) {
    solidcraft_ui_egui::gpu::watch_window(rs, 1);
    let backend = rs.adapter.get_info().backend;
    let depth = eframe::egui_wgpu::depth_format_from_bits(DEPTH_BITS, 0);
    let supported = solidcraft_ui_egui::gpu::supported_msaa_samples(&rs.adapter, &rs.device, rs.target_format, depth);
    let requested = solidcraft_ui_egui::gpu::scene_samples(backend, app.preferences.msaa, &supported);
    app.set_wgpu_split(rs, DEPTH_BITS, 0, requested);
    app.msaa_supported = solidcraft_ui_egui::gpu::scene_sample_choices(backend, supported);
}

#[unsafe(no_mangle)]
fn android_main(android: android_activity::AndroidApp) {
    // SAFETY: the process's own JVM and activity, which outlive `android_main`.
    let exit = unsafe { exit_info::last_exit(android.vm_as_ptr(), android.activity_as_ptr()) };
    let handle = android.clone();
    let saved_file = android.internal_data_path().map(|dir| dir.join("mobile_tabs"));
    let crash = CrashReport::install(android.internal_data_path(), exit);
    solidcraft_engine_app::install();
    solidcraft_engine::kernel::start();
    solidcraft_engine::kernel::rigor::follow_designs();
    solidcraft_ui_egui::i18n::install();
    solidcraft_look::install_tables();
    solidcraft_ui_egui::workspace::install_tabs();
    solidcraft_ui_egui::navigation_slots::install();

    // The window's pass has no depth buffer: the scene has its own (`install_viewport`).
    let mut options = eframe::NativeOptions { android_app: Some(android), depth_buffer: 0, ..Default::default() };
    if crash.use_gl()
        && let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
    {
        setup.instance_descriptor.backends = eframe::wgpu::Backends::GL;
    }
    let run = eframe::run_native(
        "SolidCraft",
        options,
        Box::new(|cc| {
            solidcraft_ui_egui::install_logic_input_guard(&cc.egui_ctx);
            solidcraft_ui_egui::fonts::setup_fonts(&cc.egui_ctx);
            let picker = picker::Picker::default();
            let mut app = SolveApp::new(Session::default(), picker.services(&cc.egui_ctx));
            solidcraft_ui_egui::prefs::apply_new_design(&mut app);
            // A phone has no mouse, and nothing saves this setting yet: one finger orbits, two pan
            // and pinch-zoom, and a finger held still and then dragged draws a selection box.
            app.preferences.touchscreen_navigation = true;
            if let Some(rs) = &cc.wgpu_render_state {
                install_viewport(&mut app, rs);
            }
            if let Some(text) = saved_file.as_ref().and_then(|path| std::fs::read_to_string(path).ok()) {
                app.mobile.load(&text);
            }
            let saved = app.mobile.saved_text();
            Ok(Box::new(Shell { app, crash, saved_file, saved, android: handle, typing: false, picker }))
        }),
    );
    if let Err(e) = run {
        log::error!("SolidCraft failed to start: {e}");
    }
}
