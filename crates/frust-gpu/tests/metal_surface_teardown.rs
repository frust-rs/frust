//! Probe: does a `CAMetalLayer`'s drawable pool outlive the `wgpu` surface
//! created on it? Each round creates a layer and a surface, configures it at
//! 1125x2436 `Bgra8Unorm`, acquires, clears and presents a few frames, tears
//! both down and reads the process `phys_footprint` with `/usr/bin/footprint`.
//! Every variant runs in its own child process (footprint is cumulative within
//! a process), so one variant's leftovers are never counted against the next.
//!
//! Needs a real Metal adapter, so it is `#[ignore]`d:
//!
//! ```text
//! cargo test -p frust-gpu --test metal_surface_teardown -- --ignored --nocapture
//! ```
//!
//! Environment knobs (all optional):
//! - `METAL_TEARDOWN_VARIANTS=baseline,f_reuse_all` runs only the named variants.
//! - `METAL_TEARDOWN_ROUNDS=8` rounds per variant; `METAL_TEARDOWN_FRAMES=4` frames per round.
//! - `METAL_TEARDOWN_CATEGORIES=1` prints the footprint categories that grew.
//! - `METAL_TEARDOWN_HEAP=1` prints `heap` class counts for layers, drawables,
//!   IOSurfaces and textures after the last round.
//! - `METAL_TEARDOWN_PAUSE_SECS=N` prints the child pid and sleeps N seconds after
//!   the last round, so `heap`, `vmmap --summary` and `leaks` can inspect it.
#![cfg(target_os = "macos")]

use std::ffi::c_void;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

use frust_gpu::SurfaceAlphaRequest;
use frust_gpu::surface::{ConfiguredSurface, resolve_alpha_mode, select_surface_format};
use objc2::encode::{Encode, Encoding};
use objc2::rc::{Retained, Weak, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, class, msg_send};

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

/// Child-process selector: the variant a spawned child runs.
const VARIANT_ENV: &str = "METAL_TEARDOWN_VARIANT";
/// Prefix of every line the parent forwards from a child.
const TAG: &str = "[metal-teardown]";
const WIDTH: u32 = 1125;
const HEIGHT: u32 = 2436;

/// Every variant, in run order, each changing one step of the baseline round:
/// `a_*` to `g_*` tweak the teardown or reuse the layer/surface; `h_*` to `k_*`
/// flush or commit a `CATransaction` at different points, `n_*` right after the
/// layer's `init`; `o_*`/`p_*` wrap only `init` / `init` + surface + configure
/// in an explicit transaction and never flush after it, so a later step that
/// enrols the layer shows; `l_*`/`m_*` stop before configure / before frames
/// (read their `heap` layer count, there are no drawables to weigh); `frust_*`
/// goes through `frust_gpu`'s own creation and configure path, `*_flush`
/// flushing right after its configure.
const VARIANTS: &[&str] = &[
    "baseline",
    "a_configure_1x1",
    "b_nil_device",
    "c_shrink_layer",
    "d_drain_then_drop",
    "e_max_drawables_2",
    "f_reuse_all",
    "g_reuse_layer",
    "h_ca_flush",
    "i_ca_transaction",
    "j_flush_after_configure",
    "k_flush_after_frames",
    "l_unconfigured",
    "m_configure_no_frames",
    "n_flush_after_init",
    "o_init_in_transaction",
    "p_configure_in_transaction",
    "frust_wrappers",
    "frust_wrappers_flush",
];

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

