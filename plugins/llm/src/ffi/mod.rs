//! The only module that calls llama.cpp. Raw pointers stay inside it.
//!
//! A C++ exception or a failed `GGML_ASSERT` ends the process, so the wrappers check the arguments
//! llama.cpp would only assert on.

mod context;
mod model;
mod mtmd;
mod sampler;

use std::ffi::{CStr, c_char, c_void};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::{Mutex, Once, PoisonError};
use std::thread::{self, ThreadId};

use frust_llm_sys as sys;

pub(crate) use context::{Checkpoint, Context, ContextParams, Evaluated};
pub(crate) use model::Model;
pub(crate) use mtmd::{Chunk, EncodedImage, ImageChunk, Projector};
pub(crate) use sampler::{Grammar, Sampler};

/// The `log` target of llama.cpp's messages.
const LOG_TARGET: &str = "frust_llm::llama";

/// Threads inside [`with_errors`], each with the error text llama.cpp logged on it so far.
static CAPTURES: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());

/// Initialises the backend once per process and routes llama.cpp's log to the `log` crate. The
/// backend is never freed: upstream's free only matters for MPI.
fn init_backend() {
    static BACKEND: Once = Once::new();
    BACKEND.call_once(|| {
        // SAFETY: the callback has the declared signature, is a function that lives forever and
        // uses no user data. `Once` makes this the only initialisation, before any other call.
        unsafe {
            sys::llama_log_set(Some(on_log), ptr::null_mut());
            // Also covers mtmd itself.
            sys::mtmd_helper_log_set(Some(on_log), ptr::null_mut());
            sys::llama_backend_init();
        }
    });
}

/// Runs `call` and also returns the errors llama.cpp logged on this thread meanwhile.
fn with_errors<T>(call: impl FnOnce() -> T) -> (T, String) {
    let id = thread::current().id();
    lock_captures().push((id, String::new()));
    let result = call();
    let mut captures = lock_captures();
    let text = captures
        .iter()
        .rposition(|(thread, _)| *thread == id)
        .map(|index| captures.swap_remove(index).1)
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "llama.cpp gave no reason".to_owned());
    (result, text)
}

fn lock_captures() -> std::sync::MutexGuard<'static, Vec<(ThreadId, String)>> {
    CAPTURES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// llama.cpp's log callback. It runs on whichever thread logs.
unsafe extern "C" fn on_log(level: sys::ggml_log_level, text: *const c_char, _: *mut c_void) {
    if text.is_null() {
        return;
    }
    // SAFETY: llama.cpp passes a NUL-terminated string that is valid for this call.
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
    // The installed logger is foreign code, and a panic must not unwind into C.
    let _ = catch_unwind(|| forward_log(level, text.trim_end()));
}

fn forward_log(level: sys::ggml_log_level, text: &str) {
    if text.is_empty() {
        return;
    }
    if level == sys::GGML_LOG_LEVEL_ERROR {
        let id = thread::current().id();
        if let Some((_, errors)) = lock_captures()
            .iter_mut()
            .rev()
            .find(|(thread, _)| *thread == id)
        {
            if !errors.is_empty() {
                errors.push_str("; ");
            }
            errors.push_str(text);
        }
    }
    // llama.cpp describes a whole model at its info level.
    let level = match level {
        sys::GGML_LOG_LEVEL_ERROR => log::Level::Error,
        sys::GGML_LOG_LEVEL_WARN => log::Level::Warn,
        sys::GGML_LOG_LEVEL_INFO => log::Level::Debug,
        _ => log::Level::Trace,
    };
    log::log!(target: LOG_TARGET, level, "{text}");
}

#[cfg(test)]
pub(crate) mod tests;
