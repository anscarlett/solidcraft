//! Development aid: a phone has no terminal, so the app keeps its own log and, after a run that did
//! not end cleanly, shows it on the next launch for a screenshot.
use eframe::egui;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How much of the last run's log the report keeps, from its end.
const LOG_TAIL: usize = 6000;

/// Sends each record to logcat and to the run's log file.
struct Tee {
    logcat: android_logger::AndroidLogger,
    file: Option<Mutex<File>>,
}

impl log::Log for Tee {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        self.logcat.log(record);
        if let Some(Ok(mut file)) = self.file.as_ref().map(Mutex::lock) {
            // Nowhere left to report a failure to write the log.
            let _ = writeln!(file, "{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

pub struct CrashReport {
    /// Present while the app is in front: finding it at launch means the last run died there.
    marker: Option<PathBuf>,
    report: Option<String>,
    focused: bool,
}

impl CrashReport {
    /// Reads what the last run left in `dir`, then starts this run's log and panic hook.
    pub fn install(dir: Option<PathBuf>) -> Self {
        let report = dir.as_deref().and_then(last_run);
        let file = dir.as_deref().and_then(|d| OpenOptions::new().create(true).write(true).truncate(true).open(d.join("run.log")).ok());
        let config = android_logger::Config::default().with_max_level(log::LevelFilter::Info);
        let tee = Tee { logcat: android_logger::AndroidLogger::new(config), file: file.map(Mutex::new) };
        if log::set_boxed_logger(Box::new(tee)).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }

        // Stderr goes nowhere on Android, so panics go to logcat and to a file.
        let panic_file = dir.as_ref().map(|d| d.join("panic.txt"));
        std::panic::set_hook(Box::new(move |info| {
            let text = format!("panic: {info}\n{}", std::backtrace::Backtrace::force_capture());
            if let Some(path) = &panic_file {
                // The first panic is the cause; later ones often follow from it.
                if let Ok(mut file) = OpenOptions::new().create_new(true).write(true).open(path) {
                    let _ = file.write_all(text.as_bytes());
                }
            }
            log::error!("{text}");
        }));

        let marker = dir.map(|d| d.join("running"));
        set_marker(marker.as_deref(), true);
        Self { marker, report, focused: true }
    }

    /// Called every frame: leaving the app is not a crash, even if Android then ends the process.
    pub fn watch_focus(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        if focused != self.focused {
            self.focused = focused;
            set_marker(self.marker.as_deref(), focused);
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let Some(report) = &self.report else { return };
        let mut close = false;
        let size = ctx.content_rect().size() * 0.85;
        egui::Window::new("The last run stopped unexpectedly").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.label("Screenshot this, then close it.");
            close = ui.button("Close").clicked();
            egui::ScrollArea::vertical().max_height(size.y - 80.0).show(ui, |ui| {
                ui.set_width(size.x);
                ui.monospace(report);
            });
        });
        if close {
            self.report = None;
        }
    }
}

fn set_marker(marker: Option<&Path>, on: bool) {
    let Some(path) = marker else { return };
    // Best effort: without the marker a native crash just goes unreported.
    let _ = if on { fs::write(path, []) } else { fs::remove_file(path) };
}

/// The last run's report, if it panicked or died while in front.
fn last_run(dir: &Path) -> Option<String> {
    let panic_path = dir.join("panic.txt");
    let panic = fs::read_to_string(&panic_path).ok();
    let _ = fs::remove_file(&panic_path);
    let died = dir.join("running").exists();
    if panic.is_none() && !died {
        return None;
    }
    let log = fs::read(dir.join("run.log")).unwrap_or_default();
    let tail = String::from_utf8_lossy(log.get(log.len().saturating_sub(LOG_TAIL)..).unwrap_or_default()).into_owned();
    let panic = panic.unwrap_or_else(|| "No Rust panic was recorded, so this was probably a native crash.".to_string());
    Some(format!("{panic}\n\n--- end of the last run's log ---\n{tail}"))
}
