//! Android platform shell: the Rust half of the JNI bridge.
//!
//! This crate is the Android counterpart to `frust-shell-desktop`. Where the
//! desktop shell owns a `winit` event loop, the Android shell is *driven* by the
//! Kotlin `FrustSurfaceView` (see `platform/android/frust-embedding/src/main/kotlin/dev/frust/
//! FrustSurfaceView.kt`): the JVM calls a fixed set of
//! `Java_dev_frust_FrustSurfaceView_native*` symbols, and each generated
//! app supplies its own `State`/`build` through the [`android_app!`] macro,
//! which stamps out those symbols bound to the app's types.
//!
//! # Layering
//!
//! Like the desktop shell, this is an integration crate: on Android it composes
//! `frust-core` (the retained tree / `RenderRoot`), `frust-scene`,
//! `frust-render` (the `SurfaceRenderer` §8.1 state machine) and
//! `frust-text`, plus the `jni`/`ndk` FFI crates. The platform-agnostic
//! plumbing (the `AppTree` erasure and the `guard`/`sanitize_scale`/
//! `logical_size` helpers) is reused from `frust-shell-common` rather than
//! duplicated. All of the JNI/render composition is
//! `#[cfg(target_os = "android")]`; on every other target only the macro
//! definition and one pure host-testable helper ([`ffi_support`]) compile, so
//! the crate is inert in a host `cargo test --workspace`.
//!
//! # GPU-device hand-back (`gpu` feature)
//!
//! This shell's `gpu` Cargo feature forwards into `frust-shell-common/gpu`
//! and `frust-render/gpu` (the process-wide device slot and its
//! `DeviceHandle` re-export — see `frust-shell-common`'s `gpu` module and
//! `crates/frust/src/lib.rs`'s `gpu` module), the same seam
//! `frust-shell-desktop`'s render executor installs its live device into.
//! This shell publishes its live device into that slot after every
//! successful surface install, from the render thread's loop (`jni_glue::render_loop`
//! split) and from the inline executor, and withdraws it when the owner goes
//! away: one device per render context, so a recreated context (a new
//! Activity) publishes a fresh generation and the old device is
//! withdrawn when its loop exits. `frust::gpu::with_context` therefore
//! answers `Some` once a surface exists. A default (non-`gpu`) build carries
//! a zero-sized stand-in and is unchanged.
//!
//! # Unsafe
//!
//! This crate is a sanctioned `unsafe` zone: the framework crates
//! stay `unsafe`-free, but a platform shell must cross the FFI boundary. The
//! crate's `unsafe` surface is [`jni_glue`]'s `unsafe` code — the
//! `ANativeWindow_fromSurface` call, `Box::into_raw`/`from_raw` for the opaque
//! handle, and reconstituting it as a `&mut` — each with a safety comment, plus
//! the `#[unsafe(no_mangle)]` attributes the [`android_app!`] macro emits on its
//! generated `extern "system"` exports (edition 2024 spells `no_mangle` as an
//! unsafe attribute). The performance-hint module (`adpf`) holds the one other
//! FFI surface: the `dlsym`-resolved `APerformanceHint_*`/`AWorkDuration_*`
//! entry points, the calls through them, a `gettid`, and the `unsafe impl
//! Send` for its NDK object pointers, each `SAFETY`-noted.

// The one Android-specific pure helper (the opaque-handle liveness check),
// consumed by the (Android-only) FFI layer and by host unit tests. In a non-test
// host build nothing calls it, so silence dead-code there while keeping the
// warning active for the Android target where it must stay used.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod ffi_support;

// The overlay switch, per-overlay table and frame ledger: pure state machines
// the (Android-only) JNI glue drives, host-tested with stand-in window and
// surface types.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod overlay_state;

// The shape-aware scroll-sync tail: pure logic — two scalars
// per display frame in, a hold depth out — deliberately kept out of the
// Android-only modules below so its regime state machine and hold aging are
// unit-testable on the host (the same "platform-agnostic brain" split the
// frame-id gate's `FramePairing` uses in `frust-shell-common`). Only the
// (Android-only) frame loop drives it, hence the same dead-code shape as
// [`ffi_support`].
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod sync_tail;

// The performance-hint (ADPF) session: its lifecycle policy is pure and
// host-tested (`tests/adpf.rs`); the NDK binding inside it is Android-only.
// Driven only by the (Android-only) frame loop, hence the same dead-code shape
// as [`ffi_support`].
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod adpf;

// The activity-lifecycle derivation: pure facts → `AppLifecycleState`, host-tested;
// the process-wide holder inside it is Android-only.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod lifecycle;

// Whether library load left the GPU and font warm-up to the first Activity:
// host-tested; the JNI glue that sets and spends it is Android-only.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod warm_up {
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Set by a load with no Activity, spent once by the first Activity.
    pub(crate) struct DeferredWarmUp(AtomicBool);

    impl DeferredWarmUp {
        pub(crate) const fn new() -> Self {
            Self(AtomicBool::new(false))
        }

        pub(crate) fn defer(&self) {
            self.0.store(true, Ordering::Release);
        }

        /// `true` for the one caller that now owes the warm-up.
        pub(crate) fn take(&self) -> bool {
            self.0.swap(false, Ordering::AcqRel)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::DeferredWarmUp;

        /// An ordinary launch warms up at load, so an Activity owes nothing.
        #[test]
        fn nothing_is_owed_unless_a_load_deferred() {
            assert!(!DeferredWarmUp::new().take());
        }

        /// JNI binds these by name, so a rename on one side only is silent.
        #[test]
        fn the_component_loader_and_the_glue_agree_on_names() {
            let kotlin = include_str!(
                "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustNativeLibrary.kt"
            );
            let glue = include_str!("jni_glue.rs");
            assert!(kotlin.contains("private var deferWarmUp = false"));
            assert!(glue.contains("jni_str!(\"deferWarmUp\")"));
            assert!(glue.contains("jni_str!(\"dev/frust/FrustNativeLibrary\")"));
            for (declared, export) in [
                (
                    "private external fun nativeInitPlatform(context: Context)",
                    "fn Java_dev_frust_FrustNativeLibrary_nativeInitPlatform<'local>(",
                ),
                (
                    "private external fun nativeWarmUp()",
                    "fn Java_dev_frust_FrustNativeLibrary_nativeWarmUp<'local>(",
                ),
            ] {
                assert!(kotlin.contains(declared), "{declared}");
                assert!(glue.contains(export), "{export}");
            }
        }

        #[test]
        fn a_deferred_warm_up_is_owed_once() {
            let warm_up = DeferredWarmUp::new();
            warm_up.defer();
            assert!(warm_up.take());
            assert!(!warm_up.take(), "a recreated Activity owes nothing");
        }
    }
}

