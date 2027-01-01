//! The policy behind `SessionOptions::with_untrusted`: the limits a model nobody vouches for is
//! loaded and run within, and the watchdog that ends a run at its deadline.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ort::session::RunOptions;
use ort::session::builder::SessionBuilder;
use ort::value::ValueType;

use crate::{Accelerator, OnnxError, SessionOptions, Tensor, TensorData};

/// The watchdog thread's name, within the 15 bytes Linux keeps.
const THREAD_NAME: &str = "frust-onnx-wdog";

/// The longest deadline kept as given: far enough to never pass, near enough to add to a clock.
const MAX_DEADLINE: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);

/// ONNX Runtime's session setting for the folder that a model loaded from memory has its external
/// data in. Left unset, the runtime uses the process's working directory: `/` in a mobile app, so
/// that a model could name any file the app can read.
const EXTERNAL_DATA_FOLDER_KEY: &str = "session.model_external_initializers_file_folder_path";

/// The folder given instead: a path that does not exist and that nobody can create, the model and
/// the rest of the app included, because its parent is a device and not a directory. Unlike an
/// empty directory of our own it needs no writable location or clean-up, and nothing can be put
/// in it. The runtime refuses a `..` that leads out of it.
#[cfg(not(windows))]
const NO_EXTERNAL_DATA: &str = "/dev/null/frust-onnx-no-external-data";
/// The same for Windows, where no file name can have a `<` or `>` in it.
#[cfg(windows)]
const NO_EXTERNAL_DATA: &str = r"C:\<frust-onnx-no-external-data>";

/// What an untrusted model may take; see [`SessionOptions::with_untrusted`] for what is enforced
/// and what is not.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct UntrustedLimits {
    /// The largest model file, or byte slice, that is loaded. Default 512 MiB.
    pub max_model_bytes: u64,
    /// The largest single input or output tensor, in bytes. Default 256 MiB.
    pub max_tensor_bytes: u64,
    /// How long one run may take, from when it starts (not from when it is queued). Default 30 s.
    pub run_deadline: Duration,
}

impl Default for UntrustedLimits {
    fn default() -> Self {
        Self {
            max_model_bytes: 512 * 1024 * 1024,
            max_tensor_bytes: 256 * 1024 * 1024,
            run_deadline: Duration::from_secs(30),
        }
    }
}

impl UntrustedLimits {
    /// Sets [`max_model_bytes`](Self::max_model_bytes).
    #[must_use]
    pub fn with_max_model_bytes(mut self, bytes: u64) -> Self {
        self.max_model_bytes = bytes;
        self
    }

    /// Sets [`max_tensor_bytes`](Self::max_tensor_bytes).
    #[must_use]
    pub fn with_max_tensor_bytes(mut self, bytes: u64) -> Self {
        self.max_tensor_bytes = bytes;
        self
    }

    /// Sets [`run_deadline`](Self::run_deadline).
    #[must_use]
    pub fn with_run_deadline(mut self, deadline: Duration) -> Self {
        self.run_deadline = deadline;
        self
    }

    /// Reads the model at `path`, refusing one over the limit before opening it. The read itself
    /// is bounded too, so a file that grows after the check cannot get past it.
    pub(crate) fn read_model(&self, path: &Path) -> Result<Vec<u8>, OnnxError> {
        let load_error = |reason: String| OnnxError::Load {
            path: Some(path.to_path_buf()),
            reason,
        };
        let metadata = std::fs::metadata(path).map_err(|err| load_error(err.to_string()))?;
        if !metadata.is_file() {
            return Err(load_error("not a regular file".to_owned()));
        }
        self.check_model_len(metadata.len())?;
        let file = File::open(path).map_err(|err| load_error(err.to_string()))?;
        let mut model = Vec::new();
        file.take(self.max_model_bytes.saturating_add(1))
            .read_to_end(&mut model)
            .map_err(|err| load_error(err.to_string()))?;
        self.check_model_len(model.len() as u64)?;
        Ok(model)
    }

