//! Hosted-surface wiring, checked on the source.
//!
//! The hosted path's pure pieces (the JSON ops, the size report with its
//! keyboard overlap, the touch point and consumed-scroll conversions, the IME
//! key, the hosted accessibility tree and the hosted layer table) are
//! unit-tested in `ffi_support`, and the shared contract in
//! `frust-shell-common`'s `hosted_surface`. What no host test reaches is the
//! iOS-only wiring around them — `ffi_glue`, `app` and the `ios_app!` exports
//! compile for iOS only — so this file pins it on the source, following the
//! Android shell's own `tests/hosted_surface.rs`; comment-only lines are dropped
//! before every scan.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/ffi_glue.rs");
const FRAME: &str = include_str!("../src/app/frame.rs");
const EXECUTOR: &str = include_str!("../src/app/executor.rs");
const RENDER: &str = include_str!("../src/app/render.rs");
const INPUT: &str = include_str!("../src/app/input.rs");
const PLATFORM_VIEW: &str = include_str!("../src/app/platform_view.rs");
const A11Y: &str = include_str!("../src/app/a11y.rs");
const ACCESSIBILITY: &str = include_str!("../src/accessibility.rs");

/// `source` with every comment-only line dropped.
fn code(source: &str) -> String {
    source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("* ") || line.starts_with("/**"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `source` with every run of whitespace collapsed to one space.
fn squash(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text from the first occurrence of `signature` to the end of the brace
/// block that follows it.
fn block<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("`{signature}` not found"));
    let open = start + source[start..].find('{').expect("block opens");
    let mut depth = 0usize;
    for (offset, ch) in source[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..open + offset + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unterminated block after `{signature}`");
}

/// The body of the `ffi_glue` function `name`: the first `{` after its
/// parameter list.
fn glue_fn<'a>(glue: &'a str, name: &str) -> &'a str {
    let opener = format!("pub unsafe fn {name}(");
    let start = glue
        .find(&opener)
        .unwrap_or_else(|| panic!("ffi_glue::{name} not found"));
    let params = start + opener.len();
    let params_end = params + glue[params..].find(')').expect("parameters close");
    block(&glue[params_end..], ")")
}

/// Byte offset of `needle` in `haystack`, failing with `what` when absent.
fn position(haystack: &str, needle: &str, what: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("{what}: `{needle}` not found"))
}

/// What the hosted path must never read: the overlay switch.
const OVERLAY_SWITCH: [&str; 2] = ["overlays_enabled", "overlay_mode"];

fn assert_ungated(body: &str, what: &str) {
    for switch in OVERLAY_SWITCH {
        assert!(!body.contains(switch), "{what} must not read `{switch}`");
    }
}

/// The hosted exports: emitted by `ios_app!`, each forwarding to its
/// `ffi_glue` function of the same shape.
const EXPORTS: [(&str, &str); 6] = [
    ("frust_hosted_surface_changed", "hosted_surface_changed"),
    ("frust_hosted_surface_destroyed", "hosted_surface_destroyed"),
    ("frust_hosted_take_released", "hosted_take_released"),
    ("frust_dispatch_hosted_touch", "dispatch_hosted_touch"),
    (
        "frust_hosted_init_accessibility",
        "hosted_init_accessibility",
    ),
    (
        "frust_hosted_drop_accessibility",
        "hosted_drop_accessibility",
    ),
];

#[test]
fn the_macro_emits_every_hosted_export_into_the_glue() {
    let lib = squash(&code(LIB));
    let glue = code(GLUE);
    for (export, glue_name) in EXPORTS {
        let signature = format!(
            "#[cfg(target_os = \"ios\")] #[unsafe(no_mangle)] pub unsafe extern \"C\" fn {export}("
        );
        assert!(lib.contains(&signature), "ios_app! must emit {export}");
        let forward = block(&lib, &signature);
        assert!(
            forward.contains(&format!("$crate::ffi_glue::{glue_name}(")),
            "{export} forwards to ffi_glue::{glue_name}"
        );
        glue_fn(&glue, glue_name);
    }
}