// SAFETY: matches CoreGraphics' `CGSize` layout and type encoding on 64-bit.
unsafe impl Encode for CGSize {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

/// Regression: a layer whose surface was configured through frust's wrappers on
/// a thread with no run loop must be freed once the surface is dropped and the
/// layer released. Without the transaction commit in `ConfiguredSurface`, the
/// thread's implicit `CATransaction` keeps every such layer alive.
#[test]
fn configured_surface_layer_is_freed_on_run_loop_less_thread() {
    let Some(gpu) = Gpu::try_new() else {
        eprintln!("no Metal adapter available; skipping");
        return;
    };
    let alive = std::thread::spawn(move || {
        let mut weak_layers = Vec::new();
        for _ in 0..4 {
            autoreleasepool(|_| {
                // A shell's layer is created by its view on another thread; commit
                // the transaction its own `init` opens so only frust's configure is
                // under test.
                ca_transaction("begin");
                let layer = new_layer();
                ca_transaction("commit");
                weak_layers.push(Weak::from_retained(&layer));
                // SAFETY: `layer` is a live CAMetalLayer, dropped after the surface.
                let surface = unsafe {
                    frust_gpu::lifecycle::create_metal_surface(&gpu.instance, layer_ptr(&layer))
                }
                .expect("frust create_metal_surface");
                let caps = surface.get_capabilities(&gpu.adapter);
                let format = select_surface_format(&caps).expect("surface format");
                let alpha = resolve_alpha_mode(SurfaceAlphaRequest::TranslucentPreferred, &caps);
                let configured = ConfiguredSurface::configure(
                    surface,
                    &gpu.device,
                    format,
                    alpha,
                    (WIDTH, HEIGHT),
                    wgpu::PresentMode::AutoVsync,
                );
                render_frames(&gpu, configured.surface(), 3);
                drop(configured);
                drop(layer);
            });
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("device poll");
        }
        weak_layers.iter().filter(|w| w.load().is_some()).count()
    })
    .join()
    .expect("render thread");
    assert_eq!(
        alive, 0,
        "CAMetalLayers still alive after their surface was dropped"
    );
}

#[test]
#[ignore = "needs a real Metal adapter; run: cargo test -p frust-gpu --test metal_surface_teardown -- --ignored --nocapture"]
fn metal_surface_teardown_probe() {
    if std::env::var_os(VARIANT_ENV).is_some() {
        return; // A child process: only `metal_surface_teardown_variant` works.
    }
    let selected: Vec<String> = match std::env::var("METAL_TEARDOWN_VARIANTS") {
        Ok(list) => list.split(',').map(|v| v.trim().to_owned()).collect(),
        Err(_) => VARIANTS.iter().map(|v| (*v).to_owned()).collect(),
    };
    let exe = std::env::current_exe().expect("test binary path");
    for variant in &selected {
        assert!(
            VARIANTS.contains(&variant.as_str()),
            "unknown variant {variant}"
        );
        let mut child = Command::new(&exe)
            .args([
                "metal_surface_teardown_variant",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(VARIANT_ENV, variant)
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn variant child");
        let stdout = child.stdout.take().expect("child stdout");
        for line in BufReader::new(stdout).lines() {
            let line = line.expect("child output");
            // libtest's own "test ... " prefix can share a line with ours.
            if let Some(at) = line.find(TAG) {
                println!("{}", &line[at..]);
            }
        }
        let status = child.wait().expect("wait for variant child");
        assert!(status.success(), "variant {variant} failed: {status}");
    }
}

#[test]
#[ignore = "child of metal_surface_teardown_probe; run that one instead"]
fn metal_surface_teardown_variant() {
    let Ok(variant) = std::env::var(VARIANT_ENV) else {
        return; // Only meaningful inside a child the probe spawned.
    };
    let rounds = env_usize("METAL_TEARDOWN_ROUNDS", 8);
    let frames = env_usize("METAL_TEARDOWN_FRAMES", 4);
    let gpu = Gpu::new();
    let pid = std::process::id();
    println!(
        "{TAG} {variant}: pid {pid}, main thread {}, adapter {:?}, {rounds} rounds x {frames} frames",
        MainThreadMarker::new().is_some(),
        gpu.adapter.get_info().name
    );
    let start = footprint(pid);
    println!("{TAG} {variant}: start {:.1} MB", mb(start.total));
    let mut previous = start.total;
    let mut after_first = start.total;
    let mut kept: Option<Kept> = None;
    for round in 1..=rounds {
        autoreleasepool(|_| run_round(&gpu, &variant, frames, &mut kept));
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("device poll");
        std::thread::sleep(Duration::from_millis(50));
        let now = footprint(pid).total;
        println!(
            "{TAG} {variant}: round {round}: {:.1} MB ({:+.1} MB)",
            mb(now),
            mb(now) - mb(previous)
        );
        previous = now;
        if round == 1 {
            after_first = now;
        }
    }
    let end = footprint(pid);
    // Round 1 also pays one-time device warm-up, so the steady rate starts after it.
    println!(
        "{TAG} {variant}: growth {:+.1} MB over {rounds} rounds; rounds 2-{rounds}: {:+.1} MB/round",
        mb(end.total) - mb(start.total),
        (mb(end.total) - mb(after_first)) / rounds.saturating_sub(1).max(1) as f64
    );
    if std::env::var_os("METAL_TEARDOWN_CATEGORIES").is_some() {
        print_category_growth(&variant, &start, &end);
    }
    if std::env::var_os("METAL_TEARDOWN_HEAP").is_some() {
        print_heap_counts(&variant, pid);
    }
    if let Some(secs) = std::env::var("METAL_TEARDOWN_PAUSE_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        println!("{TAG} {variant}: pausing {secs}s, inspect pid {pid}");
        std::thread::sleep(Duration::from_secs(secs));
    }
    drop(kept);
}

/// State a reuse variant keeps across rounds.
struct Kept {
    layer: Retained<AnyObject>,
    surface: Option<wgpu::Surface<'static>>,
}

struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    fn new() -> Self {
        Self::try_new().expect("no compatible GPU adapter")
    }

    /// `None` when no adapter is available.
    fn try_new() -> Option<Self> {
        pollster::block_on(async {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            let adapter = wgpu::util::initialize_adapter_from_env_or_default(&instance, None)
                .await
                .ok()?;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .ok()?;
            Some(Self {
                instance,
                adapter,
                device,
                queue,
            })
        })
    }
}

fn run_round(gpu: &Gpu, variant: &str, frames: usize, kept: &mut Option<Kept>) {
    match variant {
        "f_reuse_all" => {
            let kept = kept.get_or_insert_with(|| {
                let layer = new_layer();
                let surface = create_surface(gpu, &layer);
                configure(gpu, &surface, WIDTH, HEIGHT, 2);
                Kept {
                    layer,
                    surface: Some(surface),
                }
            });
            let surface = kept.surface.as_ref().expect("kept surface");
            render_frames(gpu, surface, frames);
        }
        "g_reuse_layer" => {
            let kept = kept.get_or_insert_with(|| Kept {
                layer: new_layer(),
                surface: None,
            });
            let surface = create_surface(gpu, &kept.layer);
            configure(gpu, &surface, WIDTH, HEIGHT, 2);
            render_frames(gpu, &surface, frames);
            drop(surface);
        }
        "frust_wrappers" | "frust_wrappers_flush" => {
            // A shell's layer comes from its view on another thread; commit the
            // transaction its own `init` opens so only frust's configure shows.
            ca_transaction("begin");
            let layer = new_layer();
            ca_transaction("commit");
            // SAFETY: `layer` is a live CAMetalLayer that outlives the surface,
            // which is dropped below before the layer is released.
            let surface = unsafe {
                frust_gpu::lifecycle::create_metal_surface(&gpu.instance, layer_ptr(&layer))
            }
            .expect("frust create_metal_surface");
            let caps = surface.get_capabilities(&gpu.adapter);
            let format = select_surface_format(&caps).expect("surface format");
            let alpha = resolve_alpha_mode(SurfaceAlphaRequest::TranslucentPreferred, &caps);
            let configured = ConfiguredSurface::configure(
                surface,
                &gpu.device,
                format,
                alpha,
                (WIDTH, HEIGHT),
                wgpu::PresentMode::AutoVsync,
            );
            if variant == "frust_wrappers_flush" {
                ca_transaction("flush");
            }
            render_frames(gpu, configured.surface(), frames);
            drop(configured);
            drop(layer);
        }
        "i_ca_transaction" => {
            ca_transaction("begin");
            one_layer_round(gpu, variant, frames);
            ca_transaction("commit");
        }
        _ => one_layer_round(gpu, variant, frames),
    }
}

/// The baseline round plus the one-call tweaks of variants a-e and h.
fn one_layer_round(gpu: &Gpu, variant: &str, frames: usize) {
    let explicit = matches!(
        variant,
        "o_init_in_transaction" | "p_configure_in_transaction"
    );
    if explicit {
        ca_transaction("begin");
    }
    let layer = new_layer();
    if variant == "n_flush_after_init" {
        ca_transaction("flush");
    }
    if variant == "o_init_in_transaction" {
        ca_transaction("commit");
    }
    let surface = create_surface(gpu, &layer);
    if variant == "l_unconfigured" {
        return;
    }
    let latency = if variant == "e_max_drawables_2" { 1 } else { 2 };
    configure(gpu, &surface, WIDTH, HEIGHT, latency);
    if variant == "p_configure_in_transaction" {
        ca_transaction("commit");
    }
    if variant == "m_configure_no_frames" {
        return;
    }
    if variant == "e_max_drawables_2" {
        // SAFETY: plain property read on a live CAMetalLayer.
        let count: usize = unsafe { msg_send![&*layer, maximumDrawableCount] };
        assert_eq!(count, 2, "maximumDrawableCount after configure");
    }
    if variant == "j_flush_after_configure" {
        ca_transaction("flush");
    }
    render_frames(gpu, &surface, frames);
    if variant == "k_flush_after_frames" {
        ca_transaction("flush");
    }
    match variant {
        "a_configure_1x1" => configure(gpu, &surface, 1, 1, 2),
        "d_drain_then_drop" => {
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("device poll");
            std::thread::sleep(Duration::from_millis(100));
        }
        _ => {}
    }
    drop(surface);
    match variant {
        // SAFETY: `setDevice:` takes a nullable `id<MTLDevice>`; the surface
        // using the layer is already dropped.
        "b_nil_device" => unsafe {
            let _: () = msg_send![&*layer, setDevice: None::<&AnyObject>];
        },
        // SAFETY: plain property writes on a live CAMetalLayer.
        "c_shrink_layer" => unsafe {
            let _: () = msg_send![&*layer, removeAllAnimations];
            let one = CGSize {
                width: 1.0,
                height: 1.0,
            };
            let _: () = msg_send![&*layer, setDrawableSize: one];
        },
        _ => {}
    }
    drop(layer);
    if variant == "h_ca_flush" {
        ca_transaction("flush");
    }
}

fn new_layer() -> Retained<AnyObject> {
    // SAFETY: `+[CAMetalLayer new]` returns a +1 retained, initialised layer.
    unsafe { msg_send![class!(CAMetalLayer), new] }
}

fn layer_ptr(layer: &Retained<AnyObject>) -> *mut c_void {
    Retained::as_ptr(layer) as *mut c_void
}

fn create_surface(gpu: &Gpu, layer: &Retained<AnyObject>) -> wgpu::Surface<'static> {
    let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer_ptr(layer));
    // SAFETY: `layer` is a live CAMetalLayer and every caller drops the surface
    // before releasing the layer.
    unsafe { gpu.instance.create_surface_unsafe(target) }.expect("create surface")
}

