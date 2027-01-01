//! Development aid: a phone has no terminal, so the app keeps its own log and, after a run that
//! crashed, shows it on the next launch for a screenshot.
use crate::exit_info::Exit;
use crate::tombstone;
use eframe::egui;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How much of the last run's log the report keeps, from its end.
const LOG_TAIL: usize = 6000;
/// A file whose presence selects OpenGL.
const USE_GL: &str = "use_gl";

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
    dir: Option<PathBuf>,
    report: Option<String>,
}

impl CrashReport {
    /// Reads what the last run left in `dir`, then starts this run's log and panic hook. `exit` is
    /// Android's record of how the last process ended.
    pub fn install(dir: Option<PathBuf>, exit: jni::errors::Result<Option<Exit>>) -> Self {
        let report = dir.as_deref().and_then(|d| last_run(d, exit));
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

        Self { dir, report }
    }

    /// Whether the user chose OpenGL over the default (Vulkan).
    pub fn use_gl(&self) -> bool {
        self.dir.as_ref().is_some_and(|d| d.join(USE_GL).exists())
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let gl = self.use_gl();
        let Some(report) = &self.report else { return };
        let mut close = false;
        let mut switch = false;
        let size = ctx.content_rect().size() * 0.85;
        egui::Window::new("The last run stopped unexpectedly").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.label(if gl { "Screenshot this. Graphics: OpenGL." } else { "Screenshot this. Graphics: default (Vulkan)." });
            ui.horizontal(|ui| {
                close = ui.button("Close").clicked();
                switch = ui.button(if gl { "Use Vulkan from next launch" } else { "Use OpenGL from next launch" }).clicked();
            });
            egui::ScrollArea::vertical().max_height(size.y - 80.0).show(ui, |ui| {
                ui.set_width(size.x);
                ui.monospace(report);
            });
        });
        if switch && let Some(flag) = self.dir.as_ref().map(|d| d.join(USE_GL)) {
            let done = if gl { fs::remove_file(flag) } else { fs::write(flag, []) };
            if let Err(e) = done {
                log::error!("could not change the graphics setting: {e}");
            }
        }
        if close {
            self.report = None;
        }
    }
}

/// The report, if the last run panicked or Android says its process crashed.
fn last_run(dir: &Path, exit: jni::errors::Result<Option<Exit>>) -> Option<String> {
    let panic_path = dir.join("panic.txt");
    let panic = fs::read_to_string(&panic_path).ok();
    let _ = fs::remove_file(&panic_path);
    let cause = match exit {
        Ok(exit) => exit.and_then(|e| unseen_crash(dir, &e)),
        Err(e) => dir.join("run.log").exists().then(|| format!("Could not read Android's exit record: {e}")),
    };
    if panic.is_none() && cause.is_none() {
        return None;
    }
    let log = fs::read(dir.join("run.log")).unwrap_or_default();
    let tail = String::from_utf8_lossy(log.get(log.len().saturating_sub(LOG_TAIL)..).unwrap_or_default()).into_owned();
    let what = [panic, cause].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
    Some(format!("{what}\n\n--- end of the last run's log ---\n{tail}"))
}

/// Describes `exit` if it was a crash that no earlier launch has reported.
fn unseen_crash(dir: &Path, exit: &Exit) -> Option<String> {
    // The `REASON_*` constants of `ApplicationExitInfo`.
    let reason = match exit.reason {
        2 => "killed by a signal",
        3 => "killed for using too much memory",
        4 => "Java crash",
        5 => "native crash",
        6 => "not responding (ANR)",
        9 => "killed for excessive resource use",
        _ => return None,
    };
    let seen = dir.join("seen_exit");
    let stamp = exit.timestamp.to_string();
    if fs::read_to_string(&seen).is_ok_and(|s| s == stamp) {
        return None;
    }
    // Best effort: failing only shows the same report again.
    let _ = fs::write(&seen, &stamp);
    // An ANR's trace is plain text, a native crash's is a protobuf tombstone.
    let trace = if exit.reason == 6 { Some(String::from_utf8_lossy(&exit.trace).chars().take(LOG_TAIL).collect()) } else { tombstone::summary(&exit.trace) };
    Some(format!("Android says: {reason}, status {}. {}\n{}", exit.status, exit.description, trace.unwrap_or_else(|| "No trace was kept.".to_string())))
}
