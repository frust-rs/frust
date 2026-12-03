//! Accessibility: the accesskit Android adapter this handle attaches to the
//! host `FrustSurfaceView`, the two UI-thread-shared channels its handlers talk
//! to the frame loop through, and the handle's attach/drain/publish arms.
//!
//! It also carries the custom-action bridge ([`A11yBridge`]): accesskit_android
//! 0.9.1 lists no custom actions on an `AccessibilityNodeInfo`, so the vendored
//! `Delegate.java` adds them itself through three natives keyed by the handle
//! value (see [`AndroidAppHandle::a11y_arm_custom_actions`]).

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};

use accesskit_android::InjectingAdapter;
use accesskit_android::jni as ak_jni;
use frust_core::SemanticsUpdate;
use frust_core::accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role,
    Toggled, TreeId, TreeUpdate,
};
use frust_shell_common::{sanitize_scale, tree_update_from_parts};

use super::AndroidAppHandle;
use super::input::under_root_owner;
use crate::ffi_support::CustomActionInterner;

/// Per-handle accessibility state: the injecting accesskit Android
/// adapter plus the two UI-thread-shared channels its handlers use to talk to
/// the frame loop.
///
/// # Threading model (verified against `accesskit_android` 0.9.1)
///
/// Every accesskit callback into this shell — `request_initial_tree` (via
/// `AccessibilityNodeProvider.createAccessibilityNodeInfo`/`findFocus`) and
/// `do_action` (via `performAction`) — is dispatched by the Android
/// accessibility framework on the app's **main (UI) thread**, the very thread
/// the Choreographer frame loop and JNI touch/IME entry points already run on.
/// So there is no true concurrency: the `Mutex`es below carry only the
/// `Send` bound the `ActionHandler`/`ActivationHandler` traits require (both are
/// `Send + 'static` and owned by the adapter), never real contention. Crucially,
/// neither handler ever touches the [`AndroidAppHandle`]: `do_action` only
/// enqueues, and the `&mut self` frame pass drains that queue and calls
/// [`AppTree::perform_accessibility_action`](frust_shell_common::AppTree::perform_accessibility_action)
/// itself — so an assistive-tech action can never alias the handle mid-frame.
///
/// Since 0.9 `InjectingAdapter::update_if_active` may be called from any thread
/// (it attaches the caller to the JVM and posts to the UI thread); this shell
/// still calls it on the UI thread only, which that contract permits.
pub(super) struct AndroidA11y {
    /// The accesskit_android injecting adapter. On construction it attaches a
    /// `View.AccessibilityDelegate` + `OnHoverListener` to the host
    /// `FrustSurfaceView` (posted to the UI thread), and it pushes
    /// `TreeUpdate`s via [`InjectingAdapter::update_if_active`]. Every push is a
    /// cheap no-op until a screen reader activates the tree.
    adapter: InjectingAdapter,
    /// Actions requested by assistive tech: pushed by the adapter's
    /// `ActionHandler` ([`ForgeActionHandler::do_action`]) and drained by the
    /// frame loop ([`AndroidAppHandle::apply_pending_accessibility_actions`]).
    pending_actions: Arc<Mutex<VecDeque<ActionRequest>>>,
    /// The latest full accessibility tree, published by the frame loop and read
    /// by the adapter's `ActivationHandler`
    /// ([`ForgeActivationHandler::request_initial_tree`]) the moment a screen
    /// reader activates, so it sees real content instead of the adapter's
    /// placeholder window. `None` until the first post-layout semantics pass.
    tree_snapshot: Arc<Mutex<Option<TreeUpdate>>>,
    /// The custom-action bridge, shared with [`ForgeActionHandler`] and, by a
    /// [`Weak`] in [`BRIDGES`], with the custom-action natives.
    bridge: Arc<Mutex<A11yBridge>>,
    /// The semantics generation last assembled and pushed, so the frame loop
    /// skips reassembling+re-pushing an unchanged tree (via
    /// [`AppTree::semantics_if_changed`](frust_shell_common::AppTree::semantics_if_changed)).
    last_pushed_gen: u64,
    /// The sanitised density the last pushed tree's root was scaled by. A
    /// density change rides `surfaceChanged` without bumping the semantics
    /// generation, so a push is forced whenever this differs from the frame's
    /// density; otherwise TalkBack's focus rects would keep the old scale
    /// until some unrelated semantics change.
    last_pushed_scale: f64,
}