// The stylus editor rectangle: logical bounds to the physical px a touch position uses,
// host-tested; only the (Android-only) accessibility module calls it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod editor_rect {
    /// `[x0, y0, x1, y1]` in logical px as `[x, y, width, height]` in physical px.
    /// `scale` is already sanitized. `None` when a value is not finite as an `f32`
    /// or the rectangle has no area (what a pod with a non-finite transform reports).
    pub(crate) fn physical_editor_rect(bounds: [f64; 4], scale: f64) -> Option<[f32; 4]> {
        let [x0, y0, x1, y1] = bounds;
        let rect = [x0, y0, x1 - x0, y1 - y0].map(|v| (v * scale) as f32);
        let usable = rect.iter().all(|v| v.is_finite()) && rect[2] > 0.0 && rect[3] > 0.0;
        usable.then_some(rect)
    }

    #[cfg(test)]
    mod tests {
        use super::physical_editor_rect;

        #[test]
        fn logical_bounds_become_physical_origin_and_size() {
            assert_eq!(
                physical_editor_rect([16.0, 24.0, 120.0, 72.0], 2.75),
                Some([44.0, 66.0, 286.0, 132.0])
            );
        }

        /// A field scrolled partly above the viewport keeps its negative origin.
        #[test]
        fn a_negative_origin_is_kept() {
            assert_eq!(
                physical_editor_rect([-8.0, -20.0, 92.0, 28.0], 2.0),
                Some([-16.0, -40.0, 200.0, 96.0])
            );
        }

        #[test]
        fn non_finite_input_gives_none() {
            for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                for slot in 0..4 {
                    let mut bounds = [16.0, 24.0, 120.0, 72.0];
                    bounds[slot] = bad;
                    assert_eq!(physical_editor_rect(bounds, 2.0), None, "{bad} at {slot}");
                }
                assert_eq!(physical_editor_rect([0.0, 0.0, 1.0, 1.0], bad), None);
            }
        }

        /// Finite in `f64`, infinite once narrowed to the `f32` the wire carries.
        #[test]
        fn a_value_past_f32_gives_none() {
            assert_eq!(physical_editor_rect([0.0, 0.0, 1e300, 1.0], 2.0), None);
        }

        #[test]
        fn a_rectangle_without_area_gives_none() {
            assert_eq!(physical_editor_rect([5.0, 5.0, 5.0, 9.0], 2.0), None);
            assert_eq!(physical_editor_rect([5.0, 9.0, 8.0, 5.0], 2.0), None);
        }
    }
}

// Each published node's description (a semantics hint), by AccessKit node id: the
// accessibility delegate reads it because accesskit_android publishes none.
// Host-tested; only the (Android-only) accessibility module fills it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod node_descriptions {
    use std::collections::BTreeMap;

    /// A node's own live setting, as the node's data carries it: never the one a
    /// screen reader sees it inherit from a live container.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum OwnLive {
        Off,
        Polite,
        Assertive,
    }

    /// The description to store for a node. A node that is itself a live region
    /// has none: its spoken text is its label. A node inside one sets no live
    /// value of its own and keeps its description.
    pub(crate) fn stored_description(
        own_live: Option<OwnLive>,
        description: Option<&str>,
    ) -> Option<&str> {
        match own_live {
            Some(OwnLive::Polite | OwnLive::Assertive) => None,
            Some(OwnLive::Off) | None => description.filter(|text| !text.is_empty()),
        }
    }

    /// The descriptions [`stored_description`] kept from the last published tree.
    #[derive(Debug, Default)]
    pub(crate) struct NodeDescriptions(BTreeMap<u64, String>);

    impl NodeDescriptions {
        /// Take `nodes`, the whole tree as `(node id, own live setting,
        /// description)`, in place of everything held. Every publish is a full
        /// tree, so a removed node or a cleared description leaves nothing
        /// behind.
        pub(crate) fn replace_all<'a>(
            &mut self,
            nodes: impl IntoIterator<Item = (u64, Option<OwnLive>, Option<&'a str>)>,
        ) {
            self.0 = nodes
                .into_iter()
                .filter_map(|(id, own_live, description)| {
                    let description = stored_description(own_live, description)?;
                    Some((id, description.to_owned()))
                })
                .collect();
        }

        pub(crate) fn get(&self, id: u64) -> Option<&str> {
            self.0.get(&id).map(String::as_str)
        }

        /// Whether no node has a description: nothing is worth a probe then.
        pub(crate) fn is_empty(&self) -> bool {
            self.0.is_empty()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{NodeDescriptions, OwnLive, stored_description};

        /// A publish in which no node sets a live value.
        fn publish(store: &mut NodeDescriptions, nodes: &[(u64, Option<&str>)]) {
            store.replace_all(nodes.iter().map(|&(id, text)| (id, None, text)));
        }

        fn published(nodes: &[(u64, Option<&str>)]) -> NodeDescriptions {
            let mut store = NodeDescriptions::default();
            publish(&mut store, nodes);
            store
        }

        #[test]
        fn a_published_description_is_held_by_node_id() {
            let store = published(&[(1, None), (5, Some("Sign in first"))]);
            assert_eq!(store.get(5), Some("Sign in first"));
            assert_eq!(store.get(1), None);
            assert!(!store.is_empty());
        }

        #[test]
        fn a_later_tree_inserts_and_updates() {
            let mut store = published(&[(5, Some("Sign in first"))]);
            publish(
                &mut store,
                &[(5, Some("No network")), (6, Some("Opens a menu"))],
            );
            assert_eq!(store.get(5), Some("No network"));
            assert_eq!(store.get(6), Some("Opens a menu"));
        }

        #[test]
        fn a_cleared_or_empty_description_is_dropped() {
            let mut store = published(&[(5, Some("Sign in first")), (6, Some("Opens a menu"))]);
            publish(&mut store, &[(5, None), (6, Some(""))]);
            assert_eq!(store.get(5), None);
            assert_eq!(store.get(6), None);
            assert!(store.is_empty());
        }

        #[test]
        fn a_removed_node_is_dropped() {
            let mut store = published(&[(5, Some("Sign in first")), (6, Some("Opens a menu"))]);
            publish(&mut store, &[(6, Some("Opens a menu"))]);
            assert_eq!(store.get(5), None);
            assert_eq!(store.get(6), Some("Opens a menu"));
        }

        #[test]
        fn a_replaced_tree_keeps_nothing_of_the_old_one() {
            let mut store = published(&[(5, Some("Sign in first"))]);
            publish(&mut store, &[(u64::MAX, None)]);
            assert_eq!(store.get(5), None);
            assert!(store.is_empty());
        }

        #[test]
        fn an_unknown_id_has_none() {
            assert_eq!(published(&[(5, Some("Sign in first"))]).get(9), None);
            assert_eq!(NodeDescriptions::default().get(5), None);
        }

        #[test]
        fn a_node_that_is_itself_a_live_region_stores_no_description() {
            for live in [OwnLive::Polite, OwnLive::Assertive] {
                assert_eq!(stored_description(Some(live), Some("Newest last")), None);
                let mut store = NodeDescriptions::default();
                store.replace_all([(5, Some(live), Some("Newest last"))]);
                assert_eq!(store.get(5), None, "{live:?}");
                assert!(store.is_empty(), "nothing to probe for: {live:?}");
            }
        }

        #[test]
        fn a_node_that_is_no_live_region_stores_its_description() {
            for live in [None, Some(OwnLive::Off)] {
                assert_eq!(
                    stored_description(live, Some("allow always")),
                    Some("allow always")
                );
                let mut store = NodeDescriptions::default();
                store.replace_all([(5, live, Some("allow always"))]);
                assert_eq!(store.get(5), Some("allow always"), "{live:?}");
            }
        }

        /// A live container and what is inside it: only the container's own
        /// description is withheld.
        #[test]
        fn a_mixed_tree_stores_what_the_decision_returns_for_each_node() {
            let tree = [
                (1, Some(OwnLive::Polite), Some("Newest last")),
                (2, None, Some("allow once")),
                (3, None, Some("allow always")),
                (4, Some(OwnLive::Off), Some("Opens a menu")),
                (5, Some(OwnLive::Assertive), Some("Retrying")),
                (6, None, None),
                (7, None, Some("")),
            ];
            let mut store = NodeDescriptions::default();
            store.replace_all(tree);
            for (id, live, description) in tree {
                assert_eq!(store.get(id), stored_description(live, description), "{id}");
            }
            assert_eq!(store.get(1), None);
            assert_eq!(store.get(2), Some("allow once"));
            assert_eq!(store.get(3), Some("allow always"));
            assert_eq!(store.get(4), Some("Opens a menu"));
            assert_eq!(store.get(5), None);
        }
    }
}

