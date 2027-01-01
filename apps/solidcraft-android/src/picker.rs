//! Open and Save dialogs: Android's document picker, through `MainActivity`, which hands back
//! the path of a working copy of the chosen document and writes it back as it changes.
use android_activity::AndroidApp;
use eframe::egui;
use jni::objects::{JObject, JString, JValue};
use jni::{JavaVM, jni_sig, jni_str};
use solidcraft_ui_egui::{FilePickerFuture, Services};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};
use std::time::Duration;

/// What the app asked for.
enum Ask {
    Open,
    Save(String),
}

/// One dialog at a time: the app waits for each answer before it asks again.
#[derive(Default)]
struct Slot {
    asked: Option<Ask>,
    waiting: bool,
    answer: Option<Option<String>>,
    waker: Option<Waker>,
}

#[derive(Clone, Default)]
pub struct Picker(Arc<Mutex<Slot>>);

impl Picker {
    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self, ask: Ask, ctx: &egui::Context) -> FilePickerFuture {
        *self.slot() = Slot { asked: Some(ask), ..Slot::default() };
        ctx.request_repaint();
        let picker = self.clone();
        Box::pin(std::future::poll_fn(move |cx| {
            let mut slot = picker.slot();
            match slot.answer.take() {
                Some(path) => Poll::Ready(path),
                None => {
                    slot.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }))
    }

    pub fn services(&self, ctx: &egui::Context) -> Services {
        let (open, open_ctx) = (self.clone(), ctx.clone());
        let (save, save_ctx) = (self.clone(), ctx.clone());
        Services {
            // Android filters by media type, which design and CAD files do not have: offer all.
            pick_open: Some(Box::new(move |_| open.ask(Ask::Open, &open_ctx))),
            pick_save: Some(Box::new(move |name, _| save.ask(Ask::Save(name.to_string()), &save_ctx))),
            ..Services::default()
        }
    }

    /// Put up a dialog the app has asked for, and collect its answer.
    pub fn run(&self, ctx: &egui::Context, android: &AndroidApp) {
        let mut slot = self.slot();
        if let Some(ask) = slot.asked.take() {
            // SAFETY: the process's own JVM and activity, which outlive the app.
            match unsafe { show(android.vm_as_ptr(), android.activity_as_ptr(), &ask) } {
                Ok(()) => slot.waiting = true,
                Err(e) => {
                    log::warn!("could not open the file picker: {e}");
                    slot.answer = Some(None);
                }
            }
        }
        if slot.waiting {
            // SAFETY: as above.
            match unsafe { take(android.vm_as_ptr(), android.activity_as_ptr()) } {
                Ok(None) => ctx.request_repaint_after(Duration::from_millis(200)),
                Ok(Some(path)) => {
                    slot.waiting = false;
                    slot.answer = Some((!path.is_empty()).then_some(path));
                }
                Err(e) => {
                    log::warn!("could not read the file picker's answer: {e}");
                    slot.waiting = false;
                    slot.answer = Some(None);
                }
            }
        }
        if slot.answer.is_some()
            && let Some(waker) = slot.waker.take()
        {
            drop(slot);
            waker.wake();
        }
    }
}

/// # Safety
/// `vm` and `activity` must be the process's `JavaVM` and a live reference to its `Activity`.
unsafe fn show(vm: *mut c_void, activity: *mut c_void, ask: &Ask) -> jni::errors::Result<()> {
    // SAFETY: the caller's contract.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        // SAFETY: the caller's contract.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        let called = match ask {
            Ask::Open => env.call_method(&activity, jni_str!("pickOpen"), jni_sig!("()V"), &[]).map(|_| ()),
            Ask::Save(name) => {
                let name = env.new_string(name)?;
                env.call_method(&activity, jni_str!("pickSave"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&name)]).map(|_| ())
            }
        };
        if called.is_err() {
            env.exception_clear();
        }
        called
    })
}

/// # Safety
/// As [`show`].
unsafe fn take(vm: *mut c_void, activity: *mut c_void) -> jni::errors::Result<Option<String>> {
    // SAFETY: the caller's contract.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        // SAFETY: the caller's contract.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        let answer = env.call_method(&activity, jni_str!("takePicked"), jni_sig!("()Ljava/lang/String;"), &[]);
        if answer.is_err() {
            env.exception_clear();
        }
        let answer = answer?.l()?;
        if answer.is_null() {
            return Ok(None);
        }
        Ok(Some(env.cast_local::<JString>(answer)?.try_to_string(env)?))
    })
}