    pub(crate) fn check_model_len(&self, bytes: u64) -> Result<(), OnnxError> {
        if bytes <= self.max_model_bytes {
            return Ok(());
        }
        Err(OnnxError::TooLarge {
            what: format!("the model ({bytes} bytes)"),
            limit: self.max_model_bytes,
        })
    }

    /// Refuses `value`, the type of the input or output called `what`, when its size is known and
    /// over the limit. A dynamic dimension, a string tensor or a non-tensor has no known size.
    pub(crate) fn check_value(&self, what: &str, value: &ValueType) -> Result<(), OnnxError> {
        let ValueType::Tensor { ty, shape, .. } = value else {
            return Ok(());
        };
        // Eight elements of an n-bit type take n bytes; this counts the sub-byte types exactly.
        let (Some(bits), false) = (ty.byte_size(8), shape.iter().any(|&dim| dim < 0)) else {
            return Ok(());
        };
        let bytes = shape
            .iter()
            .try_fold(bits as u128, |acc, &dim| {
                acc.checked_mul(dim.unsigned_abs().into())
            })
            .map(|bits| bits.div_ceil(8));
        if bytes.is_some_and(|bytes| bytes <= self.max_tensor_bytes.into()) {
            return Ok(());
        }
        Err(self.tensor_too_large(format!("{what} of shape {:?}", &shape[..])))
    }

    /// Refuses a run input over the limit.
    pub(crate) fn check_input(&self, name: &str, tensor: &Tensor) -> Result<(), OnnxError> {
        let bytes = match tensor.data() {
            TensorData::F32(data) => size_of_val(data.as_slice()),
            TensorData::U8(data) => size_of_val(data.as_slice()),
            TensorData::I64(data) => size_of_val(data.as_slice()),
        };
        if bytes as u64 <= self.max_tensor_bytes {
            return Ok(());
        }
        Err(self.tensor_too_large(format!("input `{name}` ({bytes} bytes)")))
    }

    fn tensor_too_large(&self, what: String) -> OnnxError {
        OnnxError::TooLarge {
            what,
            limit: self.max_tensor_bytes,
        }
    }
}

/// The accelerator an untrusted model is loaded with: always the CPU, so that no vendor compiler
/// sees the model. A strict choice of anything else is refused.
pub(crate) fn accelerator(options: &SessionOptions) -> Result<Accelerator, OnnxError> {
    let wants_other = !matches!(options.accelerator, Accelerator::Auto | Accelerator::Cpu);
    if options.strict_accelerator && wants_other {
        return Err(OnnxError::Unsupported(format!(
            "an untrusted model runs on the CPU only, not on {}",
            options.accelerator.provider()
        )));
    }
    Ok(Accelerator::Cpu)
}

/// Makes the load fail for a model that keeps tensor data outside its own bytes.
pub(crate) fn refuse_external_data(builder: SessionBuilder) -> Result<SessionBuilder, String> {
    builder
        .with_config_entry(EXTERNAL_DATA_FOLDER_KEY, NO_EXTERNAL_DATA)
        .map_err(|err| err.to_string())
}

/// Ends runs at their deadline from one thread per session, started on the first run and joined
/// when the session is dropped. A session's runs are serialised, so one slot is enough.
#[derive(Default)]
pub(crate) struct Watchdog {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    armed: Option<(Instant, Arc<RunOptions>)>,
    /// The armed run was terminated; cleared by the next [`Watchdog::arm`].
    fired: bool,
    closed: bool,
}

