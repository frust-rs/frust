//! Vision tasks from pixels to a result in one call: a subject mask
//! ([`segment_subject`](VisionModels::segment_subject)), face boxes with landmarks
//! ([`detect_faces`](VisionModels::detect_faces)) and a relative depth map
//! ([`estimate_depth`](VisionModels::estimate_depth)).
//!
//! [`VisionModels`] finds each task's model in a [`ModelStore`] (the [`catalog`]
//! row for the task, or a custom file given with [`with_model`](VisionModels::with_model)), loads
//! it through its own [`SessionCache`] and checks the model's inputs and outputs fit the task
//! before running it. A model that is not in the store is [`OnnxError::ModelMissing`]; nothing
//! is ever substituted for a missing or failing model. With
//! [`require_verified`](VisionModels::require_verified) a model is also checked against its
//! manifest before it is loaded.
//!
//! Every task function is **blocking**: it may load a model and then runs it on the calling
//! thread. Call it from a worker thread (in a frust app, inside `frust::spawn_blocking`), never
//! from the UI thread. Each has a `_with` variant taking a [`VisionCancel`], through which another
//! thread ends it early.

mod depth;
mod faces;
mod segment;

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use frust_models::{ModelId, ModelStore, ModelsError, Verification};
use ort::session::RunOptions;

use crate::catalog::{self, VisionModel, VisionTask};
use crate::image::{ChannelOrder, Normalization, Plane, RgbaView, to_nchw_f32};
use crate::{
    Accelerator, DType, OnnxError, Provider, Session, SessionCache, SessionOptions, Tensor,
    normalize_plane,
};

pub use depth::DepthConvention;
pub use faces::{
    DEFAULT_MIN_SCORE, Face, NMS_IOU, TOP_K, YUNET_STRIDES, YunetLevel, decode_yunet, map_to_image,
    nms,
};
pub use segment::RawPlane;

/// Every task, in catalog order.
const TASKS: [VisionTask; 3] = [
    VisionTask::Segmentation,
    VisionTask::FaceDetection,
    VisionTask::Depth,
];

/// One completed run of a vision task: the provider that ran it and how long it took.
///
/// The reactive handle reports one per task (`api::VisionHandle::last_run`, behind the
/// `frust-api` feature), written only for a run whose result it published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisionRun {
    /// The execution provider of the session that ran it ([`Session::provider`]); `None` when
    /// the handle cannot tell, as when the session was dropped before the run ended.
    ///
    /// [`Session::provider`]: crate::Session::provider
    pub provider: Option<Provider>,
    /// Wall time from taking the request off the queue to its result: loading the model
    /// when [`loaded_model`](Self::loaded_model) is set, the pixel conversion, the inference and
    /// the decode. Time spent waiting in the queue is not included.
    pub duration: Duration,
    /// Whether the session was loaded during this run (the task's first run, or the first after
    /// its session was evicted or the cache cleared), so [`duration`](Self::duration) includes
    /// the load. Read from the session cache's load count, so a load another thread makes on
    /// the same [`VisionModels`] meanwhile counts too.
    pub loaded_model: bool,
}

/// Cancels vision tasks from another thread: give it to a `_with` task function, such as
/// [`VisionModels::estimate_depth_with`], and call [`cancel`](Self::cancel).
///
/// Clones are cheap and share one token. A cancel is final: every later task given the token
/// returns [`OnnxError::Cancelled`], so use a new token for each piece of work that is cancelled
/// on its own. One token may be given to several tasks, which it then cancels together.
///
/// A task cancelled before it starts returns without reading the store. One cancelled during its
/// model run ends at the next node boundary, so one long node still finishes first. Between the
/// stages of a task (loading, preprocessing, the run, postprocessing) the token is checked; a
/// stage other than the run is not interrupted, so a cancel during a model's load (or its
/// verification) or while another run holds the session is acted on once that is over.
#[derive(Clone, Default)]
pub struct VisionCancel {
    state: Arc<Mutex<CancelState>>,
}

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    /// The run options of the model runs under way with this token.
    runs: Vec<Arc<RunOptions>>,
}

