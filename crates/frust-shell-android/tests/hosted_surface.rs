//! Hosted-surface wiring, checked on the source.
//!
//! The hosted path's pure pieces (the JSON ops and the logical/physical
//! conversions) are unit-tested in `ffi_support`, and the shared contract in
//! `frust-shell-common`'s `hosted_surface`. What no host test reaches is the
//! Android-only wiring: the hand-written JNI exports, the frame's handshake
//! and ingest, both executor arms drawing hosted scenes, and the Kotlin
//! registry a plugin presenter calls. This file pins that wiring on the
//! source, following `frame_sync.rs` and `shortcut_publish.rs`; comment-only
//! lines are dropped before every scan.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/jni_glue.rs");
const FRAME: &str = include_str!("../src/app/frame.rs");
const EXECUTOR: &str = include_str!("../src/app/executor.rs");
const RENDER: &str = include_str!("../src/app/render.rs");
const INPUT: &str = include_str!("../src/app/input.rs");
const PLATFORM_VIEW: &str = include_str!("../src/app/platform_view.rs");
const SURFACE: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);
const HOST: &str =
    include_str!("../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustViewHost.kt");
const HOSTED_VIEW: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustHostedSurfaceView.kt"
);
const A11Y: &str = include_str!("../src/app/a11y.rs");
const CORE_INPUT: &str = include_str!("../../frust-core/src/input.rs");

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

/// The body of the export whose signature contains `name`: the first `{`
/// after the parameter list (`) {` or `) -> T {`), whose types hold no `)`.
fn export_body<'a>(source: &'a str, name: &str) -> &'a str {
    let opener = format!("fn Java_dev_frust_FrustSurfaceView_{name}<'local>(");
    let start = source
        .find(&opener)
        .unwrap_or_else(|| panic!("{name} export not found"));
    let params = start + opener.len();
    let params_end = params + source[params..].find(')').expect("parameters close");
    block(&source[params_end..], ")")
}

/// Byte offset of `needle` in `haystack`, failing with `what` when absent.
fn position(haystack: &str, needle: &str, what: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("{what}: `{needle}` not found"))
}

/// What the hosted path must never read: the overlay switch, on either side.
const OVERLAY_SWITCH: [&str; 4] = [
    "overlays_enabled",
    "overlay_mode",
    "overlayMode",
    "OVERLAY_MODE",
];

fn assert_ungated(body: &str, what: &str) {
    for switch in OVERLAY_SWITCH {
        assert!(!body.contains(switch), "{what} must not read `{switch}`");
    }
}

#[test]
fn the_exports_are_hand_written_in_the_glue_and_declared_in_kotlin() {
    let glue = squash(&code(GLUE));
    let surface = squash(&code(SURFACE));
    for (name, kotlin) in [
        (
            "nativeHostedSurfaceChanged",
            "private external fun nativeHostedSurfaceChanged( surfaceId: Long, surface: Surface, \
             width: Int, height: Int, density: Float, )",
        ),
        (
            "nativeHostedSurfaceDestroyed",
            "private external fun nativeHostedSurfaceDestroyed(surfaceId: Long)",
        ),
        (
            "nativeHostedTouch",
            "private external fun nativeHostedTouch( handle: Long, surfaceId: Long, action: Int, \
             pointerId: Int, x: Float, y: Float, ): Long",
        ),
    ] {
        let signature = format!(
            "#[unsafe(no_mangle)] pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_{name}<'local>("
        );
        assert!(
            glue.contains(&signature),
            "{name} must be hand-written in jni_glue.rs"
        );
        assert!(
            !LIB.contains(name),
            "{name} must not be in the android_app! macro"
        );
        assert!(
            surface.contains(kotlin),
            "{name} must be declared in FrustSurfaceView.kt"
        );
    }
    // The wrappers the hosted view calls, and the touch wrapper's handle guard.
    let wrapper = block(&surface, "internal fun hostedTouch(");
    let guarded = position(wrapper, "if (handle == 0L) return", "hostedTouch");
    let called = position(
        wrapper,
        "nativeHostedTouch(handle, surfaceId,",
        "hostedTouch",
    );
    assert!(
        guarded < called,
        "the handle guard precedes the native call"
    );
    assert!(
        block(&surface, "internal fun hostedSurfaceChanged(")
            .contains("nativeHostedSurfaceChanged(surfaceId, surface, width, height, scaleFactor)"),
        "the hosted size is converted by the density the main surface uses"
    );
    assert!(
        block(&surface, "internal fun hostedSurfaceDestroyed(")
            .contains("nativeHostedSurfaceDestroyed(surfaceId)")
    );
}

