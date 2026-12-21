//! [`SurfaceRenderer`]: the surface-lifecycle state machine that
//! renders a [`frust_scene::Scene`] into one window's swapchain each frame.
//!
//! Wraps the pure lifecycle logic in [`frust_gpu::lifecycle`] around the
//! actual `wgpu` resources: it starts in [`SurfacePhase::NoSurface`], becomes
//! renderable on `on_surface_created`, resizes on `on_surface_changed`, tears
//! down on `on_surface_destroyed`, and drops to [`SurfacePhase::SurfaceLost`]
//! when the swapchain reports `Lost` mid-frame.
//!
//! The frame — there is one renderer and one path family — is:
//! encode copies the frame's scene and plans it (`EngineRenderer::prepare`,
//! so a frame the engine refuses is skipped before anything is acquired),
//! then acquire → the scene's fragment-shader quads rendered into their own
//! offscreen targets (`frust_engine::ShaderQuadPass`, a no-op for a scene
//! drawing none) → one `EngineRenderer::encode_prepared` into the acquired
//! swapchain view and its surface-owned depth attachment
//! ([`RenderPath::EngineDirect`](crate::context::RenderPath::EngineDirect)) → submit → present →
//! `end_frame`. Every one of those passes goes into a single encoder, which is
//! what puts a shader quad's own pass ahead of the frame that samples it. No
//! intermediate and no blit. A swapchain whose compositor
//! genuinely reads it as STRAIGHT alpha takes the same shape with one pass
//! appended and one indirection added: the frame is encoded into a
//! surface-owned intermediate and un-premultiplied into the acquired view from
//! there, in the same encoder
//! ([`RenderPath::EngineDirectUnpremultiply`](crate::context::RenderPath::EngineDirectUnpremultiply)).
//! iOS's sole
//! translucent mode (`PostMultiplied`) does NOT take that arm: it is backed
//! by Metal, whose compositor reads a `PostMultiplied` swapchain premultiplied
//! regardless of the mode's name (an upstream wgpu-hal truth bug — see
//! [`crate::context::choose_engine_render_path`]), so it stays on the
//! `EngineDirect` arm above with no conversion pass at all.
//!
//! This crate remaps the v3 present spans on the engine arm — see
//! [`SurfaceRenderer::submit`].

use core::ffi::c_void;
use core::ops::Range;

use anyhow::{Result, anyhow};

use std::sync::OnceLock;
use std::time::Duration;
use web_time::Instant;

use kurbo::Affine;

use crate::context::{EngineSurface, RenderPath};
use crate::overlay::{
    CutServiceability, OverlayCut, OverlayCutOutcome, SegmentedOutcome, SegmentedPresents,
};
use crate::refusal::{EngineRefusalReport, Refusal, RefusalInjector, RefusalStage, RefusalSummary};
use frust_gpu::lifecycle::{
    AcquireAction, AcquireOutcome, AcquireStatus, EncodeOutcome, FrameOutcome, SurfaceEvent,
    SurfacePhase, decide_acquire_streaks, next_invalid_streak, next_phase, next_transient_streak,
};
use frust_gpu::{DetachedSurface, RenderContext, SurfaceAlphaRequest};

/// The live GPU resources of a [`SurfacePhase::SurfaceReady`] surface.
///
/// The tier backend is created per surface (it is device-bound) and, with the
/// `RenderSurface`, is dropped on every transition out of `SurfaceReady`,
/// upholding the "no `SurfaceTexture`/surface outlives a transition" invariant.
struct ReadySurface {
    surface: EngineSurface,
    /// The tier-specific renderer that produces this frame's pixels — on the
    /// engine arms it targets the acquired swapchain texture in `submit`.
    backend: TierBackend,
    /// The device's persisted `wgpu::PipelineCache` (handed to the engine's
    /// pipeline build) paired with the adapter fingerprint
    /// its data is framed under, so [`SurfaceRenderer::pipeline_cache_data`] can
    /// hand back a validatable blob. `None` on adapters without
    /// `PIPELINE_CACHE` (Metal/DX12) — see
    /// [`frust_gpu::RenderContext::create_pipeline_cache`].
    pipeline_cache: Option<(wgpu::PipelineCache, String)>,
    /// Whether this surface's first frame has yet to meet the engine's
    /// pipeline warm-up through [`SurfaceRenderer`]'s [`FirstFrameWarmUp`]
    /// strategy. Set by every install — each one builds a fresh engine and
    /// starts a fresh warm-up — and cleared by the first encode of that frame.
    warm_up_pending: bool,
}

/// How the first frame after a surface install meets the pipeline warm-up the
/// install started, chosen by [`FIRST_FRAME_WARM_UP_VAR`].
///
/// The install queues every warm-up variant on the engine's background worker
/// and returns at once, so the first frame usually arrives while that worker
/// is still compiling. Whatever the strategy, nothing is compiled twice and no
/// frame is encoded or submitted for the warm-up's sake: the strategies differ
/// only in how much of the list must exist before the first frame records, and
/// on which thread the rest is built.
///
/// [`Self::Steal`] is the default because it is the fastest first frame by a
/// wide margin: the other two make the first frame pay for the whole list,
/// and building it on two threads ([`Self::Finish`]) measured no faster than
/// on the worker alone ([`Self::Await`]) — every build goes through the one
/// driver pipeline cache. On a Pixel 4a (Adreno 618) the first frame's
/// pipeline wait was about 15 ms stealing against 75 ms for either of the
/// other two with the driver cache seeded, and about 180 ms against 410 ms
/// without one. The other two remain for a host whose first frame is followed
/// at once by frames that need the whole list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstFrameWarmUp {
    /// Settle nothing up front: the frame requests the variants it draws,
    /// stealing a queued one and waiting for one in flight, and the worker
    /// builds the rest after it.
    Steal,
    /// Wait — up to [`FIRST_FRAME_WARM_UP_TIMEOUT`] — for the worker to build
    /// the whole list, compiling nothing on the render thread.
    Await,
    /// Request the whole list on the render thread
    /// (`frust_engine::EngineRenderer::finish_warm_up`): queued variants are
    /// built here while the worker builds others, in-flight ones are awaited.
    Finish,
}

/// Selects the [`FirstFrameWarmUp`] strategy: `steal`, `await` or `finish`
/// (any case), from the compile-time `--define` or the runtime environment —
/// a non-empty runtime value wins. Unset, empty or unrecognised means
/// [`FirstFrameWarmUp::DEFAULT`].
pub(crate) const FIRST_FRAME_WARM_UP_VAR: &str = "FRUST_FIRST_FRAME_WARM_UP";

/// The longest [`FirstFrameWarmUp::Await`] holds the first frame back. Far
/// above any healthy device's whole warm-up; a driver that has not finished by
/// then lets the frame steal what it still needs instead of stalling it.
pub(crate) const FIRST_FRAME_WARM_UP_TIMEOUT: Duration = Duration::from_secs(1);

impl FirstFrameWarmUp {
    /// The strategy a build without [`FIRST_FRAME_WARM_UP_VAR`] runs.
    pub(crate) const DEFAULT: Self = Self::Steal;

    /// The strategy the process configuration selects.
    pub(crate) fn from_config() -> Self {
        Self::parse(
            option_env!("FRUST_FIRST_FRAME_WARM_UP"),
            std::env::var(FIRST_FRAME_WARM_UP_VAR).ok().as_deref(),
        )
    }

    /// The pure decision [`Self::from_config`] makes from the compile-time and
    /// runtime values.
    pub(crate) fn parse(compile_time: Option<&str>, runtime: Option<&str>) -> Self {
        let chosen = runtime
            .filter(|value| !value.is_empty())
            .or(compile_time.filter(|value| !value.is_empty()));
        match chosen {
            None => Self::DEFAULT,
            Some(value) if value.eq_ignore_ascii_case("steal") => Self::Steal,
            Some(value) if value.eq_ignore_ascii_case("await") => Self::Await,
            Some(value) if value.eq_ignore_ascii_case("finish") => Self::Finish,
            Some(value) => {
                log::warn!(
                    "frust-render: unknown {FIRST_FRAME_WARM_UP_VAR}={value:?} (expected steal, \
                     await or finish); using {}",
                    Self::DEFAULT.name()
                );
                Self::DEFAULT
            }
        }
    }

    /// The value [`FIRST_FRAME_WARM_UP_VAR`] names this strategy by.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Steal => "steal",
            Self::Await => "await",
            Self::Finish => "finish",
        }
    }
}

/// Applies `strategy` to `engine` before the first frame after an install
/// records, once per surface: `pending` is that surface's
/// [`ReadySurface::warm_up_pending`], cleared here. Encodes and submits
/// nothing. The strategy is logged once per process, with what it left.
fn settle_first_frame_warm_up(
    pending: &mut bool,
    strategy: FirstFrameWarmUp,
    engine: &mut frust_engine::EngineRenderer,
    device: &wgpu::Device,
) {
    if !std::mem::take(pending) {
        return;
    }
    let done = match strategy {
        FirstFrameWarmUp::Steal => engine.warm_up_done(),
        FirstFrameWarmUp::Await => engine.wait_warm_up(FIRST_FRAME_WARM_UP_TIMEOUT),
        FirstFrameWarmUp::Finish => {
            engine.finish_warm_up(device);
            engine.warm_up_done()
        }
    };
    static STRATEGY_LOGGED: OnceLock<()> = OnceLock::new();
    STRATEGY_LOGGED.get_or_init(|| {
        log::info!(
            "frust-render first-frame warm-up: strategy={} (warm-up done before the first \
             frame: {done}, {} pipelines compiled)",
            strategy.name(),
            engine.compiled_pipelines()
        );
    });
}

/// The per-surface renderer.
///
/// The engine variant records into the acquired swapchain view (or, on the
/// un-premultiplying arm, into the surface's intermediate) in
/// [`SurfaceRenderer::submit`]. A one-variant enum — the experimental
/// `vello_cpu`-backed `Cpu` variant and its `cpu-tier` feature were retired
/// alongside the vello-classic renderer's own removal, and the cargo feature
/// that once gated this one went with the choice it described.
// The renderer is boxed: the whole `ReadySurface` already lives behind a
// `Box` (`SurfaceState::Ready`), so nothing on the hot path pays for its
// size.
enum TierBackend {
    /// The frust-owned engine path: a
    /// `frust_scene::Scene` compiled into sparse strips and recorded into the
    /// frame's own `wgpu::CommandEncoder` by
    /// [`frust_engine::EngineRenderer`], which never submits — the encoder is
    /// created and submitted in [`SurfaceRenderer::submit`].
    Engine {
        engine: Box<frust_engine::EngineRenderer>,
        /// How many of this surface's frames the engine has refused so far
        /// (a scheduler escalation, an unserveable frame, a capacity ceiling).
        ///
        /// Counted rather than logged per frame: a refusal that reproduces
        /// every frame would otherwise flood the log with one identical line
        /// per vsync. The count feeds [`frust_gpu::context::decide_log_action`] —
        /// the same latch the uncaptured-`wgpu`-error handler uses — so the
        /// first few refusals are reported in full, the latch is announced
        /// once, and the running total keeps surfacing on the periodic debug
        /// bump afterwards.
        refused_frames: u32,
        /// The periodic-summary clock that takes over once the latch above has
        /// gone silent (see [`log_engine_refusal`]).
        refusal_summary: RefusalSummary,
        /// The frame's fragment-shader pre-pass: every
        /// `frust_scene::Command::ShaderQuad` this surface draws, rendered
        /// into a pooled offscreen target and registered with `engine` as a
        /// scene texture before the frame that samples it is compiled.
        ///
        /// Per surface, beside the renderer whose registry it writes and
        /// seeded from the same persisted `wgpu::PipelineCache`: its targets
        /// and compiled user programs are device-bound, so they die with the
        /// surface exactly as the engine's own resources do.
        shader_quads: Box<frust_engine::ShaderQuadPass>,
        /// This surface's GPU timestamp ring — real per-pass GPU time, rather
        /// than the CPU wall-clock spans around `encode`/`submit`.
        ///
        /// Created for every engine surface and *inert* unless the device was
        /// created with `wgpu::Features::TIMESTAMP_QUERY`, which is the only
        /// thing that decides whether a frame line reports `gpu_q=1`. Inert
        /// costs one empty `Vec` and a branch per pass — no query set, no
        /// buffers, no map — so there is nothing to feature-gate at this
        /// level.
        timestamps: frust_gpu::diag::TimestampRing,
        /// This surface engine's side of the external-pass seam
        /// (`crate::external_pass`): which registration it last ran under
        /// each id, reconciled against the process-wide registry on every
        /// drain so this engine — and only this one — clears the bindings
        /// of passes that went away.
        ///
        /// Built fresh beside every engine, because the bindings it tracks
        /// live in that engine and die with it.
        external_passes: crate::external_pass::ExternalPassDrain,
    },
}

/// One frame's real GPU time, split by the spans `frust-engine` names
/// ([`frust_engine::EngineSpan`]).
///
/// The value [`SurfaceRenderer::gpu_pass_timings`] hands a shell so it can put
/// GPU cost on the frame line beside the CPU spans it measured itself. Plain
/// `Duration`s — no `wgpu` type crosses this crate's boundary
/// (`docs/CODE_STANDARDS.md`'s wgpu-leak anti-pattern).
///
/// [`Self::total`] is the sum of the four, which is the frame's *attributed*
/// GPU pass time: the queue and driver gaps between passes belong to no pass
/// and are deliberately not folded in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuPassTimings {
    /// Work recorded ahead of the frame's own passes — the glyph-atlas replay.
    pub prepass: Duration,
    /// The frame's own surface passes: clear, opaque strips, alpha strips and
    /// the hole punch.
    pub main: Duration,
    /// Off-screen layer pages and filter passes.
    pub composite: Duration,
    /// The present-side conversion pass a straight-alpha swapchain needs.
    pub blit: Duration,
}

impl GpuPassTimings {
    /// The sum of every span.
    #[must_use]
    pub fn total(&self) -> Duration {
        self.prepass
            .saturating_add(self.main)
            .saturating_add(self.composite)
            .saturating_add(self.blit)
    }
}

/// The surface half of the lifecycle machine, parallel to [`SurfacePhase`].
///
/// `Ready` is boxed: the live GPU resources dwarf the empty variants, and
/// boxing keeps the common `NoSurface`/`Lost` states cheap to move.
enum SurfaceState {
    NoSurface,
    Ready(Box<ReadySurface>),
    Lost,
}

/// A frame that has been rendered and queue-submitted but **not yet
/// presented** — the deferred half of [`SurfaceRenderer::submit_deferred`].
///
/// Opaque by design: it wraps a `wgpu::SurfaceTexture` (and the
/// `wgpu::Queue` that presents it) behind private fields with no accessor,
/// exactly like [`DetachedSurface`](crate::DetachedSurface), so no `wgpu` type
/// is nameable outside this crate (`docs/CODE_STANDARDS.md`'s wgpu-leak
/// anti-pattern). It is `Send` — a `wgpu::SurfaceTexture` owns its swapchain
/// frame and borrows nothing, and a `wgpu::Queue` is a cheap `Send + Sync`
/// handle — which is the whole point: a shell can hand it from the render
/// thread to the thread that must issue the present.
///
/// **Why deferring the present is a contract, not a micro-optimisation.** On
/// iOS, a `CAMetalLayer` with `presentsWithTransaction = true` requires
/// `[drawable present]` to run on the thread committing the `CATransaction`
/// that carries the sibling views' geometry. wgpu-hal's Metal present already
/// implements exactly that shape when the layer has the flag set (submit a
/// present command buffer, `waitUntilScheduled`, then `drawable.present()`) —
/// it simply runs it on whichever thread calls [`Self::present`]. Under the
/// render-thread split that thread commits no transaction, so the drawable is
/// never handed to the compositor at all (measured: total loss of presentation).
/// Handing this value to the UI thread and
/// presenting *there* is what lets frust's surface land in the same transaction
/// as the platform-view geometry while the split stays on.
///
/// Dropping one without presenting is safe and deliberate: the drawable returns
/// to the layer's pool un-presented and that frame is simply skipped — the
/// depth-1 latest-wins discipline (a newer frame supersedes an un-presented
/// older one rather than blocking on it).
pub struct DeferredPresent {
    texture: wgpu::SurfaceTexture,
    /// The queue the present is scheduled on. Carried because wgpu 30 moved
    /// the present from `SurfaceTexture::present(self)` onto
    /// `Queue::present(texture)`, and this handle outlives the `RenderContext`
    /// borrow that produced it.
    queue: wgpu::Queue,
}

impl std::fmt::Debug for DeferredPresent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeferredPresent").finish_non_exhaustive()
    }
}

impl DeferredPresent {
    /// Wraps an acquired, submitted, un-presented frame — the overlay spike's
    /// way of handing its frame out beside the main one
    /// ([`crate::overlay::OverlaySurface::take_deferred_present`]).
    pub(crate) fn new(texture: wgpu::SurfaceTexture, queue: wgpu::Queue) -> Self {
        Self { texture, queue }
    }

    /// Present the deferred frame **on the calling thread**.
    ///
    /// Consumes the handle, so a frame can never be presented twice. With
    /// `presentsWithTransaction` set on the target `CAMetalLayer` this is the
    /// call that must run on the transaction-committing (UI) thread; on every
    /// other platform/configuration it is an ordinary present that happens to
    /// have been moved off the submit site.
    pub fn present(self) {
        self.queue.present(self.texture);
    }
}

