//! Shows and hides the system keyboard through `MainActivity.setKeyboard`: asking the native
//! window for it, as winit does, is ignored by Android.
use jni::objects::{JObject, JValue};
use jni::{JavaVM, jni_sig, jni_str};
use std::ffi::c_void;

/// # Safety
/// `vm` and `activity` must be the process's `JavaVM` and a live reference to its `Activity`.
pub unsafe fn set(vm: *mut c_void, activity: *mut c_void, show: bool) -> jni::errors::Result<()> {
    // SAFETY: the caller's contract.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        // SAFETY: the caller's contract.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        let called = env.call_method(&activity, jni_str!("setKeyboard"), jni_sig!("(Z)V"), &[JValue::from(show)]).map(|_| ());
        if called.is_err() {
            // A pending Java exception would fail the next, unrelated call.
            env.exception_clear();
        }
        called
    })
}