impl AndroidA11y {
    /// Build the adapter and its shared channels, attaching accessibility to
    /// `host` (the `FrustSurfaceView`). Contains no `unsafe`: the raw-pointer
    /// bridge from this shell's `jni` 0.22 to accesskit_android's `jni` 0.21
    /// lives at the FFI boundary in [`crate::jni_glue::native_init_accessibility`];
    /// this method receives already-bridged references.
    ///
    /// [`InjectingAdapter::new`] can panic on a JNI error (e.g. a missing
    /// `dev.accesskit.android.Delegate` class); the caller's `guard` wrapper
    /// catches it, leaving the handle with no a11y rather than failing.
    fn new(env: &mut ak_jni::JNIEnv, host: &ak_jni::objects::JObject) -> Self {
        let pending_actions: Arc<Mutex<VecDeque<ActionRequest>>> =
            Arc::new(Mutex::new(VecDeque::new()));
        let tree_snapshot: Arc<Mutex<Option<TreeUpdate>>> = Arc::new(Mutex::new(None));
        let bridge = Arc::new(Mutex::new(A11yBridge::new(
            tree_snapshot.clone(),
            pending_actions.clone(),
        )));
        let adapter = InjectingAdapter::new(
            env,
            host,
            ForgeActivationHandler {
                tree_snapshot: tree_snapshot.clone(),
            },
            ForgeActionHandler {
                pending_actions: pending_actions.clone(),
                bridge: bridge.clone(),
            },
        );
        Self {
            adapter,
            pending_actions,
            tree_snapshot,
            bridge,
            last_pushed_gen: 0,
            last_pushed_scale: 0.0,
        }
    }
}

/// accesskit `ActivationHandler`: hands a newly-activated screen reader the
/// latest full tree the frame loop published (or `None` before the first
/// semantics pass, in which case the adapter serves its own placeholder until
/// the next `update_if_active`). Reads the shared snapshot slot only — never the
/// [`AndroidAppHandle`]. Runs on the Android UI thread.
struct ForgeActivationHandler {
    tree_snapshot: Arc<Mutex<Option<TreeUpdate>>>,
}

impl ActivationHandler for ForgeActivationHandler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.tree_snapshot.lock().ok().and_then(|slot| slot.clone())
    }
}

/// accesskit `ActionHandler`: records a requested action for the frame loop to
/// apply against the retained tree. It only enqueues — being `Send + 'static`
/// and owned by the adapter, it has no access to the [`AndroidAppHandle`], so it
/// cannot alias the `&mut self` frame pass that drains it. Runs on the Android
/// UI thread, the same thread as that frame pass.
///
/// The one exception is the custom-action probe: while [`A11yBridge`] is
/// armed, a `Focus` request is the delegate asking which node a virtual view id
/// names, so it is captured there and never enqueued. `do_action` runs with
/// the adapter's own mutex held, so it takes the bridge lock only to flip the
/// probe and never calls back into the adapter.
struct ForgeActionHandler {
    pending_actions: Arc<Mutex<VecDeque<ActionRequest>>>,
    bridge: Arc<Mutex<A11yBridge>>,
}

impl ActionHandler for ForgeActionHandler {
    fn do_action(&mut self, request: ActionRequest) {
        let captured = self
            .bridge
            .lock()
            .is_ok_and(|mut bridge| bridge.capture(&request));
        if captured {
            return;
        }
        if let Ok(mut queue) = self.pending_actions.lock() {
            queue.push_back(request);
        }
    }
}

/// The custom-action probe's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    /// No probe in flight: every request is enqueued.
    Idle,
    /// The delegate is about to send the probe's `Focus` request.
    Armed,
    /// The probe's `Focus` request named this node.
    Captured(NodeId),
}