/// Per-surface renderer and lifecycle state machine.
///
/// Holds the current surface state plus the cross-call stashes one frame
/// needs. Constructed empty with [`SurfaceRenderer::new`]; the shell brings it
/// online with [`on_surface_created`](Self::on_surface_created).
pub struct SurfaceRenderer {
    state: SurfaceState,
    /// Consecutive `AcquireStatus::Invalid` acquires retried via `Reconfigure`
    /// since the last successful acquire or surface (re)install — see
    /// `frust_gpu::lifecycle`'s `decide_acquire`/`MAX_INVALID_RECONFIGURES`.
    /// Reset on a successful acquire, on giving up (transitioning to
    /// `SurfaceLost`), and on installing a fresh surface.
    consecutive_invalid: u8,
    /// Consecutive `AcquireStatus::Transient` (`Timeout`/`Occluded`) acquires
    /// skipped since the last other acquire status or surface (re)install —
    /// see `frust_gpu::lifecycle`'s `decide_acquire_streaks`/
    /// `MAX_TRANSIENT_SKIPS`: at the cap the swapchain is reconfigured instead
    /// of skipped, which reclaims any image a dropped, un-presented texture
    /// leaked on Vulkan.
    consecutive_transient: u8,
    /// Persisted, framed `wgpu::PipelineCache` blob (see
    /// [`frust_gpu::pipeline_cache`]) a prior run wrote and the shell restored from
    /// disk via [`set_initial_pipeline_cache_data`](Self::set_initial_pipeline_cache_data),
    /// consumed at the next surface install to seed the engine's shader-pipeline
    /// compilation. `None` is a cold start. Only meaningful on adapters with
    /// `PIPELINE_CACHE` (any Vulkan adapter); validated and discarded elsewhere.
    initial_cache_data: Option<Vec<u8>>,
    /// Sub-step durations of the first surface install, until a shell takes them.
    install_timings: Option<InstallTimings>,
    /// Whether the first install has been measured (later installs are not).
    install_timings_seen: bool,
    /// The swapchain texture [`Self::acquire`] acquired and stashed for
    /// [`Self::submit`] to render into and present (the acquire/submit span split).
    /// `None` outside an in-flight `acquire`→`submit` pair — set only on an
    /// [`AcquireOutcome::Acquired`] result, taken by the next [`Self::submit`].
    /// A `wgpu::SurfaceTexture` is owned (it does not borrow the surface), so
    /// stashing it here between the two clock-separated calls keeps the wgpu type
    /// confined to `frust-render` while letting a shell time each span with its
    /// own clock (timing stays shell-owned — see `frust-shell-common::perf`).
    ///
    /// Never dropped un-presented while its swapchain lives: on `wgpu-hal`'s
    /// Vulkan backend a dropped `SurfaceTexture` is never returned to the
    /// swapchain (its discard is a no-op, upstream gfx-rs/wgpu#5723), so each
    /// such drop leaks an image until acquire times out for good. The only
    /// drops are the ones that destroy or recreate the swapchain in the same
    /// step — [`Self::adopt_surface_state`] and [`Self::on_surface_changed`] —
    /// which reclaims every image it held.
    pending_present: Option<wgpu::SurfaceTexture>,
    /// The `base_color` [`Self::encode`] was called with, stashed since the
    /// render that consumes `base_color` runs in [`Self::submit`] (it targets
    /// the acquired swapchain texture, which does not exist until
    /// [`Self::acquire`]), so the color must survive the gap between `encode`
    /// and `submit`. `None` outside an in-flight engine frame.
    pending_base_color: Option<peniko::Color>,
    /// The engine tier's owned copy of the frame's scene — its counterpart to
    /// [`Self::scene`], and reused across frames for the same reason.
    ///
    /// [`Self::encode`] plans it (`EngineRenderer::prepare`), but recording
    /// it needs the GPU resources only [`Self::submit`] has (the acquired
    /// swapchain view), and `encode_prepared` takes the planned scene again,
    /// so the borrowed `&Scene` has to survive the gap between the two calls.
    /// `clone_from` reuses this buffer's capacity, so a steady-state frame
    /// allocates nothing.
    ///
    /// **Measurement note.** `encode_us` holds the copy plus the plan — the
    /// scene compile and the frame's schedule — and `submit_us` the paint
    /// resolution and command recording.
    engine_scene: frust_scene::Scene,
    /// The attachment the in-flight frame was planned against, from the
    /// [`Self::encode`] that planned it until the `submit` that records it
    /// (see [`check_plan_target`]). Dropped wherever the plan itself is.
    planned_target: Option<PlanTarget>,
    /// Every frame this renderer's engine refused ([`Self::engine_refusals`]).
    refusals: EngineRefusalReport,
    /// The `FRUST_RENDER_INJECT_REFUSAL` clock, read from the process
    /// configuration once, here.
    injector: RefusalInjector,
    /// The first rendered frame's submit decomposition, until the shell takes
    /// it (see [`Self::take_first_submit_breakdown`]).
    #[cfg(feature = "perf-trace")]
    first_submit: Option<FirstSubmitBreakdown>,
    /// Whether a first rendered frame has been measured already.
    #[cfg(feature = "perf-trace")]
    first_submit_seen: bool,
    /// What [`Self::take_retained_ledger`] last handed out: the engine's
    /// retained generation, or `Some(None)` for the empty ledger of a renderer
    /// with no engine. `None` until the first take and again at every surface
    /// episode's start or end, so the next take always publishes.
    retained_published: Option<Option<u64>>,
    /// The paint serial the shell named for the next scene
    /// ([`Self::note_scene_serial`]); `0` until one is noted.
    scene_serial: u64,
    /// The scene [`Self::encode`] took last, until a `submit` commits or
    /// drops it: its paint serial, and whether it records a retained page.
    /// `None` outside an in-flight frame.
    pending_serial: Option<(u64, bool)>,
    /// The paint serial of the last scene a `submit` committed — the
    /// [`ResidentPages::frame`] every published ledger carries. A refused or
    /// skipped frame does not advance it; it outlives surface episodes.
    committed_serial: u64,
    /// Whether a scene recording a retained page was committed since the
    /// ledger was last handed out: the UI waits for a ledger covering that
    /// scene before drawing the page, so the next
    /// [`Self::take_retained_ledger`] publishes even when the store itself did
    /// not change (a page re-recorded at the same extent).
    recording_committed: bool,
    /// The device scale (physical / logical) last handed to
    /// [`Self::note_device_scale`], kept as raw bits so a change is an exact
    /// comparison. Outlives surface episodes: a recreate at the same scale is
    /// not a scale change (the fresh engine's store is empty anyway).
    device_scale: Option<u64>,
    /// Whether [`Self::encode`] hands the overlay spike's range to an overlay
    /// and keeps only the commands before the cut for this surface (see
    /// [`Self::set_overlay_split`]). Never set unless the spike is on, so off
    /// it the frame is the scene, copied whole, exactly as before.
    overlay_split: bool,
    /// The whole scene a segmented encode ([`Self::encode_segmented`] with at
    /// least one cut) was handed, kept for [`Self::submit_segmented`] to cut
    /// each overlay's range from — `engine_scene` holds only the main
    /// segment then. Reused across frames like `engine_scene`.
    segment_scene: frust_scene::Scene,
    /// Whether `segment_scene` holds the in-flight frame's scene: set by a
    /// segmented encode, cleared by every other encode and by the submit that
    /// consumes it.
    segment_pending: bool,
    /// The segmented encode's classification of each cut, in cut order
    /// ([`crate::overlay::cut_is_servable`]): which ranges the main segment
    /// excluded and the overlays draw, and which it kept. Valid exactly while
    /// `segment_pending` is; reused across frames.
    segment_service: Vec<CutServiceability>,
    /// How each surface's first frame meets the engine's pipeline warm-up,
    /// read from the process configuration once, here.
    first_frame_warm_up: FirstFrameWarmUp,
    /// The driver pipeline cache of the last surface episode, paired with its
    /// adapter fingerprint, kept from that episode's end until the next one
    /// begins so [`Self::pipeline_cache_data`] can still be read once the
    /// surface is gone — the moment a backgrounding app persists it.
    retired_pipeline_cache: Option<(wgpu::PipelineCache, String)>,
    /// Whether [`Self::trim_memory`] has been called. Outlives surface
    /// episodes, so an engine a later install builds is trimmed too: the trim
    /// is one-way for this renderer's life.
    memory_trimmed: bool,
}

/// One retained page the renderer holds resident: the key it was recorded
/// under (`Command::PushRetained`'s `key`), its rasterized extent in physical
/// pixels and the scale it was rasterized at.
///
/// Both are the page *as rasterized*: the bracket's rectangle mapped through
/// its transform with the presentation scale applied, so `scale` is the device
/// scale times the bracket's own `scale` (see `frust_engine::cache::retained`).
/// A page is reusable by a `DrawRetained` with the same linear transform at any
/// alpha and any translation, and by nothing else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResidentPage {
    /// The raw retained key.
    pub key: u64,
    /// The page's extent in physical pixels.
    pub extent_px: (u32, u32),
    /// The device scale the page was rasterized at.
    pub scale: f32,
}

/// The retained pages a [`SurfaceRenderer`] holds resident after its last
/// frame — the renderer's side of the resident-key ledger.
///
/// Plain data, so this crate needs no `frust-core` edge: a shell converts it
/// into `frust_core::RetainedLedger` (`RetainedLedger::from_entries`) and hands
/// it to the UI tree for the next paint, one frame stale by design.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResidentPages {
    /// Resident pages, in no particular order.
    pub pages: Vec<ResidentPage>,
    /// The paint serial ([`SurfaceRenderer::note_scene_serial`]) of the last
    /// scene whose retained-store commit the renderer completed before this
    /// was taken — what lets the UI tell a page holding its latest recording
    /// from one holding an older recording under the same key. A refused or
    /// failed frame does not advance it; the empty ledger a store clear,
    /// surface destroy or scale change leaves carries the last committed
    /// serial (`0` before any).
    pub frame: u64,
}

/// `engine`'s retained store as the plain data a shell publishes, stamped with
/// `frame`, the serial of the last committed scene — the one conversion
/// [`SurfaceRenderer::retained_ledger`] makes, kept free so it is testable
/// against a real engine with no surface in the loop.
fn resident_pages(engine: &frust_engine::EngineRenderer, frame: u64) -> ResidentPages {
    ResidentPages {
        pages: engine
            .retained_ledger()
            .map(|entry| ResidentPage {
                key: entry.key,
                extent_px: entry.extent_px,
                scale: entry.scale,
            })
            .collect(),
        frame,
    }
}

/// Whether `scene` records a retained page (opens a `PushRetained` bracket).
fn scene_records_retained(scene: &frust_scene::Scene) -> bool {
    scene
        .commands()
        .iter()
        .any(|command| matches!(command, frust_scene::Command::PushRetained { .. }))
}

/// Where the first rendered frame's `submit` time went.
///
/// The three parts partition the span: `encode` excludes `pipeline_wait`, and
/// `queue` is `Queue::submit` plus `Queue::present` (the present is absent
/// when the caller presents a deferred frame itself).
#[cfg(feature = "perf-trace")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FirstSubmitBreakdown {
    /// Time inside the pipeline cache resolving not-yet-held variants.
    pub pipeline_wait: std::time::Duration,
    /// The engine's encode, less `pipeline_wait`.
    pub encode: std::time::Duration,
    /// `Queue::submit` plus the present.
    pub queue: std::time::Duration,
}

/// The first-frame timing probe `submit_impl` threads through its arms. A
/// zero-sized no-op without `perf-trace`.
#[cfg(feature = "perf-trace")]
struct SubmitProbe {
    armed: bool,
    encode_start: Option<web_time::Instant>,
    queue_start: Option<web_time::Instant>,
    breakdown: FirstSubmitBreakdown,
}

#[cfg(feature = "perf-trace")]
impl SubmitProbe {
    fn new(armed: bool) -> Self {
        Self {
            armed,
            encode_start: None,
            queue_start: None,
            breakdown: FirstSubmitBreakdown::default(),
        }
    }

    fn encode_begin(&mut self, engine: &mut frust_engine::EngineRenderer) {
        if self.armed {
            // Discard whatever earlier work (the install's warm-up) accrued.
            let _ = engine.take_pipeline_wait();
            self.encode_start = Some(web_time::Instant::now());
        }
    }

    fn encode_end(&mut self, engine: &mut frust_engine::EngineRenderer) {
        if let Some(start) = self.encode_start.take() {
            let total = start.elapsed();
            self.breakdown.pipeline_wait = engine.take_pipeline_wait();
            self.breakdown.encode = total.saturating_sub(self.breakdown.pipeline_wait);
        }
    }

    fn queue_begin(&mut self) {
        if self.armed {
            self.queue_start = Some(web_time::Instant::now());
        }
    }

    fn queue_end(&mut self) {
        if let Some(start) = self.queue_start.take() {
            self.breakdown.queue = start.elapsed();
        }
    }
}

#[cfg(not(feature = "perf-trace"))]
struct SubmitProbe;

#[cfg(not(feature = "perf-trace"))]
impl SubmitProbe {
    fn new(_armed: bool) -> Self {
        Self
    }
    fn encode_begin(&mut self, _engine: &mut frust_engine::EngineRenderer) {}
    fn encode_end(&mut self, _engine: &mut frust_engine::EngineRenderer) {}
    fn queue_begin(&mut self) {}
    fn queue_end(&mut self) {}
}

impl Default for SurfaceRenderer {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the first surface install spent its time, from the
/// `on_surface_created_*` entry to `install_surface`'s exit. Durations, not
/// offsets. `device_create` is a part of `engine_surface` (reported on its own);
/// the other fields are disjoint, so
/// `engine_surface + cache_seed + caps_probe + engine.* + rest` is the whole
/// install.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstallTimings {
    /// Surface creation, device creation, capability gate and swapchain configure.
    pub engine_surface: Duration,
    /// The `ensure_device` call inside `engine_surface`.
    pub device_create: Duration,
    /// `create_pipeline_cache` (the driver-cache seed; ~0 off Vulkan).
    pub cache_seed: Duration,
    /// `TierCaps::probe`.
    pub caps_probe: Duration,
    /// `EngineRenderer::new`'s own split.
    pub engine: frust_engine::renderer::ConstructionTimings,
    /// The rest of `install_surface` (timestamp ring, shader quad pass, state adoption).
    pub rest: Duration,
}

impl SurfaceRenderer {
    /// Creates an empty renderer in [`SurfacePhase::NoSurface`].
    ///
    /// No GPU work happens here; the surface is created later by the shell via
    /// [`on_surface_created`](Self::on_surface_created) once a window/surface
    /// exists (deferred window creation on desktop, `surfaceCreated` on Android).
    pub fn new() -> Self {
        Self {
            state: SurfaceState::NoSurface,
            consecutive_invalid: 0,
            consecutive_transient: 0,
            initial_cache_data: None,
            install_timings: None,
            install_timings_seen: false,
            pending_present: None,
            pending_base_color: None,
            engine_scene: frust_scene::Scene::default(),
            planned_target: None,
            refusals: EngineRefusalReport::default(),
            injector: RefusalInjector::from_config(),
            #[cfg(feature = "perf-trace")]
            first_submit: None,
            #[cfg(feature = "perf-trace")]
            first_submit_seen: false,
            retained_published: None,
            scene_serial: 0,
            pending_serial: None,
            committed_serial: 0,
            recording_committed: false,
            device_scale: None,
            overlay_split: false,
            segment_scene: frust_scene::Scene::default(),
            segment_pending: false,
            segment_service: Vec::new(),
            first_frame_warm_up: FirstFrameWarmUp::from_config(),
            retired_pipeline_cache: None,
            memory_trimmed: false,
        }
    }

    /// Takes the first rendered frame's submit decomposition, once.
    ///
    /// `Some` from the first [`FrameOutcome::Rendered`] submit until taken;
    /// `None` before it, after it was taken, and on every later frame.
    #[cfg(feature = "perf-trace")]
    pub fn take_first_submit_breakdown(&mut self) -> Option<FirstSubmitBreakdown> {
        self.first_submit.take()
    }

    /// Drops the in-flight frame's cross-call stash: the engine arm's
    /// `base_color`, the encoded scene's serial and its plan's target.
    ///
    /// It describes one frame of one surface, so any event that ends a
    /// surface's life (`on_surface_destroyed`) or replaces it
    /// (`install_surface`) must drop it rather than let the next `submit`
    /// consume a stale colour. Idempotent.
    fn clear_pending_frame(&mut self) {
        self.pending_base_color = None;
        self.pending_serial = None;
        self.segment_pending = false;
        self.planned_target = None;
    }

    /// Every frame this renderer's engine has refused so far, across every
    /// surface it held: refused at the encode-stage plan (skipped before
    /// anything was acquired) or while recording after acquire. The count is
    /// the sum of the per-surface counts the refusal log reports; the first
    /// reason is latched.
    #[must_use]
    pub fn engine_refusals(&self) -> EngineRefusalReport {
        self.refusals.clone()
    }

    /// Adopt `state` and reset everything else scoped to ONE surface: the
    /// `Invalid`-reconfigure and `Transient`-skip streaks, the in-flight
    /// frame's stash and any swapchain texture still stashed for it.
    ///
    /// The one place a surface episode begins or ends. `install_surface`
    /// enters through it with the freshly built [`SurfaceState::Ready`];
    /// `on_surface_destroyed` leaves through it with
    /// [`SurfaceState::NoSurface`]; and [`Self::acquire`]'s give-up arm leaves
    /// through it with [`SurfaceState::Lost`] — so a reset can never be
    /// written into one of those paths and forgotten in another. Everything
    /// reset here describes the surface being replaced or torn down: the
    /// streak belonged to it, and the stash describes one of its frames.
    /// Nothing else may assign `self.state`.
    ///
    /// The retained ledger last published is reset with them: a new episode's
    /// engine starts with an empty store and an ended one has none, so the
    /// next [`Self::take_retained_ledger`] publishes (the empty ledger, either
    /// way) whatever generation the old engine had reached.
    ///
    /// A swapchain texture still stashed by an `acquire` no `submit` consumed
    /// is dropped here, deliberately and before the surface it came from: it
    /// belongs to the swapchain this episode change destroys, which takes the
    /// image with it, and presenting it would show a frame nothing was drawn
    /// into on a surface that is going away.
    ///
    /// An episode that ends hands its driver pipeline cache to
    /// [`Self::retired_pipeline_cache`]; the rest of the episode is dropped when
    /// this method's block for the old surface ends, which joins the engine's
    /// warm-up worker, so everything it built is in the cache by the time the
    /// method returns. That is safe because nothing reads the retired cache
    /// before then. An episode that begins drops whatever was retired there.
    fn adopt_surface_state(&mut self, state: SurfaceState) {
        self.pending_present = None;
        let previous = std::mem::replace(&mut self.state, SurfaceState::NoSurface);
        if let SurfaceState::Ready(ready) = previous {
            let ReadySurface { pipeline_cache, .. } = *ready;
            if pipeline_cache.is_some() {
                self.retired_pipeline_cache = pipeline_cache;
            }
        }
        if matches!(state, SurfaceState::Ready(_)) {
            self.retired_pipeline_cache = None;
        }
        self.state = state;
        self.consecutive_invalid = 0;
        self.consecutive_transient = 0;
        self.clear_pending_frame();
        self.retained_published = None;
    }

    /// Restores the persisted pipeline-cache blob a prior run produced via
    /// [`pipeline_cache_data`](Self::pipeline_cache_data), to seed the engine's
    /// shader-pipeline compilation at the next surface install and cut warm-start
    /// shader/pipeline compilation to near zero on Vulkan.
    ///
    /// Builder-style (a setter rather than a new `on_surface_created*`
    /// parameter) so the three surface-creation entry points — and every shell
    /// call site — keep their signatures; the shell (persistence lands in tasks
    /// 13/14) calls this once after [`SurfaceRenderer::new`] and before the
    /// first `on_surface_created*`. Has no effect in practice on adapters
    /// without `PIPELINE_CACHE` (Metal/DX12): the blob is validated against
    /// the live adapter at install time and discarded on any mismatch. Passing
    /// `None` clears any restored blob (a cold start).
    ///
    /// **Caller contract (provenance):** `data` must be bytes this renderer
    /// itself previously produced via
    /// [`pipeline_cache_data`](Self::pipeline_cache_data) and the shell
    /// persisted verbatim — never bytes from any other source. The framing
    /// check downstream (`frust_gpu::pipeline_cache::unframe`) proves the
    /// magic tag and the adapter fingerprint, which is provenance by
    /// convention rather than integrity: a deliberately forged blob passing
    /// that frame reaches `wgpu`'s `unsafe` pipeline-cache seam, whose
    /// contract makes foreign data undefined behaviour. This method stays
    /// safe because the obligation is a data-handling rule for the shell's
    /// persistence layer, not something a signature can enforce.
    pub fn set_initial_pipeline_cache_data(&mut self, data: Option<Vec<u8>>) {
        self.initial_cache_data = data;
    }

    /// The current pipeline-cache data to persist, framed with the adapter
    /// fingerprint so a later launch can validate it before reuse (see
    /// [`frust_gpu::pipeline_cache`]).
    ///
    /// Read from the live surface's cache, or — between a surface's destroy
    /// and the next install — from the cache that surface left behind, which
    /// then holds everything its engine built. `None` when there is neither —
    /// nothing installed yet, or an adapter without `PIPELINE_CACHE`
    /// (Metal/DX12) — or when the driver has produced nothing to hand back
    /// yet. The shell writes the returned bytes to disk and feeds them back via
    /// [`set_initial_pipeline_cache_data`](Self::set_initial_pipeline_cache_data)
    /// on the next launch.
    pub fn pipeline_cache_data(&self) -> Option<Vec<u8>> {
        let (cache, key) = match &self.state {
            SurfaceState::Ready(ready) => ready.pipeline_cache.as_ref()?,
            SurfaceState::NoSurface | SurfaceState::Lost => self.retired_pipeline_cache.as_ref()?,
        };
        let data = cache.get_data()?;
        Some(frust_gpu::pipeline_cache::frame(key, &data))
    }

    /// How many pipelines the engine's warm-up worker has finished building,
    /// or `None` outside [`SurfacePhase::SurfaceReady`].
    ///
    /// Diagnostic: a shell logs it beside the persisted pipeline-cache size so
    /// a small blob can be read against how much of the warm-up had landed.
    pub fn pipeline_warm_up_finished(&self) -> Option<u64> {
        let SurfaceState::Ready(ready) = &self.state else {
            return None;
        };
        let TierBackend::Engine { engine, .. } = &ready.backend;
        Some(engine.warm_up_finished())
    }

    /// Whether the engine's warm-up has built every pipeline on its list, by
    /// whichever thread built it, or `None` outside
    /// [`SurfacePhase::SurfaceReady`].
    ///
    /// A shell reads it to time a [`Self::pipeline_cache_data`] persist: the
    /// blob read once this is `true` holds the whole warm-up list.
    pub fn pipeline_warm_up_done(&self) -> Option<bool> {
        let SurfaceState::Ready(ready) = &self.state else {
            return None;
        };
        let TierBackend::Engine { engine, .. } = &ready.backend;
        Some(engine.warm_up_done())
    }

    /// How many render pipelines the engine has compiled so far, or `None`
    /// outside [`SurfacePhase::SurfaceReady`]. Diagnostic, beside the
    /// persisted pipeline-cache size.
    pub fn compiled_pipelines(&self) -> Option<u64> {
        let SurfaceState::Ready(ready) = &self.state else {
            return None;
        };
        let TierBackend::Engine { engine, .. } = &ready.backend;
        Some(engine.compiled_pipelines())
    }

    /// The retained pages the renderer holds resident after its last frame (see
    /// [`ResidentPages`]): the engine's retained-page store, read as plain
    /// data. Empty outside [`SurfacePhase::SurfaceReady`] — with no surface there
    /// is no engine and no page. Never blocks, and allocates nothing while the
    /// store is empty.
    pub fn retained_ledger(&self) -> ResidentPages {
        let SurfaceState::Ready(ready) = &self.state else {
            return ResidentPages {
                pages: Vec::new(),
                frame: self.committed_serial,
            };
        };
        let TierBackend::Engine { engine, .. } = &ready.backend;
        resident_pages(engine, self.committed_serial)
    }

    /// [`Self::retained_ledger`], but only when it changed since the last call
    /// — a page added, evicted or re-rendered at another extent, the store
    /// cleared, or the surface created, recreated or destroyed (each of which
    /// starts the next call over, so a fresh or torn-down surface always
    /// publishes its empty ledger) — or when a committed scene recorded a page
    /// while the store holds any: the UI draws a page only once a ledger
    /// covers the scene that recorded it, and a page re-recorded at the same
    /// extent changes nothing else. `None` when neither happened.
    ///
    /// What a shell calls after each frame's submit to publish the ledger
    /// without re-publishing an unchanged one every frame.
    pub fn take_retained_ledger(&mut self) -> Option<ResidentPages> {
        let (generation, holds_pages) = match &self.state {
            SurfaceState::Ready(ready) => {
                let TierBackend::Engine { engine, .. } = &ready.backend;
                (
                    Some(engine.retained_generation()),
                    engine.retained_ledger().next().is_some(),
                )
            }
            SurfaceState::NoSurface | SurfaceState::Lost => (None, false),
        };
        let recorded = std::mem::take(&mut self.recording_committed) && holds_pages;
        if self.retained_published == Some(generation) && !recorded {
            return None;
        }
        self.retained_published = Some(generation);
        Some(self.retained_ledger())
    }

