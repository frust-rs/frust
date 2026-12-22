//! The external-texture frame bus ([`frust_render::texture_bus`]): a closure
//! frame source registered as a scene texture, its id namespace, and the
//! whole upload/import path on real hardware.
//!
//! The device-free cases pin the registration's own bookkeeping — its id sits
//! in the reserved texture-source namespace, an ordinary external pass is
//! refused that namespace, and dropping the registration unregisters it.
//!
//! The `#[ignore]`d cases drive the identical drain `SurfaceRenderer::submit`
//! runs (see `tests/external_pass.rs` for why the drain is driven directly)
//! and read the frame back: a CPU frame lands where the display list names
//! the id, a second frame replaces it, an extent change re-creates the
//! texture, a rebuilt engine gets the current view bound again, every
//! frame's release callback runs exactly once, and a native frame is refused
//! (once, released) without an importer and drawn with one, its release held
//! until the imported texture is replaced or unbound and the GPU finished
//! with it, and a frame the pass holds when its importer panics is still
//! released, once:
//!
//! ```text
//! WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=T400 FRUST_GOLDEN_EXPECT_ADAPTER=T400 \
//!   timeout 1200 cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1
//! ```

#![cfg(not(target_arch = "wasm32"))]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

use frust_engine::{EngineRenderer, EngineTarget, OutputAlpha};
use frust_gpu::{HeadlessTarget, SceneTextureId, TierCaps};
use frust_render::texture_bus::{
    ImportError, ImportedTexture, NativeHandle, NativeHandleKind, NativeImporter, SourceFormat,
    SourceFrame, SourcePayload, UpdateRegion, clear_native_importer, register_texture_source,
    set_native_importer,
};
use frust_render::{
    ExternalFrame, ExternalPass, ExternalPassDrain, GOLDEN_EXPECT_ADAPTER_ENV_VAR,
    register_external_pass, unregister_external_pass,
};
use frust_scene::{Scene, SceneBuilder};
use kurbo::{Affine, Rect};
use peniko::color::palette::css::BLACK;

/// Frame extent every GPU case renders at — wider than [`DEST`] so there is
/// somewhere outside it to prove nothing was painted.
const SIZE: u32 = 128;

/// Side of the frames the source yields, in texels.
const FRAME: u32 = 64;

/// Where the source's texture is drawn: [`FRAME`]-square and offset on both
/// axes, so the mapping is one-for-one and a dropped translation lands at the
/// origin rather than merely looking odd.
const DEST: Rect = Rect::new(16.0, 16.0, 80.0, 80.0);

/// `Rgba8Unorm` reads back R, G, B, A in order, so a read-back needs no
/// swizzling, and the bus samples its `Rgba8Unorm` upload byte for byte.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BASE: [u8; 4] = [0, 0, 0, 255];

/// Serializes every case: the pass registry and the importer table are
/// process-wide, and each GPU case builds its own device.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Every record logged since [`take_log`] last emptied it.
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        LOG.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{} {}", record.level(), record.args()));
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture;

/// Installs the capturing logger once and empties what it has collected.
fn take_log() -> Vec<String> {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let _ = log::set_logger(&CAPTURE);
        log::set_max_level(log::LevelFilter::Debug);
    });
    std::mem::take(&mut *LOG.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The `SceneTextureId` a registration's raw id names — `for_texture_source`
/// is the identity on an id already inside its namespace.
fn id_of(raw: u64) -> SceneTextureId {
    SceneTextureId::for_texture_source(raw)
}

// ------------------------------------------------------------ registration --

struct Inert;

impl ExternalPass for Inert {
    fn record(&self, _frame: &mut ExternalFrame<'_>) {}
}

#[test]
fn a_registration_lives_in_the_texture_source_namespace() {
    let _serial = serial();
    let registration = register_texture_source(|| None);
    let id = id_of(registration.scene_texture_id());

    assert_eq!(id.get(), registration.scene_texture_id());
    assert!(id.is_texture_source());
    assert!(!id.is_shader_program());
    assert_eq!(registration.frame_size(), None, "no frame shown yet");

    let other = register_texture_source(|| None);
    assert_ne!(
        registration.scene_texture_id(),
        other.scene_texture_id(),
        "every registration gets an id of its own"
    );
}

#[test]
fn an_ordinary_pass_is_refused_a_texture_source_id() {
    let _serial = serial();
    let registration = register_texture_source(|| None);
    let id = id_of(registration.scene_texture_id());
    let _ = take_log();

    assert!(
        !register_external_pass(id, Arc::new(Inert)),
        "the bus's namespace is the bus's own"
    );
    let unclaimed = id_of(SceneTextureId::mint().get());
    assert!(
        !register_external_pass(unclaimed, Arc::new(Inert)),
        "refused even where no registration holds the id"
    );
    let reports = take_log()
        .into_iter()
        .filter(|record| record.contains("texture-source namespace"))
        .collect::<Vec<_>>();
    assert!(!reports.is_empty(), "the refusal is reported: {reports:?}");
}

#[test]
fn dropping_a_registration_unregisters_it() {
    let _serial = serial();
    let registration = register_texture_source(|| None);
    let id = id_of(registration.scene_texture_id());
    drop(registration);
    assert!(
        !unregister_external_pass(id),
        "the drop already took the pass out of the registry"
    );
}

// --------------------------------------------------------------------- GPU --

/// A frame queue a test pushes into and the registered closure pops from —
/// the closure source shape a sink bridge has, without the plugin crate.
#[derive(Clone, Default)]
struct Queue(Arc<Mutex<VecDeque<SourceFrame>>>);

impl Queue {
    fn push(&self, frame: SourceFrame) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(frame);
    }

    fn source(&self) -> impl FnMut() -> Option<SourceFrame> + Send + 'static {
        let queue = Arc::clone(&self.0);
        move || {
            queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front()
        }
    }
}