// The accessibility node probe: the delegate's `ACTION_FOCUS` question about one
// virtual view id, and the answer it takes back. Host-tested; only the
// (Android-only) accessibility module drives it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod node_probe {
    /// One bridge's probe. Node ids are AccessKit's, as integers.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum NodeProbe {
        /// No probe in flight: every request is enqueued.
        #[default]
        Idle,
        /// The delegate is about to send the probe's `Focus` request.
        Armed,
        /// The probe's `Focus` request named this node.
        Captured(u64),
    }

    impl NodeProbe {
        /// Arm the probe, unless no node has a custom action or a description:
        /// there is nothing to ask about then.
        pub(crate) fn arm(&mut self, has_custom_actions: bool, has_descriptions: bool) -> bool {
            let wanted = has_custom_actions || has_descriptions;
            if wanted {
                *self = Self::Armed;
            }
            wanted
        }

        /// Record an armed probe's target. `focus_target` is the node a `Focus`
        /// request names, `None` for any other request. `true` when the request
        /// was the probe and must not be enqueued.
        pub(crate) fn capture(&mut self, focus_target: Option<u64>) -> bool {
            match focus_target {
                Some(node) if *self == Self::Armed => {
                    *self = Self::Captured(node);
                    true
                }
                _ => false,
            }
        }

        /// The node the probe captured, always leaving it idle.
        pub(crate) fn take(&mut self) -> Option<u64> {
            match std::mem::take(self) {
                Self::Captured(node) => Some(node),
                Self::Idle | Self::Armed => None,
            }
        }
    }

    /// The probed node's answer as the delegate reads it: `[description,
    /// androidId, label, ..]`, the description empty when the node has none.
    /// `None` when the node has neither.
    pub(crate) fn probe_reply(
        description: Option<&str>,
        actions: &[(i32, String)],
    ) -> Option<Vec<String>> {
        if description.is_none() && actions.is_empty() {
            return None;
        }
        let pairs = actions
            .iter()
            .flat_map(|(id, label)| [id.to_string(), label.clone()]);
        Some(
            std::iter::once(description.unwrap_or_default().to_owned())
                .chain(pairs)
                .collect(),
        )
    }

    #[cfg(test)]
    mod tests {
        use super::{NodeProbe, probe_reply};
        use crate::node_descriptions::NodeDescriptions;

        fn actions() -> Vec<(i32, String)> {
            vec![(70, "Delete".to_owned()), (71, "Archive".to_owned())]
        }

        #[test]
        fn an_armed_probe_captures_a_focus_request_and_does_not_enqueue() {
            let mut probe = NodeProbe::default();
            assert!(probe.arm(true, false));
            assert!(probe.capture(Some(5)), "captured, so not enqueued");
            assert_eq!(probe, NodeProbe::Captured(5));
            assert!(!probe.capture(Some(6)), "one probe captures one request");
            assert_eq!(probe.take(), Some(5));
        }

        #[test]
        fn an_idle_probe_leaves_focus_to_be_enqueued() {
            let mut probe = NodeProbe::default();
            assert!(!probe.capture(Some(5)));
            assert_eq!(probe, NodeProbe::Idle);
        }

        #[test]
        fn an_armed_probe_ignores_any_other_request() {
            let mut probe = NodeProbe::default();
            assert!(probe.arm(true, true));
            assert!(!probe.capture(None));
            assert_eq!(probe, NodeProbe::Armed);
        }

        #[test]
        fn take_resets_the_probe() {
            let mut probe = NodeProbe::default();
            assert!(probe.arm(true, false));
            assert!(probe.capture(Some(5)));
            let _ = probe.take();
            assert_eq!(probe, NodeProbe::Idle);
            assert!(!probe.capture(Some(5)), "the next Focus is a real one");
            // An armed probe that captured nothing is reset too.
            assert!(probe.arm(true, false));
            assert_eq!(probe.take(), None);
            assert_eq!(probe, NodeProbe::Idle);
        }

        #[test]
        fn a_stale_take_returns_nothing() {
            let mut probe = NodeProbe::default();
            assert_eq!(probe.take(), None);
            assert!(probe.arm(false, true));
            assert!(probe.capture(Some(5)));
            assert_eq!(probe.take(), Some(5));
            assert_eq!(probe.take(), None);
        }

        #[test]
        fn one_probe_yields_the_actions_and_the_description_of_its_node() {
            let mut descriptions = NodeDescriptions::default();
            descriptions.replace_all([(5, None, Some("Sign in first")), (6, None, Some("Other"))]);
            let mut probe = NodeProbe::default();
            assert!(probe.arm(true, !descriptions.is_empty()));
            assert!(probe.capture(Some(5)));
            let node = probe.take().expect("captured");
            assert_eq!(
                probe_reply(descriptions.get(node), &actions()),
                Some(
                    ["Sign in first", "70", "Delete", "71", "Archive"]
                        .map(str::to_owned)
                        .to_vec()
                )
            );
        }

        #[test]
        fn a_reply_carries_whichever_of_the_two_the_node_has() {
            assert_eq!(
                probe_reply(Some("Sign in first"), &[]),
                Some(vec!["Sign in first".to_owned()])
            );
            assert_eq!(
                probe_reply(None, &actions()[..1]),
                Some(["", "70", "Delete"].map(str::to_owned).to_vec())
            );
            assert_eq!(probe_reply(None, &[]), None);
        }

        #[test]
        fn a_tree_with_only_descriptions_or_only_actions_arms() {
            for (custom, described) in [(false, true), (true, false)] {
                let mut probe = NodeProbe::default();
                assert!(probe.arm(custom, described));
                assert_eq!(probe, NodeProbe::Armed);
            }
        }

        #[test]
        fn a_tree_with_neither_does_not_arm() {
            let mut probe = NodeProbe::default();
            assert!(!probe.arm(false, false));
            assert_eq!(probe, NodeProbe::Idle);
            assert!(!probe.capture(Some(5)), "Focus is enqueued as usual");
        }
    }
}