/// What the custom-action natives share with the adapter's action handler.
///
/// accesskit_android 0.9.1 exposes no custom actions, and Java sees only a
/// virtual view id while the adapter's id map is crate-private. So the
/// delegate recovers the node by a probe: it arms the bridge, sends the
/// adapter `ACTION_FOCUS` for the virtual view id, and the handler records the
/// target node instead of enqueueing it ([`Self::capture`]). At 0.9.1 that
/// native calls the handler synchronously, changes no other adapter state and
/// raises no event; it calls nothing at all while the tree is a placeholder or
/// the id is unknown, which leaves the probe empty and lists no custom action.
///
/// Each listed action gets an Android id from the interner, and an invoked id
/// is resolved back and checked against the current snapshot before it is
/// queued for the frame loop like any other action.
///
/// Lock order: the adapter's mutex, then this one (in `do_action`); this one,
/// then the snapshot or the queue (in the natives). Nothing holds this lock
/// across a call into the adapter.
pub(super) struct A11yBridge {
    probe: Probe,
    interner: CustomActionInterner,
    tree_snapshot: Arc<Mutex<Option<TreeUpdate>>>,
    pending_actions: Arc<Mutex<VecDeque<ActionRequest>>>,
    /// Whether the last published tree has any node offering a custom
    /// action: the arm native's fast path when none does.
    has_custom: bool,
    /// Whether the empty-probe warning was already logged for this bridge.
    warned_empty_probe: bool,
}

impl A11yBridge {
    fn new(
        tree_snapshot: Arc<Mutex<Option<TreeUpdate>>>,
        pending_actions: Arc<Mutex<VecDeque<ActionRequest>>>,
    ) -> Self {
        Self {
            probe: Probe::Idle,
            interner: CustomActionInterner::default(),
            tree_snapshot,
            pending_actions,
            has_custom: false,
            warned_empty_probe: false,
        }
    }

    /// Arm the probe, unless no node offers a custom action.
    fn arm(&mut self) -> bool {
        if !self.has_custom {
            return false;
        }
        self.probe = Probe::Armed;
        true
    }

    /// Record an armed probe's `Focus` target; `true` when `request` was the
    /// probe and must not be enqueued.
    fn capture(&mut self, request: &ActionRequest) -> bool {
        if self.probe == Probe::Armed && request.action == Action::Focus {
            self.probe = Probe::Captured(request.target_node);
            return true;
        }
        false
    }

    /// Take the probe's result, always leaving it idle: the captured node's
    /// custom actions as `(android id, label)` pairs, or `None` when it offers
    /// none or the probe captured nothing.
    fn take_custom_actions(&mut self) -> Option<Vec<(i32, String)>> {
        let probe = std::mem::replace(&mut self.probe, Probe::Idle);
        let node_id = match probe {
            Probe::Captured(node_id) => node_id,
            Probe::Armed | Probe::Idle => {
                if !self.warned_empty_probe {
                    self.warned_empty_probe = true;
                    log::warn!(
                        "frust-shell-android: the custom-action probe captured no node; \
                         listing no custom actions (accesskit_android behaviour changed?)"
                    );
                }
                return None;
            }
        };
        let snapshot = self.tree_snapshot.lock().ok()?;
        let node = offering_node(snapshot.as_ref()?, node_id)?;
        let interner = &mut self.interner;
        let generation = interner.generation();
        let listed = node
            .custom_actions()
            .iter()
            .map(|action| {
                (
                    interner.intern(node_id.0, action.id),
                    action.description.clone(),
                )
            })
            .collect();
        if interner.generation() != generation {
            log::info!(
                "frust-shell-android: custom-action ids started over; ids listed earlier no \
                 longer resolve"
            );
        }
        Some(listed)
    }

    /// Queue the custom action `android_id` names, if its node still offers
    /// it in the current snapshot.
    fn perform_custom_action(&mut self, android_id: i32) -> bool {
        let Some((node, id)) = self.interner.resolve(android_id) else {
            return false;
        };
        let node_id = NodeId(node);
        let offered = self.tree_snapshot.lock().is_ok_and(|snapshot| {
            snapshot
                .as_ref()
                .and_then(|tree| offering_node(tree, node_id))
                .is_some_and(|node| node.custom_actions().iter().any(|a| a.id == id))
        });
        if !offered {
            return false;
        }
        let Ok(mut queue) = self.pending_actions.lock() else {
            return false;
        };
        queue.push_back(ActionRequest {
            action: Action::CustomAction,
            target_tree: TreeId::ROOT,
            target_node: node_id,
            data: Some(ActionData::CustomAction(id)),
        });
        true
    }
}

/// Whether `node` lists custom actions a screen reader may invoke.
fn offers_custom_actions(node: &Node) -> bool {
    node.supports_action(Action::CustomAction)
        && !node.is_disabled()
        && !node.custom_actions().is_empty()
}