impl Watchdog {
    /// Watches the run about to start with `run_options`, until the guard is finished or dropped.
    /// Fails, rather than letting the run go unwatched, when the thread cannot be started.
    pub(crate) fn arm(
        &self,
        run_options: &Arc<RunOptions>,
        deadline: Duration,
    ) -> Result<Armed<'_>, OnnxError> {
        let mut thread = lock(&self.thread);
        if thread.is_none() {
            let shared = Arc::clone(&self.shared);
            let spawned = thread::Builder::new()
                .name(THREAD_NAME.to_owned())
                .spawn(move || shared.watch())
                .map_err(|err| {
                    OnnxError::Run(format!("could not start the {THREAD_NAME} thread: {err}"))
                })?;
            *thread = Some(spawned);
        }
        drop(thread);
        let at = Instant::now() + deadline.min(MAX_DEADLINE);
        let mut state = lock(&self.shared.state);
        state.fired = false;
        state.armed = Some((at, Arc::clone(run_options)));
        self.shared.changed.notify_one();
        Ok(Armed(&self.shared))
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        lock(&self.shared.state).closed = true;
        self.shared.changed.notify_one();
        let thread = self
            .thread
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(thread) = thread.take() {
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn watch(&self) {
        let mut state = lock(&self.state);
        while !state.closed {
            let now = Instant::now();
            state = match &state.armed {
                None => self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some((at, _)) if *at > now => {
                    let left = *at - now;
                    self.changed
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                Some((_, run_options)) => {
                    if let Err(err) = run_options.terminate() {
                        log::warn!("frust-onnx: could not terminate a run: {err}");
                    }
                    state.fired = true;
                    state.armed = None;
                    state
                }
            };
        }
    }
}

/// A run under watch; dropping it disarms the watchdog.
pub(crate) struct Armed<'a>(&'a Shared);

impl Armed<'_> {
    /// Disarms the watchdog and reports whether the deadline had passed.
    pub(crate) fn finish(self) -> bool {
        let mut state = lock(&self.0.state);
        state.armed = None;
        state.fired
    }
}

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        lock(&self.0.state).armed = None;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use ort::value::{Shape, SymbolicDimensions, TensorElementType};

    use super::*;
    use crate::CoreMlUnits;

    // Decided here, not through a session: off Apple a CoreML request falls back to the CPU in
    // any mode, so a loaded session's provider would prove nothing.
    #[test]
    fn every_accelerator_becomes_the_cpu() {
        for wanted in [
            Accelerator::Auto,
            Accelerator::Cpu,
            Accelerator::CoreMl(CoreMlUnits::All),
            Accelerator::Xnnpack,
        ] {
            let options = SessionOptions::default().with_accelerator(wanted);
            assert_eq!(accelerator(&options), Ok(Accelerator::Cpu), "{wanted:?}");
        }
    }

    #[test]
    fn a_strict_choice_other_than_the_cpu_is_refused() {
        let strict = SessionOptions::default().with_strict_accelerator(true);
        for refused in [Accelerator::CoreMl(CoreMlUnits::All), Accelerator::Xnnpack] {
            let options = strict.clone().with_accelerator(refused);
            assert!(
                matches!(accelerator(&options), Err(OnnxError::Unsupported(_))),
                "{refused:?}"
            );
        }
        for allowed in [Accelerator::Auto, Accelerator::Cpu] {
            let options = strict.clone().with_accelerator(allowed);
            assert_eq!(accelerator(&options), Ok(Accelerator::Cpu));
        }
    }

    #[test]
    fn a_declared_size_counts_the_element_type() {
        let fits = |ty, dims: &[i64], limit| {
            let value = ValueType::Tensor {
                ty,
                shape: Shape::from(dims),
                dimension_symbols: SymbolicDimensions::empty(dims.len()),
            };
            UntrustedLimits::default()
                .with_max_tensor_bytes(limit)
                .check_value("x", &value)
                .is_ok()
        };
        for (ty, bytes) in [
            (TensorElementType::Float64, 24),
            (TensorElementType::Float16, 6),
            (TensorElementType::Bool, 3),
            (TensorElementType::Int4, 2),
        ] {
            assert!(fits(ty, &[3, 1], bytes), "{ty:?}");
            assert!(!fits(ty, &[3, 1], bytes - 1), "{ty:?}");
        }
        assert!(fits(TensorElementType::Uint8, &[], 1), "a scalar");
        assert!(!fits(TensorElementType::Uint8, &[i64::MAX; 3], u64::MAX));
        assert!(
            fits(TensorElementType::Uint8, &[-1, i64::MAX], 1),
            "dynamic"
        );
        assert!(fits(TensorElementType::String, &[i64::MAX], 1), "unsized");
    }
}