#[test]
fn the_kotlin_registry_serves_the_presenter() {
    let host = squash(&code(HOST));
    for needle in [
        "private val hostedSurfaces = HashMap<Long, FrustHostedSurfaceView>()",
        "fun acquireHostedSurface(surfaceId: Long): View? {",
        "fun releaseHostedSurface(surfaceId: Long) {",
        "@JvmStatic fun of(activity: Activity): FrustViewHost? {",
        "\"hostedSurface\" -> applyHostedSurface(cmd)",
        "\"disposeHostedSurface\" -> applyDisposeHostedSurface(cmd)",
    ] {
        assert!(host.contains(needle), "FrustViewHost.kt: `{needle}`");
    }
    // A create builds a view once per id; a dispose of an unknown id does nothing.
    let create = block(&host, "private fun applyHostedSurface(");
    assert!(create.contains("if (surfaceId < 0 || hostedSurfaces.containsKey(surfaceId)) return"));
    assert!(create.contains("FrustHostedSurfaceView(activity, surfaceView, surfaceId)"));
    let dispose = block(&host, "private fun applyDisposeHostedSurface(");
    let forgotten = position(
        dispose,
        "val view = hostedSurfaces.remove(surfaceId) ?: return",
        "dispose",
    );
    let withdrawn = position(
        dispose,
        "surfaceView.hostedSurfaceDestroyed(surfaceId)",
        "dispose",
    );
    assert!(
        forgotten < withdrawn,
        "an unknown id returns before any native call"
    );
    // Release detaches and keeps the view for a later acquire.
    let release = block(&host, "fun releaseHostedSurface(");
    assert!(release.contains("val view = hostedSurfaces[surfaceId] ?: return"));
    assert!(release.contains("detach(view)"));
    assert!(!release.contains("hostedSurfaces.remove"));
}

#[test]
fn the_hosted_view_is_translucent_touchable_and_sized_by_its_own_surface() {
    let view = squash(&code(HOSTED_VIEW));
    assert!(view.contains(
        "class FrustHostedSurfaceView internal constructor( context: Context, private val \
         frustView: FrustSurfaceView,"
    ));
    assert!(view.contains(") : SurfaceView(context), SurfaceHolder.Callback,"));
    assert!(view.contains("holder.setFormat(PixelFormat.TRANSLUCENT)"));
    assert!(view.contains("holder.addCallback(this)"));
    assert!(view.contains("override fun onTouchEvent(event: MotionEvent): Boolean {"));
    assert!(
        !view.contains("setZOrderOnTop") && !view.contains("isClickable = false"),
        "a touchable view keeps the default stacking"
    );
    // Sized from its own surface callbacks, never the main window.
    assert!(block(&view, "override fun surfaceCreated(").contains(
        "frustView.hostedSurfaceChanged(surfaceId, holder.surface, frame.width(), frame.height())"
    ));
    assert!(
        block(&view, "override fun surfaceChanged(")
            .contains("frustView.hostedSurfaceChanged(surfaceId, holder.surface, width, height)")
    );
    // The gesture is cancelled before the surface is withdrawn.
    let destroyed = block(&view, "override fun surfaceDestroyed(");
    let cancel = position(destroyed, "cancelGesture()", "surfaceDestroyed");
    let withdraw = position(
        destroyed,
        "frustView.hostedSurfaceDestroyed(surfaceId)",
        "surfaceDestroyed",
    );
    assert!(cancel < withdraw, "cancel first, then withdraw readiness");
    let cancel = block(&view, "internal fun cancelGesture(");
    assert!(cancel.contains("cancelFrust()"));
    assert!(
        block(&view, "private fun cancelFrust(").contains(
            "frustView.hostedTouch(surfaceId, TOUCH_CANCEL, activePointerId, lastX, lastY)"
        )
    );
    // The touch ABI is the main surface's.
    for (name, code) in [
        ("TOUCH_DOWN", 0),
        ("TOUCH_MOVE", 1),
        ("TOUCH_UP", 2),
        ("TOUCH_CANCEL", 3),
    ] {
        assert!(
            view.contains(&format!("const val {name} = {code}")),
            "{name}"
        );
    }
}