impl std::fmt::Debug for VisionCancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VisionCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl VisionCancel {
    /// A token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancels every task given this token or a clone of it, now and later. Returns at once,
    /// without waiting for a task to end.
    pub fn cancel(&self) {
        let mut state = self.lock();
        state.cancelled = true;
        for run in &state.runs {
            if let Err(err) = run.terminate() {
                log::warn!("frust-onnx: could not terminate a run: {err}");
            }
        }
    }

    /// Whether [`cancel`](Self::cancel) has been called.
    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// [`OnnxError::Cancelled`] once cancelled.
    fn check(&self) -> Result<(), OnnxError> {
        if self.is_cancelled() {
            return Err(OnnxError::Cancelled);
        }
        Ok(())
    }

    /// Runs `session` on the calling thread, terminable through this token; a run that was
    /// cancelled is [`OnnxError::Cancelled`] however it ended.
    fn run(
        &self,
        session: &Session,
        inputs: &[(&str, &Tensor)],
    ) -> Result<Vec<(String, Tensor)>, OnnxError> {
        let run_options = Arc::new(session.run_options()?);
        let watched = self.watch(&run_options)?;
        let outputs = session.run_pairs(inputs, Some(&run_options));
        drop(watched);
        self.check()?;
        outputs
    }

    /// Has a cancel terminate `run` until the guard is dropped; refuses a token already
    /// cancelled.
    fn watch<'a>(&'a self, run: &'a Arc<RunOptions>) -> Result<Watched<'a>, OnnxError> {
        let mut state = self.lock();
        if state.cancelled {
            return Err(OnnxError::Cancelled);
        }
        state.runs.push(Arc::clone(run));
        Ok(Watched { token: self, run })
    }

    fn lock(&self) -> MutexGuard<'_, CancelState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A run a [`VisionCancel`] can terminate, until dropped.
struct Watched<'a> {
    token: &'a VisionCancel,
    run: &'a Arc<RunOptions>,
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        self.token
            .lock()
            .runs
            .retain(|run| !Arc::ptr_eq(run, self.run));
    }
}

/// The models behind the vision tasks: where they are stored, how their sessions are loaded,
/// and the sessions already loaded.
///
/// `VisionModels` is `Send + Sync`; share one behind an `Arc`. Its cache holds at most
/// [`SessionCache::DEFAULT_MAX_SESSIONS`] sessions, one per task: call
/// [`cache().clear()`](SessionCache::clear) when the platform reports memory pressure.
///
/// # One session at a time
///
/// An app that cannot afford three loaded models has two ways to keep one, and pays the load
/// again at the next use of each. It can call [`cache().clear()`](SessionCache::clear) after
/// each task (the way for shared models, a `VisionHandle`'s included), or make a
/// `VisionModels` for one task and drop it afterwards: the cache goes with it, and so do its
/// sessions, unless the app holds one itself (through [`cache`](Self::cache)). In both, a run
/// still under way keeps its session until it ends.
#[derive(Debug)]
pub struct VisionModels {
    cache: SessionCache,
    store: ModelStore,
    options: SessionOptions,
    /// What sessions are loaded with in place of `options.accelerator`.
    accelerator: Mutex<Accelerator>,
    custom: HashMap<VisionTask, ModelId>,
    require_verified: AtomicBool,
    /// The cached sessions whose file was verified just before they were loaded. Locked across
    /// a verify and its load, so two tasks never hash at once and refuse each other as busy.
    verified: Mutex<Vec<Weak<Session>>>,
}

/// A task's session with the input it is fed through.
struct Loaded {
    session: Arc<Session>,
    input: String,
    width: u32,
    height: u32,
}

/// A plane task's first output plane as the model produced it, at the model's size.
struct ModelPlane {
    data: Vec<f32>,
    width: usize,
    height: usize,
}