/// The node `id` in `tree`, if it offers custom actions.
fn offering_node(tree: &TreeUpdate, id: NodeId) -> Option<&Node> {
    tree.nodes
        .iter()
        .find(|(node_id, _)| *node_id == id)
        .map(|(_, node)| node)
        .filter(|node| offers_custom_actions(node))
}

/// The custom-action natives' view of each live handle's bridge, keyed by the
/// handle value. The natives only look a key up here and never dereference the
/// handle, so the handlers-never-touch-the-handle invariant above holds for
/// them too. Dead entries are pruned on every insert.
static BRIDGES: Mutex<BTreeMap<i64, Weak<Mutex<A11yBridge>>>> = Mutex::new(BTreeMap::new());

/// The live bridge registered under `key`, if any.
fn bridge_for(key: i64) -> Option<Arc<Mutex<A11yBridge>>> {
    BRIDGES.lock().ok()?.get(&key).and_then(Weak::upgrade)
}

/// Assemble an accesskit [`TreeUpdate`] from a [`SemanticsUpdate`] via the
/// shared [`tree_update_from_parts`], with the root carrying
/// `Affine::scale(scale)`.
///
/// Semantics bounds are logical px, but `accesskit_android` reports
/// `AccessibilityNodeInfo` bounds and reads hover points in the view's physical
/// px, so the density must be stamped on the root. `scale` is the
/// [`sanitize_scale`]d density the frame used for layout and paint. v1 always
/// publishes the whole tree: every node is a "new or changed" entry, `tree`
/// names the root, and `focus` is the focused node or the root fallback
/// ([`SemanticsUpdate::focus_id`]).
fn tree_update_from_semantics(update: SemanticsUpdate, scale: f64) -> TreeUpdate {
    let focus = update.focus_id();
    let mut nodes = update.nodes;
    for (_, node) in &mut nodes {
        publish_radio_selection_as_checked(node);
    }
    tree_update_from_parts(nodes, update.root, focus, scale)
}

/// Android-only: publish a radio's `selected` value as `toggled` instead.
///
/// Radios publish `Role::RadioButton` / `Role::MenuItemRadio` with `selected`
/// only, but `accesskit_android` 0.9.1 sets `checkable` and `checked` on the
/// `AccessibilityNodeInfo` from `toggled` alone and maps `selected` to
/// `setSelected`, so a selected radio would read checked=false. Setting
/// `toggled` from `selected` makes it read checked=true, and `selected` is
/// cleared so TalkBack says only "checked", as a native radio does.
/// A node that already carries `toggled`, or has no `selected`, is left alone.
/// iOS and macOS read `selected` correctly and never call this.
fn publish_radio_selection_as_checked(node: &mut Node) {
    if !matches!(node.role(), Role::RadioButton | Role::MenuItemRadio) {
        return;
    }
    if node.toggled().is_some() {
        return;
    }
    if let Some(selected) = node.is_selected() {
        node.set_toggled(Toggled::from(selected));
        node.clear_selected();
    }
}

impl AndroidAppHandle {
    /// Attach the accesskit Android adapter to the host `FrustSurfaceView`
    /// (`nativeInitAccessibility`).
    ///
    /// `env`/`host` are the bridged (this shell's `jni` 0.22 → accesskit_android's
    /// `jni` 0.21) references built at the FFI boundary in
    /// [`crate::jni_glue::native_init_accessibility`]. Idempotent: a second call
    /// (e.g. a spurious re-init) is ignored, so the adapter — which panics if the
    /// host already has an accessibility delegate — is only ever created once per
    /// handle. Any panic constructing the adapter (a JNI hiccup, a missing
    /// `Delegate` class) unwinds into the caller's `guard`, leaving `self.a11y`
    /// as it was (`None`): accessibility is best-effort and never blocks the app.
    pub(crate) fn attach_accessibility(
        &mut self,
        env: &mut ak_jni::JNIEnv,
        host: &ak_jni::objects::JObject,
    ) {
        if self.a11y.is_some() {
            return;
        }
        self.a11y = Some(AndroidA11y::new(env, host));
    }