#[test]
fn the_handshake_parks_reports_and_the_frame_forwards_them_before_the_gate() {
    let glue = code(GLUE);
    let changed = export_body(&glue, "nativeHostedSurfaceChanged");
    let published = position(changed, "hosted_table().publish(", "changed");
    let recorded = position(changed, "hosted_reports().record(", "changed");
    let requested = position(changed, "HOSTED_FRAME_REQUEST.request();", "changed");
    assert!(published < recorded && recorded < requested);
    assert!(
        changed.contains("hosted_report_from_physical(width, height, sanitize_scale(density))")
    );
    let destroyed = export_body(&glue, "nativeHostedSurfaceDestroyed");
    let not_ready = position(destroyed, "hosted_reports().record(", "destroyed");
    let withdrawn = position(
        destroyed,
        "hosted_table().withdraw(surface_id)",
        "destroyed",
    );
    assert!(
        not_ready < withdrawn,
        "readiness is withdrawn, then the table entry"
    );
    assert!(destroyed.contains("HOSTED_REPORT_WITHDRAWN"));
    assert!(
        block(&glue, "pub(crate) fn forward_hosted_reports(").contains("parked.forward(app)"),
        "the parked reports reach the tree through `HostedSurfaceReports::forward`"
    );

    let frame = code(FRAME);
    let ready_gate = position(&frame, "if !self.executor.has_surface() {", "frame.rs");
    let forwarded = position(
        &frame,
        "crate::jni_glue::forward_hosted_reports(&mut *self.app);",
        "frame.rs",
    );
    let flags = position(
        &frame,
        "change_flags_pending: self.app.has_pending_change_flags(),",
        "frame.rs",
    );
    let requested = position(
        &frame,
        "|| crate::jni_glue::take_hosted_frame_request(),",
        "frame.rs",
    );
    let decided = position(
        &frame,
        "let decision = self.frame_gate.decide_paced(inputs, pacing);",
        "frame.rs",
    );
    let paint = position(&frame, "self.app.paint(", "frame.rs");
    assert!(ready_gate < forwarded && forwarded < flags && flags < decided);
    assert!(requested < decided && decided < paint);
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
        "let overlays_on = crate::jni_glue::overlays_enabled();",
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
    assert!(ingest.contains("self.platform_view_state.ingest_hosted_surfaces(frames);"));
    assert!(ingest.contains("draws: hosted_draws(frames),"));
    assert!(
        !ingest.contains("platform_view_due"),
        "the hosted batch is not paired with the frame"
    );
    assert_ungated(ingest, "ingest_hosted_surfaces");
}

#[test]
fn the_hosted_path_never_reads_the_overlay_switch() {
    let glue = code(GLUE);
    for name in [
        "nativeHostedSurfaceChanged",
        "nativeHostedSurfaceDestroyed",
        "nativeHostedTouch",
    ] {
        assert_ungated(export_body(&glue, name), name);
    }
    for signature in [
        "pub(crate) fn take_hosted_frame_request(",
        "pub(crate) fn forward_hosted_reports(",
        "pub(crate) fn prepare_hosted_surfaces(",
        "pub(crate) fn drop_hosted_surfaces(",
        "impl Drop for FrameHosted {",
    ] {
        assert_ungated(block(&glue, signature), signature);
    }
    assert_ungated(
        block(&code(RENDER), "fn render_hosted_scenes("),
        "render_hosted_scenes",
    );
    assert_ungated(
        block(&code(INPUT), "pub(crate) fn dispatch_hosted_touch("),
        "dispatch_hosted_touch",
    );
    let host = code(HOST);
    for signature in [
        "fun acquireHostedSurface(",
        "fun releaseHostedSurface(",
        "private fun applyHostedSurface(",
        "private fun applyDisposeHostedSurface(",
    ] {
        assert_ungated(block(&host, signature), signature);
    }
    assert_ungated(&code(HOSTED_VIEW), "FrustHostedSurfaceView.kt");
}