    /// Name the paint serial (`frust_core::PaintOutcome::paint_serial`) of the
    /// scene the next [`Self::encode`] takes. A shell calls it before every
    /// encode, on whichever thread renders, with the serial that travelled
    /// with the scene; once that scene's frame is committed, every ledger this
    /// renderer publishes carries the serial as its [`ResidentPages::frame`].
    /// A shell that never calls it publishes ledgers stamped `0`.
    pub fn note_scene_serial(&mut self, serial: u64) {
        self.scene_serial = serial;
    }

    /// Whether a frame was refused since the last call because a
    /// `DrawRetained` named a page the engine did not hold (the engine then
    /// empties its store), clearing the flag.
    ///
    /// The refused frame presented nothing, so a shell seeing `true` owes the
    /// widget tree one more paint, against the emptied ledger it publishes
    /// alongside — otherwise an idle screen would keep the frame before the
    /// refused one until something else asked for a paint.
    pub fn take_retained_refusal(&mut self) -> bool {
        match &mut self.state {
            SurfaceState::Ready(ready) => {
                let TierBackend::Engine { engine, .. } = &mut ready.backend;
                engine.take_retained_refusal()
            }
            SurfaceState::NoSurface | SurfaceState::Lost => false,
        }
    }

    /// Answer platform memory pressure (iOS `didReceiveMemoryWarning`): the
    /// engine holds its retained pages and glyph atlas to the plain mobile
    /// tier's ceilings (`frust_engine::EngineRenderer::trim_memory`, which
    /// logs what it did). One-way: every engine a later surface install builds
    /// is trimmed as it is built. With no surface, only that is recorded.
    ///
    /// Evicted retained pages advance the store's generation, so the next
    /// [`Self::take_retained_ledger`] publishes the smaller ledger.
    pub fn trim_memory(&mut self) {
        self.memory_trimmed = true;
        if let SurfaceState::Ready(ready) = &mut self.state {
            let TierBackend::Engine { engine, .. } = &mut ready.backend;
            engine.trim_memory();
        }
    }

    /// Whether [`Self::trim_memory`] has been called on this renderer.
    #[must_use]
    pub fn memory_trimmed(&self) -> bool {
        self.memory_trimmed
    }

    /// Drop every retained page the engine holds — what a device-scale change
    /// calls for, since every body is about to be laid out again. The next
    /// [`Self::take_retained_ledger`] reports the empty store. A no-op with no
    /// surface.
    pub fn clear_retained(&mut self) {
        if let SurfaceState::Ready(ready) = &mut self.state {
            let TierBackend::Engine { engine, .. } = &mut ready.backend;
            engine.clear_retained();
        }
    }

    /// Note the device scale (physical / logical, already sanitized by the
    /// shell) the coming frames are painted at — the one place a shell reports
    /// a scale change to the retained store.
    ///
    /// When `scale` differs from the last noted one (or none was noted yet),
    /// every resident page was rasterized for a scale no frame will name
    /// again, so the store is cleared ([`Self::clear_retained`]) and the next
    /// [`Self::take_retained_ledger`] publishes the empty ledger even when the
    /// store was empty already — the UI thread then paints every retained
    /// body again instead of naming pages that are gone. The same scale again
    /// is a no-op, so a shell may call this at every surface create and
    /// resize. Returns whether the scale changed.
    pub fn note_device_scale(&mut self, scale: f64) -> bool {
        let bits = scale.to_bits();
        if self.device_scale == Some(bits) {
            return false;
        }
        self.device_scale = Some(bits);
        self.clear_retained();
        self.retained_published = None;
        true
    }

    /// Whether the **live** surface actually resolved to a translucent
    /// (alpha-compositing) mode — the truth a shell's Mode B paint contract
    /// must key off, replacing the `SurfaceAlphaRequest` it *asked* for.
    ///
    /// [`SurfaceAlphaRequest::TranslucentPreferred`] is a *preference*: the
    /// configure step resolves it against the platform's advertised alpha modes
    /// and silently degrades to an opaque swapchain (with a `log::warn!`) when
    /// none is available. A shell that clears its base color to `TRANSPARENT`
    /// and lets `platform_view` slots punch their rects on the strength of the
    /// request alone then presents black rectangles on that opaque swapchain.
    /// Reading this after every successful `on_surface_created*`/
    /// [`on_surface_installed`](Self::on_surface_installed) — and re-reading it
    /// after every recreate — is what makes a fallback degrade to the Mode A
    /// contract (opaque base, no punch) instead.
    ///
    /// `false` outside [`SurfacePhase::SurfaceReady`]: with no live surface
    /// there is nothing translucent to composite against, and `false` is the
    /// safe (Mode A) default — never punch a hole you can't prove is a window.
    ///
    /// Deliberately **not** named `is_surface_translucent`: `RenderRoot` (which
    /// sits on the other side of this same call chain) already owns a method by
    /// that name for the *pushed* flag, and a shell threads this value straight
    /// into it. The signature is `wgpu`-free, like every other value crossing
    /// this crate's boundary (`docs/CODE_STANDARDS.md`'s wgpu-leak
    /// anti-pattern).
    pub fn surface_resolved_translucent(&self) -> bool {
        match &self.state {
            SurfaceState::Ready(ready) => ready.surface.resolved_translucent(),
            SurfaceState::NoSurface | SurfaceState::Lost => false,
        }
    }

    /// The most recent frame's real GPU time per pass, or `None` when this
    /// surface produces no such measurement.
    ///
    /// `None` — the `gpu_q=0` case a shell reports — for every reason there is:
    /// no live surface, a device created without
    /// `wgpu::Features::TIMESTAMP_QUERY` (which a build that did not compile
    /// `perf-trace` in never asks for), and the first few frames of a surface,
    /// before the ring's first readback has landed.
    ///
    /// The reading lags the calling frame: a frame's queries are mapped
    /// without ever blocking the frame path, so what comes back is a recent
    /// frame's GPU cost rather than the one being recorded. In steady state one
    /// fresh reading lands per frame, so the series is complete and offset,
    /// not sparse — see [`frust_gpu::diag::TimestampRing`].
    pub fn gpu_pass_timings(&self) -> Option<GpuPassTimings> {
        let SurfaceState::Ready(ready) = &self.state else {
            return None;
        };
        let TierBackend::Engine { timestamps, .. } = &ready.backend;
        let reading = timestamps.latest()?;
        let span = |which: frust_engine::EngineSpan| reading.span(which.index());
        Some(GpuPassTimings {
            prepass: span(frust_engine::EngineSpan::Prepass),
            main: span(frust_engine::EngineSpan::Main),
            composite: span(frust_engine::EngineSpan::Composite),
            blit: span(frust_engine::EngineSpan::Blit),
        })
    }

    /// Arms (or disarms) the overlay spike's split on this surface: while
    /// armed, [`Self::encode`] keeps only the commands before the scene's
    /// [`spike_cut`](crate::overlay::spike_cut) for this surface's frame,
    /// leaving the commands from the cut on to the host's
    /// [`OverlaySurface`](crate::overlay::OverlaySurface), which draws them
    /// from the same scene. A scene with no cut is drawn whole.
    ///
    /// A host arms it exactly while it has a live overlay to hand the range
    /// to — armed with none, those commands would be drawn nowhere. Refused
    /// (a no-op answering `false`) unless the spike is switched on
    /// ([`crate::overlay::OVERLAY_SPIKE_ENV_VAR`]), so no production path can
    /// arm it; answers whether the split is now armed.
    ///
    /// The surface keeps its single-target shape either way: the cut changes
    /// which commands this surface's one frame draws, never where it draws.
    /// The bracket rule a cut obeys is
    /// [`frust_engine::renderer::project_command_range`]'s.
    pub fn set_overlay_split(&mut self, armed: bool) -> bool {
        self.overlay_split = armed && crate::overlay::overlay_spike_enabled();
        self.overlay_split
    }

    /// The live surface's persisted driver cache, for an overlay built beside
    /// it to compile its pipelines through (see
    /// [`OverlaySurface::new`](crate::overlay::OverlaySurface::new)); `None`
    /// without a live surface or on an adapter without `PIPELINE_CACHE`.
    pub(crate) fn shared_pipeline_cache(&self) -> Option<wgpu::PipelineCache> {
        match &self.state {
            SurfaceState::Ready(ready) => ready
                .pipeline_cache
                .as_ref()
                .map(|(cache, _)| cache.clone()),
            SurfaceState::NoSurface | SurfaceState::Lost => None,
        }
    }

    /// The current lifecycle phase.
    pub fn phase(&self) -> SurfacePhase {
        match self.state {
            SurfaceState::NoSurface => SurfacePhase::NoSurface,
            SurfaceState::Ready(_) => SurfacePhase::SurfaceReady,
            SurfaceState::Lost => SurfacePhase::SurfaceLost,
        }
    }

    /// Brings the surface online (`surfaceCreated`/`resumed`): creates the
    /// swapchain and a device-bound renderer, transitioning to
    /// [`SurfacePhase::SurfaceReady`].
    ///
    /// Valid from any phase — calling it in `SurfaceLost` is how the shell
    /// recovers, and calling it in `SurfaceReady` replaces the surface (the old
    /// one is dropped first). `window` is any raw window handle the shell owns
    /// (`wgpu::SurfaceTarget`); no `winit` dependency is imposed here.
    ///
    /// Presentation uses vsync (`PresentMode::AutoVsync`), matching the
    /// vsync-driven frame pacing the platform shells provide.
    pub async fn on_surface_created(
        &mut self,
        ctx: &mut RenderContext,
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
        alpha: SurfaceAlphaRequest,
    ) -> Result<()> {
        let started = Instant::now();
        let surface = crate::context::create_engine_surface_from_target(
            ctx,
            window,
            width.max(1),
            height.max(1),
            wgpu::PresentMode::AutoVsync,
            alpha,
        )
        .await
        .map_err(|e| anyhow!("frust-render: failed to create render surface: {e}"))?;
        self.install_surface(ctx, surface, started)
    }

    /// Brings the surface online from a [`DetachedSurface`] that was created on
    /// the windowing/main thread via
    /// [`RenderContext::surface_factory`](crate::RenderContext::surface_factory),
    /// transitioning to [`SurfacePhase::SurfaceReady`] (the
    /// render-thread split).
    ///
    /// The desktop counterpart of [`on_surface_created`](Self::on_surface_created)
    /// for the split: `on_surface_created` reads the window handle *and*
    /// configures on one thread, but winit only yields that handle on the main
    /// thread — so the split creates the surface there
    /// ([`SurfaceFactory::create_detached_surface`](crate::SurfaceFactory::create_detached_surface))
    /// and hands the `Send` surface here, where the render thread that owns this
    /// renderer/context does the device + swapchain + blitter work. Presentation
    /// uses vsync (`PresentMode::AutoVsync`), matching `on_surface_created`.
    ///
    /// Valid from any phase (recreation after `SurfaceLost`/resume replaces the
    /// old surface — dropped first).
    pub async fn on_surface_installed(
        &mut self,
        ctx: &mut RenderContext,
        surface: DetachedSurface,
        width: u32,
        height: u32,
        alpha: SurfaceAlphaRequest,
    ) -> Result<()> {
        let started = Instant::now();
        let surface = crate::context::create_engine_surface(
            ctx,
            surface.into_surface(),
            width.max(1),
            height.max(1),
            wgpu::PresentMode::AutoVsync,
            alpha,
        )
        .await
        .map_err(|e| anyhow!("frust-render: failed to configure detached surface: {e}"))?;
        self.install_surface(ctx, surface, started)
    }

    /// Brings the surface online from a raw `ANativeWindow` pointer (Android
    /// `surfaceCreated`), transitioning to [`SurfacePhase::SurfaceReady`].
    ///
    /// Compiled unconditionally so a host `cargo check --target
    /// aarch64-linux-android` covers it. This is one of the framework's
    /// sanctioned unsafe entry points (see also
    /// [`on_surface_created_from_metal_layer`](Self::on_surface_created_from_metal_layer));
    /// the raw-pointer handling is isolated in
    /// [`frust_gpu::lifecycle::create_android_surface`].
    ///
    /// # Safety
    ///
    /// `window_ptr` must be a valid, acquired `ANativeWindow*` that outlives the
    /// surface (and all its `SurfaceTexture`s). See
    /// [`frust_gpu::lifecycle::create_android_surface`] for the full contract.
    pub async unsafe fn on_surface_created_from_android_window(
        &mut self,
        ctx: &mut RenderContext,
        window_ptr: *mut c_void,
        width: u32,
        height: u32,
        alpha: SurfaceAlphaRequest,
    ) -> Result<()> {
        let started = Instant::now();
        // SAFETY: forwarded to the caller's `on_surface_created_from_android_window`
        // contract — `window_ptr` is a valid, acquired ANativeWindow* outliving
        // the surface.
        let raw =
            unsafe { frust_gpu::lifecycle::create_android_surface(ctx.instance(), window_ptr) }?;
        let surface = crate::context::create_engine_surface(
            ctx,
            raw,
            width.max(1),
            height.max(1),
            wgpu::PresentMode::AutoVsync,
            alpha,
        )
        .await
        .map_err(|e| anyhow!("frust-render: failed to configure Android surface: {e}"))?;
        self.install_surface(ctx, surface, started)
    }

    /// Brings the surface online from a raw `CAMetalLayer*` pointer (iOS/macOS
    /// Swift shell surface creation), transitioning to
    /// [`SurfacePhase::SurfaceReady`].
    ///
    /// Only compiled on Apple targets (mirrors [`frust_gpu::lifecycle::create_metal_surface`]'s
    /// gating): the raw-pointer handling is isolated there, one of the
    /// framework's sanctioned unsafe boundaries alongside
    /// [`on_surface_created_from_android_window`](Self::on_surface_created_from_android_window).
    ///
    /// Presentation uses `Fifo` — the only present mode guaranteed on
    /// iOS/Metal (vsync-equivalent, matching the desktop/Android
    /// `AutoVsync` paths in spirit).
    ///
    /// # Safety
    ///
    /// `layer_ptr` must be a valid, live `CAMetalLayer*` that outlives the
    /// surface (and all its `SurfaceTexture`s). See
    /// [`frust_gpu::lifecycle::create_metal_surface`] for the full contract.
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    pub async unsafe fn on_surface_created_from_metal_layer(
        &mut self,
        ctx: &mut RenderContext,
        layer_ptr: *mut c_void,
        width: u32,
        height: u32,
        alpha: SurfaceAlphaRequest,
    ) -> Result<()> {
        let started = Instant::now();
        // SAFETY: forwarded to the caller's `on_surface_created_from_metal_layer`
        // contract — `layer_ptr` is a valid, live CAMetalLayer* outliving the
        // surface.
        let raw = unsafe { frust_gpu::lifecycle::create_metal_surface(ctx.instance(), layer_ptr) }?;
        let surface = crate::context::create_engine_surface(
            ctx,
            raw,
            width.max(1),
            height.max(1),
            wgpu::PresentMode::Fifo,
            alpha,
        )
        .await
        .map_err(|e| anyhow!("frust-render: failed to configure Metal surface: {e}"))?;
        self.install_surface(ctx, surface, started)
    }

    /// Wraps a freshly created `RenderSurface` in a device-bound renderer and
    /// installs it as the live surface. Shared by the safe and Android paths.
    fn install_surface(
        &mut self,
        ctx: &RenderContext,
        surface: EngineSurface,
        started: Instant,
    ) -> Result<()> {
        let engine_surface = started.elapsed();
        let device_create = surface.device_create;
        let install_started = Instant::now();
        // Seed the engine's shader-pipeline compilation from a persisted
        // `wgpu::PipelineCache` when the adapter supports it (Vulkan/Android) and
        // the shell restored a validated blob via
        // `set_initial_pipeline_cache_data`. Returns `None` on adapters without
        // `PIPELINE_CACHE` (Metal/DX12). Created before the backend below so
        // it can be handed to `EngineRenderer::new`.
        // SAFETY: `initial_cache_data` arrives only via
        // `set_initial_pipeline_cache_data`, whose documented caller contract
        // requires bytes this renderer itself produced through
        // `pipeline_cache_data` and the shell persisted verbatim — the
        // provenance `create_pipeline_cache`'s `# Safety` section requires.
        // This call site cannot itself prove that history; it relies on that
        // documented contract plus `unframe`'s magic-tag/adapter-fingerprint
        // check, which rejects every accidental mismatch (integrity against a
        // deliberate forgery is out of scope — see the setter's doc). `None`
        // is a cold start.
        let cache_started = Instant::now();
        let pipeline_cache =
            unsafe { ctx.create_pipeline_cache(self.initial_cache_data.as_deref()) };
        let cache_seed = cache_started.elapsed();

        // Build the backend. There is exactly one renderer and no tier to
        // dispatch on: `context::create_engine_surface` has already refused an
        // adapter the engine cannot drive, before any surface is configured.
        let (backend, caps_probe, engine_timings) = {
            let device = &ctx.device_handle().device;
            // Built for the format this surface's FRAMES will target,
            // because the engine warms its strip pipelines for exactly one
            // of them: the swapchain's own on the direct arm, the engine's
            // off-screen format on the un-premultiplying one, whose frames
            // land in a surface-owned intermediate instead
            // ([`engine_target_format`]).
            //
            // A resize keeps that format (`EngineSurface::resize`
            // rewrites only the dimensions), so `on_surface_changed`
            // resizes the renderer in place; a FORMAT change arrives as a
            // fresh surface and lands back here, building a renderer
            // warmed for the new format — off the frame path, and seeded
            // from the same persisted `wgpu::PipelineCache` blob, so a
            // re-warm after a format change is a driver-cache hit rather
            // than a cold compile.
            let probe_started = Instant::now();
            let caps = frust_gpu::TierCaps::probe(&ctx.device_handle().adapter);
            let caps_probe = probe_started.elapsed();
            let engine_format = engine_target_format(&surface.path, surface.config().format);
            let mut engine = frust_engine::EngineRenderer::new(
                device,
                &caps,
                engine_format,
                pipeline_cache.as_ref(),
            )
            .map_err(|e| anyhow!("frust-render: failed to create engine renderer: {e}"))?;
            if self.memory_trimmed {
                engine.trim_memory();
            }
            let engine_timings = engine.construction_timings();
            // One line per process naming the renderer, next to the
            // `render-path`/`aa-mode` lines, so a capture proves which
            // renderer produced the frames it is timing.
            //
            // FIXED EVIDENCE MARKER: the `frust-render tier=engine (...)`
            // text below is byte-for-byte load-bearing — every device gate
            // greps logcat/console for it and `benchmarks/RESULTS.md`
            // quotes it verbatim. It outlived the retirement of the tier
            // *selection* deliberately (there is nothing left to select,
            // but the receipts still have to match), so do not reword,
            // re-case or re-punctuate it, and emit it unconditionally.
            static ENGINE_LOGGED: OnceLock<()> = OnceLock::new();
            ENGINE_LOGGED.get_or_init(|| {
                log::info!(
                    "frust-render tier=engine (frust-engine strip pipeline, format={:?} into \
                     a {:?} swapchain, {}x{}, adapter `{}`)",
                    engine_format,
                    surface.config().format,
                    surface.config().width,
                    surface.config().height,
                    caps.adapter_name
                );
            });
            // Built from the LIVE device rather than from `caps`: the
            // adapter offering `TIMESTAMP_QUERY` is not the same statement
            // as the device having been created with it, and creating a
            // query set the device never enabled is a validation error
            // rather than a missing measurement. The ring asks the device
            // itself and goes inert when the answer is no.
            let timestamps = frust_gpu::diag::TimestampRing::new(
                device,
                &ctx.device_handle().queue,
                frust_engine::EngineSpan::COUNT,
                frust_engine::diag::TIMESTAMP_RING_LABEL,
            );
            let backend = TierBackend::Engine {
                engine: Box::new(engine),
                refused_frames: 0,
                refusal_summary: RefusalSummary::default(),
                shader_quads: Box::new(frust_engine::ShaderQuadPass::new(pipeline_cache.clone())),
                timestamps,
                external_passes: crate::external_pass::ExternalPassDrain::new(
                    ctx.device_handle().generation(),
                ),
            };
            (backend, caps_probe, engine_timings)
        };
        debug_assert_eq!(
            next_phase(self.phase(), SurfaceEvent::Created),
            SurfacePhase::SurfaceReady,
            "Created must reach SurfaceReady"
        );
        // Pair the live pipeline cache with the adapter fingerprint its data is
        // framed under, so `pipeline_cache_data()` can hand back a validatable
        // blob without re-reading the adapter. `None` when the adapter lacks
        // `PIPELINE_CACHE`.
        let pipeline_cache = pipeline_cache.map(|cache| (cache, ctx.adapter_cache_key()));
        // Dropping the previous `SurfaceState` here tears down any prior surface
        // before the new one goes live: no surface outlives a
        // transition.
        //
        // Through `adopt_surface_state` for the resets that come with it: a
        // freshly (re)installed surface starts a new `Invalid`-reconfigure
        // episode (any prior streak belonged to the surface just replaced),
        // and the in-flight frame's stashes describe a frame of that same
        // replaced surface (the composite one holding handles on textures
        // from the cache that died with it), so carrying either into the new
        // surface's first `submit` would paint the old frame's pages and
        // colour onto it.
        self.adopt_surface_state(SurfaceState::Ready(Box::new(ReadySurface {
            surface,
            backend,
            pipeline_cache,
            warm_up_pending: true,
        })));
        if !self.install_timings_seen {
            self.install_timings_seen = true;
            let measured = cache_seed
                + caps_probe
                + engine_timings.shader_modules
                + engine_timings.warm_up_start
                + engine_timings.rest;
            self.install_timings = Some(InstallTimings {
                engine_surface,
                device_create,
                cache_seed,
                caps_probe,
                engine: engine_timings,
                rest: install_started.elapsed().saturating_sub(measured),
            });
        }
        Ok(())
    }