    /// Register this handle's custom-action bridge under `key` (the handle
    /// value Kotlin holds) for the custom-action natives. A no-op without an
    /// attached adapter; re-registering replaces the entry.
    pub(crate) fn register_accessibility_bridge(&self, key: i64) {
        let Some(a11y) = self.a11y.as_ref() else {
            return;
        };
        if let Ok(mut bridges) = BRIDGES.lock() {
            bridges.retain(|_, bridge| bridge.strong_count() > 0);
            bridges.insert(key, Arc::downgrade(&a11y.bridge));
        }
    }

    /// `nativeA11yArmCustomActions`: arm the probe of the bridge registered
    /// under `key`. `false`, the fast path, when no node offers a custom
    /// action or no bridge is registered. Never dereferences `key`.
    pub(crate) fn a11y_arm_custom_actions(key: i64) -> bool {
        bridge_for(key).is_some_and(|bridge| bridge.lock().is_ok_and(|mut b| b.arm()))
    }

    /// `nativeA11yTakeCustomActions`: take the probe's result from the bridge
    /// registered under `key`, leaving the probe idle. Never dereferences
    /// `key`.
    pub(crate) fn a11y_take_custom_actions(key: i64) -> Option<Vec<(i32, String)>> {
        let bridge = bridge_for(key)?;
        let mut bridge = bridge.lock().ok()?;
        bridge.take_custom_actions()
    }

    /// `nativeA11yPerformCustomAction`: queue the custom action `android_id`
    /// names on the bridge registered under `key`, if its node still offers
    /// it. Never dereferences `key`.
    pub(crate) fn a11y_perform_custom_action(key: i64, android_id: i32) -> bool {
        bridge_for(key).is_some_and(|bridge| {
            bridge
                .lock()
                .is_ok_and(|mut b| b.perform_custom_action(android_id))
        })
    }

    /// Drain and apply any accessibility actions assistive tech queued since the
    /// last frame, routing each to
    /// [`AppTree::perform_accessibility_action`](frust_shell_common::AppTree::perform_accessibility_action).
    ///
    /// Drained into a local `Vec` first so the shared queue lock is released
    /// before `self.app` is touched — this both keeps the lock hold-time
    /// minimal and sidesteps borrowing `self.a11y` across the `&mut self.app`
    /// calls. The `needs_redraw` each action returns is implicit here: the
    /// continuous Choreographer loop already reconsiders the frame every tick.
    ///
    /// Returns whether any action was applied this call, which [`Self::frame`]
    /// feeds into `FrameInputs::a11y_action_performed` so an assistive-tech
    /// action forces the frame to run (the state it mutated must be reflected).
    pub(super) fn apply_pending_accessibility_actions(&mut self) -> bool {
        let drained: Vec<ActionRequest> = match self.a11y.as_ref() {
            Some(a11y) => match a11y.pending_actions.lock() {
                Ok(mut queue) => queue.drain(..).collect(),
                Err(_) => Vec::new(),
            },
            None => return false,
        };
        let performed = !drained.is_empty();
        let app = &mut self.app;
        // A click or focus lands as synthesized pointer events and any other
        // action as a semantics event, in the very same handlers real input
        // reaches — so it needs the ambient `Owner` just as much (see
        // [`under_root_owner`]).
        under_root_owner(|| {
            for request in drained {
                let _ = app.perform_accessibility_action(
                    request.target_node.0,
                    request.action,
                    request.data,
                );
            }
        });
        performed
    }

