//! `rb-ffi`: the C ABI used by the Flutter app (and later by Max for Live or
//! a plugin). Commands are JSON strings; see `README.md` and
//! `include/rb_ffi.h`. Every entry point is panic-safe and accepts null.

#![allow(clippy::missing_safety_doc)]

pub mod commands;
pub mod engine;
pub mod jobs;
pub mod live;

use commands::{dispatch, Shared};
use engine::Engine;
use jobs::Jobs;
use rb_audio::TransportClock;
use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

/// What `rb_engine_new` hands out.
pub struct Handle {
    engine: Shared,
    jobs: Arc<Jobs>,
    /// Lock-free view of the player clock for the per-frame getters.
    clock: Option<TransportClock>,
}

impl Handle {
    pub fn new() -> Handle {
        let engine = Engine::new();
        let clock = engine.player.as_ref().map(|p| p.clock());
        Handle { engine: Arc::new(Mutex::new(engine)), jobs: Arc::new(Jobs::default()), clock }
    }

    /// Run one JSON command and return the JSON response.
    pub fn command(&self, request: &str) -> String {
        let req: Value = match serde_json::from_str(request) {
            Ok(v) => v,
            Err(e) => return json!({"ok": false, "error": format!("invalid JSON: {e}")}).to_string(),
        };
        let reply = dispatch(&self.engine, &self.jobs, &req);
        let mut out = match reply.result {
            Ok(v) => json!({"ok": true, "result": v}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        if let Some(w) = reply.warning {
            out["warning"] = json!(w);
        }
        out.to_string()
    }
}

impl Default for Handle {
    fn default() -> Self {
        Handle::new()
    }
}

unsafe fn handle<'a>(p: *mut c_void) -> Option<&'a Handle> {
    (p as *const Handle).as_ref()
}

/// Create an engine. Free it with `rb_engine_free`.
#[no_mangle]
pub extern "C" fn rb_engine_new() -> *mut c_void {
    catch_unwind(|| Box::into_raw(Box::new(Handle::new())) as *mut c_void).unwrap_or(std::ptr::null_mut())
}

/// Destroy an engine created by `rb_engine_new` (null is ignored).
#[no_mangle]
pub unsafe extern "C" fn rb_engine_free(engine: *mut c_void) {
    if !engine.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(engine as *mut Handle))));
    }
}

fn to_c(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " ")).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

/// Run a JSON command. The returned string must be freed with `rb_string_free`.
#[no_mangle]
pub unsafe extern "C" fn rb_engine_command(engine: *mut c_void, json_utf8: *const c_char) -> *mut c_char {
    let out = catch_unwind(AssertUnwindSafe(|| {
        let Some(h) = handle(engine) else { return json!({"ok": false, "error": "null engine"}).to_string() };
        if json_utf8.is_null() {
            return json!({"ok": false, "error": "null request"}).to_string();
        }
        match CStr::from_ptr(json_utf8).to_str() {
            Ok(s) => h.command(s),
            Err(_) => json!({"ok": false, "error": "request is not UTF-8"}).to_string(),
        }
    }))
    .unwrap_or_else(|_| json!({"ok": false, "error": "internal error (panic)"}).to_string());
    to_c(out)
}

/// Free a string returned by `rb_engine_command` (null is ignored).
#[no_mangle]
pub unsafe extern "C" fn rb_string_free(s: *mut c_char) {
    if !s.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(CString::from_raw(s))));
    }
}

unsafe fn with_clock<T: Copy>(engine: *mut c_void, default: T, f: impl FnOnce(&TransportClock) -> T) -> T {
    catch_unwind(AssertUnwindSafe(|| match handle(engine).and_then(|h| h.clock.as_ref()) {
        Some(c) => f(c),
        None => default,
    }))
    .unwrap_or(default)
}

/// Playback position in frames at `rb_transport_sample_rate` (0 without a device).
#[no_mangle]
pub unsafe extern "C" fn rb_transport_position(engine: *mut c_void) -> u64 {
    with_clock(engine, 0, |c| c.position_samples())
}

/// Playback position in seconds.
#[no_mangle]
pub unsafe extern "C" fn rb_transport_seconds(engine: *mut c_void) -> f64 {
    with_clock(engine, 0.0, |c| c.position_seconds())
}

/// The device sample rate the transport counts in.
#[no_mangle]
pub unsafe extern "C" fn rb_transport_sample_rate(engine: *mut c_void) -> u32 {
    with_clock(engine, 0, |c| c.sample_rate())
}

/// 1 while playing, 0 otherwise.
#[no_mangle]
pub unsafe extern "C" fn rb_transport_is_playing(engine: *mut c_void) -> i32 {
    with_clock(engine, 0, |c| i32::from(c.is_playing()))
}

/// Length of the loaded buffer in seconds.
#[no_mangle]
pub unsafe extern "C" fn rb_transport_duration(engine: *mut c_void) -> f64 {
    with_clock(engine, 0.0, |c| c.duration_seconds())
}