    /// The first surface install's sub-step durations, once (`None` afterwards,
    /// and before any install). Startup evidence only.
    pub fn take_install_timings(&mut self) -> Option<InstallTimings> {
        self.install_timings.take()
    }

    /// Resizes the swapchain (`surfaceChanged`/`Resized`).
    ///
    /// Only acts in [`SurfacePhase::SurfaceReady`]; a resize with no surface is
    /// dropped. The renderer (and its compiled pipelines) is preserved — only
    /// the surface config and its sized attachments are recreated. Zero
    /// dimensions are ignored (a minimized window keeps its last valid size).
    pub fn on_surface_changed(&mut self, ctx: &RenderContext, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        // `engine.resize` below drops the engine's held plan, so the next
        // submit re-plans against the new extent; its target goes with it.
        self.planned_target = None;
        // A resize between `acquire` and `submit` breaks their pairing — every
        // shell runs the two back to back. Should one arrive anyway, the
        // stashed texture is dropped HERE, ahead of the reconfigure: `wgpu`
        // will not configure a surface with a frame still out, and the
        // reconfigure that follows recreates the swapchain, reclaiming the
        // image a dropped texture would otherwise leak on Vulkan.
        debug_assert!(
            self.pending_present.is_none(),
            "frust-render: a resize arrived between acquire and submit"
        );
        self.pending_present = None;
        if let SurfaceState::Ready(ready) = &mut self.state {
            ready
                .surface
                .resize(&ctx.device_handle().device, width, height);
            match &mut ready.backend {
                TierBackend::Engine { engine, .. } => {
                    // The engine's own extent-sized resources (its intermediate
                    // pool's parked entries, and the depth attachment it would
                    // own if the surface did not) are re-established here,
                    // off the frame path. The surface's own depth attachment
                    // was recreated by `EngineSurface::resize` above, in
                    // the same step that reconfigured the swapchain.
                    //
                    // The pipelines survive: only a FORMAT change would need a
                    // renderer warmed for a different target, and a resize
                    // never changes one — `EngineSurface::resize` rewrites
                    // the dimensions alone. Asserted rather than assumed, since a
                    // silent divergence would compile a fresh pipeline on the
                    // frame path for every frame that followed. Compared
                    // against the format the ARM implies, not the swapchain's
                    // own, so the un-premultiplying arm (whose frames target
                    // the engine's off-screen format) is not reported as drift
                    // on every resize.
                    let expected =
                        engine_target_format(&ready.surface.path, ready.surface.config().format);
                    if engine.format() != expected {
                        log::warn!(
                            "frust-render: engine renderer warmed for {:?} but this surface's \
                             frames now target {:?} — a format change must arrive as a fresh \
                             surface, not a resize",
                            engine.format(),
                            expected
                        );
                    }
                    engine.resize(&ctx.device_handle().device, width, height);
                }
            }
        }
    }

    /// Tears the surface down (`surfaceDestroyed`/`suspended`), transitioning to
    /// [`SurfacePhase::NoSurface`].
    ///
    /// Drops the `RenderSurface` (and its renderer) so no surface or texture
    /// outlives the platform's underlying window. Idempotent.
    pub fn on_surface_destroyed(&mut self) {
        debug_assert_eq!(
            next_phase(self.phase(), SurfaceEvent::Destroyed),
            SurfacePhase::NoSurface,
            "Destroyed must reach NoSurface"
        );
        // Release the in-flight frame's stash while the surface that produced
        // it is still alive: it describes a frame of the surface that is
        // dying, and a stale `base_color` is wrong to hand the next `submit`.
        // Idempotent — a cleared stash clears again to nothing, which is what
        // the repeated-`Destroyed` contract needs.
        self.clear_pending_frame();
        if let SurfaceState::Ready(ready) = &mut self.state {
            match &mut ready.backend {
                // Nothing to release ahead of time: every texture this
                // backend holds (resource textures, the intermediate pool, its
                // own depth attachment) dies with the renderer below, and the
                // surface's own depth attachment — plus, on the
                // un-premultiplying arm, its intermediate — dies with the
                // surface beside it.
                TierBackend::Engine { .. } => {}
            }
        }
        // The same door `install_surface` enters by, which repeats the
        // (idempotent) stash reset above and also clears the
        // `Invalid`-reconfigure streak — behaviour-neutral here, since that
        // streak belonged to the surface just torn down and `install_surface`
        // resets it again.
        self.adopt_surface_state(SurfaceState::NoSurface);
    }

    /// Encodes `scene` and presents it, clearing to `base_color`; returns the
    /// [`FrameOutcome`] so the shell can react.
    ///
    /// This is a thin convenience wrapper over the two-phase seam
    /// [`Self::encode`] + [`Self::present`]: it encodes, and — unless the frame
    /// was skipped for want of a renderable surface — presents. A caller that
    /// wants to attribute GPU encode cost separately from the swapchain-acquire
    /// (vsync) wait — the render-thread-split decision hinges on that split —
    /// calls the two entry points directly and times each with
    /// its own clock (timing stays shell-owned; this crate reads no clock — see
    /// `frust-shell-common::perf`'s layering note).
    ///
    /// In [`SurfacePhase::NoSurface`]/[`SurfacePhase::SurfaceLost`] the frame is
    /// dropped ([`FrameOutcome::Skipped`]) — never panicking, never queueing.
    /// On an `Outdated` acquire the surface is reconfigured and
    /// [`FrameOutcome::Redraw`] asks the shell to try again; on `Lost` the
    /// surface is dropped, the machine moves to [`SurfacePhase::SurfaceLost`],
    /// and [`FrameOutcome::SurfaceLost`] tells the shell to recreate it.
    ///
    /// Nothing accumulates across calls: each frame re-encodes from `scene`.
    pub fn render(
        &mut self,
        ctx: &RenderContext,
        scene: &frust_scene::Scene,
        base_color: peniko::Color,
    ) -> Result<FrameOutcome> {
        match self.encode(ctx, scene, base_color)? {
            EncodeOutcome::Skipped => Ok(FrameOutcome::Skipped),
            EncodeOutcome::Encoded => self.present(ctx),
        }
    }

    /// Phase 1 of the frame — the **encode** span: take the frame's scene and
    /// plan it. It does **not** touch the swapchain, so a caller timing this
    /// call in isolation measures encode cost with no vsync wait folded in.
    /// This copies the display list, stashes `base_color`, and runs the
    /// engine's CPU plan for the texture the frame will really render into
    /// (`EngineRenderer::prepare`: the scene compile, the frame's schedule
    /// and its texture-ceiling checks), so `encode_us` is no longer a memcpy.
    /// The recording moves to [`Self::submit`] (it needs the acquired
    /// swapchain texture).
    ///
    /// Returns [`EncodeOutcome::Skipped`] (no work done, nothing queued) in any
    /// phase but [`SurfacePhase::SurfaceReady`], and for a frame the engine
    /// refuses to plan — counted in [`Self::engine_refusals`] and logged under
    /// the same latch as every refusal — so a refused plan never acquires a
    /// swapchain image; otherwise [`EncodeOutcome::Encoded`], after which
    /// [`Self::present`] finishes the frame. Nothing accumulates across frames.
    pub fn encode(
        &mut self,
        ctx: &RenderContext,
        scene: &frust_scene::Scene,
        base_color: peniko::Color,
    ) -> Result<EncodeOutcome> {
        // Frames are dropped in every phase but SurfaceReady.
        if !self.phase().can_render() {
            return Ok(EncodeOutcome::Skipped);
        }
        // Disjoint field borrows: the live surface and the engine's scene copy;
        // `consecutive_invalid` belongs to `present`.
        let Self {
            state,
            engine_scene,
            ..
        } = self;
        let SurfaceState::Ready(ready) = state else {
            // Unreachable: `can_render()` above guaranteed SurfaceReady.
            return Ok(EncodeOutcome::Skipped);
        };
        // Reborrow through the `Box` once so `ready.backend` and `ready.surface`
        // are disjoint field borrows of a plain `&mut ReadySurface` — the tier
        // `match` below mutates `backend` while reading `surface`, which the
        // borrow checker only allows on a single deref.
        let ready: &mut ReadySurface = ready;

        // Encode this frame's pixels. The engine renders in `submit`, which
        // is why its surface is configured on one of the two engine paths
        // (`context::choose_engine_render_path`): straight into the acquired
        // swapchain view, or into a surface-owned intermediate the same
        // `submit` un-premultiplies from. `RenderPath` has no other variant to
        // wire wrong — `submit_impl`'s own exhaustive match over `&surface.path`
        // is where a future third arm must be handled, as a compile error
        // rather than a runtime check here.
        // The frame's whole CPU-side encode on this arm: copy the display list
        // somewhere that outlives the borrow, since `EngineRenderer::encode`
        // compiles it itself in `submit`. `clone_from` reuses the buffer's
        // capacity, so a steady-state frame allocates nothing — see the
        // field's measurement note.
        //
        // The overlay spike's split is the one exception, and only while a
        // host armed it (`set_overlay_split`, refused with the spike off):
        // the copy is the commands before the cut alone, cut by the same
        // projection the overlay draws the rest through.
        match self
            .overlay_split
            .then(|| crate::overlay::spike_cut(scene))
            .flatten()
        {
            Some(cut) => {
                let TierBackend::Engine { engine, .. } = &ready.backend;
                frust_engine::renderer::project_command_range(
                    scene,
                    0..cut,
                    frust_engine::renderer::RangeOptions {
                        keep_draw_retained: engine.retained_layers(),
                    },
                    engine_scene,
                );
            }
            None => engine_scene.clone_from(scene),
        }
        if self.plan_engine_frame(ctx) == EncodeOutcome::Skipped {
            return Ok(EncodeOutcome::Skipped);
        }
        // Carried to `submit`, where the render that consumes it runs.
        self.pending_base_color = Some(base_color);
        // The scene's serial, committed by the `submit` that renders it.
        self.pending_serial = Some((self.scene_serial, scene_records_retained(scene)));
        // A whole-frame encode: no overlay draws any of it.
        self.segment_pending = false;

        Ok(EncodeOutcome::Encoded)
    }

    /// Plans the in-flight frame — `engine_scene`, the main segment of a
    /// segmented frame — for the texture this surface's arm will render it
    /// into ([`plan_target`]), keeping the plan for `submit`'s
    /// `encode_prepared`. A refused plan (or an injected `plan:` refusal)
    /// skips the frame through [`Self::refuse_planned_frame`].
    fn plan_engine_frame(&mut self, ctx: &RenderContext) -> EncodeOutcome {
        let refusal = {
            let Self {
                state,
                engine_scene,
                injector,
                planned_target,
                ..
            } = self;
            let SurfaceState::Ready(ready) = state else {
                return EncodeOutcome::Skipped;
            };
            let ReadySurface {
                surface, backend, ..
            } = &mut **ready;
            let TierBackend::Engine { engine, .. } = backend;
            let config = surface.config();
            let (format, usage) = (config.format, config.usage);
            let extent = (config.width, config.height);
            let target = plan_target(
                &mut surface.path,
                &ctx.device_handle().device,
                format,
                usage,
                extent,
                engine_scene,
            );
            match plan_frame(engine, injector, engine_scene, target) {
                Ok(()) => {
                    *planned_target = Some(target);
                    return EncodeOutcome::Encoded;
                }
                Err(refusal) => refusal,
            }
        };
        self.refuse_planned_frame(ctx, &refusal)
    }

    /// Skips a frame refused at the encode-stage plan exactly as a refusal
    /// after acquire is handled — the surface's counter, the latched log, the
    /// renderer's report and the engine's end of frame — and drops the
    /// in-flight frame's stash as a skipped frame does. Nothing was acquired,
    /// so there is no swapchain image to give back.
    fn refuse_planned_frame(&mut self, ctx: &RenderContext, refusal: &Refusal) -> EncodeOutcome {
        if let SurfaceState::Ready(ready) = &mut self.state {
            let TierBackend::Engine {
                engine,
                refused_frames,
                refusal_summary,
                ..
            } = &mut ready.backend;
            *refused_frames = refused_frames.saturating_add(1);
            log_engine_refusal(*refused_frames, refusal_summary, Instant::now(), refusal);
            engine.end_frame(&ctx.device_handle().queue);
        }
        self.refusals.note(refusal);
        self.clear_pending_frame();
        EncodeOutcome::Skipped
    }

    /// [`Self::encode`] for a **segmented** frame (render-model Phase 4,
    /// decision D10): the overlays above hosted native views draw the command
    /// ranges `cuts` of `scene` — the differ's
    /// `ViewCommand::Overlay.command_range`s, ascending and disjoint — and
    /// this surface draws everything else.
    ///
    /// **The main segment** is the complement of the cuts
    /// ([`crate::overlay::main_segment_ranges`]): `0..first.start`, every gap
    /// between two cuts, and whatever follows the last one, each gap projected
    /// on its own through [`frust_engine::renderer::project_command_ranges`]
    /// so its clips and layers are closed and reopened around the cuts (the
    /// bracket rule of [`frust_engine::renderer::project_command_range`]).
    /// The differ's cuts tile the tail from the first cut whenever every
    /// visible slot after it has content above it, so the main segment is
    /// usually `0..first.start`; a slot with nothing above it leaves a gap
    /// (its hole-punch, say) that the main surface keeps drawing.
    ///
    /// **Only servable cuts are taken** ([`crate::overlay::cut_is_servable`]):
    /// a cut whose range holds content an overlay cannot draw — a retained
    /// page's composite or recording, a retained bracket open across the cut,
    /// an external texture, a backdrop blur — stays in the main segment,
    /// drawn exactly as an uncut frame draws it, and its overlay records an
    /// empty range. [`Self::submit_segmented`] reports the classification per
    /// cut ([`OverlayCutOutcome::serviceability`]).
    ///
    /// The main segment is planned exactly as [`Self::encode`] plans the
    /// whole frame — the command range the engine will record — and a refused
    /// plan skips the frame before acquire in the same way. The whole scene is
    /// copied once more, for [`Self::submit_segmented`] to cut each overlay's
    /// range from. With no cut this is exactly [`Self::encode`] (the whole
    /// frame, copied whole), and so is a frame the overlay spike's split
    /// ([`Self::set_overlay_split`]) is armed on: explicit cuts replace the
    /// spike's fixed one here, never combine with it.
    ///
    /// Follow with [`Self::acquire`] and [`Self::submit_segmented`] (or
    /// [`Self::submit_segmented_deferred`]) with an [`OverlayCut`] per cut, in
    /// the same order. A plain [`Self::submit`] after a segmented encode draws
    /// the main segment alone.
    pub fn encode_segmented(
        &mut self,
        ctx: &RenderContext,
        scene: &frust_scene::Scene,
        base_color: peniko::Color,
        cuts: &[Range<usize>],
    ) -> Result<EncodeOutcome> {
        if cuts.is_empty() {
            return self.encode(ctx, scene, base_color);
        }
        if !self.phase().can_render() {
            return Ok(EncodeOutcome::Skipped);
        }
        let Self {
            state,
            engine_scene,
            segment_service,
            ..
        } = self;
        let SurfaceState::Ready(ready) = state else {
            return Ok(EncodeOutcome::Skipped);
        };
        let TierBackend::Engine { engine, .. } = &ready.backend;
        segment_service.clear();
        segment_service.extend(
            cuts.iter()
                .map(|cut| crate::overlay::cut_is_servable(scene.commands(), cut.clone())),
        );
        // A kept cut's served range is empty, so it removes nothing from the
        // main segment.
        let served: Vec<Range<usize>> = cuts
            .iter()
            .zip(segment_service.iter())
            .map(|(cut, service)| service.served_range(cut))
            .collect();
        crate::overlay::project_main_segment(
            scene,
            &served,
            frust_engine::renderer::RangeOptions {
                keep_draw_retained: engine.retained_layers(),
            },
            engine_scene,
        );
        if self.plan_engine_frame(ctx) == EncodeOutcome::Skipped {
            return Ok(EncodeOutcome::Skipped);
        }
        self.segment_scene.clone_from(scene);
        self.pending_base_color = Some(base_color);
        self.pending_serial = Some((self.scene_serial, scene_records_retained(scene)));
        self.segment_pending = true;
        Ok(EncodeOutcome::Encoded)
    }

    /// Phase 2 of the frame — the **present** span: a thin wrapper over the
    /// two-phase [`Self::acquire`] + [`Self::submit`] seam, kept for callers
    /// (and the [`Self::render`] convenience wrapper) that time present as one
    /// span. It acquires the swapchain texture (the blocking vsync/present
    /// wait) and, on success, renders/submits/presents it.
    ///
    /// A caller wanting the finer **acquire** (blocking vsync wait) vs
    /// **submit** (GPU render + queue-submit + present) attribution — to
    /// separate GPU saturation from render cost — calls
    /// [`Self::acquire`] and [`Self::submit`] directly, timing each with its own
    /// clock (timing stays shell-owned; this crate reads no clock — see
    /// `frust-shell-common::perf`'s layering note). `present`'s combined span
    /// equals `acquire` + `submit` by construction.
    ///
    /// Assumes [`Self::encode`] has already copied and planned this frame's
    /// display list; a frame it refused returned
    /// [`EncodeOutcome::Skipped`] and never reaches this call.
    /// In any phase but [`SurfacePhase::SurfaceReady`] the call is a
    /// no-op returning [`FrameOutcome::Skipped`]. On an `Outdated`
    /// acquire the surface is reconfigured and [`FrameOutcome::Redraw`] asks the
    /// shell to try again; on `Lost` the surface is dropped, the machine moves
    /// to [`SurfacePhase::SurfaceLost`], and [`FrameOutcome::SurfaceLost`] tells
    /// the shell to recreate it.
    pub fn present(&mut self, ctx: &RenderContext) -> Result<FrameOutcome> {
        match self.acquire(ctx)? {
            AcquireOutcome::Acquired => self.submit(ctx),
            AcquireOutcome::Reconfigured => Ok(FrameOutcome::Redraw),
            AcquireOutcome::Lost => Ok(FrameOutcome::SurfaceLost),
            AcquireOutcome::Skipped => Ok(FrameOutcome::Skipped),
        }
    }