#[test]
fn the_size_and_withdraw_exports_never_reborrow_the_handle() {
    // UIKit runs layout and window callbacks while another export may be on
    // the stack, so these touch only process-wide state.
    let glue = code(GLUE);
    for name in [
        "hosted_surface_changed",
        "hosted_surface_destroyed",
        "hosted_take_released",
    ] {
        let body = glue_fn(&glue, name);
        assert!(
            !body.contains("handle_mut("),
            "{name} must not reborrow the handle"
        );
        assert_ungated(body, name);
    }
    let withdraw = block(&glue, "fn withdraw_hosted(");
    assert!(!withdraw.contains("handle_mut("));
    let parked = block(&glue, "fn drop_parked_hosted(");
    assert!(parked.contains("present.drop_overlay(surface_id)"));
}

#[test]
fn the_handshake_parks_reports_and_the_frame_forwards_them_before_the_gate() {
    let glue = code(GLUE);
    let changed = glue_fn(&glue, "hosted_surface_changed");
    let report = position(
        changed,
        "crate::ffi_support::hosted_report_from_view(",
        "changed",
    );
    let attached = position(changed, "table.attach(surface_id, layer, size)", "changed");
    let recorded = position(changed, "hosted_reports().record(", "changed");
    let requested = position(changed, "HOSTED_FRAME_REQUEST.request();", "changed");
    assert!(report < attached && attached < recorded && recorded < requested);
    assert!(changed.contains("f64::from(keyboard_overlap)"));
    assert!(
        changed.contains("withdraw_hosted(surface_id)"),
        "no extent withdraws"
    );
    // A replaced layer's parked present goes before its surface.
    let dropped = position(changed, "drop_parked_hosted(surface_id)", "changed");
    assert!(dropped < attached);

    let destroyed = glue_fn(&glue, "hosted_surface_destroyed");
    let not_ready = position(destroyed, "hosted_reports().record(", "destroyed");
    let withdrawn = position(destroyed, "withdraw_hosted(surface_id)", "destroyed");
    assert!(
        not_ready < withdrawn,
        "readiness is withdrawn, then the layer"
    );
    assert!(destroyed.contains("HOSTED_REPORT_WITHDRAWN"));
    let withdraw = block(&glue, "fn withdraw_hosted(");
    let parked = position(withdraw, "drop_parked_hosted(surface_id)", "withdraw");
    let detached = position(withdraw, "table.detach(surface_id)", "withdraw");
    assert!(
        parked < detached,
        "a parked present never outlives its surface"
    );
    assert!(
        block(&glue, "pub(crate) fn forward_hosted_reports(").contains("parked.forward(app)"),
        "the parked reports reach the tree through `HostedSurfaceReports::forward`"
    );

    let frame = code(FRAME);
    let ready_gate = position(
        &frame,
        "if !crate::ffi_support::should_render_frame(ready, self.paused) {",
        "frame.rs",
    );
    let forwarded = position(
        &frame,
        "crate::ffi_glue::forward_hosted_reports(&mut *self.app);",
        "frame.rs",
    );
    let request = position(
        &frame,
        "let hosted_frame_request = crate::ffi_glue::take_hosted_frame_request();",
        "frame.rs",
    );
    let flags = position(
        &frame,
        "change_flags_pending: self.app.has_pending_change_flags(),",
        "frame.rs",
    );
    let ored = position(&frame, "|| hosted_frame_request,", "frame.rs");
    let decided = position(
        &frame,
        "if self.frame_gate.decide_paced(inputs, pacing).is_skip() {",
        "frame.rs",
    );
    assert!(ready_gate < forwarded && forwarded < request && request < flags);
    assert!(flags < decided && ored < decided);
}

#[test]
fn the_frame_ingests_hosted_records_after_paint_without_the_overlay_switch() {
    let frame = code(FRAME);
    let paint = position(&frame, "self.app.paint(", "frame.rs");
    let hosted = position(
        &frame,
        "let hosted = self.ingest_hosted_surfaces(scale);",
        "frame.rs",
    );
    let switch = position(
        &frame,
        "let overlays_on = crate::ffi_glue::overlays_enabled() && self.executor_is_split();",
        "frame.rs",
    );
    let submitted = position(&frame, "self.executor.submit_frame(", "frame.rs");
    assert!(paint < hosted && hosted < switch && switch < submitted);
    assert!(
        frame[submitted..].contains("hosted,"),
        "the hosted scenes ride the frame"
    );

    let platform_view = code(PLATFORM_VIEW);
    let ingest = block(&platform_view, "pub(crate) fn ingest_hosted_surfaces(");
    assert!(ingest.contains("self.platform_views.ingest_hosted_surfaces(frames);"));
    assert!(ingest.contains("draws: hosted_draws(frames),"));
    assert!(
        !ingest.contains("platform_view_due"),
        "the hosted batch is not paired with the frame"
    );
    assert_ungated(ingest, "ingest_hosted_surfaces");
    // The hosted ops reach Swift: no command is filtered out any more.
    let mapping = block(&platform_view, "fn to_pv_command(");
    assert!(mapping.contains("ViewCommand::HostedSurface {"));
    assert!(mapping.contains("crate::ffi_support::hosted_surface_command("));
    assert!(mapping.contains("ViewCommand::DisposeHostedSurface { surface_id }"));
    assert!(!mapping.contains("return None"));
}