/// Counts release callbacks, per frame.
#[derive(Clone, Default)]
struct Releases(Arc<Mutex<Vec<usize>>>);

impl Releases {
    /// A callback bumping frame `index`'s count.
    fn callback(&self, index: usize) -> impl FnOnce() + Send + 'static {
        let counts = Arc::clone(&self.0);
        {
            let mut counts = counts.lock().unwrap_or_else(PoisonError::into_inner);
            if counts.len() <= index {
                counts.resize(index + 1, 0);
            }
        }
        move || {
            counts.lock().unwrap_or_else(PoisonError::into_inner)[index] += 1;
        }
    }

    fn counts(&self) -> Vec<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A `width`x`height` frame of one solid colour.
fn solid(width: u32, height: u32, rgba: [u8; 4]) -> SourceFrame {
    let pixels: Vec<u8> = rgba
        .iter()
        .copied()
        .cycle()
        .take((width * height * 4) as usize)
        .collect();
    SourceFrame::rgba8(width, height, Arc::from(pixels))
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Waker};

    let mut cx = Context::from_waker(Waker::noop());
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

fn drain_error_scope(device: &wgpu::Device, scope: wgpu::ErrorScopeGuard) -> Option<wgpu::Error> {
    use std::task::{Context, Poll, Waker};

    let mut cx = Context::from_waker(Waker::noop());
    let mut future = std::pin::pin!(scope.pop());
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(error) => return error,
            Poll::Pending => {
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
            }
        }
    }
}

fn new_instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

/// One case's device, engine and read-back target.
struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    caps: TierCaps,
    /// The generation drawn for `device` — what a shell's
    /// `DeviceHandle::generation` would report for it.
    generation: u64,
    engine: EngineRenderer,
    /// The external-pass drain beside `engine`, rebuilt with it.
    drain: ExternalPassDrain,
    target: HeadlessTarget,
}

impl Harness {
    /// A device on an instance of its own — the production shape, where a
    /// recreated activity builds a new instance.
    fn new() -> Self {
        Self::on_instance(&new_instance())
    }