    /// Phase 2a of the frame — the **acquire** sub-span: acquire the swapchain
    /// texture (the blocking vsync/present wait, per the surface's present mode),
    /// classify the result, and — on a usable acquire — stash the
    /// texture for [`Self::submit`] to blit into. Timing this call in isolation
    /// attributes the blocking present/vsync wait separately from [`Self::submit`]'s
    /// blit/queue-submit work — the split needed to separate GPU saturation
    /// from blit cost.
    ///
    /// Returns [`AcquireOutcome::Acquired`] when a texture was stashed (the
    /// caller must follow with [`Self::submit`]); otherwise a terminal outcome —
    /// [`AcquireOutcome::Reconfigured`] (`Outdated` acquire, surface reconfigured),
    /// [`AcquireOutcome::Lost`] (surface dropped, now `SurfaceLost`), or
    /// [`AcquireOutcome::Skipped`] (no renderable surface or a transient failure).
    /// In any phase but [`SurfacePhase::SurfaceReady`] it is a no-op returning
    /// [`AcquireOutcome::Skipped`].
    pub fn acquire(&mut self, ctx: &RenderContext) -> Result<AcquireOutcome> {
        // Frames are dropped in every phase but SurfaceReady.
        if !self.phase().can_render() {
            return Ok(AcquireOutcome::Skipped);
        }
        // A texture is still stashed: an earlier `acquire` no `submit`
        // consumed, which breaks the two calls' pairing. Its frame is handed
        // out again instead of acquiring a second one — overwriting the stash
        // would drop the first un-presented, which leaks its image on Vulkan
        // (see `pending_present`), and `wgpu` refuses a second acquire while
        // one is out anyway.
        debug_assert!(
            self.pending_present.is_none(),
            "frust-render: acquire called twice without a submit between"
        );
        if self.pending_present.is_some() {
            return Ok(AcquireOutcome::Acquired);
        }
        // Disjoint field borrows: the live surface, the two acquire streaks,
        // and the stash slot (the reusable scene belongs to `encode`).
        let Self {
            state,
            consecutive_invalid,
            consecutive_transient,
            pending_present,
            ..
        } = self;
        let SurfaceState::Ready(ready) = state else {
            // Unreachable: `can_render()` above guaranteed SurfaceReady.
            return Ok(AcquireOutcome::Skipped);
        };
        let ready: &mut ReadySurface = ready;

        use wgpu::CurrentSurfaceTexture as Cst;
        let acquired = ready.surface.gpu.surface().get_current_texture();
        let status = match &acquired {
            Cst::Success(_) | Cst::Suboptimal(_) => AcquireStatus::Usable,
            Cst::Outdated => AcquireStatus::Outdated,
            Cst::Lost => AcquireStatus::Lost,
            Cst::Timeout | Cst::Occluded => AcquireStatus::Transient,
            Cst::Validation => AcquireStatus::Invalid,
        };

        let action = decide_acquire_streaks(status, *consecutive_invalid, *consecutive_transient);
        // Reset-on-success / increment-on-retry / reset-on-give-up (the same
        // discipline mirrored from iOS's `recreate_failures`) — pure and
        // unit-tested in `next_invalid_streak` itself.
        if status == AcquireStatus::Invalid && action == AcquireAction::Lose {
            // The cap was hit rather than a genuine `Lost` acquire: log once so
            // the giving-up transition is visible before the streak resets.
            log::warn!(
                "frust-render: giving up on Invalid-acquire reconfigure after \
                 {consecutive_invalid} consecutive attempts; surface lost"
            );
        }
        if status == AcquireStatus::Transient && action == AcquireAction::Reconfigure {
            // A run of timeouts long enough to be a wedge rather than a slow
            // compositor: the swapchain is recreated, reclaiming any image a
            // dropped texture leaked. Warned once per process, then debug.
            static TRANSIENT_CAP_LOGGED: OnceLock<()> = OnceLock::new();
            if TRANSIENT_CAP_LOGGED.set(()).is_ok() {
                log::warn!(
                    "frust-render: {consecutive_transient} consecutive timed-out or occluded \
                     acquires; reconfiguring the swapchain"
                );
            } else {
                log::debug!(
                    "frust-render: {consecutive_transient} consecutive timed-out or occluded \
                     acquires; reconfiguring the swapchain"
                );
            }
        }
        *consecutive_invalid = next_invalid_streak(status, action, *consecutive_invalid);
        *consecutive_transient = next_transient_streak(status, action, *consecutive_transient);

        let outcome = match action {
            AcquireAction::Present => {
                let surface_texture = match acquired {
                    Cst::Success(t) | Cst::Suboptimal(t) => t,
                    // `decide_acquire(Usable, _) == Present`, and only Success/
                    // Suboptimal classify as Usable — so this is unreachable.
                    // Report rather than panic to honour the no-panic invariant.
                    _ => {
                        return Err(anyhow!("frust-render: acquire classification desync"));
                    }
                };
                // Stash the acquired texture for `submit`; the blocking vsync wait
                // ended above, so timing stops here for the acquire sub-span.
                *pending_present = Some(surface_texture);
                AcquireOutcome::Acquired
            }
            AcquireAction::Reconfigure => {
                ready.surface.reconfigure(&ctx.device_handle().device);
                AcquireOutcome::Reconfigured
            }
            AcquireAction::Lose => {
                debug_assert_eq!(
                    next_phase(SurfacePhase::SurfaceReady, SurfaceEvent::Lost),
                    SurfacePhase::SurfaceLost,
                    "Lost must reach SurfaceLost from SurfaceReady"
                );
                AcquireOutcome::Lost
            }
            AcquireAction::Skip => AcquireOutcome::Skipped,
        };
        if matches!(outcome, AcquireOutcome::Lost) {
            // Drop the surface and its outstanding resources before returning
            // so the shell can recreate cleanly — through the same door
            // `install_surface` and `on_surface_destroyed` use, once the field
            // borrows above have ended. That also drops the in-flight frame's
            // stash: no `submit` will ever consume it now, and a stale
            // `base_color` describes a surface that no longer exists. No
            // swapchain texture is stashed on this path — a `Lose` acquire
            // stashes nothing, and a stash left by an earlier acquire returned
            // above before acquiring — but the door drops `pending_present`
            // with the surface regardless (see `adopt_surface_state`). The
            // streaks were already reset above (`next_invalid_streak`,
            // reset-on-give-up; `next_transient_streak`, reset on any
            // non-`Transient` status); the door zeroing them again is a no-op.
            // The shell's own recovery path (recreate on
            // resize/redraw/surfaceChanged) then starts a fresh episode.
            self.adopt_surface_state(SurfaceState::Lost);
        }
        Ok(outcome)
    }

    /// Phase 2b of the frame — the **submit** sub-span: turn the swapchain
    /// texture [`Self::acquire`] stashed into a presented frame, then present it.
    /// Timing this call in isolation attributes the submit work separately from
    /// [`Self::acquire`]'s blocking vsync wait.
    ///
    /// What the submit span contains: the frame [`Self::encode`] planned is
    /// recorded HERE (`EngineRenderer::encode_prepared`), targeting the
    /// acquired swapchain texture (which does not exist until
    /// [`Self::acquire`]) or the surface's intermediate, then submitted and
    /// presented. So the frame's GPU work lands in `submit_us`, while its
    /// compile and schedule land in `encode_us`. A frame whose target changed
    /// since it was planned is re-planned here, so a refusal can still arrive
    /// after acquire.
    ///
    /// **v3 wire mapping.** The `acquire_us`/`submit_us` field names and the
    /// wire format are unchanged (`perf.rs` is untouched). The swapchain
    /// **acquire** (the blocking vsync wait) happens in [`Self::acquire`] and
    /// is recorded in `acquire_us`, so acquire precedes the GPU render, which
    /// lives entirely in this span.
    ///
    /// Must follow an [`AcquireOutcome::Acquired`] result from [`Self::acquire`]
    /// on the same frame — it consumes the stashed texture. With nothing stashed
    /// (no prior `Acquired`, or the surface vanished between the two calls) it is
    /// a no-op returning [`FrameOutcome::Skipped`]; otherwise
    /// [`FrameOutcome::Rendered`] — or, for a frame the engine refused after
    /// acquire, [`FrameOutcome::Skipped`] with the acquired texture still
    /// presented: cleared to the frame's base colour on the direct arm, the
    /// last frame re-converted on the straight-alpha arm. A texture acquired
    /// on Vulkan must be presented — dropping one leaks its swapchain image
    /// (`wgpu-hal`'s discard is a no-op) — so a refusal costs at most that
    /// one frame.
    ///
    /// A caller that must issue the present itself, on another thread, calls
    /// [`Self::submit_deferred`] instead.
    pub fn submit(&mut self, ctx: &RenderContext) -> Result<FrameOutcome> {
        #[cfg(feature = "perf-trace")]
        let measuring = !self.first_submit_seen;
        let SubmitParts {
            outcome,
            texture: presentable,
            ..
        } = self.submit_impl(ctx, &mut [])?;
        if let Some(surface_texture) = presentable {
            #[cfg(feature = "perf-trace")]
            let present_start =
                (measuring && self.first_submit.is_some()).then(web_time::Instant::now);
            ctx.device_handle().queue.present(surface_texture);
            #[cfg(feature = "perf-trace")]
            if let (Some(start), Some(breakdown)) = (present_start, self.first_submit.as_mut()) {
                breakdown.queue = breakdown.queue.saturating_add(start.elapsed());
            }
        }
        Ok(outcome)
    }

    /// [`Self::submit`] with the final present step handed back to the caller
    /// instead of issued here: identical GPU work (render + queue-submit), but
    /// the acquired swapchain frame is returned as an opaque, `Send`
    /// [`DeferredPresent`] the caller presents on a thread of its choosing.
    ///
    /// The iOS `presentsWithTransaction` contract is why this exists — see
    /// [`DeferredPresent`]'s docs for the full mechanism. Everything else is
    /// unchanged: same outcomes, same stash discipline, and
    /// `Some(DeferredPresent)` accompanies every frame that acquired a texture:
    /// the [`FrameOutcome::Rendered`] case, and a frame the engine refused
    /// after acquire ([`FrameOutcome::Skipped`] with its backstop drawn — see
    /// [`Self::submit`]). Every other outcome carries `None`. Present whatever
    /// is returned: dropping the handle instead skips that frame's present
    /// without error, but on Vulkan it also leaks the swapchain image.
    pub fn submit_deferred(
        &mut self,
        ctx: &RenderContext,
    ) -> Result<(FrameOutcome, Option<DeferredPresent>)> {
        let SubmitParts {
            outcome,
            texture: presentable,
            ..
        } = self.submit_impl(ctx, &mut [])?;
        Ok((
            outcome,
            // The queue is read INSIDE the map, never before it: `ctx`'s device
            // is created lazily by surface creation, and reading it eagerly
            // would panic on the no-surface path that returns `None` here.
            presentable.map(|texture| DeferredPresent {
                texture,
                queue: ctx.device_handle().queue.clone(),
            }),
        ))
    }

    /// [`Self::submit`] for a frame [`Self::encode_segmented`] cut: the main
    /// segment AND every overlay's range recorded into **one** encoder — the
    /// external passes, the main segment's passes, then each [`OverlayCut`]'s
    /// [`OverlaySurface::record`](crate::overlay::OverlaySurface::record) in
    /// the order given — and **one** `Queue::submit`, so the GPU runs every
    /// target's work in order and no overlay waits on a submit of its own.
    /// Then the presents, on the calling thread: the main surface first, then
    /// each overlay that rendered, in cut order (bottom to top).
    ///
    /// The engine records and this crate submits once per frame, per the
    /// frame-recording invariant (its atlas-growth and glyph-replay
    /// exceptions aside) — the overlays' engines included. Each target
    /// still compiles its own segment: a compiled frame is specific to its
    /// target's size and root, so a segmented frame costs one compile per
    /// target (the main segment's plus one per overlay).
    ///
    /// The overlays share nothing with the main surface but its device and
    /// queue: their engines keep retention off, which is why a cut holding
    /// retained content (or an external texture, or a backdrop blur) was kept
    /// on the main surface by the encode — its overlay records an empty range
    /// and draws nothing, see [`crate::overlay::cut_is_servable`] — and each
    /// schedules its own budget.
    ///
    /// When the main frame does not render (nothing acquired, a surface gone,
    /// or an engine refusal) no overlay records either: every
    /// [`OverlayCutOutcome`] is [`OverlayFrame::Skipped`](crate::overlay::OverlayFrame::Skipped)
    /// and every overlay keeps its previous frame on screen. A main frame
    /// refused after acquire still submits and presents its backstop (see
    /// [`Self::submit`]); otherwise nothing is submitted. An overlay the
    /// engine refuses on its own is reported in its outcome and presents
    /// nothing (its acquired frame is kept for its next record), while the
    /// main frame and the other overlays still land. After a plain
    /// [`Self::encode`] the overlays are skipped the same way — there is no
    /// cut scene to draw them from.
    pub fn submit_segmented(
        &mut self,
        ctx: &RenderContext,
        overlays: &mut [OverlayCut<'_>],
    ) -> Result<SegmentedOutcome> {
        let parts = self.submit_impl(ctx, overlays)?;
        if let Some(texture) = parts.texture {
            ctx.device_handle().queue.present(texture);
        }
        for (cut, outcome) in overlays.iter_mut().zip(&parts.overlays) {
            if matches!(
                outcome.result,
                Ok(crate::overlay::OverlayFrame::Rendered(_))
            ) {
                cut.overlay.present();
            }
        }
        Ok(SegmentedOutcome {
            frame: parts.outcome,
            overlays: parts.overlays,
            encoders: parts.encoders,
            submits: parts.submits,
        })
    }

    /// [`Self::submit_segmented`] with every present handed back instead of
    /// issued: identical GPU work, and the main frame plus each rendered
    /// overlay's frame returned as a [`SegmentedPresents`] for a host that
    /// lands them together itself — on Apple, inside the one `CATransaction`
    /// that also carries the native views' geometry
    /// ([`SegmentedPresents::present_all`] on the transaction's thread; see
    /// [`DeferredPresent`] for why the thread matters).
    pub fn submit_segmented_deferred(
        &mut self,
        ctx: &RenderContext,
        overlays: &mut [OverlayCut<'_>],
    ) -> Result<(SegmentedOutcome, SegmentedPresents)> {
        let parts = self.submit_impl(ctx, overlays)?;
        let mut presents = SegmentedPresents {
            main: parts.texture.map(|texture| DeferredPresent {
                texture,
                queue: ctx.device_handle().queue.clone(),
            }),
            overlays: Vec::new(),
        };
        for (cut, outcome) in overlays.iter_mut().zip(&parts.overlays) {
            if matches!(
                outcome.result,
                Ok(crate::overlay::OverlayFrame::Rendered(_))
            ) && let Some(present) = cut.overlay.take_deferred_present()
            {
                presents.overlays.push((cut.overlay_id, present));
            }
        }
        Ok((
            SegmentedOutcome {
                frame: parts.outcome,
                overlays: parts.overlays,
                encoders: parts.encoders,
                submits: parts.submits,
            },
            presents,
        ))
    }

    /// Shared body of [`Self::submit`]/[`Self::submit_deferred`] and the
    /// segmented pair: everything up to (but not including) `Queue::present`,
    /// handing the acquired frame back so each wrapper decides where the
    /// present happens. `cuts` is empty on the single-target path, which then
    /// records and submits exactly what it always did.
    fn submit_impl(
        &mut self,
        ctx: &RenderContext,
        cuts: &mut [OverlayCut<'_>],
    ) -> Result<SubmitParts> {
        // Whether this frame's encode left a cut scene for the overlays;
        // consumed by this submit whatever it does.
        let segmented = std::mem::take(&mut self.segment_pending);
        // Nothing acquired this frame (no prior `Acquired`): nothing to present.
        let Some(surface_texture) = self.pending_present.take() else {
            return Ok(SubmitParts::skipped(
                cuts,
                frame_service(segmented, &self.segment_service),
            ));
        };
        // Only the first rendered frame is measured; a refused or skipped one
        // leaves the probe armed for the next.
        #[cfg(feature = "perf-trace")]
        let mut probe = SubmitProbe::new(!self.first_submit_seen);
        #[cfg(not(feature = "perf-trace"))]
        let mut probe = SubmitProbe::new(false);
        let Self {
            state,
            pending_base_color,
            engine_scene,
            segment_scene,
            segment_service,
            first_frame_warm_up,
            planned_target,
            refusals,
            injector,
            ..
        } = self;
        // Taken whatever happens: a plan is recorded by one submit at most.
        let planned_target = planned_target.take();
        let service = frame_service(segmented, segment_service);
        // A texture in hand means a ready surface: `pending_present` is set
        // only by an acquire on one, and every way out of `Ready` goes through
        // `adopt_surface_state`, which drops the stash with the swapchain it
        // came from. Asserted rather than handled — a release build that got
        // here anyway drops the texture with the surface it no longer has,
        // which destroyed its swapchain and so leaks nothing.
        debug_assert!(
            matches!(state, SurfaceState::Ready(_)),
            "frust-render: a swapchain texture outlived its surface"
        );
        let SurfaceState::Ready(ready) = state else {
            return Ok(SubmitParts::skipped(cuts, service));
        };
        // The overlays' outcomes and the frame's encoder/submit counts.
        let overlays;
        let mut encoders = 0_u32;
        let mut submits = 0_u32;
        let ReadySurface {
            surface,
            backend,
            warm_up_pending,
            ..
        } = &mut **ready;
        let device_handle = ctx.device_handle();
        let swapchain_view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        // Read before the arm is borrowed mutably below (the direct arm's
        // backdrop root is created lazily, inside the match).
        let surface_format = surface.config().format;
        let (surface_width, surface_height) = (surface.config().width, surface.config().height);
        let engine_format = engine_target_format(&surface.path, surface_format);

        match &mut surface.path {
            // The engine tier's whole frame: one encoder, one
            // `EngineRenderer::encode_prepared` into the acquired swapchain
            // view and the surface's own depth attachment, one submit, then the
            // engine's end-of-frame maintenance. The renderer records into the
            // encoder and never submits, so every pass of the frame lands in
            // this one command buffer, in order, against the texture about to
            // be presented.
            //
            // A frame whose scene carries a backdrop blur is the one exception
            // to "straight into the swapchain": it reads a region of its own
            // target back, which a `RENDER_ATTACHMENT`-only swapchain cannot
            // be read from, so it renders into the surface's backdrop root
            // (same format, same extent, so the same pipelines and depth
            // attachment) and one copy pass presents it — the frame's only
            // extra pass, paid on exactly the frames that blur
            // (`context::frame_renders_via_intermediate`).
            RenderPath::EngineDirect { depth, backdrop } => {
                // `refused_frames` is counted by `present_refused_frame`.
                let TierBackend::Engine {
                    engine,
                    shader_quads,
                    timestamps,
                    external_passes,
                    ..
                } = backend;
                let root = crate::context::frame_renders_via_intermediate(
                    crate::context::RenderPathKind::EngineDirect,
                    crate::context::scene_carries_backdrop(engine_scene),
                )
                .then(|| {
                    backdrop.prepare(
                        &device_handle.device,
                        surface_format,
                        surface_width,
                        surface_height,
                    )
                });
                let engine_view = root.map_or(&swapchain_view, |(view, _)| view);
                // Set in `encode`; a well-formed frame always encoded first —
                // the same fallback every other arm takes.
                let base_color = pending_base_color.take().unwrap_or(peniko::Color::BLACK);
                let mut encoder =
                    device_handle
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("frust-render engine"),
                        });
                encoders += 1;
                // Whatever the process registered ahead of the scene:
                // caller-supplied passes recorded into this SAME encoder and
                // binding their own targets into the engine's external-texture
                // registry, plus the unbind of any id this surface's drain ran
                // a pass under whose registration is gone (see
                // `crate::external_pass`). Ahead of the shader quads for the
                // same two orderings they need, and a no-op — one lock, no
                // encoder work — on the process that registered none.
                crate::external_pass::run_external_passes(
                    &device_handle.device,
                    &device_handle.queue,
                    &mut encoder,
                    engine,
                    external_passes,
                );
                // The frame's shader quads, rendered into this SAME encoder
                // ahead of the scene's own passes and registered with the
                // engine before it compiles: a quad's target must already be
                // bound when the display list naming it is walked, and must be
                // written before the pass that samples it runs. One encoder
                // gives both orderings for free.
                shader_quads.prepare(
                    &device_handle.device,
                    &device_handle.queue,
                    &mut encoder,
                    engine_scene,
                    Affine::IDENTITY,
                    engine,
                );
                // Opens this frame's ring slot and harvests whatever an earlier
                // frame left mapped in it — the one place a reading becomes
                // visible to `gpu_pass_timings`. A no-op on an inert ring.
                timestamps.begin_frame(&device_handle.device);
                probe.encode_begin(engine);
                settle_first_frame_warm_up(
                    warm_up_pending,
                    *first_frame_warm_up,
                    engine,
                    &device_handle.device,
                );
                check_plan_target(
                    planned_target,
                    engine.format(),
                    engine_view.texture(),
                    (surface_width, surface_height),
                );
                // Records the frame `encode` planned. A resize, reconfigure or
                // texture (un)binding since then needs no invalidation here:
                // `encode_prepared` re-plans whenever the held plan no longer
                // matches the target it is handed (or was dropped), so a stale
                // plan costs a re-plan, never a wrong frame. An injected
                // `record:` refusal stands in for the engine's own here.
                let result = record_frame(injector, || {
                    engine.encode_prepared_traced(
                        &device_handle.device,
                        &device_handle.queue,
                        &mut encoder,
                        engine_scene,
                        frust_engine::EngineTarget {
                            view: engine_view,
                            format: surface_format,
                            width: surface_width,
                            height: surface_height,
                            // The surface's own attachment, recreated with the
                            // swapchain (`context::RenderPath::EngineDirect`).
                            // Nothing else writes it, so it is not pre-cleared:
                            // the frame's first depth-using pass clears it.
                            depth: Some(depth.view()),
                            // The engine's strip pipelines write premultiplied
                            // alpha, which is what this surface's swapchain
                            // expects — an opaque one ignores alpha, and a
                            // premultiplied-expecting translucent one takes it
                            // as-is. A swapchain whose compositor genuinely
                            // stores STRAIGHT alpha is the other arm below
                            // (`context::choose_engine_render_path`); a Metal
                            // `PostMultiplied` swapchain (iOS included) lands
                            // HERE despite its name, because Metal's own
                            // compositor reads that mode premultiplied regardless
                            // (`context::compositor_expects_premultiplied`).
                            output: frust_engine::OutputAlpha::Premultiplied,
                        },
                        base_color,
                        // The engine arm renders at the surface's own resolution.
                        Affine::IDENTITY,
                        frust_engine::FrameTimestamps::new(timestamps),
                    )
                });
                probe.encode_end(engine);
                match result {
                    Ok(()) => {
                        // The backdrop root's copy into the swapchain, in the
                        // frame's own encoder after every engine pass, charged
                        // to `blit` like the straight-alpha arm's conversion.
                        if let Some((view, present)) = root {
                            present.record(
                                &device_handle.device,
                                &device_handle.queue,
                                &mut encoder,
                                view,
                                &swapchain_view,
                                (surface_width, surface_height),
                                frust_engine::FrameTimestamps::new(timestamps)
                                    .writes(frust_engine::EngineSpan::Blit),
                            );
                        }
                        // A segmented frame's overlays, into this SAME encoder
                        // after every pass of the main segment: one submit
                        // carries every target's work, in order. Empty on the
                        // single-target path.
                        overlays =
                            record_overlays(&mut encoder, segmented, segment_scene, cuts, service);
                        // `resolve` records the query resolves of EARLIER,
                        // completed frames' slots into this encoder; this
                        // frame's own queries are resolved by a later frame,
                        // once its GPU work has finished. The encoder must be
                        // submitted, or `abandon_frame` called if it is
                        // dropped, so no claimed slot is left half-resolved.
                        timestamps.resolve(&mut encoder);
                        probe.queue_begin();
                        device_handle.queue.submit([encoder.finish()]);
                        submits += 1;
                        probe.queue_end();
                        timestamps.end_frame();
                        engine.end_frame(&device_handle.queue);
                        crate::overlay::end_cuts(cuts, true);
                    }
                    Err(refusal) => {
                        // A refused frame recorded nothing of its own, so the
                        // acquired texture holds no frame — but it is
                        // presented anyway, never dropped: `wgpu-hal`'s
                        // Vulkan discard is a no-op (upstream
                        // gfx-rs/wgpu#5723), so a dropped texture leaks its
                        // swapchain image and two or three of them wedge
                        // acquire for good. One clear to the frame's base
                        // colour fills it instead (the refusal costs at most
                        // that one frame), recorded and submitted in this
                        // same encoder.
                        return Ok(SubmitParts::refused(
                            backend.present_refused_frame(
                                (&device_handle.device, &device_handle.queue),
                                encoder,
                                refusals,
                                &refusal,
                                RefusalBackstop::Clear {
                                    target: &swapchain_view,
                                    base_color,
                                },
                            ),
                            surface_texture,
                            cuts,
                            service,
                        ));
                    }
                }
            }
            // The engine tier's straight-alpha arm: the same one-encoder frame
            // as above with one pass appended — `encode_prepared` into the
            // surface's own intermediate, then the un-premultiplying fragment
            // pass from that intermediate into the acquired swapchain texture,
            // recorded into the SAME encoder so the conversion can never
            // execute against a frame that was not submitted with it. One
            // submit, then the engine's end-of-frame maintenance.
            //
            // The deferred-present contract is untouched: this is still
            // `submit_impl`, so a caller that hands the frame back
            // un-presented (`Self::submit_deferred`) gets a fully converted
            // swapchain texture to present inside its own transaction. (iOS
            // itself never reaches this arm — its sole translucent mode is a
            // Metal `PostMultiplied` swapchain, which
            // `context::choose_engine_render_path` now routes onto
            // `EngineDirect` above instead; this arm serves a genuinely
            // straight-alpha, non-Metal `PostMultiplied` compositor.)
            RenderPath::EngineDirectUnpremultiply {
                depth,
                intermediate_view,
                present,
            } => {
                // `refused_frames` is counted by `present_refused_frame`.
                let TierBackend::Engine {
                    engine,
                    shader_quads,
                    timestamps,
                    external_passes,
                    ..
                } = backend;
                let base_color = pending_base_color.take().unwrap_or(peniko::Color::BLACK);
                let mut encoder =
                    device_handle
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("frust-render engine unpremultiply"),
                        });
                encoders += 1;
                // Whatever the process registered ahead of the scene:
                // caller-supplied passes recorded into this SAME encoder and
                // binding their own targets into the engine's external-texture
                // registry, plus the unbind of any id this surface's drain ran
                // a pass under whose registration is gone (see
                // `crate::external_pass`). Ahead of the shader quads for the
                // same two orderings they need, and a no-op — one lock, no
                // encoder work — on the process that registered none.
                crate::external_pass::run_external_passes(
                    &device_handle.device,
                    &device_handle.queue,
                    &mut encoder,
                    engine,
                    external_passes,
                );
                // The same pre-pass the direct arm records, for the same two
                // orderings — the conversion pass appended after the frame
                // changes neither of them.
                shader_quads.prepare(
                    &device_handle.device,
                    &device_handle.queue,
                    &mut encoder,
                    engine_scene,
                    Affine::IDENTITY,
                    engine,
                );
                timestamps.begin_frame(&device_handle.device);
                probe.encode_begin(engine);
                settle_first_frame_warm_up(
                    warm_up_pending,
                    *first_frame_warm_up,
                    engine,
                    &device_handle.device,
                );
                check_plan_target(
                    planned_target,
                    engine.format(),
                    intermediate_view.texture(),
                    (surface_width, surface_height),
                );
                // The direct arm's `encode_prepared` contract: a stale plan is
                // re-planned, never recorded wrong; and its `record:`
                // injection.
                let result = record_frame(injector, || {
                    engine.encode_prepared_traced(
                        &device_handle.device,
                        &device_handle.queue,
                        &mut encoder,
                        engine_scene,
                        frust_engine::EngineTarget {
                            // The frame lands in the intermediate, never in the
                            // swapchain: what the swapchain receives is the
                            // conversion's output.
                            view: intermediate_view,
                            format: engine_format,
                            width: surface_width,
                            height: surface_height,
                            depth: Some(depth.view()),
                            // The INTERMEDIATE's own convention, which is
                            // premultiplied like every other engine target — the
                            // strip pipelines are fixed premultiplied, so this is
                            // what keeps the frame's base colour in the same space
                            // as everything drawn over it. The SURFACE's straight
                            // alpha is what selected this arm
                            // (`UnpremultiplyPass::selected_by`) and is served by
                            // the pass below, not by relabelling this target.
                            output: frust_engine::OutputAlpha::Premultiplied,
                        },
                        base_color,
                        Affine::IDENTITY,
                        frust_engine::FrameTimestamps::new(timestamps),
                    )
                });
                probe.encode_end(engine);
                match result {
                    Ok(()) => {
                        // The conversion pass itself: charged to `blit` with a
                        // fresh pair from the same ring the frame's encode just
                        // recorded its other spans into — `None` on an
                        // inert ring (no `perf-trace`, or the device never got
                        // `TIMESTAMP_QUERY`), exactly like every other pass.
                        present.record(
                            &device_handle.device,
                            &mut encoder,
                            intermediate_view,
                            &swapchain_view,
                            frust_engine::FrameTimestamps::new(timestamps)
                                .writes(frust_engine::EngineSpan::Blit),
                        );
                        // The overlays after the conversion, as on the direct
                        // arm: one encoder, one submit.
                        overlays =
                            record_overlays(&mut encoder, segmented, segment_scene, cuts, service);
                        timestamps.resolve(&mut encoder);
                        probe.queue_begin();
                        device_handle.queue.submit([encoder.finish()]);
                        submits += 1;
                        probe.queue_end();
                        timestamps.end_frame();
                        engine.end_frame(&device_handle.queue);
                        crate::overlay::end_cuts(cuts, true);
                    }
                    Err(refusal) => {
                        // Presented anyway, for the direct arm's reason (the
                        // Vulkan discard no-op). Here the backstop is the
                        // conversion pass itself, re-run from the
                        // intermediate: `encode_prepared` returns every
                        // refusal "before anything is recorded, uploaded,
                        // allocated or submitted" (its `# Errors` contract),
                        // so the intermediate still holds the last frame this
                        // surface drew, and the swapchain receives that frame
                        // again rather than a blank one. (An intermediate
                        // recreated by a resize and not yet drawn holds the
                        // transparent black `wgpu` initialises it to.)
                        return Ok(SubmitParts::refused(
                            backend.present_refused_frame(
                                (&device_handle.device, &device_handle.queue),
                                encoder,
                                refusals,
                                &refusal,
                                RefusalBackstop::Reconvert {
                                    present,
                                    intermediate: intermediate_view,
                                    target: &swapchain_view,
                                },
                            ),
                            surface_texture,
                            cuts,
                            service,
                        ));
                    }
                }
            }
        }
        #[cfg(feature = "perf-trace")]
        if probe.armed && !self.first_submit_seen {
            self.first_submit_seen = true;
            self.first_submit = Some(probe.breakdown);
        }
        // The frame's retained-store commit completed: from here on the
        // ledger describes the store after this scene (see `committed_serial`).
        if let Some((serial, records)) = self.pending_serial.take() {
            self.committed_serial = serial;
            self.recording_committed |= records;
        }
        Ok(SubmitParts {
            outcome: FrameOutcome::Rendered,
            texture: Some(surface_texture),
            overlays,
            encoders,
            submits,
        })
    }
}