#[test]
fn both_executor_arms_draw_hosted_scenes_after_the_main_frame() {
    // The shared tail draws them, after the main frame's submit.
    let render = code(RENDER);
    let tail = block(&render, "pub(crate) fn render_scene(");
    let submitted = position(
        tail,
        "let render_result = match acquire_result {",
        "render_scene",
    );
    let drawn = position(
        tail,
        "render_hosted_scenes(hosted, hosted_surfaces);",
        "render_scene",
    );
    assert!(submitted < drawn);
    let hosted = block(&render, "fn render_hosted_scenes(");
    assert!(hosted.contains("assemble_hosted_draws(&hosted.draws, surfaces.live_ids())"));
    assert!(hosted.contains("surface.render_scene(&draw.scene, hosted.scale)"));
    assert!(hosted.contains("surface.present();"));

    // Split: the render loop takes the hosted surfaces out and hands the
    // frame's hosted scenes to the tail.
    let glue = code(GLUE);
    let render_loop = block(&glue, "pub(crate) fn render_loop(");
    let prepared = position(
        render_loop,
        "let hosted_surfaces = prepare_hosted_surfaces(&renderer, &mut render_cx);",
        "render_loop",
    );
    let called = position(render_loop, "crate::app::render_scene(", "render_loop");
    let passed = position(render_loop, "&frame.scene.hosted,", "render_loop");
    assert!(prepared < called && called < passed);

    // Inline: the executor does the same on the UI thread.
    let executor = code(EXECUTOR);
    let inline_impl = block(&executor, "impl InlineExecutor {");
    let inline = block(inline_impl, "fn submit_frame(");
    let prepared = position(
        inline,
        "let hosted_surfaces = prepare_hosted_surfaces(&self.renderer, &mut self.render_cx);",
        "inline submit_frame",
    );
    let called = position(inline, "render_scene(", "inline submit_frame");
    assert!(prepared < called);
    assert!(inline.contains("hosted_surfaces,"));
    // ...and the split moves the hosted scenes across with the scene.
    let dispatch = block(&executor, "pub(super) fn submit_frame(");
    assert!(
        dispatch
            .contains("inline.submit_frame(scene, base_color, ui, paint_serial, perf_on, &hosted)")
    );
    assert!(squash(dispatch).contains("base_color, hosted, };"));
}

#[test]
fn the_hosted_table_has_its_own_ungated_drop_at_surface_loss_and_exit() {
    let glue = code(GLUE);
    let render_loop = block(&glue, "pub(crate) fn render_loop(");
    let destroyed = position(
        render_loop,
        "RenderCommand::SurfaceDestroyed",
        "render_loop",
    );
    let dropped = destroyed
        + position(
            &render_loop[destroyed..],
            "drop_hosted_surfaces();",
            "render_loop",
        );
    let ack = destroyed
        + position(
            &render_loop[destroyed..],
            "ack.acknowledge();",
            "render_loop",
        );
    assert!(
        dropped < ack,
        "dropped before the destroy ack releases the window"
    );
    let after_loop = &glue[glue.find("pub(crate) fn render_loop(").unwrap()..];
    let end = block(after_loop, "pub(crate) fn render_loop(");
    assert!(
        end.trim_end_matches('}')
            .trim_end()
            .ends_with("drop_hosted_surfaces();"),
        "the render thread drops them as it exits"
    );
    // Inline: at surface loss, at a recreate and with the handle.
    let surface_destroyed = block(&glue, "pub fn native_on_surface_destroyed(");
    let inline_drop = position(
        surface_destroyed,
        "drop_hosted_surfaces();",
        "surface destroyed",
    );
    let destroy = position(
        surface_destroyed,
        "app.destroy_surface();",
        "surface destroyed",
    );
    assert!(inline_drop < destroy);
    let changed = block(&glue, "pub fn native_on_surface_changed(");
    let dropped = position(changed, "drop_hosted_surfaces();", "surface changed");
    let rebuilt = position(
        changed,
        "on_surface_created_from_android_window(",
        "surface changed",
    );
    assert!(dropped < rebuilt);
    assert!(block(&glue, "pub fn native_on_destroy(").contains("drop_hosted_surfaces();"));
}

#[test]
fn touches_reach_the_tree_through_the_hosted_event_under_the_root_owner() {
    let glue = code(GLUE);
    let touch = export_body(&glue, "nativeHostedTouch");
    assert!(touch.contains(
        "let (cx, cy) = app.dispatch_hosted_touch(surface_id, phase, pointer_id, x, y);"
    ));
    assert!(touch.contains("pack_hosted_scroll_consumed(cx, cy)"));
    let input = code(INPUT);
    let dispatch = block(&input, "pub(crate) fn dispatch_hosted_touch(");
    for needle in [
        "self.events_since_last_frame = true;",
        "hosted_surface_id(self.app.hosted_surface_frames(), surface_id)",
        "hosted_point_logical(x, y, scale)",
        "hosted_pointer_event(id, core_phase, Point::new(lx, ly))",
        "under_root_owner(|| app.event(&event))",
    ] {
        assert!(
            dispatch.contains(needle),
            "dispatch_hosted_touch: `{needle}`"
        );
    }
}