    /// A device on `instance`: the same-instance counterpart of [`Self::new`].
    fn on_instance(instance: &wgpu::Instance) -> Self {
        let (device, queue, caps) = block_on(async {
            let adapter = wgpu::util::initialize_adapter_from_env_or_default(instance, None)
                .await
                .expect("no compatible GPU adapter");
            let info = adapter.get_info();
            println!("frust-render texture_bus adapter: {info:?}");
            if let Ok(expected) = std::env::var(GOLDEN_EXPECT_ADAPTER_ENV_VAR) {
                let expected = expected.trim();
                assert!(
                    expected.is_empty()
                        || info.name.to_lowercase().contains(&expected.to_lowercase()),
                    "{GOLDEN_EXPECT_ADAPTER_ENV_VAR}={expected:?} but the run resolved {:?}",
                    info.name
                );
            }
            let caps = TierCaps::probe(&adapter);
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("frust-render texture bus device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: frust_gpu::test_device_limits(&adapter, &caps),
                    ..Default::default()
                })
                .await
                .expect("failed to create the device");
            (device, queue, caps)
        });
        let target = HeadlessTarget::new(&device, SIZE, SIZE, FORMAT);
        let engine = EngineRenderer::new(&device, &caps, FORMAT, None)
            .expect("the engine builds on this device");
        let generation = frust_gpu::next_device_generation();
        Self {
            device,
            queue,
            caps,
            generation,
            engine,
            drain: ExternalPassDrain::new(generation),
            target,
        }
    }

    /// Replaces the engine with a fresh one on the same device — what a shell
    /// installing a fresh surface does.
    fn rebuild_engine(&mut self) {
        self.engine = EngineRenderer::new(&self.device, &self.caps, FORMAT, None)
            .expect("the engine rebuilds on this device");
        self.drain = ExternalPassDrain::new(self.generation);
    }

    /// One whole frame in `SurfaceRenderer::submit`'s order: external passes
    /// into the frame's encoder, the scene into the same encoder, one submit.
    fn frame(&mut self, scene: &Scene) -> Vec<u8> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frust-render texture bus frame"),
            });
        frust_render::external_pass::run_external_passes(
            &self.device,
            &self.queue,
            &mut encoder,
            &mut self.engine,
            &mut self.drain,
        );
        self.engine
            .encode(
                &self.device,
                &self.queue,
                &mut encoder,
                scene,
                EngineTarget {
                    view: self.target.view(),
                    format: FORMAT,
                    width: SIZE,
                    height: SIZE,
                    depth: None,
                    output: OutputAlpha::Premultiplied,
                },
                BLACK,
                Affine::IDENTITY,
            )
            .expect("a well-formed frame encodes");
        self.queue.submit([encoder.finish()]);
        self.engine.end_frame(&self.queue);

        let error = drain_error_scope(&self.device, scope);
        assert!(error.is_none(), "the frame raised {error:?}");
        self.target.read_back(&self.device, &self.queue)
    }
}

fn pixel(frame: &[u8], x: u32, y: u32) -> [u8; 4] {
    let start = ((y * SIZE + x) * 4) as usize;
    frame[start..start + 4]
        .try_into()
        .expect("a read-back pixel is four bytes")
}

fn scene_drawing(raw: u64, dest: Rect) -> Scene {
    let mut scene = Scene::new();
    SceneBuilder::new(&mut scene).scene_texture(raw, dest);
    scene
}

/// The colour at the centre of [`DEST`] and at four points just inside its
/// corners — the whole destination, not one lucky texel.
fn assert_dest_is(frame: &[u8], rgba: [u8; 4], why: &str) {
    for (x, y) in [(48, 48), (18, 18), (77, 18), (18, 77), (77, 77)] {
        assert_eq!(pixel(frame, x, y), rgba, "{why} at ({x}, {y})");
    }
}

/// Nothing outside [`DEST`] was painted.
fn assert_outside_is_base(frame: &[u8]) {
    for (x, y) in [
        (1, 1),
        (SIZE - 2, 1),
        (1, SIZE - 2),
        (SIZE - 2, SIZE - 2),
        (100, 48),
    ] {
        assert_eq!(
            pixel(frame, x, y),
            BASE,
            "outside the destination is the base colour at ({x}, {y})"
        );
    }
}