impl ModelPlane {
    /// Resized to `width` x `height` with its values kept, beside the extremes it had before.
    fn into_raw(self, width: usize, height: usize) -> Result<RawPlane, OnnxError> {
        let (min, max) = extremes(&self.data);
        let resized = crate::resize_plane(&self.data, self.width, self.height, width, height);
        Ok(RawPlane {
            plane: Plane::new(width, height, resized)?,
            min,
            max,
        })
    }

    /// Min-max normalised to 0..1 by the same extremes, then resized to `width` x `height`.
    fn into_normalised(mut self, width: usize, height: usize) -> Result<Plane, OnnxError> {
        normalize_plane(&mut self.data);
        let resized = crate::resize_plane(&self.data, self.width, self.height, width, height);
        Plane::new(width, height, resized)
    }
}

/// The smallest and largest finite values of `data`, the ones [`normalize_plane`] rescales by;
/// both 0 when there is none.
fn extremes(data: &[f32]) -> (f32, f32) {
    let mut finite = data.iter().copied().filter(|v| v.is_finite());
    let Some(first) = finite.next() else {
        return (0.0, 0.0);
    };
    finite.fold((first, first), |(min, max), v| (min.min(v), max.max(v)))
}

impl VisionModels {
    /// Models found in `store`, loaded with `options`. Nothing is read until a task runs.
    pub fn new(store: ModelStore, options: SessionOptions) -> Self {
        Self {
            cache: SessionCache::default(),
            store,
            accelerator: Mutex::new(options.accelerator),
            options,
            custom: HashMap::new(),
            require_verified: AtomicBool::new(false),
            verified: Mutex::new(Vec::new()),
        }
    }

    /// Uses the store file `id` for `task` instead of the catalog model.
    ///
    /// The file must take and return what the catalog model does (one `[1, 3, H, W]` f32 input;
    /// for faces, the twelve YuNet outputs); that is checked when the model is first loaded, and
    /// a model that does not fit is [`OnnxError::Unsupported`]. Static input sides are used as
    /// declared; dynamic ones take the catalog model's size.
    #[must_use]
    pub fn with_model(mut self, task: VisionTask, id: ModelId) -> Self {
        self.custom.insert(task, id);
        self
    }

    /// With `on`, a model is verified against its manifest ([`ModelStore::verify`]) before its
    /// session is loaded; off by default.
    ///
    /// A file whose size or SHA-256 differs from the manifest's is
    /// [`OnnxError::ModelMismatch`], and one with no recorded digest (or no readable manifest)
    /// is [`OnnxError::ModelUnverifiable`]; neither is loaded. A verification that cannot be
    /// made, as while a download or an import of the model is running, is [`OnnxError::Load`],
    /// and the next call tries again.
    ///
    /// What passing proves is that the file matched its recorded digest **when it was last
    /// hashed**: the result is cached by the file's size and modification time, so a change that
    /// keeps both goes unseen. It does not say who wrote the manifest, and it covers the model
    /// file alone, not external data the model refers to. It costs one hash of the whole file
    /// the first time and after any change, on the thread that loads the model; a session
    /// already loaded is not checked again until it has to be reloaded (for example after
    /// [`cache().clear()`](SessionCache::clear)). A session that was loaded without
    /// verification (with the option off, or through [`cache`](Self::cache)) is not used while
    /// it is on: it is verified and loaded again.
    #[must_use]
    pub fn require_verified(self, on: bool) -> Self {
        self.set_require_verified(on);
        self
    }

    /// [`require_verified`](Self::require_verified) on models already shared.
    pub(crate) fn set_require_verified(&self, on: bool) {
        self.require_verified.store(on, Ordering::SeqCst);
    }

    /// The store the models are read from.
    pub fn store(&self) -> &ModelStore {
        &self.store
    }

    /// The options the models were built with. Sessions are loaded with them, the accelerator
    /// being [`accelerator`](Self::accelerator)'s.
    pub fn options(&self) -> &SessionOptions {
        &self.options
    }