/// What [`SurfaceRenderer::submit_impl`] hands its wrappers: the main frame's
/// outcome and un-presented texture, the overlays' outcomes, and the frame's
/// encoder and submit counts ([`SegmentedOutcome`]'s).
///
/// `texture` is `Some` for every frame that acquired one — a rendered frame,
/// and a frame the engine refused after acquire ([`Self::refused`]), whose
/// backstop must be presented like any other frame — and every wrapper
/// presents (or hands out) whatever it holds.
struct SubmitParts {
    outcome: FrameOutcome,
    texture: Option<wgpu::SurfaceTexture>,
    overlays: Vec<OverlayCutOutcome>,
    encoders: u32,
    submits: u32,
}

impl SubmitParts {
    /// A frame that did not render: nothing to present, every overlay
    /// skipped (carrying the frame's classification of its cut, `service`),
    /// nothing submitted.
    fn skipped(cuts: &[OverlayCut<'_>], service: &[CutServiceability]) -> Self {
        Self {
            outcome: FrameOutcome::Skipped,
            texture: None,
            overlays: crate::overlay::skipped_cuts(cuts, service),
            encoders: 0,
            submits: 0,
        }
    }

    /// A frame the engine refused after acquire: [`FrameOutcome::Skipped`] —
    /// the scene was not drawn — with the acquired `texture` still handed back
    /// for the present its backstop needs, its one encoder and `submits`
    /// ([`TierBackend::present_refused_frame`]'s), and every overlay skipped.
    fn refused(
        submits: u32,
        texture: wgpu::SurfaceTexture,
        cuts: &[OverlayCut<'_>],
        service: &[CutServiceability],
    ) -> Self {
        Self {
            texture: Some(texture),
            encoders: 1,
            submits,
            ..Self::skipped(cuts, service)
        }
    }
}

/// The frame's recording after acquire: an injected `record:` refusal
/// ([`RefusalStage::Record`]) first, standing in for the engine's own, then
/// `record` — the arm's `encode_prepared` call — whose refusal is the
/// engine's. Either way the refusal arrives before anything was recorded, so
/// both take exactly the same path from here.
fn record_frame(
    injector: &mut RefusalInjector,
    record: impl FnOnce() -> Result<(), frust_engine::EngineError>,
) -> Result<(), Refusal> {
    if injector.refuses(RefusalStage::Record) {
        return Err(Refusal::Injected);
    }
    record().map_err(Refusal::Engine)
}

/// What a frame refused after acquire records into the acquired swapchain
/// texture `target` instead of the frame, so the texture can still be
/// presented ([`TierBackend::present_refused_frame`]).
enum RefusalBackstop<'a> {
    /// The direct arm's: one clear to the frame's `base_color` (premultiplied,
    /// the convention the engine clears this target in).
    Clear {
        target: &'a wgpu::TextureView,
        base_color: peniko::Color,
    },
    /// The straight-alpha arm's: its un-premultiplying conversion re-run from
    /// `intermediate`, which still holds the last frame the surface drew.
    Reconvert {
        present: &'a frust_engine::gpu::present::UnpremultiplyPass,
        intermediate: &'a wgpu::TextureView,
        target: &'a wgpu::TextureView,
    },
}

impl RefusalBackstop<'_> {
    /// Records the backstop's one pass into `encoder`, untimed.
    fn record(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        match self {
            Self::Clear { target, base_color } => {
                let [r, g, b, a] = base_color.premultiply().components;
                let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("frust-render refused-frame clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: f64::from(r),
                                g: f64::from(g),
                                b: f64::from(b),
                                a: f64::from(a),
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
            Self::Reconvert {
                present,
                intermediate,
                target,
            } => present.record(device, encoder, intermediate, target, None),
        }
    }
}

impl TierBackend {
    /// Finishes a frame refused after acquire — `refusal`, the engine's own or
    /// an injected `record:` one — so its acquired swapchain texture can still
    /// be presented, answering the submits it issued (one).
    ///
    /// Exactly the handling a refused plan gets ([`Refusal`] counted on this
    /// surface, logged under the latch, noted in `refusals`), plus the
    /// timestamp ring's slot abandoned — no pass of the frame ran, so there is
    /// nothing to measure — and then `backstop` recorded into the frame's own
    /// `encoder` (whatever external and shader-quad passes it already holds
    /// run with it, into their own targets) and submitted, before the
    /// engine's end of frame. The caller presents the texture: on Vulkan a
    /// dropped one is never given back (see [`RefusalBackstop`]'s callers).
    fn present_refused_frame(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        mut encoder: wgpu::CommandEncoder,
        refusals: &mut EngineRefusalReport,
        refusal: &Refusal,
        backstop: RefusalBackstop<'_>,
    ) -> u32 {
        let TierBackend::Engine {
            engine,
            refused_frames,
            refusal_summary,
            timestamps,
            ..
        } = self;
        timestamps.abandon_frame();
        *refused_frames = refused_frames.saturating_add(1);
        log_engine_refusal(*refused_frames, refusal_summary, Instant::now(), refusal);
        refusals.note(refusal);
        backstop.record(device, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.end_frame(queue);
        1
    }
}

/// The overlay half of a segmented frame's encoder: every cut's served range
/// of the frame's whole scene (`service`, the encode's classification), when
/// the frame's encode was segmented; every cut skipped otherwise (a plain
/// `encode` left no whole scene to cut).
fn record_overlays(
    encoder: &mut wgpu::CommandEncoder,
    segmented: bool,
    scene: &frust_scene::Scene,
    cuts: &mut [OverlayCut<'_>],
    service: &[CutServiceability],
) -> Vec<OverlayCutOutcome> {
    if segmented {
        crate::overlay::record_cuts(encoder, scene, cuts, service)
    } else {
        crate::overlay::skipped_cuts(cuts, service)
    }
}

/// The in-flight frame's cut classification: the segmented encode's, or none
/// after a plain encode.
fn frame_service(segmented: bool, service: &[CutServiceability]) -> &[CutServiceability] {
    if segmented { service } else { &[] }
}

/// The target format a surface's [`frust_engine::EngineRenderer`] must be
/// warmed for, given the arm it was configured on and the format its swapchain
/// reports.
///
/// The engine warms its strip pipelines for exactly one colour format, and a
/// pipeline whose colour target disagrees with its attachment is a validation
/// error rather than a mis-render. On [`RenderPath::EngineDirect`] the frame's
/// attachment IS the swapchain, so that is the format; on
/// [`RenderPath::EngineDirectUnpremultiply`] the frame's attachment is the
/// intermediate instead, whose format is the engine's own off-screen one
/// (`context::create_engine_intermediate` creates it with exactly this), and
/// only the conversion pass speaks the swapchain's format.
///
/// One answer for both the install site and the resize-time drift check
/// below, so the two cannot disagree about which format this surface's
/// renderer was built for.
fn engine_target_format(
    path: &RenderPath,
    surface_format: wgpu::TextureFormat,
) -> wgpu::TextureFormat {
    match path {
        RenderPath::EngineDirectUnpremultiply { .. } => {
            frust_engine::gpu::pipelines::INTERMEDIATE_FORMAT
        }
        RenderPath::EngineDirect { .. } => surface_format,
    }
}

/// The texture a frame's engine pass will render into, as far as its plan
/// depends on it: the extent and the usage (`EngineRenderer::prepare` takes
/// the target to be single-sampled and in the renderer's own format, which
/// every attachment [`plan_target`] names is).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlanTarget {
    width: u32,
    height: u32,
    usage: wgpu::TextureUsages,
}

/// The attachment `submit_impl` will hand the engine for a frame of `scene`
/// on `path`, sized `extent` with a swapchain of `format` and `usage`: the
/// swapchain itself on the direct arm, its backdrop root for a direct frame
/// carrying a backdrop blur — created here, ahead of acquire, so the plan
/// reads the root's real usage; `submit_impl` reuses it — and the
/// intermediate on the un-premultiplying arm.
fn plan_target(
    path: &mut RenderPath,
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    extent: (u32, u32),
    scene: &frust_scene::Scene,
) -> PlanTarget {
    let (width, height) = extent;
    let usage = match path {
        RenderPath::EngineDirect { backdrop, .. } => {
            if crate::context::frame_renders_via_intermediate(
                crate::context::RenderPathKind::EngineDirect,
                crate::context::scene_carries_backdrop(scene),
            ) {
                let (view, _) = backdrop.prepare(device, format, width, height);
                view.texture().usage()
            } else {
                usage
            }
        }
        RenderPath::EngineDirectUnpremultiply {
            intermediate_view, ..
        } => intermediate_view.texture().usage(),
    };
    PlanTarget {
        width,
        height,
        usage,
    }
}

/// The encode-stage plan of one frame: `plan:` injection first, then
/// `EngineRenderer::prepare` for `target` at the identity root every engine
/// arm renders at.
fn plan_frame(
    engine: &mut frust_engine::EngineRenderer,
    injector: &mut RefusalInjector,
    scene: &frust_scene::Scene,
    target: PlanTarget,
) -> Result<(), Refusal> {
    if injector.refuses(RefusalStage::Plan) {
        return Err(Refusal::Injected);
    }
    engine
        .prepare(
            scene,
            target.width,
            target.height,
            target.usage,
            Affine::IDENTITY,
        )
        .map_err(Refusal::Engine)
}

/// Whether a plan made for `planned` by a renderer in `engine_format` is the
/// one `encode_prepared` keeps for `actual` at `extent` — its own matching
/// rule: extent, usage and region-copy mode.
fn plan_is_consumable(
    planned: PlanTarget,
    engine_format: wgpu::TextureFormat,
    actual: &wgpu::Texture,
    extent: (u32, u32),
) -> bool {
    use frust_engine::renderer::RegionCopyMode;
    (planned.width, planned.height) == extent
        && planned.usage == actual.usage()
        && RegionCopyMode::of_usage(planned.usage, engine_format) == RegionCopyMode::of(actual)
}

/// Reports, once per process, a frame planned against a target other than
/// the one it is recorded into: `encode_prepared` would re-plan it after
/// acquire, so every such frame's refusal could land after acquire again.
/// `None` — no plan held, or dropped by a resize — is the expected re-plan.
fn check_plan_target(
    planned: Option<PlanTarget>,
    engine_format: wgpu::TextureFormat,
    actual: &wgpu::Texture,
    extent: (u32, u32),
) {
    let Some(planned) = planned else {
        return;
    };
    if plan_is_consumable(planned, engine_format, actual, extent) {
        return;
    }
    static MISMATCH_LOGGED: OnceLock<()> = OnceLock::new();
    MISMATCH_LOGGED.get_or_init(|| {
        log::warn!(
            "frust-render: frame planned for {planned:?} but recorded into a {}x{} {:?} \
             {:?} target — the engine re-plans it after acquire",
            actual.width(),
            actual.height(),
            actual.usage(),
            actual.format()
        );
    });
}

/// Reports the `count`-th frame this surface's engine renderer refused, under
/// [`frust_gpu::context::decide_log_action`]'s latch.
///
/// A refusal is a per-frame event on a path that can reproduce every vsync — a
/// scheduler escalation on a layer shape the engine does not serve, or a
/// capacity ceiling a busy frame keeps hitting — so logging each one would
/// bury the log without adding information after the first few. The latch is
/// the one the uncaptured-`wgpu`-error handler already uses: the first few
/// refusals are logged in full, the latch is announced once naming the running
/// total, and from then on a warn-level summary at most once per
/// [`crate::refusal::SUMMARY_PERIOD`] keeps a continuing streak visible (how
/// many frames since the last one, the running total, the latest reason's
/// first 160 characters); a streak that ends logs nothing further. Every line
/// carries the count, so a capture read later says how many frames were lost,
/// not merely that some were.
fn log_engine_refusal(
    count: u32,
    summary: &mut RefusalSummary,
    now: Instant,
    error: &dyn std::fmt::Display,
) {
    match refusal_log(count, summary, now, error) {
        None => {}
        Some(line @ RefusalLog::Bump { .. }) => log::debug!("{}", line.message()),
        Some(line) => log::warn!("{}", line.message()),
    }
}

/// One line a refused frame may log, decided apart from the logger so the
/// choice is tested by value. [`log_engine_refusal`] maps it onto `log`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RefusalLog {
    /// One of the first refusals, in full.
    Full { count: u32, reason: String },
    /// The latch engaging: the further refusals are suppressed from here on.
    Suppressed { count: u32 },
    /// A periodic summary of a continuing streak.
    Summary {
        since_last: u32,
        count: u32,
        reason: String,
    },
    /// The debug-level count while the streak stays suppressed.
    Bump { count: u32 },
}

impl RefusalLog {
    /// The text the line logs.
    fn message(&self) -> String {
        match self {
            Self::Full { count, reason } => format!(
                "frust-render: engine refused frame {count} on this surface — {reason}; the \
                 frame is dropped rather than presented"
            ),
            Self::Suppressed { count } => format!(
                "frust-render: further engine frame refusals suppressed (total so far: {count})"
            ),
            Self::Summary {
                since_last,
                count,
                reason,
            } => format!(
                "frust-render: engine still refusing frames: {since_last} refused since the \
                 last report, {count} total on this surface; latest: {reason}"
            ),
            Self::Bump { count } => format!(
                "frust-render: engine frame refusals now {count} on this surface (still \
                 suppressed)"
            ),
        }
    }
}

/// What the refusal of frame `count` logs, if anything. Advances the summary
/// clock exactly as the logging path always has.
fn refusal_log(
    count: u32,
    summary: &mut RefusalSummary,
    now: Instant,
    error: &dyn std::fmt::Display,
) -> Option<RefusalLog> {
    match frust_gpu::context::decide_log_action(count) {
        frust_gpu::context::LogAction::Log => Some(RefusalLog::Full {
            count,
            reason: error.to_string(),
        }),
        frust_gpu::context::LogAction::SuppressionNotice => {
            summary.start(now);
            Some(RefusalLog::Suppressed { count })
        }
        frust_gpu::context::LogAction::Silent { debug_bump } => {
            if let Some(since_last) = summary.note(now) {
                Some(RefusalLog::Summary {
                    since_last,
                    count,
                    reason: crate::refusal::truncate_reason(&error.to_string()),
                })
            } else if debug_bump {
                Some(RefusalLog::Bump { count })
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continuing_streak_logs_in_full_then_a_notice_then_bounded_summaries() {
        let t0 = Instant::now();
        let period = crate::refusal::SUMMARY_PERIOD;
        let mut clock = RefusalSummary::default();
        let mut decided = Vec::new();
        // 5 in full, the notice, then 3 silent ones inside the window.
        for count in 1..=9u32 {
            decided.push(refusal_log(
                count,
                &mut clock,
                t0,
                &format!("reason {count}"),
            ));
        }
        // One past the window: a summary quoting the latest reason.
        decided.push(refusal_log(10, &mut clock, t0 + period, &"x".repeat(300)));
        // Inside the next window: nothing more.
        decided.push(refusal_log(11, &mut clock, t0 + period, &"y"));
        let logged: Vec<RefusalLog> = decided.into_iter().flatten().collect();

        assert_eq!(logged.len(), 7, "{logged:#?}");
        for (i, line) in logged[..5].iter().enumerate() {
            let count = i as u32 + 1;
            assert_eq!(
                *line,
                RefusalLog::Full {
                    count,
                    reason: format!("reason {count}"),
                }
            );
        }
        assert_eq!(logged[5], RefusalLog::Suppressed { count: 6 });
        assert_eq!(
            logged[5].message(),
            "frust-render: further engine frame refusals suppressed (total so far: 6)"
        );
        assert_eq!(
            logged[6],
            RefusalLog::Summary {
                since_last: 4,
                count: 10,
                reason: "x".repeat(160),
            }
        );
        assert_eq!(
            logged[6].message(),
            format!(
                "frust-render: engine still refusing frames: 4 refused since the last \
                 report, 10 total on this surface; latest: {}",
                "x".repeat(160)
            )
        );
    }

    #[test]
    fn a_streak_that_ends_logs_nothing_further() {
        let t0 = Instant::now();
        let mut clock = RefusalSummary::default();
        // Six refusals at once take the count past the latch, which starts the
        // summary clock.
        let mut logged = Vec::new();
        for count in 1..=6u32 {
            logged.extend(refusal_log(count, &mut clock, t0, &"r"));
        }
        assert_eq!(logged.len(), 6, "five in full and the notice: {logged:?}");
        assert_eq!(logged[5], RefusalLog::Suppressed { count: 6 });

        // One more refusal inside the window is counted but not yet reported.
        assert_eq!(
            refusal_log(7, &mut clock, t0 + Duration::from_secs(1), &"r"),
            None,
            "inside the window nothing is due"
        );

        // The streak then stops. Nothing is emitted on a timer, so nothing more
        // appears until the next refusal. The first refusal after a gap longer
        // than the period reports the two refusals since the notice (count 7,
        // silent at the time, and this one at count 8), not the gap itself.
        assert_eq!(
            refusal_log(8, &mut clock, t0 + crate::refusal::SUMMARY_PERIOD * 5, &"r"),
            Some(RefusalLog::Summary {
                since_last: 2,
                count: 8,
                reason: "r".to_string(),
            })
        );
    }

    #[test]
    fn the_first_frame_warm_up_strategy_parses_from_either_source() {
        use FirstFrameWarmUp::{Await, Finish, Steal};
        assert_eq!(
            FirstFrameWarmUp::parse(None, None),
            FirstFrameWarmUp::DEFAULT
        );
        assert_eq!(FirstFrameWarmUp::parse(Some("steal"), None), Steal);
        assert_eq!(FirstFrameWarmUp::parse(None, Some("AWAIT")), Await);
        assert_eq!(
            FirstFrameWarmUp::parse(Some("await"), Some("Finish")),
            Finish
        );
        // An empty runtime value falls through to the compile-time one.
        assert_eq!(FirstFrameWarmUp::parse(Some("steal"), Some("")), Steal);
        assert_eq!(
            FirstFrameWarmUp::parse(Some(""), Some("")),
            FirstFrameWarmUp::DEFAULT
        );
        assert_eq!(
            FirstFrameWarmUp::parse(None, Some("eager")),
            FirstFrameWarmUp::DEFAULT,
            "an unknown value keeps the default rather than guessing"
        );
        for strategy in [Steal, Await, Finish] {
            assert_eq!(
                FirstFrameWarmUp::parse(None, Some(strategy.name())),
                strategy
            );
        }
    }

    /// Serializes every test in this binary that creates a GPU device, the
    /// same guard the workspace's other GPU suites take: the NVIDIA Vulkan
    /// driver serializes `vkDestroyDevice` against other Vulkan work on a
    /// process-global mutex, and two tests tearing devices down at once
    /// have deadlocked inside it. Poison is ignored deliberately — one
    /// test's failure must not cascade into its siblings.
    static RENDER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A device on the environment's adapter, with the limits production asks
    /// for, and that adapter's capabilities.
    fn test_device() -> (wgpu::Device, wgpu::Queue, frust_gpu::TierCaps) {
        pollster::block_on(async {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            // The environment-aware initializer, so `WGPU_ADAPTER_NAME` picks
            // the GPU on a multi-adapter host instead of the run silently
            // landing on whichever one enumerates first.
            let adapter = wgpu::util::initialize_adapter_from_env_or_default(&instance, None)
                .await
                .expect("no compatible GPU adapter");
            println!("frust-render engine arm adapter: {:?}", adapter.get_info());
            let caps = frust_gpu::TierCaps::probe(&adapter);
            // The limits production asks for, not the defaults, so the target
            // this test builds is sized against the same ceiling
            // `context::extent_within_limits` refuses on.
            let limits = crate::context::effective_limits(
                adapter.limits(),
                crate::context::is_ios_simulator(),
            );
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("frust-render engine arm test"),
                    required_features: wgpu::Features::empty(),
                    required_limits: limits,
                    ..Default::default()
                })
                .await
                .expect("failed to create device");
            (device, queue, caps)
        })
    }

    #[test]
    fn starts_with_no_surface() {
        let renderer = SurfaceRenderer::new();
        assert_eq!(renderer.phase(), SurfacePhase::NoSurface);
    }

    /// One surface episode ending drops everything scoped to it: the
    /// `Invalid`-reconfigure streak and the stashed base colour, which
    /// described a frame of the surface being replaced.
    ///
    /// Asserted through `adopt_surface_state` itself — the single door
    /// `install_surface` and `on_surface_destroyed` both go through — rather
    /// than by re-typing their reset statements here. A previous version of
    /// this test did the latter and would have stayed green if either caller
    /// stopped resetting anything at all.
    #[test]
    fn adopting_a_surface_state_drops_the_previous_frames_stashes() {
        let mut renderer = SurfaceRenderer::new();
        renderer.pending_base_color = Some(peniko::Color::WHITE);
        renderer.consecutive_invalid = 3;
        renderer.consecutive_transient = 2;

        renderer.adopt_surface_state(SurfaceState::NoSurface);

        assert!(renderer.pending_base_color.is_none());
        assert_eq!(renderer.consecutive_invalid, 0);
        assert_eq!(renderer.consecutive_transient, 0);
        assert!(renderer.pending_present.is_none());
        assert_eq!(renderer.phase(), SurfacePhase::NoSurface);
        // Idempotent, as the repeated-`Destroyed` contract needs.
        renderer.adopt_surface_state(SurfaceState::NoSurface);
        assert!(renderer.pending_base_color.is_none());
        assert_eq!(renderer.consecutive_invalid, 0);
    }

    /// The give-up arm of `acquire` leaves through the same door: adopting
    /// [`SurfaceState::Lost`] drops the in-flight stash, so a surface that
    /// went away mid-frame cannot hand its base colour to the next one.
    #[test]
    fn adopting_the_lost_state_drops_the_dying_surfaces_stashes() {
        let mut renderer = SurfaceRenderer::new();
        renderer.pending_base_color = Some(peniko::Color::WHITE);

        renderer.adopt_surface_state(SurfaceState::Lost);

        assert_eq!(renderer.phase(), SurfacePhase::SurfaceLost);
        assert!(
            renderer.pending_base_color.is_none(),
            "a lost surface's base colour must not outlive it"
        );
    }

    #[test]
    fn resolved_translucent_is_false_without_a_live_surface() {
        // The Mode A default: with no surface installed
        // there is nothing proven translucent, so a shell reading this before
        // its first install keeps the opaque paint contract rather than
        // punching holes it can't back.
        let renderer = SurfaceRenderer::new();
        assert!(!renderer.surface_resolved_translucent());
    }

    #[test]
    fn deferred_present_is_send() {
        // The whole point of `DeferredPresent` is crossing a thread boundary
        // (render thread → the thread committing the CATransaction), so pin the
        // auto-trait: losing it would break `frust-shell-ios`'s present-sync
        // handoff at a distance, in a crate that can't see this type's fields.
        fn assert_send<T: Send>() {}
        assert_send::<DeferredPresent>();
    }

    #[test]
    fn submit_deferred_yields_no_frame_without_a_surface() {
        // No GPU needed: with nothing acquired (no surface at all) the deferred
        // submit skips exactly like `submit`, and hands back no present handle —
        // `Some(..)` accompanies only `Rendered`.
        let ctx = RenderContext::new();
        let mut renderer = SurfaceRenderer::new();

        let (outcome, deferred) = renderer
            .submit_deferred(&ctx)
            .expect("submit_deferred in NoSurface must not error");
        assert_eq!(outcome, FrameOutcome::Skipped);
        assert!(deferred.is_none());
    }

    #[test]
    fn render_is_skipped_without_a_surface() {
        // No GPU needed: a `NoSurface` renderer short-circuits before any wgpu
        // work. `RenderContext::new()` only builds a wgpu `Instance` (no device).
        let ctx = RenderContext::new();
        let mut renderer = SurfaceRenderer::new();
        let scene = frust_scene::Scene::new();

        let outcome = renderer
            .render(&ctx, &scene, peniko::Color::WHITE)
            .expect("render in NoSurface must not error");
        assert_eq!(outcome, FrameOutcome::Skipped);
    }

    /// Destroy is idempotent, reaches `NoSurface`, and drops the in-flight
    /// stash: a stale `base_color` describes the dead surface's frame, not
    /// the next one's.
    #[test]
    fn destroy_is_idempotent_and_resets_to_no_surface() {
        let mut renderer = SurfaceRenderer::new();
        renderer.pending_base_color = Some(peniko::Color::WHITE);

        renderer.on_surface_destroyed();
        assert_eq!(renderer.phase(), SurfacePhase::NoSurface);
        assert!(
            renderer.pending_base_color.is_none(),
            "the dying surface's base colour must not reach the next submit"
        );

        renderer.on_surface_destroyed();
        assert_eq!(renderer.phase(), SurfacePhase::NoSurface);
        assert!(renderer.pending_base_color.is_none());
    }

    #[test]
    fn resize_without_surface_is_a_no_op() {
        let ctx = RenderContext::new();
        let mut renderer = SurfaceRenderer::new();
        renderer.on_surface_changed(&ctx, 800, 600);
        assert_eq!(renderer.phase(), SurfacePhase::NoSurface);
    }

    #[test]
    fn pipeline_cache_data_is_none_without_a_surface() {
        // No GPU needed: with no installed surface there is no live cache to
        // read back, regardless of whether a blob was restored.
        let mut renderer = SurfaceRenderer::new();
        assert_eq!(renderer.pipeline_cache_data(), None);
        renderer.set_initial_pipeline_cache_data(Some(vec![1, 2, 3, 4]));
        assert_eq!(renderer.pipeline_cache_data(), None);
    }

    #[test]
    fn set_initial_pipeline_cache_data_none_clears_the_blob() {
        // Setter is total and side-effect-free without a surface; clearing to
        // `None` (a cold start) is a no-op on the observable `NoSurface` state.
        let mut renderer = SurfaceRenderer::new();
        renderer.set_initial_pipeline_cache_data(Some(vec![9, 9, 9]));
        renderer.set_initial_pipeline_cache_data(None);
        assert_eq!(renderer.phase(), SurfacePhase::NoSurface);
        assert_eq!(renderer.pipeline_cache_data(), None);
    }

    /// The engine arm's real-device acceptance, headless.
    ///
    /// A windowed run is the arm's own acceptance and cannot happen on a box
    /// with no display server, so this drives the exact `EngineTarget` the
    /// engine arm of [`SurfaceRenderer::submit`] builds — the surface's
    /// reported format at `RENDER_ATTACHMENT`, the surface-owned `Depth24Plus`
    /// attachment, premultiplied output, the identity root — against an
    /// offscreen target of the same shape, under a `wgpu` validation error
    /// scope. What it proves is what the windowed run would: this seam's
    /// target construction is accepted by a real device and produces the
    /// frame's pixels. What it cannot prove is the swapchain half (acquire,
    /// present, alpha-mode compositing), which stays owed to a display.
    ///
    /// Run over BOTH surface formats, since which one a swapchain reports
    /// first is the platform's business and the engine warms its pipelines for
    /// exactly the one it is handed.
    #[test]
    #[ignore = "requires a GPU; run locally with `cargo test -p frust-render -- --ignored`"]
    fn engine_arm_records_a_frame_into_its_target_without_validation_errors() {
        let _serialized = RENDER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        const SIZE: u32 = 64;

        let (device, queue, caps) = test_device();

        let mut scene = frust_scene::Scene::new();
        {
            let mut builder = frust_scene::SceneBuilder::new(&mut scene);
            builder.fill_rect(
                kurbo::Rect::new(0.0, 0.0, SIZE as f64, SIZE as f64),
                peniko::Brush::Solid(peniko::color::palette::css::RED),
            );
        }

        for format in frust_gpu::SURFACE_FORMATS {
            let target = frust_gpu::HeadlessTarget::new(&device, SIZE, SIZE, format);
            let depth = frust_engine::DepthTexture::new(&device, SIZE, SIZE);
            let mut engine = frust_engine::EngineRenderer::new(&device, &caps, format, None)
                .expect("failed to create the engine renderer");

            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            engine
                .encode(
                    &device,
                    &queue,
                    &mut encoder,
                    &scene,
                    frust_engine::EngineTarget {
                        view: target.view(),
                        format,
                        width: SIZE,
                        height: SIZE,
                        depth: Some(depth.view()),
                        output: frust_engine::OutputAlpha::Premultiplied,
                    },
                    peniko::Color::BLACK,
                    Affine::IDENTITY,
                )
                .expect("the engine refused a plain opaque frame");
            queue.submit([encoder.finish()]);
            engine.end_frame(&queue);

            // Pop the scope by polling the device, the shape every GPU suite
            // in this workspace uses: the pop resolves only once the queue has
            // been pumped.
            let error = {
                use std::task::{Context, Poll, Waker};
                let waker = Waker::noop();
                let mut cx = Context::from_waker(waker);
                let mut pop = std::pin::pin!(scope.pop());
                loop {
                    match pop.as_mut().poll(&mut cx) {
                        Poll::Ready(error) => break error,
                        Poll::Pending => {
                            let _ = device.poll(wgpu::PollType::wait_indefinitely());
                        }
                    }
                }
            };
            assert!(
                error.is_none(),
                "the engine arm's {format:?} target raised a validation error: {error:?}"
            );

            let pixels = target.read_back(&device, &queue);
            let index = (((SIZE / 2) * SIZE + (SIZE / 2)) * 4) as usize;
            let centre: [u8; 4] = pixels[index..index + 4]
                .try_into()
                .expect("a read-back row holds four bytes per pixel");
            // Channel order differs between the two formats, so the assertion
            // that holds for both is "opaque, and not the black it was cleared
            // to" — the red rect reached the target.
            assert_eq!(centre[3], 255, "{format:?}: the frame is not opaque");
            assert!(
                centre[0] != 0 || centre[1] != 0 || centre[2] != 0,
                "{format:?}: the target still holds its clear colour ({centre:?})"
            );
        }
    }

    /// A frame refused at the encode-stage plan is skipped, counted in the
    /// report (first reason latched) and drops the in-flight stash — driven
    /// through the one door both encodes refuse by, since a test cannot build
    /// a live surface.
    #[test]
    fn a_refused_plan_skips_the_frame_counts_it_and_drops_the_stash() {
        let mut renderer = SurfaceRenderer::new();
        let ctx = RenderContext::new();
        assert_eq!(renderer.engine_refusals(), EngineRefusalReport::default());

        renderer.pending_base_color = Some(peniko::Color::WHITE);
        renderer.pending_serial = Some((3, false));
        renderer.segment_pending = true;
        renderer.planned_target = Some(PlanTarget {
            width: 4,
            height: 4,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        });
        assert_eq!(
            renderer.refuse_planned_frame(&ctx, &Refusal::Injected),
            EncodeOutcome::Skipped
        );
        assert!(renderer.pending_base_color.is_none());
        assert_eq!(renderer.pending_serial, None);
        assert!(!renderer.segment_pending);
        assert_eq!(renderer.planned_target, None);

        renderer.refuse_planned_frame(
            &ctx,
            &Refusal::Engine(frust_engine::EngineError::TargetTooLarge),
        );
        let report = renderer.engine_refusals();
        assert_eq!(report.count, 2);
        assert_eq!(
            report.first_reason.as_deref(),
            Some(crate::refusal::INJECTED_REASON),
            "the first reason is latched"
        );
    }

    /// With no surface the phase gate skips the frame before any plan, so an
    /// armed injection refuses nothing and nothing is counted.
    #[test]
    fn a_frame_without_a_surface_is_skipped_not_refused() {
        let mut renderer = SurfaceRenderer::new();
        renderer.injector = RefusalInjector::new(crate::refusal::parse_injection(Some("plan:1")));
        let ctx = RenderContext::new();
        let scene = frust_scene::Scene::new();
        assert_eq!(
            renderer.encode(&ctx, &scene, peniko::Color::BLACK).ok(),
            Some(EncodeOutcome::Skipped)
        );
        assert_eq!(
            renderer
                .encode_segmented(&ctx, &scene, peniko::Color::BLACK, &[0..0, 1..1])
                .ok(),
            Some(EncodeOutcome::Skipped)
        );
        assert_eq!(renderer.engine_refusals().count, 0);
    }

    /// The encode-stage plan on a real engine: an injected `plan:` refusal
    /// lands on exactly the configured frames and carries the injected
    /// reason, and a real plan-stage refusal arrives through the same result.
    #[test]
    #[ignore = "requires a GPU; run locally with `cargo test -p frust-render -- --ignored`"]
    fn the_encode_stage_plan_refuses_injected_and_real_frames_alike() {
        let _serialized = RENDER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let (device, _queue, caps) = test_device();
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut engine = frust_engine::EngineRenderer::new(&device, &caps, format, None)
            .expect("failed to create the engine renderer");
        let mut scene = frust_scene::Scene::new();
        {
            let mut builder = frust_scene::SceneBuilder::new(&mut scene);
            builder.fill_rect(
                kurbo::Rect::new(0.0, 0.0, 8.0, 8.0),
                peniko::Brush::Solid(peniko::color::palette::css::RED),
            );
        }
        let target = PlanTarget {
            width: 32,
            height: 32,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        };

        let mut injector = RefusalInjector::new(crate::refusal::parse_injection(Some("plan:2")));
        let outcomes: Vec<Option<String>> = (0..4)
            .map(|_| {
                plan_frame(&mut engine, &mut injector, &scene, target)
                    .err()
                    .map(|refusal| refusal.to_string())
            })
            .collect();
        let injected = Some(crate::refusal::INJECTED_REASON.to_string());
        assert_eq!(outcomes, [None, injected.clone(), None, injected]);

        let too_large = PlanTarget {
            width: 70_000,
            ..target
        };
        let refusal = plan_frame(
            &mut engine,
            &mut RefusalInjector::default(),
            &scene,
            too_large,
        );
        assert!(
            matches!(
                refusal,
                Err(Refusal::Engine(frust_engine::EngineError::TargetTooLarge))
            ),
            "a real plan refusal is reported as the engine's own: {refusal:?}"
        );
    }

    /// The recording after acquire refuses an injected `record:` frame
    /// without calling the engine, and hands the engine's own refusal through
    /// the same result; a `plan:` injection never touches this stage.
    #[test]
    fn the_recording_after_acquire_refuses_injected_and_real_frames_alike() {
        let mut injector = RefusalInjector::new(crate::refusal::parse_injection(Some("record:2")));
        let mut recorded = 0;
        let outcomes: Vec<Option<String>> = (0..4)
            .map(|_| {
                record_frame(&mut injector, || {
                    recorded += 1;
                    Ok(())
                })
                .err()
                .map(|refusal| refusal.to_string())
            })
            .collect();
        let injected = Some(crate::refusal::INJECTED_REASON.to_string());
        assert_eq!(outcomes, [None, injected.clone(), None, injected]);
        assert_eq!(recorded, 2, "an injected refusal never reaches the engine");

        let refusal = record_frame(&mut RefusalInjector::default(), || {
            Err(frust_engine::EngineError::PaintCapacity)
        });
        assert!(
            matches!(
                refusal,
                Err(Refusal::Engine(frust_engine::EngineError::PaintCapacity))
            ),
            "the engine's own refusal is reported as its own: {refusal:?}"
        );

        let mut plan_only = RefusalInjector::new(crate::refusal::parse_injection(Some("plan:1")));
        assert!(record_frame(&mut plan_only, || Ok(())).is_ok());
    }

    /// Pops `scope` by pumping `device` — the shape every GPU suite in this
    /// workspace uses: the pop resolves only once the queue has been polled.
    fn pop_scope(device: &wgpu::Device, scope: wgpu::ErrorScopeGuard) -> Option<wgpu::Error> {
        use std::task::{Context, Poll, Waker};
        let mut cx = Context::from_waker(Waker::noop());
        let mut pop = std::pin::pin!(scope.pop());
        loop {
            match pop.as_mut().poll(&mut cx) {
                Poll::Ready(error) => break error,
                Poll::Pending => {
                    let _ = device.poll(wgpu::PollType::wait_indefinitely());
                }
            }
        }
    }

    /// An engine surface backend on `device`, as `install_surface` builds
    /// one, warmed for `format`.
    fn engine_backend(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        caps: &frust_gpu::TierCaps,
        format: wgpu::TextureFormat,
    ) -> TierBackend {
        TierBackend::Engine {
            engine: Box::new(
                frust_engine::EngineRenderer::new(device, caps, format, None)
                    .expect("failed to create the engine renderer"),
            ),
            refused_frames: 0,
            refusal_summary: RefusalSummary::default(),
            shader_quads: Box::new(frust_engine::ShaderQuadPass::new(None)),
            timestamps: frust_gpu::diag::TimestampRing::new(
                device,
                queue,
                frust_engine::EngineSpan::COUNT,
                "frust-render refused-frame test timestamps",
            ),
            external_passes: crate::external_pass::ExternalPassDrain::new(
                frust_gpu::next_device_generation(),
            ),
        }
    }

    /// The centre pixel of a `size` x `size` read-back.
    fn centre_pixel(pixels: &[u8], size: u32) -> [u8; 4] {
        let index = (((size / 2) * size + (size / 2)) * 4) as usize;
        pixels[index..index + 4]
            .try_into()
            .expect("a read-back row holds four bytes per pixel")
    }

    fn assert_near(actual: [u8; 4], expected: [u8; 4], what: &str) {
        assert!(
            actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 2),
            "{what}: {actual:?}, expected about {expected:?}"
        );
    }

    /// A frame the direct arm refuses after acquire — injected through the
    /// `record:` knob, and a real engine refusal — is counted, logged and
    /// noted exactly as before, and its swapchain texture (a headless
    /// stand-in) is cleared to the frame's base colour and submitted rather
    /// than left blank to be dropped: a presentable frame, not a leaked
    /// image.
    #[test]
    #[ignore = "requires a GPU; run locally with `cargo test -p frust-render -- --ignored`"]
    fn a_frame_refused_after_acquire_presents_its_base_colour() {
        let _serialized = RENDER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        const SIZE: u32 = 32;
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let (device, queue, caps) = test_device();
        let mut backend = engine_backend(&device, &queue, &caps, format);
        let mut refusals = EngineRefusalReport::default();
        let mut injector = RefusalInjector::new(crate::refusal::parse_injection(Some("record:1")));
        let swapchain = frust_gpu::HeadlessTarget::new(&device, SIZE, SIZE, format);
        let depth = frust_engine::DepthTexture::new(&device, SIZE, SIZE);
        let scene = frust_scene::Scene::new();
        // Half-transparent red: the clear is premultiplied, as the engine's is.
        let base_color = peniko::Color::new([1.0, 0.0, 0.0, 0.5]);

        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        for (round, injector) in [&mut injector, &mut RefusalInjector::default()]
            .into_iter()
            .enumerate()
        {
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            let TierBackend::Engine { engine, .. } = &mut backend;
            // A real refusal: a target past the device grid, refused by the
            // re-plan `encode_prepared` makes for it before anything is
            // recorded.
            let refusal = record_frame(injector, || {
                engine.encode_prepared(
                    &device,
                    &queue,
                    &mut encoder,
                    &scene,
                    frust_engine::EngineTarget {
                        view: swapchain.view(),
                        format,
                        width: 70_000,
                        height: SIZE,
                        depth: Some(depth.view()),
                        output: frust_engine::OutputAlpha::Premultiplied,
                    },
                    base_color,
                    Affine::IDENTITY,
                )
            })
            .expect_err("both rounds refuse the frame");
            if round == 0 {
                assert!(matches!(refusal, Refusal::Injected), "{refusal:?}");
            } else {
                assert!(
                    matches!(
                        refusal,
                        Refusal::Engine(frust_engine::EngineError::TargetTooLarge)
                    ),
                    "{refusal:?}"
                );
            }
            let submits = backend.present_refused_frame(
                (&device, &queue),
                encoder,
                &mut refusals,
                &refusal,
                RefusalBackstop::Clear {
                    target: swapchain.view(),
                    base_color,
                },
            );
            assert_eq!(submits, 1, "the backstop is submitted");
        }
        assert!(
            pop_scope(&device, scope).is_none(),
            "the backstop raised a validation error"
        );

        let TierBackend::Engine { refused_frames, .. } = &backend;
        assert_eq!(*refused_frames, 2, "the surface's counter counts both");
        assert_eq!(refusals.count, 2);
        assert_eq!(
            refusals.first_reason.as_deref(),
            Some(crate::refusal::INJECTED_REASON),
            "the injected refusal's reason is latched first"
        );
        // Bgra8Unorm: premultiplied (0.5, 0, 0, 0.5) is B=0, G=0, R=128, A=128.
        assert_near(
            centre_pixel(&swapchain.read_back(&device, &queue), SIZE),
            [0, 0, 128, 128],
            "the refused frame's swapchain texture holds the base colour",
        );
    }

    /// The straight-alpha arm's backstop re-runs its conversion from the
    /// intermediate, which a refused frame left holding the last frame drawn:
    /// the swapchain stand-in receives that frame un-premultiplied again, not
    /// a blank image.
    #[test]
    #[ignore = "requires a GPU; run locally with `cargo test -p frust-render -- --ignored`"]
    fn a_straight_alpha_frame_refused_after_acquire_presents_the_last_frame_again() {
        let _serialized = RENDER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        const SIZE: u32 = 32;
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let intermediate_format = frust_engine::gpu::pipelines::INTERMEDIATE_FORMAT;
        let (device, queue, caps) = test_device();
        let mut backend = engine_backend(&device, &queue, &caps, intermediate_format);
        let mut refusals = EngineRefusalReport::default();
        let intermediate = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frust-render intermediate stand-in"),
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            format: intermediate_format,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let intermediate_view = intermediate.create_view(&wgpu::TextureViewDescriptor::default());
        let present = frust_engine::gpu::present::UnpremultiplyPass::new(&device, format, None);
        let swapchain = frust_gpu::HeadlessTarget::new(&device, SIZE, SIZE, format);

        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        // The last good frame: premultiplied half-transparent red.
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        RefusalBackstop::Clear {
            target: &intermediate_view,
            base_color: peniko::Color::new([1.0, 0.0, 0.0, 0.5]),
        }
        .record(&device, &mut encoder);
        queue.submit([encoder.finish()]);

        let encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        let refusal = record_frame(
            &mut RefusalInjector::new(crate::refusal::parse_injection(Some("record:1"))),
            || unreachable!("an injected refusal never reaches the engine"),
        )
        .expect_err("record:1 refuses the first frame");
        let submits = backend.present_refused_frame(
            (&device, &queue),
            encoder,
            &mut refusals,
            &refusal,
            RefusalBackstop::Reconvert {
                present: &present,
                intermediate: &intermediate_view,
                target: swapchain.view(),
            },
        );
        assert_eq!(submits, 1);
        assert!(
            pop_scope(&device, scope).is_none(),
            "the re-conversion raised a validation error"
        );
        assert_eq!(refusals.count, 1);
        // Un-premultiplied: straight red at half alpha, B=0, G=0, R=255, A=128.
        assert_near(
            centre_pixel(&swapchain.read_back(&device, &queue), SIZE),
            [0, 0, 255, 128],
            "the last frame is converted onto the refused frame's texture again",
        );
    }

    /// Plans a frame of `scene` for `target`, then records it into `view`,
    /// answering how many plans the engine's retained clock counted for the
    /// recording alone — `0` when the plan was consumed, `1` when
    /// `encode_prepared` had to re-plan.
    fn plans_made_by_the_recording(
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        engine: &mut frust_engine::EngineRenderer,
        scene: &frust_scene::Scene,
        target: PlanTarget,
        (view, format): (&wgpu::TextureView, wgpu::TextureFormat),
        depth: &frust_engine::DepthTexture,
    ) -> u64 {
        plan_frame(engine, &mut RefusalInjector::default(), scene, target)
            .expect("the engine refused to plan a plain frame");
        let planned = engine.retained_frame();
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        engine
            .encode_prepared(
                device,
                queue,
                &mut encoder,
                scene,
                frust_engine::EngineTarget {
                    view,
                    format,
                    width: target.width,
                    height: target.height,
                    depth: Some(depth.view()),
                    output: frust_engine::OutputAlpha::Premultiplied,
                },
                peniko::Color::BLACK,
                Affine::IDENTITY,
            )
            .expect("the engine refused to record a plain frame");
        queue.submit([encoder.finish()]);
        engine.end_frame(queue);
        engine.retained_frame() - planned
    }

    /// Each arm plans against the attachment `submit_impl` really records
    /// into — the swapchain, the direct arm's backdrop root, the
    /// un-premultiplying arm's intermediate — so `encode_prepared` consumes
    /// the plan instead of re-planning after acquire. The engine's retained
    /// clock, which ticks once per plan, is the witness; a plan made against
    /// the swapchain's usage for a backdrop frame is the negative control.
    #[test]
    #[ignore = "requires a GPU; run locally with `cargo test -p frust-render -- --ignored`"]
    fn the_plan_is_made_for_the_attachment_the_frame_records_into() {
        let _serialized = RENDER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        const SIZE: u32 = 64;
        let extent = (SIZE, SIZE);
        let swapchain_usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let (device, queue, caps) = test_device();
        let gpu = (&device, &queue);
        let depth = frust_engine::DepthTexture::new(&device, SIZE, SIZE);

        let mut plain = frust_scene::Scene::new();
        {
            let mut builder = frust_scene::SceneBuilder::new(&mut plain);
            builder.fill_rect(
                kurbo::Rect::new(0.0, 0.0, 32.0, 32.0),
                peniko::Brush::Solid(peniko::color::palette::css::RED),
            );
        }
        let mut blurred = plain.clone();
        {
            let mut builder = frust_scene::SceneBuilder::new(&mut blurred);
            builder.backdrop_blur(kurbo::Rect::new(8.0, 8.0, 40.0, 40.0), 4.0);
        }

        // The direct arm, over a stand-in for the swapchain texture.
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut engine = frust_engine::EngineRenderer::new(&device, &caps, format, None)
            .expect("failed to create the engine renderer");
        let mut path = RenderPath::EngineDirect {
            depth: frust_engine::DepthTexture::new(&device, SIZE, SIZE),
            backdrop: crate::context::BackdropRoot::default(),
        };
        let swapchain = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frust-render swapchain stand-in"),
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: swapchain_usage,
            format,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let swapchain_view = swapchain.create_view(&wgpu::TextureViewDescriptor::default());
        let target = plan_target(&mut path, &device, format, swapchain_usage, extent, &plain);
        assert_eq!(target.usage, swapchain_usage);
        assert!(plan_is_consumable(target, format, &swapchain, extent));
        assert_eq!(
            plans_made_by_the_recording(
                gpu,
                &mut engine,
                &plain,
                target,
                (&swapchain_view, format),
                &depth
            ),
            0,
            "a direct frame's plan is consumed"
        );

        let target = plan_target(
            &mut path,
            &device,
            format,
            swapchain_usage,
            extent,
            &blurred,
        );
        let RenderPath::EngineDirect { backdrop, .. } = &mut path else {
            unreachable!("built as the direct arm");
        };
        let root = backdrop.prepare(&device, format, SIZE, SIZE).0.clone();
        assert_eq!(
            target.usage,
            root.texture().usage(),
            "the root, not the swapchain"
        );
        assert!(plan_is_consumable(target, format, root.texture(), extent));
        assert_eq!(
            plans_made_by_the_recording(
                gpu,
                &mut engine,
                &blurred,
                target,
                (&root, format),
                &depth
            ),
            0,
            "a backdrop frame's plan is consumed by the root it records into"
        );
        let wrong = PlanTarget {
            usage: swapchain_usage,
            ..target
        };
        assert!(!plan_is_consumable(wrong, format, root.texture(), extent));
        assert_eq!(
            plans_made_by_the_recording(gpu, &mut engine, &blurred, wrong, (&root, format), &depth),
            1,
            "a plan for the wrong usage is re-made after acquire"
        );

        // The un-premultiplying arm, whose frames land in its intermediate.
        let format = frust_engine::gpu::pipelines::INTERMEDIATE_FORMAT;
        let mut engine = frust_engine::EngineRenderer::new(&device, &caps, format, None)
            .expect("failed to create the engine renderer");
        let intermediate = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frust-render intermediate stand-in"),
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            format,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let mut path = RenderPath::EngineDirectUnpremultiply {
            depth: frust_engine::DepthTexture::new(&device, SIZE, SIZE),
            intermediate_view: intermediate.create_view(&wgpu::TextureViewDescriptor::default()),
            present: frust_engine::gpu::present::UnpremultiplyPass::new(
                &device,
                wgpu::TextureFormat::Bgra8Unorm,
                None,
            ),
        };
        for scene in [&plain, &blurred] {
            let target = plan_target(
                &mut path,
                &device,
                wgpu::TextureFormat::Bgra8Unorm,
                swapchain_usage,
                extent,
                scene,
            );
            assert_eq!(
                target.usage,
                intermediate.usage(),
                "the intermediate's usage"
            );
            let RenderPath::EngineDirectUnpremultiply {
                intermediate_view, ..
            } = &path
            else {
                unreachable!("built as the un-premultiplying arm");
            };
            let view = intermediate_view.clone();
            assert!(plan_is_consumable(target, format, view.texture(), extent));
            assert_eq!(
                plans_made_by_the_recording(
                    gpu,
                    &mut engine,
                    scene,
                    target,
                    (&view, format),
                    &depth
                ),
                0,
                "an un-premultiplying frame's plan is consumed"
            );
        }
    }

    /// A trim with no surface trims no engine but is remembered, so the engine
    /// the next install builds is trimmed as it is built; the ledger it leaves
    /// unpublished stays unpublished, and a second trim is the same as one.
    #[test]
    fn a_memory_trim_without_a_surface_is_remembered_for_the_next_engine() {
        let mut renderer = SurfaceRenderer::new();
        assert!(!renderer.memory_trimmed());
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default())
        );

        renderer.trim_memory();
        assert!(renderer.memory_trimmed());
        assert_eq!(renderer.phase(), SurfacePhase::NoSurface);
        assert_eq!(
            renderer.take_retained_ledger(),
            None,
            "no engine, so nothing to evict and nothing to republish"
        );

        renderer.trim_memory();
        assert!(renderer.memory_trimmed(), "one-way, and idempotent");
    }