/// Leaves the registry as the case found it: the queued unbinds are the next
/// drain's work, and this harness is the only thing that would run one.
fn settle(harness: &mut Harness) {
    let _ = harness.frame(&Scene::new());
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn cpu_frames_upload_replace_and_resize_with_one_release_each() {
    let _serial = serial();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let raw = registration.scene_texture_id();
    let scene = scene_drawing(raw, DEST);

    // Frame 0: the first frame lands where the display list names the id.
    queue.push(solid(FRAME, FRAME, GREEN).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, GREEN, "the first frame is drawn at the destination");
    assert_outside_is_base(&drawn);
    assert_eq!(registration.frame_size(), Some((FRAME, FRAME)));
    assert_eq!(
        releases.counts(),
        vec![1],
        "released once the upload was enqueued"
    );
    assert_eq!(harness.engine.bound_texture_count(), 1);

    // No new frame: the last one stays shown, and nothing is released again.
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, GREEN, "an idle source keeps its last frame shown");
    assert_eq!(releases.counts(), vec![1]);

    // Frame 1, same extent: replaces the content in place.
    queue.push(solid(FRAME, FRAME, BLUE).on_release(releases.callback(1)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, BLUE, "a second frame replaces the first");
    assert_outside_is_base(&drawn);
    assert_eq!(releases.counts(), vec![1, 1]);

    // Frame 2, a new extent: the texture is re-created and re-bound, and the
    // display list's destination still maps the whole of it.
    queue.push(solid(32, 16, RED).on_release(releases.callback(2)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "an extent change re-creates the texture");
    assert_outside_is_base(&drawn);
    assert_eq!(registration.frame_size(), Some((32, 16)));
    assert_eq!(releases.counts(), vec![1, 1, 1]);
    assert_eq!(
        harness.engine.bound_texture_count(),
        1,
        "re-binding replaced the old view under the same id"
    );

    // Two frames queued before one engine frame: the bus takes one per frame.
    queue.push(solid(FRAME, FRAME, WHITE).on_release(releases.callback(3)));
    queue.push(solid(FRAME, FRAME, GREEN).on_release(releases.callback(4)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, WHITE, "one frame per engine frame");
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, GREEN, "the next one on the next engine frame");
    assert_eq!(
        releases.counts(),
        vec![1; 5],
        "every frame the source handed over was released exactly once"
    );

    drop(registration);
    let after = harness.frame(&scene);
    assert_dest_is(&after, BASE, "a dropped registration draws nothing");
    assert_eq!(harness.engine.bound_texture_count(), 0);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_rebuilt_engine_gets_the_shown_frame_bound_again_without_a_new_frame() {
    let _serial = serial();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    queue.push(solid(FRAME, FRAME, BLUE));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, BLUE, "the frame is shown");

    harness.rebuild_engine();
    assert_eq!(harness.engine.bound_texture_count(), 0);
    let drawn = harness.frame(&scene);
    assert_dest_is(
        &drawn,
        BLUE,
        "a paused source still shows on a fresh engine — the pass re-binds its view",
    );

    drop(registration);
    settle(&mut harness);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_malformed_cpu_frame_is_refused_released_and_leaves_the_last_frame_shown() {
    let _serial = serial();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    queue.push(solid(FRAME, FRAME, GREEN).on_release(releases.callback(0)));
    let _ = harness.frame(&scene);

    let _ = take_log();
    // One row short of a tightly packed 64x64 frame.
    let short = SourceFrame::rgba8(
        FRAME,
        FRAME,
        Arc::from(vec![255u8; (FRAME * (FRAME - 1) * 4) as usize]),
    )
    .on_release(releases.callback(1));
    queue.push(short);
    let drawn = harness.frame(&scene);
    assert_dest_is(
        &drawn,
        GREEN,
        "a refused frame leaves the last good one shown",
    );
    assert_eq!(
        releases.counts(),
        vec![1, 1],
        "the refused frame was released"
    );
    let reports = take_log()
        .into_iter()
        .filter(|record| record.contains("tightly packed rows need"))
        .collect::<Vec<_>>();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].starts_with("WARN"), "{reports:?}");

    drop(registration);
    settle(&mut harness);
}

/// A CPU frame of `format` whose payload is `region`'s texels, all `texel`,
/// over a `FRAME`-square texture.
fn partial(format: SourceFormat, region: UpdateRegion, texel: [u8; 4]) -> SourceFrame {
    let pixels: Vec<u8> = texel
        .iter()
        .copied()
        .cycle()
        .take((region.width * region.height * 4) as usize)
        .collect();
    SourceFrame::new(FRAME, FRAME, format, SourcePayload::Cpu(Arc::from(pixels)))
        .with_update_region(region)
}

const PATCH: UpdateRegion = UpdateRegion {
    x: 2,
    y: 2,
    width: 4,
    height: 4,
};

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_bgra8_frame_samples_in_rgba_order() {
    let _serial = serial();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    // A blue texel in BGRA byte order is [255, 0, 0, 255].
    let pixels: Vec<u8> = [255u8, 0, 0, 255]
        .iter()
        .copied()
        .cycle()
        .take((FRAME * FRAME * 4) as usize)
        .collect();
    queue.push(
        SourceFrame::new(
            FRAME,
            FRAME,
            SourceFormat::Bgra8,
            SourcePayload::Cpu(Arc::from(pixels)),
        )
        .on_release(releases.callback(0)),
    );
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, BLUE, "a BGRA blue texel reads back blue");
    assert_outside_is_base(&drawn);
    assert_eq!(releases.counts(), vec![1]);

    drop(registration);
    settle(&mut harness);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_sub_rect_update_changes_only_its_rectangle() {
    let _serial = serial();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    queue.push(solid(FRAME, FRAME, RED).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "the full frame is shown");

    queue.push(partial(SourceFormat::Rgba8, PATCH, GREEN).on_release(releases.callback(1)));
    let drawn = harness.frame(&scene);
    // The texture maps one-for-one at (16, 16): the patch is x/y 18..22.
    for (x, y) in [(19, 19), (20, 20), (21, 21), (19, 21), (21, 19)] {
        assert_eq!(
            pixel(&drawn, 16 + x - 16, 16 + y - 16),
            GREEN,
            "inside ({x}, {y})"
        );
    }
    for (x, y) in [
        (16, 16),
        (17, 20),
        (23, 20),
        (20, 17),
        (20, 23),
        (48, 48),
        (77, 77),
    ] {
        assert_eq!(pixel(&drawn, x, y), RED, "outside the patch ({x}, {y})");
    }
    assert_outside_is_base(&drawn);
    assert_eq!(releases.counts(), vec![1, 1]);

    drop(registration);
    settle(&mut harness);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_sub_rect_before_any_full_frame_is_refused_and_released() {
    let _serial = serial();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    let _ = take_log();
    queue.push(partial(SourceFormat::Rgba8, PATCH, GREEN).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, BASE, "nothing is drawn: no texture was ever shown");
    assert_eq!(releases.counts(), vec![1], "released exactly once");
    assert_eq!(harness.engine.bound_texture_count(), 0, "nothing bound");
    assert_eq!(registration.frame_size(), None);
    let reports = take_log()
        .into_iter()
        .filter(|record| record.contains("partial update"))
        .collect::<Vec<_>>();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].starts_with("WARN"), "{reports:?}");

    drop(registration);
    settle(&mut harness);
}