// The logger level: the `debug.frust.log` property, else the build's default — the parser is
// host-tested; the property read inside it is Android-only.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod log_level;

// The panic hook: logs a panic's message and location to logcat before the abort. The
// formatting is host-tested; it is installed from `JNI_OnLoad`.
mod panic_hook;

#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
pub mod jni_glue;
// Debug-only pthread key count; see the module comment for how it is taken.
#[cfg(all(target_os = "android", debug_assertions))]
mod tls_keys;

// Re-exports the macro-generated `extern "system" fn`s reach for, so a generated
// app only needs to depend on `frust` (which re-exports `android_app!`), never
// on `jni`/`frust-shell-common`/`frust-shell-android` directly. The
// platform-agnostic erasure lives in `frust-shell-common`; it is surfaced
// through `$crate` here so the macro's `$crate::new_boxed_app`/
// `$crate::new_boxed_app_with`/`$crate::AppTree` paths resolve. Android-only: the
// macro body is never expanded off-Android (its call site is
// `#[cfg(target_os = "android")]`).
#[cfg(target_os = "android")]
#[doc(hidden)]
pub use frust_shell_common::{AppTree, new_boxed_app_with};

/// Re-exported `jni` types used verbatim by [`android_app!`]'s expansion.
///
/// Referencing them through `$crate::__jni` keeps the generated `extern` symbols
/// free of any assumption that the app crate depends on `jni` directly.
#[cfg(target_os = "android")]
#[doc(hidden)]
pub mod __jni {
    // `EnvUnowned` is the FFI-safe env type for native-method arguments in
    // `jni` 0.22 (the bare `JNIEnv` alias is deprecated). For the surface/touch
    // exports we only read its raw pointer to hand to the NDK; the IME exports
    // additionally call the JNI string API through it (`EnvUnowned::with_env`) to
    // read/return a `java.lang.String` — see [`crate::jni_glue`].
    pub use jni::EnvUnowned;
    pub use jni::objects::{JClass, JFloatArray, JObject, JString};
    pub use jni::sys::{jboolean, jfloat, jfloatArray, jint, jlong, jobjectArray, jstring};
}