#[test]
fn the_wire_mapping_sends_both_hosted_ops() {
    let glue = code(GLUE);
    let mapping = block(&glue, "fn platform_view_commands_to_json(");
    assert!(mapping.contains("ViewCommand::HostedSurface {"));
    assert!(mapping.contains("hosted_surface_command_json("));
    assert!(mapping.contains("PlatformViewCommandJson::DisposeHostedSurface {"));
    assert!(
        !mapping.contains("return None"),
        "no command is dropped on the way out"
    );
}

#[test]
fn the_hosted_state_is_process_statics_matching_the_overlay_pattern() {
    let glue = code(GLUE);
    for needle in [
        "static HOSTED_TABLE: Mutex<HostedTable> = Mutex::new(HostedSurfaceTable::new());",
        "type HostedTable = HostedSurfaceTable<NativeWindow, frust_render::overlay::OverlaySurface>;",
        "static HOSTED_FRAME_REQUEST: FrameRequest = FrameRequest::new();",
        "static HOSTED_REPORTS: Mutex<HostedSurfaceReports> = Mutex::new(HostedSurfaceReports::new());",
    ] {
        assert!(glue.contains(needle), "jni_glue.rs: `{needle}`");
    }
    for (name, source) in [
        ("jni_glue.rs", GLUE),
        ("frame.rs", FRAME),
        ("executor.rs", EXECUTOR),
        ("render.rs", RENDER),
        ("input.rs", INPUT),
        ("platform_view.rs", PLATFORM_VIEW),
    ] {
        assert!(
            !code(source).contains("thread_local!"),
            "{name} adds no thread_local"
        );
    }
}

#[test]
fn the_ime_json_names_the_hosted_surface_holding_the_focus() {
    // One builder for the export and the frame sync, so a move of the focused
    // field between surfaces reports the IME bit.
    let glue = code(GLUE);
    let json = block(
        &glue,
        "fn ime_state_json(app: &AndroidAppHandle) -> String {",
    );
    assert!(json.contains("build_ime_state_json(&ime_state_to_json(state))"));
    assert!(json.contains("app.ime_hosted_surface()"));
    assert!(json.contains("ime_json_with_hosted_surface(json, hosted)"));
    assert!(
        block(&glue, "pub fn native_ime_state(").contains("let json = ime_state_json(app);"),
        "nativeImeState serves the hosted surface"
    );
    assert!(
        block(&glue, "pub fn native_frame_sync(").contains("let ime_json = ime_state_json(app);"),
        "the frame sync compares the same JSON"
    );
    assert_eq!(
        glue.matches("build_ime_state_json(&ime_state_to_json(app.ime_state()))")
            .count(),
        0,
        "no IME JSON is built without the hosted surface"
    );
    // Derived live from what core publishes: the record whose focus link is
    // the root's live session.
    let input = code(INPUT);
    let hosted = block(
        &input,
        "pub(crate) fn ime_hosted_surface(&self) -> Option<u64> {",
    );
    assert!(hosted.contains(
        "focused_hosted_surface(self.app.hosted_surface_frames(), self.app.focus_epoch())"
    ));
}

#[test]
fn the_hosted_view_is_the_editor_while_its_subtree_holds_the_field() {
    let view = squash(&code(HOSTED_VIEW));
    for needle in [
        "isFocusable = true",
        "isFocusableInTouchMode = true",
        "override fun onCheckIsTextEditor(): Boolean = frustView.isImeEditor(this)",
        "override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? = \
         frustView.createInputConnection(this, outAttrs)",
        "override fun onKeyPreIme(keyCode: Int, event: KeyEvent): Boolean = \
         frustView.onKeyPreIme(keyCode, event)",
        "override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean = \
         frustView.onKeyDown(keyCode, event)",
        "override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean = \
         frustView.onKeyUp(keyCode, event)",
        "if (!gainFocus) frustView.hostedKeyFocusLost()",
        "frustView.hostedWindowFocusChanged(this, hasWindowFocus)",
    ] {
        assert!(
            view.contains(needle),
            "FrustHostedSurfaceView.kt: `{needle}`"
        );
    }
    for hook in [
        "override fun onAttachedToWindow()",
        "override fun onDetachedFromWindow()",
    ] {
        assert!(
            block(&view, hook).contains("frustView.hostedViewWindowChanged()"),
            "{hook} re-runs the IME poll so the editor follows the view"
        );
    }
    // A down takes key focus in the view's own window; an up reports a tap.
    let touch = block(
        &view,
        "override fun onTouchEvent(event: MotionEvent): Boolean {",
    );
    assert!(touch.contains("if (!isFocused) requestFocus()"));
    assert!(touch.contains("forward(TOUCH_UP, event.getX(index), event.getY(index), tap)"));

    let host = squash(&code(HOST));
    assert!(host.contains(
        "internal fun hostedSurfaceView(surfaceId: Long): FrustHostedSurfaceView? = \
         hostedSurfaces[surfaceId]"
    ));
}