    /// Publish the current accessibility tree to the adapter, if it
    /// changed since the last push. Must run **after** [`Self::frame`]'s layout
    /// so node bounds are valid.
    ///
    /// Gated twice over: the [`AppTree::semantics_if_changed`](frust_shell_common::AppTree::semantics_if_changed)
    /// generation check skips reassembling an unchanged tree here (a density
    /// change, which moves no generation, forces the walk instead), and the
    /// adapter's own `update_if_active` is a cheap no-op until a screen reader
    /// activates. The assembled tree is also snapshotted for a late-activating
    /// screen reader's `request_initial_tree`, so it sees real content rather
    /// than the adapter's placeholder window. Its root carries the same
    /// `sanitize_scale`d density the frame laid out and painted with, so
    /// TalkBack's focus rects land in physical px.
    pub(super) fn publish_semantics(&mut self) {
        // Cheap generation gate first (immutable `a11y` borrow, released before
        // the `&mut self.app` call below).
        let (last_gen, last_scale) = match self.a11y.as_ref() {
            Some(a11y) => (a11y.last_pushed_gen, a11y.last_pushed_scale),
            None => return,
        };
        let scale = sanitize_scale(self.scale);
        // A density change does not move the generation, so it forces the
        // walk itself: the same nodes with a new root transform.
        let update = if scale == last_scale {
            self.app.semantics_if_changed(last_gen)
        } else {
            Some(self.app.semantics())
        };
        let Some(update) = update else {
            return; // tree and density unchanged since the last push
        };
        let current_gen = self.app.semantics_generation();
        let tree_update = tree_update_from_semantics(update, scale);
        let has_custom = tree_update
            .nodes
            .iter()
            .any(|(_, node)| offers_custom_actions(node));
        if let Some(a11y) = self.a11y.as_mut() {
            if let Ok(mut slot) = a11y.tree_snapshot.lock() {
                *slot = Some(tree_update.clone());
            }
            // Released before the adapter call below: `do_action` takes this
            // lock under the adapter's own.
            if let Ok(mut bridge) = a11y.bridge.lock() {
                bridge.has_custom = has_custom;
            }
            a11y.adapter.update_if_active(move || tree_update);
            a11y.last_pushed_gen = current_gen;
            a11y.last_pushed_scale = scale;
        }
    }
}