    /// The accelerator sessions are loaded with: the one in [`options`](Self::options) until
    /// [`set_accelerator`](Self::set_accelerator) changes it.
    pub fn accelerator(&self) -> Accelerator {
        *self
            .accelerator
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Loads every later session with `accelerator`, for a holder of shared models (a
    /// `VisionHandle`'s included). A change drops every cached session, so each task's next run
    /// loads again and its first run on the new choice includes that load; the same value again
    /// does nothing. Never waits for a run: one already under way finishes on the old session,
    /// and its [`VisionRun::provider`] may then be `None`. Fall back, strictness and untrusted
    /// mode apply as for [`SessionOptions::accelerator`].
    pub fn set_accelerator(&self, accelerator: Accelerator) {
        let mut current = self
            .accelerator
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *current != accelerator {
            *current = accelerator;
            self.cache.clear();
        }
    }

    /// The options the next session is loaded with, and cached sessions are looked up by.
    fn session_options(&self) -> SessionOptions {
        self.options.clone().with_accelerator(self.accelerator())
    }

    /// The loaded sessions.
    pub fn cache(&self) -> &SessionCache {
        &self.cache
    }

    /// Whether the model `task` uses is in the store.
    pub fn is_installed(&self, task: VisionTask) -> bool {
        self.model_id(task)
            .is_some_and(|id| self.store.get(&id).is_some())
    }

    /// The execution provider of `task`'s session when it is loaded, `None` when it is not (or
    /// its model is not in the store). Never loads the model; reads the store's directory.
    pub fn loaded_provider(&self, task: VisionTask) -> Option<Provider> {
        let local = self.store.get(&self.model_id(task)?)?;
        self.cache
            .peek(&local.path, &self.session_options())
            .map(|session| session.provider())
    }

    /// The catalog models still to download, in catalog order. A task given a custom model with
    /// [`with_model`](Self::with_model) is not listed: the app installs that file itself.
    pub fn missing(&self) -> Vec<&'static VisionModel> {
        TASKS
            .iter()
            .filter(|task| !self.custom.contains_key(task))
            .filter_map(|&task| catalog::for_task(task).next())
            .filter(|model| self.store.get(&(model.id)()).is_none())
            .collect()
    }

    fn model_id(&self, task: VisionTask) -> Option<ModelId> {
        match self.custom.get(&task) {
            Some(id) => Some(id.clone()),
            None => catalog::for_task(task).next().map(|model| (model.id)()),
        }
    }

    /// The session for `task`, loaded on first use and checked against the task: one image
    /// input, and outputs `outputs_fit` accepts.
    fn load(
        &self,
        task: VisionTask,
        outputs_fit: fn(&Session) -> Result<(), String>,
    ) -> Result<Loaded, OnnxError> {
        let default = catalog::for_task(task)
            .next()
            .ok_or_else(|| OnnxError::Unsupported(format!("the catalog has no {task:?} model")))?;
        let (id, key) = match self.custom.get(&task) {
            Some(id) => (id.clone(), id.to_string()),
            None => ((default.id)(), default.key.to_owned()),
        };
        let Some(local) = self.store.get(&id) else {
            return Err(OnnxError::ModelMissing { key });
        };
        let session = self.session(&id, &key, &local.path)?;
        let fit = image_input(&session, default.input)
            .and_then(|input| outputs_fit(&session).map(|()| input));
        let (input, width, height) = fit.map_err(|reason| {
            self.cache.evict(&local.path);
            OnnxError::Unsupported(format!("`{key}` is not a {task:?} model: {reason}"))
        })?;
        Ok(Loaded {
            session,
            input,
            width,
            height,
        })
    }

    /// The cached or newly loaded session of the model `id` stored at `path`, verified first
    /// when [`require_verified`](Self::require_verified) is on.
    fn session(&self, id: &ModelId, key: &str, path: &Path) -> Result<Arc<Session>, OnnxError> {
        let options = self.session_options();
        if !self.require_verified.load(Ordering::SeqCst) {
            return self.cache.get_or_load(path, &options);
        }
        let mut verified = self.verified.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = self.cache.peek(path, &options)
            && verified
                .iter()
                .any(|known| std::ptr::eq(known.as_ptr(), Arc::as_ptr(&session)))
        {
            return Ok(session);
        }
        self.verify(id, key, path)?;
        // Whatever is cached for the file was not verified: load what was just checked.
        self.cache.evict(path);
        let session = self.cache.get_or_load(path, &options)?;
        verified.retain(|known| known.strong_count() > 0);
        verified.push(Arc::downgrade(&session));
        Ok(session)
    }

    /// Fails unless the stored file of `id` is the one its manifest describes.
    fn verify(&self, id: &ModelId, key: &str, path: &Path) -> Result<(), OnnxError> {
        let key = || key.to_owned();
        match self.store.verify(id) {
            Ok(Verification::Verified) => Ok(()),
            Ok(Verification::Mismatch) => Err(OnnxError::ModelMismatch { key: key() }),
            // `Verification` is non-exhaustive: anything but `Verified` refuses the load.
            Ok(_) => Err(OnnxError::ModelUnverifiable { key: key() }),
            Err(ModelsError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {
                Err(OnnxError::ModelMissing { key: key() })
            }
            Err(err) => Err(OnnxError::Load {
                path: Some(path.to_path_buf()),
                reason: format!("`{}` could not be verified: {err}", key()),
            }),
        }
    }

    /// Runs `task` on `image` resized to the model's input with ImageNet statistics (RGB), and
    /// returns its first output's first plane min-max normalised to 0..1 at the image's size.
    fn normalised_plane(
        &self,
        task: VisionTask,
        image: RgbaView<'_>,
        cancel: &VisionCancel,
    ) -> Result<Plane, OnnxError> {
        let output = self.model_plane(task, image, cancel)?;
        let (width, height) = (image.width() as usize, image.height() as usize);
        let plane = output.into_normalised(width, height)?;
        cancel.check()?;
        Ok(plane)
    }

    /// [`normalised_plane`](Self::normalised_plane) with the values left as the model gave them.
    fn raw_plane(
        &self,
        task: VisionTask,
        image: RgbaView<'_>,
        cancel: &VisionCancel,
    ) -> Result<RawPlane, OnnxError> {
        let output = self.model_plane(task, image, cancel)?;
        let (width, height) = (image.width() as usize, image.height() as usize);
        let raw = output.into_raw(width, height)?;
        cancel.check()?;
        Ok(raw)
    }

    /// What both plane forms are made from: the load, the preprocessing and the run, with
    /// `cancel` checked before each and after the last.
    fn model_plane(
        &self,
        task: VisionTask,
        image: RgbaView<'_>,
        cancel: &VisionCancel,
    ) -> Result<ModelPlane, OnnxError> {
        cancel.check()?;
        let model = self.load(task, first_output_is_a_plane)?;
        cancel.check()?;
        let input = to_nchw_f32(
            image,
            model.width,
            model.height,
            Normalization::IMAGENET,
            ChannelOrder::Rgb,
        )?;
        let outputs = cancel.run(&model.session, &[(model.input.as_str(), &input)])?;
        let (_, first) = outputs
            .first()
            .ok_or_else(|| OnnxError::Run("the model returned no output".to_owned()))?;
        let (data, width, height) = first_plane(first)?;
        cancel.check()?;
        Ok(ModelPlane {
            data,
            width,
            height,
        })
    }
}

/// The model's single image input: its name and the side lengths to feed it, a dynamic side
/// taking `default`'s.
fn image_input(session: &Session, default: (u32, u32)) -> Result<(String, u32, u32), String> {
    let [input] = session.inputs() else {
        return Err(format!(
            "it takes {} inputs, not one image",
            session.inputs().len()
        ));
    };
    let fits = |dim: Option<usize>, want: usize| dim.is_none_or(|dim| dim == want);
    let side = |dim: Option<usize>, default: u32| match dim {
        None => Ok(default),
        Some(0) => Err(format!("input `{}` has a zero side", input.name)),
        Some(dim) => u32::try_from(dim).map_err(|_| format!("input `{}` is too large", input.name)),
    };
    match input.shape.as_slice() {
        [batch, channels, height, width]
            if input.dtype == DType::F32 && fits(*batch, 1) && fits(*channels, 3) =>
        {
            Ok((
                input.name.clone(),
                side(*width, default.0)?,
                side(*height, default.1)?,
            ))
        }
        shape => Err(format!(
            "input `{}` is {} {shape:?}, not f32 [1, 3, H, W]",
            input.name, input.dtype
        )),
    }
}

fn first_output_is_a_plane(session: &Session) -> Result<(), String> {
    match session.outputs().first() {
        Some(output) if output.dtype == DType::F32 && output.shape.len() >= 2 => Ok(()),
        Some(output) => Err(format!(
            "output `{}` is {} of rank {}, not an f32 plane",
            output.name,
            output.dtype,
            output.shape.len()
        )),
        None => Err("it has no output".to_owned()),
    }
}

/// The first `H x W` plane of an f32 output shaped `[.., H, W]`, with its width and height.
fn first_plane(tensor: &Tensor) -> Result<(Vec<f32>, usize, usize), OnnxError> {
    let bad = || {
        OnnxError::Run(format!(
            "the output is {} {:?}, not an f32 plane",
            tensor.dtype(),
            tensor.shape()
        ))
    };
    let (&[.., height, width], Some(data)) = (tensor.shape(), tensor.as_f32()) else {
        return Err(bad());
    };
    let len = width
        .checked_mul(height)
        .filter(|&len| len > 0 && len <= data.len());
    let len = len.ok_or_else(bad)?;
    Ok((data[..len].to_vec(), width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_accelerator_drops_the_cached_sessions() {
        let root =
            std::env::temp_dir().join(format!("frust-onnx-accelerator-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = ModelStore::with_root(root.clone()).unwrap();
        let id = ModelId::new("local", "fixtures", "add_f32.onnx").unwrap();
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/add_f32.onnx");
        store.import(fixture.as_ref(), &id, None).unwrap();
        let path = store.path_for(&id);
        let models = VisionModels::new(store, SessionOptions::default())
            .with_model(VisionTask::Depth, id.clone());
        assert_eq!(models.accelerator(), Accelerator::Auto);

        let first = models.session(&id, "add", &path).unwrap();
        models.set_accelerator(Accelerator::Auto);
        assert_eq!(models.cache().len(), 1, "the same choice keeps the session");

        models.set_accelerator(Accelerator::Nnapi);
        assert_eq!(models.accelerator(), Accelerator::Nnapi);
        assert!(models.cache().is_empty());
        assert_eq!(models.loaded_provider(VisionTask::Depth), None);

        let second = models.session(&id, "add", &path).unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.options().accelerator, Accelerator::Nnapi);
        assert_eq!(
            models.loaded_provider(VisionTask::Depth),
            Some(second.provider())
        );
        assert_eq!(models.options().accelerator, Accelerator::Auto);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A scratch store holding one fixture, and its identifier.
    fn fixture_store(tag: &str, file: &str) -> (std::path::PathBuf, ModelStore, ModelId) {
        let root = std::env::temp_dir().join(format!("frust-onnx-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = ModelStore::with_root(root.clone()).unwrap();
        let id = ModelId::new("local", "fixtures", file).unwrap();
        let fixture = format!("{}/tests/fixtures/{file}", env!("CARGO_MANIFEST_DIR"));
        store.import(fixture.as_ref(), &id, None).unwrap();
        (root, store, id)
    }

    /// A synthetic model output with a range that is neither 0..1 nor symmetric.
    fn synthetic() -> ModelPlane {
        let data = (0..12).map(|i| ((i * 7) % 12) as f32 * 0.0613 + 0.118);
        ModelPlane {
            data: data.collect(),
            width: 4,
            height: 3,
        }
    }

    fn rescaled(raw: &RawPlane) -> Vec<f32> {
        let span = raw.max - raw.min;
        raw.plane
            .data
            .iter()
            .map(|v| (v - raw.min) / span)
            .collect()
    }

    #[test]
    fn the_raw_plane_rescaled_by_its_extremes_is_the_normalised_plane() {
        // At the model's own size the resize changes nothing, so the two are equal to the bit.
        let raw = synthetic().into_raw(4, 3).unwrap();
        let normalised = synthetic().into_normalised(4, 3).unwrap();
        assert_eq!(rescaled(&raw), normalised.data);

        // Resized, the two are rescaled on either side of the resize: equal within rounding.
        for (width, height) in [(9, 7), (3, 2), (1, 1)] {
            let raw = synthetic().into_raw(width, height).unwrap();
            let normalised = synthetic().into_normalised(width, height).unwrap();
            assert_eq!((raw.plane.width, raw.plane.height), (width, height));
            for (got, want) in rescaled(&raw).into_iter().zip(normalised.data) {
                assert!((got - want).abs() < 1e-6, "{got} != {want}");
            }
        }
    }

    #[test]
    fn a_raw_plane_keeps_the_values_and_the_extremes_of_the_model_output() {
        let raw = synthetic().into_raw(4, 3).unwrap();
        assert_eq!(raw.plane.data, synthetic().data);
        assert_eq!((raw.min, raw.max), (0.118, 11.0 * 0.0613 + 0.118));

        // A shrink samples between the extremes, which still describe the model's output.
        let small = synthetic().into_raw(1, 1).unwrap();
        assert_eq!((small.min, small.max), (raw.min, raw.max));
        assert!(small.plane.data[0] > small.min && small.plane.data[0] < small.max);

        assert_eq!(extremes(&[f32::NAN, -2.0, f32::INFINITY, 3.0]), (-2.0, 3.0));
        assert_eq!(extremes(&[f32::NAN]), (0.0, 0.0));
    }

    /// The slow-loop fixture as a session, and inputs that keep it running for hours.
    fn slow_loop(options: &SessionOptions) -> (Session, Tensor, Tensor) {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/slow_loop.onnx");
        let session = Session::from_file_with(path, options).unwrap();
        let x = Tensor::from_f32([1], vec![1.0]).unwrap();
        let trips = Tensor::from_i64([], vec![1_000_000_000_000]).unwrap();
        (session, x, trips)
    }

    fn cancel_after(delay: Duration) -> (VisionCancel, std::thread::JoinHandle<()>) {
        let cancel = VisionCancel::new();
        let other = cancel.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(delay);
            other.cancel();
        });
        (cancel, thread)
    }

    #[test]
    fn a_cancel_ends_a_run_under_way_with_or_without_a_deadline() {
        let untrusted = SessionOptions::default().with_untrusted(
            crate::UntrustedLimits::default().with_run_deadline(Duration::from_secs(60)),
        );
        for options in [SessionOptions::default(), untrusted] {
            let (session, x, trips) = slow_loop(&options);
            let (cancel, thread) = cancel_after(Duration::from_millis(100));
            let started = std::time::Instant::now();
            assert_eq!(
                cancel.run(&session, &[("x", &x), ("trips", &trips)]),
                Err(OnnxError::Cancelled)
            );
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(cancel.lock().runs.is_empty(), "the run is forgotten");
            thread.join().unwrap();
        }
    }

    #[test]
    fn a_deadline_still_ends_a_run_whose_token_is_not_cancelled() {
        let deadline = Duration::from_millis(100);
        let options = SessionOptions::default()
            .with_untrusted(crate::UntrustedLimits::default().with_run_deadline(deadline));
        let (session, x, trips) = slow_loop(&options);
        assert_eq!(
            VisionCancel::new().run(&session, &[("x", &x), ("trips", &trips)]),
            Err(OnnxError::DeadlineExceeded { deadline })
        );
    }

    #[test]
    fn dropping_the_models_drops_their_sessions() {
        let (root, store, id) = fixture_store("drop-models", "add_f32.onnx");
        let path = store.path_for(&id);
        let models = VisionModels::new(store, SessionOptions::default());
        let session = Arc::downgrade(&models.session(&id, "add", &path).unwrap());
        assert!(session.upgrade().is_some());
        drop(models);
        assert!(session.upgrade().is_none());
        let _ = std::fs::remove_dir_all(root);
    }
}