#[test]
fn each_hosted_view_gets_its_own_adapter_through_hand_written_exports() {
    let glue = squash(&code(GLUE));
    let surface = squash(&code(SURFACE));
    for (name, kotlin) in [
        (
            "nativeHostedInitAccessibility",
            "private external fun nativeHostedInitAccessibility(handle: Long, surfaceId: Long, \
             view: View)",
        ),
        (
            "nativeHostedDropAccessibility",
            "private external fun nativeHostedDropAccessibility(handle: Long, surfaceId: Long)",
        ),
        (
            "nativeHostedA11yArmCustomActions",
            "private external fun nativeHostedA11yArmCustomActions(handle: Long, surfaceId: \
             Long): Boolean",
        ),
        (
            "nativeHostedA11yTakeCustomActions",
            "private external fun nativeHostedA11yTakeCustomActions(handle: Long, surfaceId: \
             Long): Array<String>?",
        ),
        (
            "nativeHostedA11yPerformCustomAction",
            "private external fun nativeHostedA11yPerformCustomAction( handle: Long, surfaceId: \
             Long, androidActionId: Int, ): Boolean",
        ),
    ] {
        let signature = format!(
            "#[unsafe(no_mangle)] pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_{name}<"
        );
        assert!(
            glue.contains(&signature),
            "{name} must be hand-written in jni_glue.rs"
        );
        assert!(
            !LIB.contains(name),
            "{name} must not be in the android_app! macro"
        );
        assert!(
            surface.contains(kotlin),
            "{name} must be declared in FrustSurfaceView.kt"
        );
    }
    let init = export_body(&glue, "nativeHostedInitAccessibility");
    assert!(
        init.contains(
            "app.attach_hosted_accessibility(&mut ak_env, &ak_view, surface_id, handle);"
        )
    );
    let drop = export_body(&glue, "nativeHostedDropAccessibility");
    assert!(drop.contains("app.detach_hosted_accessibility(surface_id);"));
    // The hosted custom-action natives address the surface's own bridge.
    for name in [
        "nativeHostedA11yArmCustomActions",
        "nativeHostedA11yTakeCustomActions",
        "nativeHostedA11yPerformCustomAction",
    ] {
        assert!(
            glue[glue.find(&format!("FrustSurfaceView_{name}<")).unwrap()..]
                .split("#[unsafe(no_mangle)]")
                .next()
                .unwrap()
                .contains("(handle, Some(surface_id))"),
            "{name} keys its bridge by the surface"
        );
    }

    // The view host attaches one on create and drops it on dispose, after the window.
    let host = squash(&code(HOST));
    let create = block(&host, "private fun applyHostedSurface(");
    let stored = position(create, "hostedSurfaces[surfaceId] = view", "create");
    let attached = position(
        create,
        "surfaceView.hostedAccessibilityAttached(surfaceId, view)",
        "create",
    );
    assert!(stored < attached);
    let dispose = block(&host, "private fun applyDisposeHostedSurface(");
    let withdrawn = position(
        dispose,
        "surfaceView.hostedSurfaceDestroyed(surfaceId)",
        "dispose",
    );
    let dropped = position(
        dispose,
        "surfaceView.hostedAccessibilityDetached(surfaceId)",
        "dispose",
    );
    assert!(withdrawn < dropped);
    for (wrapper, call) in [
        (
            "internal fun hostedAccessibilityAttached(",
            "if (handle != 0L) nativeHostedInitAccessibility(handle, surfaceId, view)",
        ),
        (
            "internal fun hostedAccessibilityDetached(",
            "if (handle != 0L) nativeHostedDropAccessibility(handle, surfaceId)",
        ),
    ] {
        assert!(
            block(&surface, wrapper).contains(call),
            "{wrapper} guards the handle"
        );
    }

    // The hosted view is the delegate's custom-action host for its own surface.
    let view = squash(&code(HOSTED_VIEW));
    for needle in [
        ") : SurfaceView(context), SurfaceHolder.Callback, Delegate.CustomActionHost, \
         NestedScrollingChild3 {",
        "override fun armCustomActions(): Boolean = frustView.hostedArmCustomActions(surfaceId)",
        "override fun takeCustomActions(): Array<String>? = \
         frustView.hostedTakeCustomActions(surfaceId)",
        "override fun performCustomAction(actionId: Int): Boolean = \
         frustView.hostedPerformCustomAction(surfaceId, actionId)",
    ] {
        assert!(
            view.contains(needle),
            "FrustHostedSurfaceView.kt: `{needle}`"
        );
    }
    assert!(
        !view.contains("importantForAccessibility"),
        "never hidden from accessibility"
    );
}