#[test]
fn a_hosted_draw_is_never_encoded_onto_the_main_surface() {
    let executor = code(EXECUTOR);
    let tail = block(&executor, "pub(crate) fn render_scene(");
    // The main surface encodes `scene` alone; nothing hosted feeds the encode.
    let encode = position(
        tail,
        "None => renderer.encode(render_cx, scene, base_color),",
        "render_scene",
    );
    let submitted = position(
        tail,
        "let render_result = match acquire_result {",
        "render_scene",
    );
    let drawn = position(
        tail,
        "render_hosted_scenes(scenes, surfaces, armed.is_some())",
        "render_scene",
    );
    assert!(encode < submitted && submitted < drawn);
    assert!(!tail[..drawn].contains("hosted.draws"));
    assert!(!tail[..drawn].contains("scenes."));

    let render = code(RENDER);
    let hosted = block(&render, "pub(crate) fn render_hosted_scenes(");
    assert!(hosted.contains("assemble_hosted_draws(&hosted.draws, surfaces.live_ids())"));
    assert!(hosted.contains("surface.render_scene(&draw.scene, hosted.scale)"));
    assert!(hosted.contains("surface.take_deferred_present()"));
    assert!(hosted.contains("surface.present();"));
    assert_ungated(hosted, "render_hosted_scenes");
    assert!(
        !hosted.contains("renderer"),
        "a hosted scene never meets the main renderer"
    );
}

#[test]
fn both_executor_arms_draw_hosted_scenes_and_land_them() {
    let executor = code(EXECUTOR);
    let inline = block(
        &executor,
        "fn submit_frame(\n        &mut self,\n        scene: &Scene,",
    );
    let taken = position(
        inline,
        "take_frame_hosted(&self.renderer, &mut self.render_cx)",
        "inline",
    );
    let landed = position(inline, "land_frame_hosted(surfaces, None)", "inline");
    assert!(taken < landed);
    let glue = code(GLUE);
    let render_loop = block(&glue, "pub(crate) fn render_loop(");
    let drained = position(render_loop, "present.wait_drained();", "render_loop");
    let taken = position(
        render_loop,
        "let mut hosted = take_frame_hosted(&renderer, &mut render_cx);",
        "render_loop",
    );
    let rendered = position(render_loop, "render_scene(", "render_loop");
    let landed = position(
        render_loop,
        "land_frame_hosted(hosted, Some(&present));",
        "render_loop",
    );
    assert!(drained < taken && taken < rendered && rendered < landed);
    // Every place the main surface goes, the hosted surfaces drop with it.
    assert_eq!(
        render_loop.matches("drop_overlay_surfaces();").count(),
        render_loop.matches("drop_hosted_surfaces();").count(),
    );
    assert!(block(&glue, "pub unsafe fn destroy(").contains("clear_hosted();"));
    for signature in [
        "pub(crate) fn take_frame_hosted(",
        "pub(crate) fn land_frame_hosted(",
        "pub(crate) fn drop_hosted_surfaces(",
        "pub(crate) fn take_hosted_frame_request(",
        "pub(crate) fn forward_hosted_reports(",
    ] {
        assert_ungated(block(&glue, signature), signature);
    }
}

