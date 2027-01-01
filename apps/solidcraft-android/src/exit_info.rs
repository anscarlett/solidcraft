//! Asks Android why the app's last process ended (`ActivityManager.getHistoricalProcessExitReasons`).
use jni::objects::{JByteArray, JObject, JString, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};
use std::ffi::c_void;

pub struct Exit {
    pub reason: i32,
    pub status: i32,
    pub timestamp: i64,
    pub description: String,
    /// A protobuf tombstone for a native crash, on Android 12 and later.
    pub trace: Vec<u8>,
}

/// # Safety
/// `vm` and `activity` must be the process's `JavaVM` and a live reference to its `Activity`.
pub unsafe fn last_exit(vm: *mut c_void, activity: *mut c_void) -> jni::errors::Result<Option<Exit>> {
    // SAFETY: the caller's contract.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        // SAFETY: the caller's contract.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        let exit = query(env, &activity);
        if exit.is_err() {
            // A pending Java exception would fail the next, unrelated call.
            env.exception_clear();
        }
        exit
    })
}

fn query(env: &mut Env<'_>, activity: &JObject<'_>) -> jni::errors::Result<Option<Exit>> {
    let service = env.new_string("activity")?;
    let manager = env.call_method(activity, jni_str!("getSystemService"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"), &[JValue::Object(&service)])?.l()?;
    let own_package = JObject::null();
    let list = env
        .call_method(&manager, jni_str!("getHistoricalProcessExitReasons"), jni_sig!("(Ljava/lang/String;II)Ljava/util/List;"), &[JValue::Object(&own_package), JValue::Int(0), JValue::Int(1)])?
        .l()?;
    if env.call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?.i()? == 0 {
        return Ok(None);
    }
    let info = env.call_method(&list, jni_str!("get"), jni_sig!("(I)Ljava/lang/Object;"), &[JValue::Int(0)])?.l()?;
    let reason = env.call_method(&info, jni_str!("getReason"), jni_sig!("()I"), &[])?.i()?;
    let status = env.call_method(&info, jni_str!("getStatus"), jni_sig!("()I"), &[])?.i()?;
    let timestamp = env.call_method(&info, jni_str!("getTimestamp"), jni_sig!("()J"), &[])?.j()?;

    let description = env.call_method(&info, jni_str!("getDescription"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
    let description = if description.is_null() { String::new() } else { env.cast_local::<JString>(description)?.try_to_string(env)? };

    let mut trace = Vec::new();
    let stream = env.call_method(&info, jni_str!("getTraceInputStream"), jni_sig!("()Ljava/io/InputStream;"), &[])?.l()?;
    if !stream.is_null() {
        let array = env.call_method(&stream, jni_str!("readAllBytes"), jni_sig!("()[B"), &[])?.l()?;
        let array = env.cast_local::<JByteArray>(array)?;
        trace = env.convert_byte_array(&array)?;
    }
    Ok(Some(Exit { reason, status, timestamp, description, trace }))
}
