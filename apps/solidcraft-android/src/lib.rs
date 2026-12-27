//! SolidCraft on Android: the desktop UI in a `NativeActivity`. A starting point for a mobile UI,
//! which would replace the `ui` call in [`Shell`].
#![cfg(target_os = "android")]

use eframe::egui;
use solidcraft_engine::Session;
use solidcraft_ui_egui::{Services, SolveApp};

/// The 3D view's depth buffer, as the browser build has it.
const DEPTH_BITS: u8 = 24;

struct Shell {
    app: SolveApp,
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.app.logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.ui(ui);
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
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info));
    // Stderr goes nowhere on Android, so panics are written to logcat.
    std::panic::set_hook(Box::new(|info| log::error!("panic: {info}\n{}", std::backtrace::Backtrace::force_capture())));
    solidcraft_engine_app::install();
    solidcraft_engine::kernel::start();
    solidcraft_engine::kernel::rigor::follow_designs();
    solidcraft_ui_egui::i18n::install();
    solidcraft_look::install_tables();
    solidcraft_ui_egui::workspace::install_tabs();
    solidcraft_ui_egui::navigation_slots::install();

    // The window's pass has no depth buffer: the scene has its own (`install_viewport`).
    let options = eframe::NativeOptions { android_app: Some(android), depth_buffer: 0, ..Default::default() };
    let run = eframe::run_native(
        "SolidCraft",
        options,
        Box::new(|cc| {
            solidcraft_ui_egui::install_logic_input_guard(&cc.egui_ctx);
            solidcraft_ui_egui::fonts::setup_fonts(&cc.egui_ctx);
            let mut app = SolveApp::new(Session::default(), Services::default());
            solidcraft_ui_egui::prefs::apply_new_design(&mut app);
            // A phone has no mouse, and nothing saves this setting yet: one finger orbits, two pan
            // and pinch-zoom, and a finger held still and then dragged draws a selection box.
            app.preferences.touchscreen_navigation = true;
            if let Some(rs) = &cc.wgpu_render_state {
                install_viewport(&mut app, rs);
            }
            Ok(Box::new(Shell { app }))
        }),
    );
    if let Err(e) = run {
        log::error!("SolidCraft failed to start: {e}");
    }
}