#[test]
fn the_tree_is_split_so_every_node_has_one_host() {
    let a11y = code(A11Y);
    let publish = block(&a11y, "pub(super) fn publish_semantics(&mut self) {");
    let split = position(publish, "split_hosted_semantics(update)", "publish");
    let main = position(
        publish,
        "tree_update_from_semantics(split.main, scale)",
        "publish",
    );
    let hosted = position(
        publish,
        "hosted_tree_update(hosted_trees.remove(surface_id), scale)",
        "publish",
    );
    assert!(split < main && main < hosted);
    assert!(
        !publish.contains("tree_update_from_semantics(update"),
        "the main adapter is never handed the unsplit tree"
    );
    // A hosted adapter queues into the main adapter's queue: one action path.
    let attach = block(&a11y, "pub(crate) fn attach_hosted_accessibility(");
    assert!(attach.contains("HostedA11y::new(env, host, &a11y.pending_actions)"));
    assert!(attach.contains("a11y.owes_push = true;"));
}

#[test]
fn the_consumed_scroll_returns_to_kotlin_in_physical_px() {
    let input = code(INPUT);
    let dispatch = block(&input, "pub(crate) fn dispatch_hosted_touch(");
    assert!(dispatch.contains(") -> (f32, f32) {"));
    assert!(
        dispatch.contains("return (0.0, 0.0);"),
        "a dropped touch consumed nothing"
    );
    let pass = position(
        dispatch,
        "under_root_owner(|| app.event(&event)).scroll_consumed;",
        "pass",
    );
    let physical = position(
        dispatch,
        "((consumed.x * scale) as f32, (consumed.y * scale) as f32)",
        "conversion",
    );
    assert!(pass < physical, "logical px to physical on the Rust side");

    let glue = squash(&code(GLUE));
    let export = squash(export_body(&code(GLUE), "nativeHostedTouch"));
    assert!(
        glue.contains("x: jfloat, y: jfloat, ) -> jlong { guard(\"nativeHostedTouch\", 0, || {")
    );
    assert!(export.contains("return 0;"));
    assert!(
        block(&glue, "fn pack_hosted_scroll_consumed(")
            .contains("((u64::from(x.to_bits()) << 32) | u64::from(y.to_bits())) as jlong")
    );

    // Kotlin hands the packed value back and reads `y` from the low 32 bits.
    let surface = squash(&code(SURFACE));
    let wrapper = block(&surface, "internal fun hostedTouch(");
    assert!(wrapper.contains("tap: Boolean = false, ): Long {"));
    assert!(wrapper.contains("if (handle == 0L) return 0L"));
    assert!(wrapper.contains("return consumed"));
    let view = squash(&code(HOSTED_VIEW));
    assert!(view.contains("Float.fromBits(packed.toInt())"));
    assert!(
        block(&view, "private fun forward(").contains(
            "return frustView.hostedTouch(surfaceId, action, activePointerId, x, y, tap)"
        )
    );
}