/// Bind a generated app's `State`/`build` to the fixed Android JNI exports
/// (a Makepad `app_main!` precedent).
///
/// Stamps out the `Java_dev_frust_FrustSurfaceView_native*` symbols
/// the Kotlin `FrustSurfaceView` declares `external`, each delegating to the
/// non-generic runtime in [`jni_glue`]. `nativeInit` constructs the app's erased
/// view tree from a state factory and `$build`; the rest operate on the
/// opaque `jlong` handle. The three IME exports (`nativeImeApply`,
/// `nativeImeState`, `nativeImeAction`) carry the soft-keyboard
/// state-sync contract: Kotlin pushes a whole editing state in
/// (`nativeImeApply`), pulls the reconciled state back out (`nativeImeState`), and
/// forwards an editor action (Enter) via `nativeImeAction`. Beside them,
/// `nativeImeEditorRect` answers where the focused editor sits, for a stylus
/// stroke that starts on it. `nativeSetAppearance`
/// flips the app's theme brightness from the platform's dark-mode
/// preference, and `nativeSetReduceMotion` does the same for the platform's
/// reduced-motion accessibility preference (a different sensor over the same
/// transport — `Settings.Global.ANIMATOR_DURATION_SCALE`, not
/// `Configuration`). `nativeAppIsDark` is the read half of the appearance
/// seam: it returns whether the app's currently active theme is dark, so
/// Kotlin's status-bar icon contrast can follow the APP's resolved theme
/// (which an app-forced `frust::set_app_theme` override may have pinned away
/// from the platform's own preference) instead of re-reading
/// `Configuration.uiMode` directly. `nativeStatusBarIconsAreLight` answers the
/// status bar's icon colour alone, which `frust::set_status_bar_style` can set
/// apart from the theme. `nativeOnDeepLink` delivers a cold-start/running
/// platform deep link into the process-wide deep-link source.
/// `nativeInitAccessibility` attaches the accesskit Android
/// adapter to the host view. Further exports:
/// `nativeOnInsetsChanged` delivers the platform window insets (SafeArea),
/// `nativeOnDisplayFeatures` the display's folds and cutouts, and
/// `nativeOnBackPress` routes a hardware/gesture back press through the framework
/// (returning whether it consumed it). `nativeOnSurfaceChanged` also gained a
/// trailing `density` argument alongside these. `nativeSystemUiState`
/// returns the app-facing `frust::set_system_ui_mode` override slot's
/// packed `(generation, mode)` state for a per-frame Kotlin poll. Two more,
/// additive over those seventeen: `nativeSetSurfaceMode`
/// latches a translucent GPU surface pre-init (a one-way opt-in — see
/// `frust_shell_common::surface_mode`'s module docs), and
/// `nativePlatformViewCommands` returns the native-sibling-compositor command
/// backlog (the differ) as JSON for Kotlin's own per-frame poll, mirroring
/// `nativeSystemUiState`'s generation-gated shape but JSON-encoded (the
/// `ViewCommand` vocabulary) rather than packed into a `jlong`. One more:
/// `nativeSetFrameTimeline` pushes the Choreographer frame
/// timeline's `expectedPresentationTimeNanos − frameTimeNanos` (API 33+, the
/// one signal only the JVM side can read) into the scroll-sync tail — additive
/// and optional, `0`/never-called leaves the platform-view release path
/// gate-only. Three more carry accessibility custom actions and node
/// descriptions, neither of which the pinned accesskit_android publishes:
/// `nativeA11yArmCustomActions`, `nativeA11yTakeCustomActions` and
/// `nativeA11yPerformCustomAction`, called by the vendored `Delegate.java`
/// through `FrustSurfaceView`.
/// `nativeInit` also
/// initializes the process-wide [`frust_reactive::ReactiveRuntime`] (see
/// [`jni_glue::native_init`]) before the state factory runs, so a `State`'s own
/// construction may already create signals/controllers.
///
/// The macro is defined on every target but only *expands* to real code where
/// its call site is gated, e.g. in the generated `src/lib.rs`:
///
/// ```ignore
/// #[cfg(target_os = "android")]
/// frust::android_app!(AppState, move |s| frust::AnyView::new(root.build(s)));
/// ```
///
/// Two forms:
/// - `android_app!($state_ty, $build)` — `$state_ty` must implement
///   [`Default`]; the state is built via `<$state_ty as Default>::default`.
/// - `android_app!($state_ty, $state_init, $build)` — `$state_init` is a
///   `FnOnce() -> $state_ty` factory (e.g. a closure or a bare function path
///   like `MyState::new`), for a `State` that doesn't implement `Default`. The
///   2-arg form delegates to this one.
///
/// Either form may be prefixed with `@pre_init $pre;`, where `$pre` is a
/// `()`-typed expression the generated `nativeInit` evaluates first, inside
/// `jni_glue::native_init`'s panic guard and before it adopts the GPU device or
/// builds the app — the earliest point app code runs. A panic in it is logged
/// and `nativeInit` returns `0`, like a failed init. `frust::app!`'s `gpu_features = { .. }` key
/// uses it to request optional device features. A pre-built device lacking a
/// requested feature its adapter offers is rebuilt (`gpu` feature).
///
/// `$build` is the root component's build closure, a `FnMut(&mut State) -> impl View<State>` that returns any `View<State>`; since a `Component::build` result's opaque type captures the borrows, it must be erased with `AnyView::new` before passing it to the macro (`move |s| frust::AnyView::new(root.build(s))`).
#[macro_export]
macro_rules! android_app {
    // `$(@pre_init $pre:expr;)?` is empty for every invocation that does not
    // name it, so those expand exactly as before the hook existed.
    ($(@pre_init $pre:expr;)? $state_ty:ty, $build:expr $(,)?) => {
        $crate::android_app!(
            $(@pre_init $pre;)?
            $state_ty,
            <$state_ty as ::core::default::Default>::default,
            $build
        );
    };
    ($(@pre_init $pre:expr;)? $state_ty:ty, $state_init:expr, $build:expr $(,)?) => {
        /// JNI `nativeInit`: create the native handle for one surface.
        ///
        /// `cache_dir` is the app's `context.cacheDir.absolutePath`,
        /// used to persist the wgpu pipeline cache across launches so a warm
        /// start skips Vulkan shader-pipeline compilation. Same export name as
        /// before — the mangled JNI symbol does not encode Java-side params — but
        /// the Kotlin `external` declaration and this signature gained the
        /// `String cacheDir` parameter together (see `FrustSurfaceView`).
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeInit<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            surface: $crate::__jni::JObject<'local>,
            scale: $crate::__jni::jfloat,
            cache_dir: $crate::__jni::JString<'local>,
        ) -> $crate::__jni::jlong {
            $crate::jni_glue::native_init(env, surface, scale, cache_dir, || { $(let () = $pre;)? }, || {
                $crate::new_boxed_app_with::<$state_ty, _, _, _>($state_init, $build)
            })
        }

        /// JNI `nativeOnSurfaceChanged`: (re)create or resize the surface.
        ///
        /// `density` is the display's `displayMetrics.density` for this
        /// configuration — a **breaking** signature change from the pre-parity
        /// export (the Kotlin `external` declaration gains the trailing argument
        /// alongside it) so a density-altering config change
        /// re-sanitizes the stored scale used for layout/paint/insets.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnSurfaceChanged<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            surface: $crate::__jni::JObject<'local>,
            width: $crate::__jni::jint,
            height: $crate::__jni::jint,
            density: $crate::__jni::jfloat,
        ) {
            $crate::jni_glue::native_on_surface_changed(
                env, handle, surface, width, height, density,
            )
        }

        /// JNI `nativeOnSurfaceDestroyed`: tear the surface down.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnSurfaceDestroyed<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) {
            $crate::jni_glue::native_on_surface_destroyed(handle)
        }

        /// JNI `nativeOnFrame`: run one Choreographer-driven frame.
        ///
        /// Returns `jboolean`: `false` = a fatal render-thread
        /// failure (first-surface install could not succeed), on which Kotlin's
        /// `doFrame` stops the Choreographer loop. The JNI symbol name is
        /// unchanged; the Kotlin `external` declaration gains the `Boolean` return
        /// in lockstep (the `nativeOnSurfaceChanged`-density precedent).
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnFrame<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            frame_time_nanos: $crate::__jni::jlong,
        ) -> $crate::__jni::jboolean {
            $crate::jni_glue::native_on_frame(handle, frame_time_nanos)
        }

        /// JNI `nativeOnTouch`: deliver one touch contact.
        ///
        /// `action` is the normalised phase code (`0`=down, `1`=move, `2`=up,
        /// `3`=cancel — an ABI shared with the Kotlin `FrustSurfaceView`);
        /// `pointer_id` is that contact's own `MotionEvent.pointerId`; `x`/`y`
        /// are physical view-local pixels. A BREAKING signature change
        /// (`(JIIFF)V`, was `(JIFF)V`) — the Kotlin `external` declaration
        /// gains the `pointerId` argument alongside it, carrying every active
        /// contact rather than only the primary one.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnTouch<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            action: $crate::__jni::jint,
            pointer_id: $crate::__jni::jint,
            x: $crate::__jni::jfloat,
            y: $crate::__jni::jfloat,
        ) {
            $crate::jni_glue::native_on_touch(handle, action, pointer_id, x, y)
        }

        /// JNI `nativeOnContact`: `nativeOnTouch` plus the contact's tool,
        /// pressure, tilt and orientation; `(JIIFFIFFF)V`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnContact<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            action: $crate::__jni::jint,
            pointer_id: $crate::__jni::jint,
            x: $crate::__jni::jfloat,
            y: $crate::__jni::jfloat,
            tool: $crate::__jni::jint,
            pressure: $crate::__jni::jfloat,
            tilt: $crate::__jni::jfloat,
            orientation: $crate::__jni::jfloat,
        ) {
            $crate::jni_glue::native_on_contact(
                handle,
                action,
                pointer_id,
                x,
                y,
                tool,
                pressure,
                tilt,
                orientation,
            )
        }

        /// JNI `nativeOnStart`: activity started; pushes the derived lifecycle state.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnStart<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) {
            $crate::jni_glue::native_on_start(handle)
        }

        /// JNI `nativeOnStop`: activity stopped; pushes the derived lifecycle state.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnStop<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) {
            $crate::jni_glue::native_on_stop(handle)
        }

        /// JNI `nativeOnTrimMemory`: `onTrimMemory`/`onLowMemory`; pushes the mapped
        /// memory-pressure level and trims the render caches on a critical one.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnTrimMemory<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            level: $crate::__jni::jint,
        ) {
            $crate::jni_glue::native_on_trim_memory(handle, level)
        }

        /// JNI `nativeOnWindowFocusChanged`: window focus gained/lost; pushes the
        /// derived lifecycle state.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnWindowFocusChanged<
            'local,
        >(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            has_focus: $crate::__jni::jboolean,
        ) {
            $crate::jni_glue::native_on_window_focus_changed(handle, has_focus)
        }

        /// JNI `nativeOnResume`: activity resumed; pushes the derived lifecycle
        /// state after the foreground work.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnResume<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) {
            $crate::jni_glue::native_on_resume(handle)
        }

        /// JNI `nativeOnPause`: activity paused; pushes the derived lifecycle state before the suspend work.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnPause<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) {
            $crate::jni_glue::native_on_pause(handle)
        }

        /// JNI `nativeOnDestroy`: release the native handle.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnDestroy<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) {
            $crate::jni_glue::native_on_destroy(handle)
        }

        /// JNI `nativeSyncLifecycle`: replays the started, resumed and window-focus
        /// facts onto a handle created after the activity callbacks ran.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeSyncLifecycle<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            started: $crate::__jni::jboolean,
            resumed: $crate::__jni::jboolean,
            focused: $crate::__jni::jboolean,
        ) {
            $crate::jni_glue::native_sync_lifecycle(handle, started, resumed, focused)
        }

        /// JNI `nativeImeApply`: push a whole platform editing state into the
        /// focused widget (the mobile IME state-sync path).
        ///
        /// `text` is the Kotlin mirror `Editable`'s content; the four indices are
        /// **UTF-16 code units** (Java-native) and cross the seam unchanged — the
        /// focused widget converts them to Rust byte offsets.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeImeApply<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            text: $crate::__jni::JString<'local>,
            sel_base: $crate::__jni::jint,
            sel_ext: $crate::__jni::jint,
            comp_base: $crate::__jni::jint,
            comp_ext: $crate::__jni::jint,
        ) {
            $crate::jni_glue::native_ime_apply(
                env, handle, text, sel_base, sel_ext, comp_base, comp_ext,
            )
        }

        /// JNI `nativeImeState`: return the focused widget's published IME surface
        /// as JSON (`active`/text/selection/composing + logical-px caret) for the
        /// Kotlin side to reconcile against its mirror and drive the `IMM`.
        ///
        /// Returns `null` (a null `jstring`) when there is no live native handle.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeImeState<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jstring {
            $crate::jni_glue::native_ime_state(env, handle)
        }

        /// JNI `nativeImeEditorRect`: the focused text editor's rectangle as
        /// `[x, y, width, height]` in physical px, in the space of the view that is
        /// the platform editor (this view, or the hosted surface's view the field
        /// is in). Empty when there is no focused editable, the IME state is
        /// inactive or the rectangle is not finite.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeImeEditorRect<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jfloatArray {
            $crate::jni_glue::native_ime_editor_rect(env, handle)
        }

        /// JNI `nativeImeAction`: forward a soft-keyboard editor action
        /// (`performEditorAction`, e.g. `IME_ACTION_DONE`) as an `Enter` key press
        /// down the focus path.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeImeAction<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            action: $crate::__jni::jint,
        ) {
            $crate::jni_glue::native_ime_action(handle, action)
        }

        /// JNI `nativeSetAppearance`: flip the app's theme brightness (config/
        /// uiMode change) between light and dark.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeSetAppearance<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            dark: $crate::__jni::jboolean,
        ) {
            $crate::jni_glue::native_set_appearance(handle, dark)
        }

        /// JNI `nativeAppIsDark`: the read half of the appearance seam —
        /// return whether the APP's currently active theme is dark right now,
        /// for Kotlin to drive `updateSystemBarsAppearance` from instead of
        /// re-reading `Configuration.uiMode` directly (the
        /// device and the app can legitimately disagree once an app-forced
        /// `frust::set_app_theme` override or a design system's seeded
        /// default is in play). Additive: older generated Kotlin that never
        /// calls this is unaffected.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeAppIsDark<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jboolean {
            $crate::jni_glue::native_app_is_dark(handle)
        }

        /// JNI `nativeStatusBarIconsAreLight`: whether the status bar's icons
        /// are to be light — the app's `frust::set_status_bar_style` override,
        /// else the theme's brightness. The status bar only; the navigation
        /// bar follows `nativeAppIsDark`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeStatusBarIconsAreLight<
            'local,
        >(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jboolean {
            $crate::jni_glue::native_status_bar_icons_are_light(handle)
        }

        /// JNI `nativeSetReduceMotion`: apply the platform's reduced-motion
        /// accessibility preference (`Settings.Global.ANIMATOR_DURATION_SCALE
        /// == 0`) to the active theme's motion tokens.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeSetReduceMotion<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            reduce: $crate::__jni::jboolean,
        ) {
            $crate::jni_glue::native_set_reduce_motion(handle, reduce)
        }

        /// JNI `nativeSetTextScale`: apply the platform's font-size preference
        /// (effective scale at body size) to the active theme's type scale.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeSetTextScale<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            scale: $crate::__jni::jfloat,
        ) {
            $crate::jni_glue::native_set_text_scale(handle, scale)
        }

        /// JNI `nativeOnDeepLink`: deliver a platform deep link (cold-start or
        /// running) into the process-wide deep-link source.
        ///
        /// `url` is the Kotlin `Intent.data` `Uri`'s `toString()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnDeepLink<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            url: $crate::__jni::JString<'local>,
        ) {
            $crate::jni_glue::native_on_deep_link(env, handle, url)
        }

        /// JNI `nativeInitAccessibility`: attach the accesskit Android adapter to
        /// the host `FrustSurfaceView`.
        ///
        /// `view` is the host `View` (`this`); called once by Kotlin's
        /// `surfaceCreated` right after `nativeInit`. Best-effort and isolated in
        /// its own guarded entry so an a11y-init failure never blocks startup.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeInitAccessibility<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            view: $crate::__jni::JObject<'local>,
        ) {
            $crate::jni_glue::native_init_accessibility(env, handle, view)
        }

        /// JNI `nativeA11yArmCustomActions`: arm the probe the vendored
        /// accessibility delegate runs per node. `false` when no node has a
        /// custom action or a description, so the delegate skips the probe.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeA11yArmCustomActions<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jboolean {
            $crate::jni_glue::native_a11y_arm_custom_actions(handle)
        }

        /// JNI `nativeA11yTakeCustomActions`: the probed node's description and
        /// custom actions as `[description, androidId, label, ..]`, or `null`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeA11yTakeCustomActions<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jobjectArray {
            $crate::jni_glue::native_a11y_take_custom_actions(env, handle)
        }

        /// JNI `nativeA11yPerformCustomAction`: queue the custom action an
        /// Android action id names; `false` when it is unknown or stale.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeA11yPerformCustomAction<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            android_action_id: $crate::__jni::jint,
        ) -> $crate::__jni::jboolean {
            $crate::jni_glue::native_a11y_perform_custom_action(handle, android_action_id)
        }

        /// JNI `nativeOnInsetsChanged`: deliver the platform window insets
        /// (device px).
        ///
        /// The eight `jfloat`s are `view_padding` (`vp_*`: system-bar/cutout
        /// occlusion) then `view_insets` (`vi_*`: the IME area), each l/t/r/b.
        /// Kotlin reads them from `WindowInsetsCompat` in a
        /// `setOnApplyWindowInsetsListener` and forwards them here; the handle
        /// converts device→logical px and pushes them onto the render root.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnInsetsChanged<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            vp_l: $crate::__jni::jfloat,
            vp_t: $crate::__jni::jfloat,
            vp_r: $crate::__jni::jfloat,
            vp_b: $crate::__jni::jfloat,
            vi_l: $crate::__jni::jfloat,
            vi_t: $crate::__jni::jfloat,
            vi_r: $crate::__jni::jfloat,
            vi_b: $crate::__jni::jfloat,
        ) {
            $crate::jni_glue::native_on_insets_changed(
                handle, vp_l, vp_t, vp_r, vp_b, vi_l, vi_t, vi_r, vi_b,
            )
        }

        /// JNI `nativeOnDisplayFeatures`: deliver the display's folds and
        /// cutouts, in physical px in the surface view's own coordinates (which
        /// differ from window coordinates when native app chrome pads the root).
        ///
        /// `pack` holds ten floats per feature: `x, y, width, height`, four
        /// margins (left, top, right, bottom), `kind` (`0` fold, `1` cutout)
        /// and `active` (`0` or `1`). An empty array means no features.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnDisplayFeatures<'local>(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            pack: $crate::__jni::JFloatArray<'local>,
        ) {
            $crate::jni_glue::native_on_display_features(env, handle, pack)
        }

        /// JNI `nativeOnBackPress`: the Android back contract. Returns
        /// `JNI_TRUE` when the framework
        /// consumed the press (it will pop on the next rebuild — Kotlin must not
        /// finish the activity), `JNI_FALSE` when it should fall through to the
        /// default `OnBackPressedDispatcher` (activity finish). The generated
        /// template's `MainActivity` registers an **always-enabled**
        /// `OnBackPressedCallback` that calls this via
        /// `FrustSurfaceView.dispatchBackPress()`; on a `false` return it
        /// momentarily disables itself, re-dispatches `onBackPressed()` to fall
        /// through to the platform default, then re-enables — the standard
        /// consume-or-fall-through idiom (the callback's `isEnabled` is NOT bound
        /// to the framework's `handles_back` answer; the Rust side owns that
        /// decision per call).
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeOnBackPress<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jboolean {
            $crate::jni_glue::native_on_back_press(handle)
        }

        /// JNI `nativeSystemUiState`: return the process-wide system-UI
        /// override slot's packed `(generation, mode)` state for
        /// Kotlin's `doFrame` to poll each frame, generation-gated like
        /// `nativeImeState`'s established per-frame-poll idiom, and apply via
        /// `WindowInsetsControllerCompat` on change (the Kotlin
        /// decoder). Additive: older generated Kotlin that never calls this is
        /// unaffected.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeSystemUiState<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jlong {
            $crate::jni_glue::native_system_ui_state(handle)
        }

        /// JNI `nativeFocusGeneration`: the focus/IME session generation — a
        /// counter over changes to the published focus/IME surface. Retained
        /// for Kotlin generated before `nativeFocusEpoch`, which is what the
        /// embedding's clipboard resolver binds to now: this one stands still
        /// when focus crosses between two fields that publish alike, and moves
        /// for an edit that never left the field (see
        /// `jni_glue::native_focus_generation`). A missing handle returns `0`,
        /// which is ALSO a reachable live value here — do not read this
        /// export's `0` as "no session". Additive: older generated Kotlin that
        /// never calls this is unaffected.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeFocusGeneration<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jlong {
            $crate::jni_glue::native_focus_generation(handle)
        }

        /// JNI `nativeFocusEpoch`: the live focus session's identity, so the
        /// Kotlin clipboard resolver can bind an async URI-backed paste to the
        /// session that asked for it. `EditCommand::Paste` is focus-routed, so
        /// a slow `ContentProvider`'s answer would otherwise land in whatever
        /// field holds focus when it arrives. It advances once per honoured claim (an
        /// `EventCtx::request_focus` or a traversal grant) and once per session release, so a Tab
        /// step that lands from a live session moves it by two (by one from none) and one that lands nowhere leaves it unchanged. It moves
        /// when focus crosses
        /// fields (published surface or not) and stands still through an edit
        /// inside one session. A missing handle returns `0`, which no live
        /// root ever reports (see `jni_glue::native_focus_epoch`). Additive:
        /// older generated Kotlin that never calls this is unaffected.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeFocusEpoch<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jlong {
            $crate::jni_glue::native_focus_epoch(handle)
        }

        /// JNI `nativeFocusHolderEpoch`: the focus holder's generation, which
        /// the Kotlin IME poll restarts input on. It moves when a different
        /// widget takes focus or the session ends, never when the focused field
        /// claims focus again (see `jni_glue::native_focus_holder_epoch`). A
        /// missing handle returns `0`, which no live root ever reports.
        /// Additive: older generated Kotlin that never calls this is unaffected.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeFocusHolderEpoch<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jlong {
            $crate::jni_glue::native_focus_holder_epoch(handle)
        }

        /// JNI `nativeSetSurfaceMode`: latch a translucent (alpha-channel) GPU
        /// surface before it is created. Takes no
        /// handle — a process-wide, pre-init-only opt-in the generated glue
        /// calls BEFORE `nativeInit`; a call after a
        /// surface already exists in this process is logged and has no
        /// effect on it.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeSetSurfaceMode<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            translucent: $crate::__jni::jboolean,
        ) {
            $crate::jni_glue::native_set_surface_mode(translucent)
        }

        /// JNI `nativePlatformViewCommands`: return the native-sibling-
        /// compositor command backlog (the differ) as JSON for
        /// Kotlin's per-frame poll.
        /// `ack_generation` round-trips the generation Kotlin's own last
        /// poll returned (`0` on the first call); returns `null` on the
        /// no-change fast path or a missing handle.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativePlatformViewCommands<
            'local,
        >(
            env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            ack_generation: $crate::__jni::jlong,
        ) -> $crate::__jni::jstring {
            $crate::jni_glue::native_platform_view_commands(env, handle, ack_generation)
        }

        /// JNI `nativeSetFrameTimeline`: push this tick's Choreographer
        /// frame-timeline delta (`expectedPresentationTimeNanos −
        /// frameTimeNanos`, API 33+) into the scroll-sync tail.
        /// `0` means "no sample" — below API 33, or no platform view is
        /// hosted, in which case Kotlin never samples the timeline at all —
        /// and leaves the platform-view release path gate-only. The value is
        /// only ever a hold *depth* input; nothing about correctness depends
        /// on it.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeSetFrameTimeline<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
            expected_present_delta_nanos: $crate::__jni::jlong,
        ) {
            $crate::jni_glue::native_set_frame_timeline(handle, expected_present_delta_nanos)
        }

        /// JNI `nativeFrameSync`: one crossing per frame that packs which of
        /// the per-frame polls (IME state, clipboard write/paste, system-UI
        /// generation, app brightness) have anything to report. Additive: the
        /// five exports it gates are unchanged and Kotlin still calls them
        /// for the bits that are set.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativeFrameSync<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
            handle: $crate::__jni::jlong,
        ) -> $crate::__jni::jlong {
            $crate::jni_glue::native_frame_sync(handle)
        }

        /// JNI `nativePerfTrace`: whether this build's `perf-trace`
        /// instrumentation is live, so Kotlin arms its per-frame poll timers
        /// (the `frust-perf jni` line) only when someone can read them.
        /// Additive and read once per process; a build without `perf-trace`
        /// answers `false` as a compile-time constant.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_frust_FrustSurfaceView_nativePerfTrace<'local>(
            _env: $crate::__jni::EnvUnowned<'local>,
            _class: $crate::__jni::JClass<'local>,
        ) -> $crate::__jni::jboolean {
            $crate::jni_glue::native_perf_trace()
        }
    };
}