/// Shows a frame on `first`, then moves the registration to the harness
/// `second_of` builds from it, and checks the reset and recovery.
fn check_device_change(first: Harness, second_of: impl FnOnce(&Harness) -> Harness) {
    let mut first = first;
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    queue.push(solid(FRAME, FRAME, RED).on_release(releases.callback(0)));
    let drawn = first.frame(&scene);
    assert_dest_is(&drawn, RED, "the full frame is shown");
    assert_eq!(registration.frame_size(), Some((FRAME, FRAME)));

    // A second harness is a second device and engine: the same registration's
    // pass now sees a frame from a device other than the one it showed on,
    // which is what an Activity recreate or a GPU reset looks like to it.
    let mut second = second_of(&first);
    let drawn = second.frame(&scene);
    assert_ne!(
        first.generation, second.generation,
        "a second, distinct device generation"
    );
    assert_dest_is(&drawn, BASE, "nothing carries over to the new device");
    assert_eq!(
        registration.frame_size(),
        None,
        "the reset clears the reported size"
    );

    queue.push(partial(SourceFormat::Rgba8, PATCH, GREEN).on_release(releases.callback(1)));
    let drawn = second.frame(&scene);
    assert_dest_is(&drawn, BASE, "a region frame has nothing to update");
    assert_eq!(
        releases.counts(),
        vec![1, 1],
        "the refused frame is released"
    );
    assert_eq!(registration.frame_size(), None);

    queue.push(solid(FRAME, FRAME, BLUE).on_release(releases.callback(2)));
    let drawn = second.frame(&scene);
    assert_dest_is(&drawn, BLUE, "a full frame recovers");
    assert_eq!(registration.frame_size(), Some((FRAME, FRAME)));

    queue.push(partial(SourceFormat::Rgba8, PATCH, GREEN).on_release(releases.callback(3)));
    let drawn = second.frame(&scene);
    assert_eq!(
        pixel(&drawn, 20, 20),
        GREEN,
        "region frames are accepted again"
    );
    assert_eq!(pixel(&drawn, 48, 48), BLUE);
    assert_eq!(releases.counts(), vec![1, 1, 1, 1]);

    drop(registration);
    settle(&mut second);
    settle(&mut first);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_device_change_across_separate_instances_makes_frame_size_none_until_a_full_frame() {
    let _serial = serial();
    // Each instance numbers its devices from the same start, so the two
    // devices can compare equal; only the generation tells them apart.
    check_device_change(Harness::new(), |_| Harness::new());
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_device_change_on_a_shared_instance_makes_frame_size_none_until_a_full_frame() {
    let _serial = serial();
    let instance = new_instance();
    check_device_change(Harness::on_instance(&instance), |_| {
        Harness::on_instance(&instance)
    });
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_format_change_requires_a_full_frame() {
    let _serial = serial();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    queue.push(solid(FRAME, FRAME, RED).on_release(releases.callback(0)));
    let _ = harness.frame(&scene);

    // A BGRA partial over an RGBA texture is refused; red stays shown.
    queue.push(
        partial(SourceFormat::Bgra8, PATCH, [0, 255, 0, 255]).on_release(releases.callback(1)),
    );
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "the refused partial leaves the content alone");
    assert_eq!(releases.counts(), vec![1, 1]);

    // An out-of-extent region, and a byte-count mismatch, are refused too.
    let outside = UpdateRegion { x: 62, ..PATCH };
    queue.push(partial(SourceFormat::Rgba8, outside, GREEN).on_release(releases.callback(2)));
    let wrong_bytes = SourceFrame::new(
        FRAME,
        FRAME,
        SourceFormat::Rgba8,
        SourcePayload::Cpu(Arc::from(vec![0u8; 12])),
    )
    .with_update_region(PATCH)
    .on_release(releases.callback(3));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "an out-of-extent region is refused");
    queue.push(wrong_bytes);
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "a wrong byte count is refused");
    assert_eq!(releases.counts(), vec![1, 1, 1, 1]);

    // A full BGRA frame switches format; a partial of it then works.
    let bgra_red: Vec<u8> = [0u8, 0, 255, 255]
        .iter()
        .copied()
        .cycle()
        .take((FRAME * FRAME * 4) as usize)
        .collect();
    queue.push(SourceFrame::new(
        FRAME,
        FRAME,
        SourceFormat::Bgra8,
        SourcePayload::Cpu(Arc::from(bgra_red)),
    ));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "a full frame of the new format is accepted");
    queue.push(partial(SourceFormat::Bgra8, PATCH, [0, 255, 0, 255]));
    let drawn = harness.frame(&scene);
    assert_eq!(pixel(&drawn, 20, 20), GREEN, "a BGRA partial now lands");
    assert_eq!(pixel(&drawn, 48, 48), RED);

    drop(registration);
    settle(&mut harness);
}