    /// The ledger a shell publishes, without a surface: empty, handed out once
    /// by `take_retained_ledger` and not again until something changes — and a
    /// surface episode starting or ending is such a change, so a fresh or
    /// torn-down surface always publishes its empty ledger.
    #[test]
    fn the_retained_ledger_is_published_once_per_change_without_a_surface() {
        let mut renderer = SurfaceRenderer::new();
        assert_eq!(renderer.retained_ledger(), ResidentPages::default());

        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default()),
            "the first take always publishes"
        );
        assert_eq!(
            renderer.take_retained_ledger(),
            None,
            "nothing changed since"
        );

        renderer.adopt_surface_state(SurfaceState::NoSurface);
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default()),
            "an episode ending publishes the empty ledger again"
        );
        assert!(!renderer.take_retained_refusal());
        // Nothing to clear, and nothing to fail.
        renderer.clear_retained();
        assert_eq!(renderer.take_retained_ledger(), None);

        renderer.on_surface_destroyed();
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default()),
            "a surface destroy publishes the empty ledger, once"
        );
        assert_eq!(renderer.take_retained_ledger(), None);
    }

    /// The serial a shell names is committed only by a frame that rendered: a
    /// frame skipped for want of a surface leaves the ledger's serial where it
    /// was, an episode ending drops the in-flight one, and the empty ledger a
    /// destroy publishes still carries the last committed serial.
    #[test]
    fn only_a_rendered_frame_commits_its_scene_serial() {
        let mut renderer = SurfaceRenderer::new();
        let ctx = RenderContext::new();
        renderer.note_scene_serial(9);
        let outcome = renderer
            .encode(&ctx, &frust_scene::Scene::new(), peniko::Color::BLACK)
            .expect("no surface is not an error");
        assert_eq!(outcome, EncodeOutcome::Skipped);
        assert_eq!(renderer.pending_serial, None, "nothing was encoded");
        assert_eq!(renderer.take_retained_ledger().map(|l| l.frame), Some(0));

        // As if scene 4 had been committed and scene 5 was in flight.
        renderer.committed_serial = 4;
        renderer.pending_serial = Some((5, true));
        renderer.on_surface_destroyed();
        assert_eq!(renderer.pending_serial, None, "the in-flight scene is gone");
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages {
                pages: Vec::new(),
                frame: 4,
            }),
            "the empty ledger names the last committed scene"
        );
    }

    #[test]
    fn a_scene_records_a_retained_page_only_through_a_push_retained_bracket() {
        let rect = kurbo::Rect::new(0.0, 0.0, 4.0, 4.0);
        let mut scene = frust_scene::Scene::new();
        {
            let mut builder = frust_scene::SceneBuilder::new(&mut scene);
            builder.draw_retained(3, rect, 1.0, 1.0);
        }
        assert!(!scene_records_retained(&scene), "a draw records nothing");
        {
            let mut builder = frust_scene::SceneBuilder::new(&mut scene);
            builder.push_retained(3, rect, 1.0, 1.0);
            builder.pop_retained();
        }
        assert!(scene_records_retained(&scene));
    }

    /// A device-scale change clears the store and owes an EMPTY publish (even
    /// over an already-empty store); the same scale again changes nothing.
    #[test]
    fn a_device_scale_change_clears_and_republishes_the_empty_ledger() {
        let mut renderer = SurfaceRenderer::new();
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default())
        );

        assert!(renderer.note_device_scale(2.0), "the first scale noted");
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default()),
            "a scale change publishes the empty ledger"
        );

        assert!(!renderer.note_device_scale(2.0), "same scale: a no-op");
        assert_eq!(renderer.take_retained_ledger(), None, "and owes nothing");

        assert!(renderer.note_device_scale(3.0));
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default())
        );
        assert_eq!(renderer.take_retained_ledger(), None);

        // A surface episode ending is not a scale change: the scale survives
        // it, so a recreate at the same scale owes nothing beyond the
        // episode's own empty publish.
        renderer.on_surface_destroyed();
        assert_eq!(
            renderer.take_retained_ledger(),
            Some(ResidentPages::default())
        );
        assert!(!renderer.note_device_scale(3.0));
        assert_eq!(renderer.take_retained_ledger(), None);
    }

    /// What `retained_ledger` reports for a live engine, on a real device: the
    /// key a `PushRetained` body was recorded under, at the extent and scale
    /// its rectangle covered.
    #[test]
    #[ignore = "requires a GPU; run locally with `cargo test -p frust-render -- --ignored`"]
    fn the_retained_ledger_reports_what_the_engine_holds() {
        let _serialized = RENDER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        const SIZE: u32 = 64;
        const KEY: u64 = 41;
        let (device, queue, caps) = test_device();
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = frust_gpu::HeadlessTarget::new(&device, SIZE, SIZE, format);
        let mut engine = frust_engine::EngineRenderer::new(&device, &caps, format, None)
            .expect("failed to create the engine renderer");

        let mut scene = frust_scene::Scene::new();
        {
            let mut builder = frust_scene::SceneBuilder::new(&mut scene);
            builder.push_transform(Affine::translate((8.0, 8.0)) * Affine::scale(2.0));
            builder.push_retained(KEY, kurbo::Rect::new(0.0, 0.0, 16.0, 12.0), 0.5, 1.0);
            builder.fill_rect(
                kurbo::Rect::new(0.0, 0.0, 16.0, 12.0),
                peniko::Brush::Solid(peniko::color::palette::css::RED),
            );
            builder.pop_retained();
            builder.pop_transform();
        }
        assert!(resident_pages(&engine, 0).pages.is_empty());

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        engine
            .encode(
                &device,
                &queue,
                &mut encoder,
                &scene,
                frust_engine::EngineTarget {
                    view: target.view(),
                    format,
                    width: SIZE,
                    height: SIZE,
                    depth: None,
                    output: frust_engine::OutputAlpha::Premultiplied,
                },
                peniko::Color::BLACK,
                Affine::IDENTITY,
            )
            .expect("the engine refused a retained frame");
        queue.submit([encoder.finish()]);
        engine.end_frame(&queue);

        let resident = resident_pages(&engine, 7);
        assert_eq!(
            resident.pages,
            vec![ResidentPage {
                key: KEY,
                extent_px: (32, 24),
                scale: 2.0,
            }],
            "the body's page is reported at its rasterized extent and scale"
        );
        assert_eq!(resident.frame, 7, "stamped with the committed serial");
    }
}