#[test]
fn the_hosted_view_shares_a_vertical_drag_with_a_nested_scrolling_parent() {
    let view = squash(&code(HOSTED_VIEW));
    assert!(view.contains("Delegate.CustomActionHost, NestedScrollingChild3 {"));
    assert!(view.contains("NestedScrollingChildHelper(this)"));
    assert!(block(&view, "init {").contains("isNestedScrollingEnabled = true"));
    for (method, delegate) in [
        (
            "override fun isNestedScrollingEnabled()",
            "nested.isNestedScrollingEnabled",
        ),
        (
            "override fun startNestedScroll(axes: Int, type: Int)",
            "nested.startNestedScroll(axes, type)",
        ),
        (
            "override fun stopNestedScroll(type: Int)",
            "nested.stopNestedScroll(type)",
        ),
        (
            "override fun dispatchNestedPreFling(",
            "nested.dispatchNestedPreFling(velocityX, velocityY)",
        ),
        (
            "override fun dispatchNestedFling(",
            "nested.dispatchNestedFling(velocityX, velocityY, consumed)",
        ),
    ] {
        let at = position(&view, method, method);
        assert!(
            view[at..].contains(delegate),
            "{method} delegates to the helper"
        );
    }

    // Vertical, before a long press, and only with a parent that accepts.
    let decide = block(&view, "private fun decideDrag(");
    assert!(decide.contains("abs(y - tapDownY) > abs(x - tapDownX)"));
    assert!(decide.contains("ViewConfiguration.getLongPressTimeout()"));
    assert!(
        decide
            .contains("startNestedScroll(ViewCompat.SCROLL_AXIS_VERTICAL, ViewCompat.TYPE_TOUCH)")
    );

    // Parent first for upward travel (or downward once frust cannot take it),
    // then frust, then the parent gets what frust left.
    let shared = block(&view, "private fun nestedMove(");
    let first = position(
        shared,
        "if (dy > 0 || atStart) dy -= preScroll(dy)",
        "nestedMove",
    );
    let frust = position(shared, "val used = scrollFrust(x, dy)", "nestedMove");
    let again = position(
        shared,
        "if (dy < 0 && atStart) dy -= preScroll(dy)",
        "nestedMove",
    );
    let after = position(
        shared,
        "nested.dispatchNestedScroll(0, used, 0, dy, scrollOffset, ViewCompat.TYPE_TOUCH)",
        "nestedMove",
    );
    assert!(first < frust && frust < again && again < after);
    let pre = block(&view, "private fun preScroll(");
    let offered = position(
        pre,
        "nested.dispatchNestedPreScroll(0, dy, scrollConsumed, scrollOffset, ViewCompat.TYPE_TOUCH)",
        "preScroll",
    );
    let cancelled = position(pre, "if (taken != 0) cancelFrust()", "preScroll");
    assert!(
        offered < cancelled,
        "travel the parent took ends frust's gesture"
    );
    // The view's own movement stays out of the next move and the velocity.
    let offset = block(&view, "private fun applyOffset(");
    assert!(offset.contains("touchY -= scrollOffset[1]"));
    assert!(offset.contains("nestedYOffset += scrollOffset[1]"));
    assert!(
        block(&view, "private fun trackVelocity(")
            .contains("copy.offsetLocation(0f, nestedYOffset.toFloat())")
    );

    // Frust sees only its share; past its slop a move it consumed nothing of
    // marks the direction, which `canScrollVertically` answers from.
    let scroll = block(&view, "private fun scrollFrust(");
    assert!(
        scroll.contains("forward(TOUCH_DOWN, x, lastY)"),
        "a reopened gesture"
    );
    assert!(scroll.contains("val packed = forward(TOUCH_MOVE, x, lastY - dy)"));
    assert!(scroll.contains("if (dy < 0) atStart = used == 0 else atEnd = used == 0"));
    assert!(view.contains(
        "override fun canScrollVertically(direction: Int): Boolean = if (direction < 0) \
         !atStart else direction > 0 && !atEnd"
    ));
    let core_slop = code(CORE_INPUT)
        .lines()
        .find_map(|l| l.trim().strip_prefix("pub const TOUCH_SLOP: f64 = "))
        .map(|v| v.trim_end_matches(';').to_string())
        .expect("frust-core's TOUCH_SLOP");
    assert!(
        view.contains(&format!(
            "const val FRUST_TOUCH_SLOP_DP = {}f",
            core_slop.trim_end_matches(".0")
        )),
        "the view's slop is frust-core's TOUCH_SLOP ({core_slop})"
    );

    // The release: the fling to the parent, frust's end, then the nested scroll's.
    let release = block(&view, "private fun endNestedDrag(");
    let pre_fling = position(
        release,
        "nested.dispatchNestedPreFling(0f, velocity)",
        "release",
    );
    let fling = position(
        release,
        "nested.dispatchNestedFling(0f, velocity, frustOpen)",
        "release",
    );
    assert!(pre_fling < fling);
    assert!(release.contains(
        "if (!flingTaken && (!reopened || reopenedScrolled)) forward(TOUCH_UP, x, lastY) else cancelFrust()"
    ));
    assert!(
        block(&view, "private fun endDrag(")
            .contains("if (drag == DRAG_NESTED) stopNestedScroll(ViewCompat.TYPE_TOUCH)")
    );
    let touch = block(
        &view,
        "override fun onTouchEvent(event: MotionEvent): Boolean {",
    );
    assert!(touch.contains("endNestedDrag(event.getX(index), event.getY(index))"));
    assert!(touch.contains("MotionEvent.ACTION_CANCEL -> cancelGesture()"));
}