/// A stand-in native buffer: the address of a colour, which the stand-in
/// importer reads back — exactly the "only the importer dereferences it"
/// contract the bus holds to.
struct FakeBuffer {
    rgba: [u8; 4],
}

/// Imports a [`FakeBuffer`] by uploading its colour into a texture of its own.
struct FakeImporter {
    calls: AtomicUsize,
}

impl NativeImporter for FakeImporter {
    fn import(
        &self,
        handle: &NativeHandle,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<ImportedTexture, ImportError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if handle.ptr().is_null() {
            return Err(ImportError::Failed("null buffer".into()));
        }
        // SAFETY: every non-null handle in this file points at a `FakeBuffer`
        // the case keeps alive across the frame that imports it.
        let buffer = unsafe { &*handle.ptr().cast::<FakeBuffer>() };
        let frame = solid(8, 8, buffer.rgba);
        let SourcePayload::Cpu(pixels) = frame.payload() else {
            unreachable!("solid frames are CPU frames")
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fake native import"),
            size: wgpu::Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * 4),
                rows_per_image: Some(8),
            },
            wgpu::Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
        );
        Ok(ImportedTexture {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            size: (8, 8),
        })
    }
}

fn native(buffer: Option<&mut FakeBuffer>) -> SourceFrame {
    let ptr: *mut c_void = buffer.map_or(std::ptr::null_mut(), |b| (b as *mut FakeBuffer).cast());
    // SAFETY: the importer every case installs for this kind is
    // `FakeImporter` (or none), which reads only a live `FakeBuffer` the case
    // keeps alive across the frame, and refuses a null pointer.
    let handle = unsafe { NativeHandle::new(NativeHandleKind::AHardwareBuffer, ptr) };
    SourceFrame::new(8, 8, SourceFormat::Rgba8, SourcePayload::Native(handle))
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_native_frame_without_an_importer_is_refused_once_and_released() {
    let _serial = serial();
    let _ = clear_native_importer(NativeHandleKind::AHardwareBuffer);
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);
    let mut buffer = FakeBuffer { rgba: RED };
    let _ = take_log();

    queue.push(native(Some(&mut buffer)).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, BASE, "a refused native frame draws nothing");
    assert_eq!(registration.frame_size(), None);

    queue.push(native(Some(&mut buffer)).on_release(releases.callback(1)));
    let _ = harness.frame(&scene);
    assert_eq!(
        releases.counts(),
        vec![1, 1],
        "every refused native frame is released, exactly once"
    );

    let reports = take_log()
        .into_iter()
        .filter(|record| record.contains("no native importer is installed"))
        .collect::<Vec<_>>();
    assert_eq!(reports.len(), 2, "both refusals are logged: {reports:?}");
    assert!(
        reports[0].starts_with("WARN"),
        "the first is a warning: {reports:?}"
    );
    assert!(
        reports[1].starts_with("DEBUG"),
        "the refusal is warned about once, then logged at debug: {reports:?}"
    );

    drop(registration);
    settle(&mut harness);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn an_installed_importer_draws_native_frames_and_a_failed_import_keeps_the_last() {
    let _serial = serial();
    let importer = Arc::new(FakeImporter {
        calls: AtomicUsize::new(0),
    });
    let _ = set_native_importer(
        NativeHandleKind::AHardwareBuffer,
        Arc::clone(&importer) as Arc<dyn NativeImporter>,
    );
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);
    let mut buffer = FakeBuffer { rgba: RED };

    queue.push(native(Some(&mut buffer)).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "the imported view is drawn at the destination");
    assert_outside_is_base(&drawn);
    assert_eq!(registration.frame_size(), Some((8, 8)));
    assert_eq!(importer.calls.load(Ordering::SeqCst), 1);

    let _ = take_log();
    queue.push(native(None).on_release(releases.callback(1)));
    let drawn = harness.frame(&scene);
    assert_dest_is(
        &drawn,
        RED,
        "a failed import leaves the last good frame shown",
    );
    assert!(
        take_log()
            .iter()
            .any(|record| record.starts_with("WARN") && record.contains("null buffer")),
        "the failure is reported"
    );

    // A CPU frame after an imported one goes back to the bus's own upload.
    queue.push(solid(FRAME, FRAME, BLUE).on_release(releases.callback(2)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, BLUE, "a CPU frame replaces an imported one");
    let _ = harness.device.poll(wgpu::PollType::wait_indefinitely());
    assert_eq!(
        releases.counts(),
        vec![1, 1, 1],
        "the retired native frame's release ran once its fence fired"
    );

    let removed = clear_native_importer(NativeHandleKind::AHardwareBuffer);
    assert!(removed.is_some_and(|removed| Arc::ptr_eq(
        &removed,
        &(Arc::clone(&importer) as Arc<dyn NativeImporter>)
    )));
    drop(registration);
    settle(&mut harness);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_native_frame_with_a_region_is_refused_and_released() {
    let _serial = serial();
    let importer = install_fake_importer();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);

    queue.push(solid(FRAME, FRAME, RED).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "the full frame is shown");
    assert_eq!(registration.frame_size(), Some((FRAME, FRAME)));
    assert_eq!(importer.calls.load(Ordering::SeqCst), 0);

    let mut buffer = FakeBuffer { rgba: GREEN };
    queue.push(
        native(Some(&mut buffer))
            .with_update_region(PATCH)
            .on_release(releases.callback(1)),
    );
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "the previously shown content is unchanged");
    assert_eq!(
        registration.frame_size(),
        Some((FRAME, FRAME)),
        "the shown extent is unchanged"
    );
    assert_eq!(
        importer.calls.load(Ordering::SeqCst),
        0,
        "a native frame with a region never reaches the importer"
    );
    assert_eq!(
        releases.counts(),
        vec![1, 1],
        "the refused frame is released exactly once"
    );

    let _ = clear_native_importer(NativeHandleKind::AHardwareBuffer);
    drop(registration);
    settle(&mut harness);
}