/// Unit tests for the pure accessibility-tree assembly.
///
/// This module is inside the `#[cfg(target_os = "android")]` `app` module, so it
/// only compiles/runs for the Android target — the assembly references
/// `frust_core`/`accesskit` types, all of which are Android-gated dependencies
/// of this crate by deliberate design (see `Cargo.toml`), so it cannot be a host
/// test the way [`crate::ffi_support`]'s pure helpers are — worse, the
/// documented Android compile gate (`cargo check --target aarch64-linux-android
/// -p frust-ui`) never builds test cfg either, so nothing below is even
/// type-checked without an explicit `--all-targets`.
#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use super::{A11yBridge, ForgeActionHandler, Probe, tree_update_from_semantics};
    use frust_core::SemanticsUpdate;
    use frust_core::accesskit::{
        Action, ActionData, ActionHandler, ActionRequest, Affine, CustomAction, Node, NodeId, Rect,
        Role, Toggled, TreeId, TreeInfo, TreeUpdate,
    };

    type Queue = Arc<Mutex<VecDeque<ActionRequest>>>;

    /// A handler and its bridge over a fresh queue and `snapshot`, the way
    /// `AndroidA11y::new` wires them, minus the adapter.
    fn handler_over(snapshot: Option<TreeUpdate>) -> (ForgeActionHandler, Queue) {
        let pending: Queue = Arc::new(Mutex::new(VecDeque::new()));
        let bridge = A11yBridge::new(Arc::new(Mutex::new(snapshot)), pending.clone());
        let handler = ForgeActionHandler {
            pending_actions: pending.clone(),
            bridge: Arc::new(Mutex::new(bridge)),
        };
        (handler, pending)
    }

    /// A tree whose node 5 is a button offering custom actions 1 ("Delete")
    /// and 2 ("Archive").
    fn tree_with_custom_actions() -> TreeUpdate {
        let mut button = Node::new(Role::Button);
        button.add_action(Action::CustomAction);
        button.set_custom_actions(vec![
            CustomAction {
                id: 1,
                description: "Delete".into(),
            },
            CustomAction {
                id: 2,
                description: "Archive".into(),
            },
        ]);
        let update = SemanticsUpdate {
            nodes: vec![(NodeId(1), Node::new(Role::Window)), (NodeId(5), button)],
            root: NodeId(1),
            focus: None,
        };
        tree_update_from_semantics(update, PIXEL_5_DENSITY)
    }

    fn focus(target: u64) -> ActionRequest {
        ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: NodeId(target),
            data: None,
        }
    }

    /// Run the delegate's probe for node `target` against `handler`'s bridge
    /// and return the listed `(android id, label)` pairs.
    fn probe(handler: &mut ForgeActionHandler, target: u64) -> Option<Vec<(i32, String)>> {
        let bridge = handler.bridge.clone();
        assert!(bridge.lock().unwrap().arm());
        handler.do_action(focus(target));
        bridge.lock().unwrap().take_custom_actions()
    }

    #[test]
    fn an_armed_probe_captures_a_focus_request_and_does_not_enqueue() {
        let (mut handler, pending) = handler_over(None);
        handler.bridge.lock().unwrap().has_custom = true;
        assert!(handler.bridge.lock().unwrap().arm());
        handler.do_action(focus(5));
        assert!(pending.lock().unwrap().is_empty());
        assert_eq!(
            handler.bridge.lock().unwrap().probe,
            Probe::Captured(NodeId(5))
        );
        // Taking the result always leaves the probe idle, so the next Focus
        // request is a real one again.
        let _ = handler.bridge.lock().unwrap().take_custom_actions();
        assert_eq!(handler.bridge.lock().unwrap().probe, Probe::Idle);
        handler.do_action(focus(5));
        assert_eq!(pending.lock().unwrap().len(), 1);
    }

    #[test]
    fn an_idle_handler_enqueues_focus_as_before() {
        let (mut handler, pending) = handler_over(Some(tree_with_custom_actions()));
        handler.do_action(focus(5));
        let queued = pending.lock().unwrap().pop_front().expect("queued");
        assert_eq!(queued.action, Action::Focus);
        assert_eq!(queued.target_node, NodeId(5));
        // Without a custom action anywhere the arm native's fast path says no.
        assert!(!handler.bridge.lock().unwrap().arm());
        handler.do_action(focus(5));
        assert_eq!(pending.lock().unwrap().len(), 1);
    }

    #[test]
    fn perform_custom_action_enqueues_the_request_with_its_id() {
        let (mut handler, pending) = handler_over(Some(tree_with_custom_actions()));
        handler.bridge.lock().unwrap().has_custom = true;
        let listed = probe(&mut handler, 5).expect("node 5 offers custom actions");
        let labels: Vec<&str> = listed.iter().map(|(_, label)| label.as_str()).collect();
        assert_eq!(labels, ["Delete", "Archive"]);
        // The window offers none, so its probe lists nothing.
        assert_eq!(probe(&mut handler, 1), None);
        assert!(pending.lock().unwrap().is_empty());

        let (archive, _) = listed[1];
        assert!(
            handler
                .bridge
                .lock()
                .unwrap()
                .perform_custom_action(archive)
        );
        let queued = pending.lock().unwrap().pop_front().expect("queued");
        assert_eq!(queued.action, Action::CustomAction);
        assert_eq!(queued.target_tree, TreeId::ROOT);
        assert_eq!(queued.target_node, NodeId(5));
        assert_eq!(queued.data, Some(ActionData::CustomAction(2)));
    }

    #[test]
    fn a_stale_custom_action_is_refused() {
        let (mut handler, pending) = handler_over(Some(tree_with_custom_actions()));
        handler.bridge.lock().unwrap().has_custom = true;
        let listed = probe(&mut handler, 5).expect("node 5 offers custom actions");
        let (delete, _) = listed[0];
        let bridge = handler.bridge.clone();
        // The node withdraws action 1: its old id no longer resolves to an
        // offered action.
        {
            let bridge = bridge.lock().unwrap();
            let mut snapshot = bridge.tree_snapshot.lock().unwrap();
            let tree = snapshot.as_mut().unwrap();
            tree.nodes[1].1.set_custom_actions(vec![CustomAction {
                id: 2,
                description: "Archive".into(),
            }]);
        }
        assert!(!bridge.lock().unwrap().perform_custom_action(delete));
        // An id never issued, and one without the tag, are refused too.
        assert!(!bridge.lock().unwrap().perform_custom_action(0x46FF_FFFF));
        assert!(!bridge.lock().unwrap().perform_custom_action(1));
        // A disabled node offers nothing.
        {
            let bridge = bridge.lock().unwrap();
            let mut snapshot = bridge.tree_snapshot.lock().unwrap();
            snapshot.as_mut().unwrap().nodes[1].1.set_disabled();
        }
        let (archive, _) = listed[1];
        assert!(!bridge.lock().unwrap().perform_custom_action(archive));
        assert!(pending.lock().unwrap().is_empty());
    }

    /// A Pixel 5's display density: the scale the root must carry so a logical
    /// rect becomes the physical one `accesskit_android` reports.
    const PIXEL_5_DENSITY: f64 = 2.75;

    #[test]
    fn tree_update_carries_nodes_root_and_focused_node() {
        let mut button = Node::new(Role::Button);
        button.set_bounds(Rect::new(16.0, 24.0, 120.0, 72.0));
        let nodes = vec![(NodeId(1), Node::new(Role::Window)), (NodeId(5), button)];
        let update = SemanticsUpdate {
            nodes: nodes.clone(),
            root: NodeId(1),
            focus: Some(NodeId(5)),
        };
        let tree_update = tree_update_from_semantics(update, PIXEL_5_DENSITY);
        assert_eq!(tree_update.nodes.len(), 2);
        assert_eq!(tree_update.tree, Some(TreeInfo::new(NodeId(1))));
        assert_eq!(tree_update.tree_id, TreeId::ROOT);
        // A focused node is reported directly.
        assert_eq!(tree_update.focus, NodeId(5));
        // The root alone carries the density; the child keeps its logical
        // bounds and inherits the root's transform.
        let (_, root) = &tree_update.nodes[0];
        let (_, child) = &tree_update.nodes[1];
        assert_eq!(root.transform(), Some(&Affine::scale(PIXEL_5_DENSITY)));
        assert_eq!(child.transform(), None);
        assert_eq!(child, &nodes[1].1);
    }

    #[test]
    fn tree_update_focus_falls_back_to_root_when_unfocused() {
        let update = SemanticsUpdate {
            nodes: vec![(NodeId(1), Node::new(Role::Window))],
            root: NodeId(1),
            focus: None,
        };
        let tree_update = tree_update_from_semantics(update, PIXEL_5_DENSITY);
        // accesskit requires a non-optional focus target; the root is the
        // conventional fallback (`SemanticsUpdate::focus_id`).
        assert_eq!(tree_update.focus, NodeId(1));
        assert_eq!(
            tree_update.nodes[0].1.transform(),
            Some(&Affine::scale(PIXEL_5_DENSITY))
        );
    }

    #[test]
    fn the_action_handler_keeps_request_data() {
        let (mut handler, pending) = handler_over(None);
        handler.do_action(ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: NodeId(7),
            data: Some(ActionData::NumericValue(0.75)),
        });
        let queued = pending.lock().unwrap().pop_front().expect("queued");
        assert_eq!(queued.target_node, NodeId(7));
        assert_eq!(queued.action, Action::SetValue);
        assert_eq!(queued.data, Some(ActionData::NumericValue(0.75)));
    }

    /// The nodes of a tree update built from `nodes` under a window root.
    fn published(nodes: Vec<Node>) -> Vec<Node> {
        let mut all = vec![(NodeId(1), Node::new(Role::Window))];
        all.extend(
            nodes
                .into_iter()
                .enumerate()
                .map(|(i, n)| (NodeId(2 + i as u64), n)),
        );
        let update = SemanticsUpdate {
            nodes: all,
            root: NodeId(1),
            focus: None,
        };
        tree_update_from_semantics(update, 1.0)
            .nodes
            .into_iter()
            .skip(1)
            .map(|(_, n)| n)
            .collect()
    }

    fn with_selected(role: Role, selected: bool) -> Node {
        let mut node = Node::new(role);
        node.set_selected(selected);
        node
    }

    #[test]
    fn a_selected_radio_gains_toggled_true() {
        for role in [Role::RadioButton, Role::MenuItemRadio] {
            let out = published(vec![with_selected(role, true)]);
            assert_eq!(out[0].toggled(), Some(Toggled::True));
            assert_eq!(out[0].is_selected(), None);
        }
    }

    #[test]
    fn an_unselected_radio_gains_toggled_false() {
        for role in [Role::RadioButton, Role::MenuItemRadio] {
            let out = published(vec![with_selected(role, false)]);
            assert_eq!(out[0].toggled(), Some(Toggled::False));
            assert_eq!(out[0].is_selected(), None);
        }
    }

    #[test]
    fn a_radio_that_already_has_toggled_is_left_alone() {
        let mut radio = with_selected(Role::RadioButton, true);
        radio.set_toggled(Toggled::Mixed);
        let out = published(vec![radio.clone()]);
        assert_eq!(out[0], radio);
    }

    #[test]
    fn other_roles_and_unset_selection_are_unchanged() {
        let mut check_box = Node::new(Role::CheckBox);
        check_box.set_toggled(Toggled::True);
        let nodes = vec![
            check_box,
            with_selected(Role::Tab, true),
            with_selected(Role::ListBoxOption, true),
            Node::new(Role::RadioButton),
        ];
        let out = published(nodes.clone());
        assert_eq!(out, nodes);
    }
}