#[test]
fn present_sync_parks_hosted_presents_with_the_main_frame() {
    let executor = code(EXECUTOR);
    let tail = block(&executor, "pub(crate) fn render_scene(");
    assert!(tail.contains("let hold = armed.is_some() && hosted.is_some();"));
    let drawn = position(tail, "held.overlays", "render_scene");
    let parked = position(tail, "handoff.store(frame_id, held);", "render_scene");
    assert!(
        drawn < parked,
        "hosted presents join the parked frame before it is parked"
    );
    assert!(tail.contains("let frame_id = if held.main.is_some() { frame_id } else { 0 };"));
    // Without hosted surfaces the main frame parks as soon as it is submitted.
    assert!(tail.contains("handoff.store_main(frame_id, frame);"));
    let glue = code(GLUE);
    let land = block(&glue, "pub(crate) fn land_frame_hosted(");
    let retired = position(land, "present.drop_overlay(surface_id);", "land");
    let landed = position(land, "table.land(flying)", "land");
    assert!(
        retired < landed,
        "a retiring surface's parked present drops first"
    );
}

#[test]
fn a_hosted_touch_reaches_hosted_pointer_event_and_returns_the_consumed_scroll() {
    let input = code(INPUT);
    let dispatch = block(&input, "pub(crate) fn dispatch_hosted_touch(");
    let latched = position(dispatch, "self.events_since_last_frame = true;", "dispatch");
    let resolved = position(
        dispatch,
        "hosted_surface_id(self.app.hosted_surface_frames(), surface_id)",
        "dispatch",
    );
    let local = position(dispatch, "hosted_point(x, y)", "dispatch");
    let event = position(
        dispatch,
        "hosted_pointer_event(id, core_phase_from_touch_phase(phase), Point::new(lx, ly))",
        "dispatch",
    );
    let consumed = position(
        dispatch,
        "under_root_owner(|| app.event(&event)).scroll_consumed",
        "dispatch",
    );
    assert!(latched < resolved && resolved < local && local < event && event < consumed);
    assert!(
        !dispatch.contains("resampler"),
        "a hosted contact is delivered at once, its answer read synchronously"
    );
    assert_ungated(dispatch, "dispatch_hosted_touch");

    let glue = code(GLUE);
    let export = glue_fn(&glue, "dispatch_hosted_touch");
    assert!(export.contains("app.dispatch_hosted_touch(surface_id, phase, x, y)"));
    assert!(export.contains("crate::ffi_support::hosted_scroll_consumed(cx, cy)"));
    assert!(export.contains("consumed_x.write(cx);"));
    assert!(export.contains("consumed_y.write(cy);"));
}

#[test]
fn the_ime_state_names_the_hosted_surface_holding_focus() {
    let input = code(INPUT);
    let hosted = block(&input, "pub(crate) fn ime_hosted_surface(");
    assert!(hosted.contains(
        "focused_hosted_surface(self.app.hosted_surface_frames(), self.app.focus_epoch())"
    ));
    let glue = squash(&code(GLUE));
    assert!(glue.contains(
        "Some(app) => crate::ffi_support::ime_json_with_hosted_surface( ime_state_to_json(app.ime_state(), app.focus_holder_epoch()), app.ime_hosted_surface(), ),"
    ));
}

#[test]
fn semantics_are_split_per_view_and_hosted_adapters_share_the_main_queue() {
    let a11y = code(A11Y);
    let publish = block(&a11y, "pub(super) fn publish_semantics(");
    let unsplit = position(publish, "if !hosting {", "publish");
    let split = position(publish, "split_hosted_semantics(update)", "publish");
    assert!(
        unsplit < split,
        "no hosted record, no hosted adapter: the unsplit push"
    );
    assert!(publish.contains("a11y.publish(split.main, current_gen, scale);"));
    assert!(publish.contains("crate::ffi_support::hosted_tree_update(parts, scale)"));
    assert!(
        publish
            .contains("let hosting = has_hosted || !self.app.hosted_surface_frames().is_empty();")
    );
    assert!(
        publish.contains("Some(self.app.semantics())"),
        "an attached adapter is owed a tree"
    );

    let accessibility = code(ACCESSIBILITY);
    let new = block(&accessibility, "pub(crate) unsafe fn new(");
    assert!(new.contains("Some(main) => main.queue.clone(),"));
    assert_eq!(
        accessibility.matches("unsafe {").count(),
        1,
        "one unsafe block in the adapter module"
    );
    let glue = code(GLUE);
    let init = glue_fn(&glue, "hosted_init_accessibility");
    assert!(init.contains("IosA11yAdapter::new(view, Some(main))"));
    assert!(init.contains("app.attach_hosted_accessibility(surface_id, adapter)"));
    assert!(
        glue_fn(&glue, "hosted_drop_accessibility")
            .contains("app.detach_hosted_accessibility(surface_id)")
    );
}