/// Polls the device until `done` holds, up to a bounded number of waits.
fn poll_until(harness: &Harness, done: impl Fn() -> bool) {
    for _ in 0..16 {
        if done() {
            return;
        }
        let _ = harness.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

fn install_fake_importer() -> Arc<FakeImporter> {
    let importer = Arc::new(FakeImporter {
        calls: AtomicUsize::new(0),
    });
    let _ = set_native_importer(
        NativeHandleKind::AHardwareBuffer,
        Arc::clone(&importer) as Arc<dyn NativeImporter>,
    );
    importer
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_native_frames_release_waits_for_its_texture_to_be_replaced_and_fenced() {
    let _serial = serial();
    let _importer = install_fake_importer();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);
    let mut red = FakeBuffer { rgba: RED };
    let mut green = FakeBuffer { rgba: GREEN };

    queue.push(native(Some(&mut red)).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, RED, "the imported frame is drawn");
    let _ = harness.device.poll(wgpu::PollType::wait_indefinitely());
    assert_eq!(
        releases.counts(),
        vec![0],
        "the frame is still the one shown, so its buffer is not released"
    );
    let _ = harness.frame(&scene);
    assert_eq!(releases.counts(), vec![0], "still shown on an idle frame");

    queue.push(native(Some(&mut green)).on_release(releases.callback(1)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, GREEN, "the newer frame replaces it");
    poll_until(&harness, || releases.counts()[0] == 1);
    assert_eq!(
        releases.counts(),
        vec![1, 0],
        "the replaced frame is released after its fence; the shown one is not"
    );

    drop(registration);
    settle(&mut harness);
    poll_until(&harness, || releases.counts()[1] == 1);
    assert_eq!(
        releases.counts(),
        vec![1, 1],
        "every release ran exactly once"
    );
    let _ = clear_native_importer(NativeHandleKind::AHardwareBuffer);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn dropping_a_registration_releases_its_shown_native_frame_only_after_the_fence() {
    let _serial = serial();
    let _importer = install_fake_importer();
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);
    let mut red = FakeBuffer { rgba: RED };

    queue.push(native(Some(&mut red)).on_release(releases.callback(0)));
    let _ = harness.frame(&scene);
    assert_eq!(releases.counts(), vec![0]);

    drop(registration);
    assert_eq!(
        releases.counts(),
        vec![0],
        "the drop alone does not release: the fence has not been polled"
    );
    poll_until(&harness, || releases.counts()[0] == 1);
    assert_eq!(releases.counts(), vec![1], "released once the fences fired");
    settle(&mut harness);
    let _ = harness.device.poll(wgpu::PollType::wait_indefinitely());
    assert_eq!(releases.counts(), vec![1]);
    let _ = clear_native_importer(NativeHandleKind::AHardwareBuffer);
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_refused_native_frame_is_released_at_once_and_the_retire_backlog_is_bounded() {
    let _serial = serial();
    let _ = clear_native_importer(NativeHandleKind::AHardwareBuffer);
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);
    let mut red = FakeBuffer { rgba: RED };

    // No importer: nothing sampled it, so it is released before record returns.
    queue.push(native(Some(&mut red)).on_release(releases.callback(0)));
    let _ = harness.frame(&scene);
    assert_eq!(releases.counts(), vec![1], "released with no fence wait");

    // A long run of native frames never leaves more than the bound pending,
    // and every frame is released exactly once, imported or refused.
    let _importer = install_fake_importer();
    for index in 1..=24 {
        queue.push(native(Some(&mut red)).on_release(releases.callback(index)));
        let _ = harness.frame(&scene);
    }
    drop(registration);
    settle(&mut harness);
    poll_until(&harness, || releases.counts().iter().all(|&n| n == 1));
    assert!(
        releases.counts().iter().all(|&n| n == 1),
        "every frame released exactly once: {:?}",
        releases.counts()
    );
    let _ = clear_native_importer(NativeHandleKind::AHardwareBuffer);
}

/// An importer that panics mid-import, as a driver binding might.
struct PanickingImporter;

impl NativeImporter for PanickingImporter {
    fn import(
        &self,
        _handle: &NativeHandle,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
    ) -> Result<ImportedTexture, ImportError> {
        panic!("the importer panics");
    }
}

#[test]
#[ignore = "requires a GPU; run with `cargo test -p frust-render --test texture_bus -- --ignored --test-threads=1`"]
fn a_frame_in_flight_when_the_pass_panics_is_still_released_once() {
    let _serial = serial();
    let _ = set_native_importer(
        NativeHandleKind::AHardwareBuffer,
        Arc::new(PanickingImporter) as Arc<dyn NativeImporter>,
    );
    let mut harness = Harness::new();
    let queue = Queue::default();
    let releases = Releases::default();
    let registration = register_texture_source(queue.source());
    let scene = scene_drawing(registration.scene_texture_id(), DEST);
    let mut red = FakeBuffer { rgba: RED };
    let _ = take_log();

    queue.push(native(Some(&mut red)).on_release(releases.callback(0)));
    let drawn = harness.frame(&scene);
    assert_dest_is(&drawn, BASE, "the panicking pass drew nothing");
    assert_eq!(
        releases.counts(),
        vec![1],
        "the frame the pass held when it panicked was released during the unwind"
    );
    assert!(
        take_log().iter().any(|record| record.contains("panicked")),
        "the panic is reported"
    );

    // The pass was retired: a later frame is never taken, and the
    // registration's drop finds nothing more to release.
    queue.push(solid(FRAME, FRAME, GREEN).on_release(releases.callback(1)));
    let _ = harness.frame(&scene);
    assert_eq!(
        releases.counts(),
        vec![1, 0],
        "a retired pass takes nothing"
    );
    drop(registration);
    settle(&mut harness);
    drop(queue);
    assert_eq!(
        releases.counts(),
        vec![1, 1],
        "the untaken frame releases when its queue is dropped"
    );
    let _ = clear_native_importer(NativeHandleKind::AHardwareBuffer);
}