fn configure(gpu: &Gpu, surface: &wgpu::Surface<'static>, width: u32, height: u32, latency: u32) {
    let mut config = surface
        .get_default_config(&gpu.adapter, width, height)
        .expect("surface default config");
    config.format = wgpu::TextureFormat::Bgra8Unorm;
    config.desired_maximum_frame_latency = latency;
    surface.configure(&gpu.device, &config);
}

fn render_frames(gpu: &Gpu, surface: &wgpu::Surface<'static>, frames: usize) {
    for _ in 0..frames {
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => panic!("surface acquire failed"),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("metal teardown clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
    }
}

/// Sends `+[CATransaction begin|commit|flush]`.
fn ca_transaction(selector: &str) {
    // SAFETY: class methods taking no arguments and returning void.
    unsafe {
        match selector {
            "begin" => msg_send![class!(CATransaction), begin],
            "commit" => msg_send![class!(CATransaction), commit],
            _ => msg_send![class!(CATransaction), flush],
        }
    }
}

struct Footprint {
    total: u64,
    categories: Vec<(String, u64)>,
}

/// Runs `/usr/bin/footprint -f bytes <pid>`: `phys_footprint` plus the dirty
/// bytes of each category row.
fn footprint(pid: u32) -> Footprint {
    let out = Command::new("/usr/bin/footprint")
        .args(["-f", "bytes", &pid.to_string()])
        .output()
        .expect("run /usr/bin/footprint");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut total = None;
    let mut categories = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("phys_footprint:") {
            total = rest.split_whitespace().next().and_then(|n| n.parse().ok());
            continue;
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        // A category row: dirty B clean B reclaimable B regions name...
        if fields.len() >= 8
            && fields[1] == "B"
            && fields[3] == "B"
            && fields[5] == "B"
            && let Ok(dirty) = fields[0].parse::<u64>()
        {
            categories.push((fields[7..].join(" "), dirty));
        }
    }
    Footprint {
        total: total.unwrap_or_else(|| panic!("no phys_footprint line in:\n{text}")),
        categories,
    }
}

fn print_category_growth(variant: &str, start: &Footprint, end: &Footprint) {
    let before = |name: &str| {
        start
            .categories
            .iter()
            .find(|(n, _)| n == name)
            .map_or(0, |(_, b)| *b)
    };
    let mut grown: Vec<(String, i64)> = end
        .categories
        .iter()
        .map(|(n, b)| (n.clone(), *b as i64 - before(n) as i64))
        .filter(|(_, d)| d.abs() >= 1 << 20)
        .collect();
    grown.sort_by_key(|(_, d)| -d.abs());
    for (name, delta) in grown {
        println!(
            "{TAG} {variant}: category {name}: {:+.1} MB dirty",
            delta as f64 / 1048576.0
        );
    }
}

/// Counts the `heap` rows naming layers, drawables, IOSurfaces and textures.
fn print_heap_counts(variant: &str, pid: u32) {
    let out = Command::new("/usr/bin/heap")
        .arg(pid.to_string())
        .output()
        .expect("run /usr/bin/heap");
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let l = line.trim();
        let wanted = [
            "CAMetalLayer",
            "Drawable",
            "IOSurface",
            "Texture",
            "CAContext",
        ]
        .iter()
        .any(|k| l.contains(k));
        if wanted
            && l.split_whitespace()
                .next()
                .is_some_and(|c| c.parse::<u64>().is_ok())
        {
            println!("{TAG} {variant}: heap {l}");
        }
    }
}

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1048576.0
}
