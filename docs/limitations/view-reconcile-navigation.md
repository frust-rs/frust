# Limitations: View reconciliation, gestures, navigation

Child sequences, focus wrappers, gesture arbitration, navigator back routing and test drivers.

### `focus-wrapper-erasure-swap-blind` — a type swap inside a wrapper view with `Element = Box<dyn Widget>` is invisible to the reconciler

**Observed**: `any(Wrap(any(view)))` — where `Wrap` is a custom view type with
`type Element = Box<dyn Widget>` that forwards `build`/`rebuild`/`teardown` to
an inner `AnyView` — produces a `ChildPod` whose recorded element has the
concrete type `Box<dyn Widget>` regardless of the inner view. When the inner
view swaps concrete type (e.g. `Text` → `Padding`), the swap-detection funnel
in `authoring::rebuild_child_tracked` compares the erased element's `TypeId`
before/after the rebuild and reports `swapped == false`: both are
`Box<dyn Widget>`, though the inner rebuild succeeded. The pod's `active` and
`focused` flags are neither cleared nor reported, and any live focus session
routed into the replaced inner widget continues routing into a fresh widget
that never claimed focus — exactly the failure the swap-detection arms exist to
prevent.

**Applies to**: any `ChildPod` built from a wrapper view that re-boxes an inner
`AnyView` under its own `Element = Box<dyn Widget>`. Pre-existing and in-tree
only: `ReorderableListView` (`crates/frust-widgets/src/drag/reorderable.rs`'s `View` impl,
`self.inner: AnyView<State>`). The single-erasure case — `any(Wrap(concrete_view))`
and every in-crate container's own child list — detects swaps correctly and is
unaffected. `any(any(view))` is CLOSED by idempotent erasure (`AnyView::new`
unwraps an `AnyView` argument), so the residual is only wrapper views.
`frust_widgets::Either` and `EitherOf3`..`EitherOf8` are not this shape: their
widgets are enums over statically typed arms (no `AnyView` field), and an arm
swap is reported to the enclosing reconciler (`BuildCtx::mark_element_replaced`,
collected by `rebuild_child_tracked` and `ComponentView::rebuild`), which drops
the pod's capture and focus link exactly like an `AnyView` swap, so they are
not subject to this limitation.

**Why not fixed**: closing it needs shared `TypeId` reporting through
`ErasedView` so nesting composes. Each reconciler today probes whatever boxed
element it holds; `ErasedView` would need to report the element's concrete
`TypeId` through the erasure boundary so `Wrap`'s element type is transparent to
the swap check. That is a `frust-core` trait-surface change landing on every
reconciler at once, and was deliberately not attempted.

**Evidence**: source inspection of `crates/frust-core/src/view.rs` (AnyView's
idempotent `new`), `crates/frust-widgets/src/drag/reorderable.rs` (the only
in-tree wrapper; the `inner: AnyView<State>` field, and the `type Element = Box<dyn Widget>` in its
`impl View<State> for ReorderableListView<State>` block),
`crates/frust-widgets/tests/double_erasure_swap.rs` (tripwire test
`wrapper_view_erasure_swap_blind`), `crates/frust-widgets/tests/wrapper_view_guard.rs`
(source-scan guard failing on any new in-tree view of this shape), and `crates/frust-widgets/src/authoring.rs` (swap detection).

### `tuple-children-positional-only` — a tuple child sequence reconciles by position only

**Observed**: `Column((a, b, c))`, `.children((a, b))` and every catalog list
parameter typed `impl ViewSeq<State, M>` erase a tuple's elements into the
container's `Vec<AnyView<State>>` in order, so reconciliation matches children
by slot (plus the element `TypeId` check). Moving an element from one slot to
another — or conditionally omitting one via an `Option` element, which drops
its slot — rebuilds the widgets after it rather than relocating them; their
retained state (scroll offset, text-input buffer, animation) is lost.

**Applies to**: any tuple, array or `Option` child sequence. Identity-based
reconciliation (`keyed(key, view)`) is a `Vec` affair and is unaffected.

**Why not fixed**: a tuple has no per-element key to carry; adding one would
mean a second sequence trait or a keyed tuple wrapper, and the documented
answer (`Vec` + `keyed()` for identity, tuples for fixed shapes) covers the
cases observed in the tree.

**Workaround**: put a dynamically ordered or optional child that must keep
state in a `Vec` with `keyed(..)`, or keep it last in the tuple so no sibling
shifts.

**Evidence**: `crates/frust-core/src/view.rs` (`ViewSeq` rustdoc and the
tuple impls), `crates/frust-widgets/tests/builders.rs` (tuple == `vec![any(..)]`
== fluent equivalence, `Option` slot drop).

### `viewseq-arity-12` — a flat tuple of more than 12 views is not a child sequence

**Observed**: `ViewSeq<State, M>` is implemented for tuples of 1 to 12
elements. A 13-element tuple fails to compile with the trait's
`#[diagnostic::on_unimplemented]` note naming the accepted shapes (a `View`, a
tuple of up to 12 views, an array, a `Vec`, an `Option`, or `views(iter)`);
nesting — `((a, b, c), (d, ..))` — flattens in order and has no limit.

**Applies to**: hand-written tuple children and the codemod's rule T6, which
leaves a fully erased list of more than 12 elements as a `vec![any(..), ..]`
(listed as `T6-arity`, not rewritten). Two such lists exist in
`examples/shadcn-demo` (`pages/primitives.rs`, `pages/data_table.rs`).

**Why not fixed**: the impls are macro-generated per arity; 12 matches the
standard library's tuple-trait convention and keeps compile time flat, while
nesting already gives unbounded width.

**Workaround**: nest tuples, or use a `Vec<V>` when the elements share a type.

**Evidence**: `crates/frust-core/src/view.rs` (`compile_fail,E0277` doc test
for the 13-tuple), `scripts/codemod/frust_any_codemod.py` (`T6-arity` bucket).

### `keyed-list-all-or-nothing-debug-only` — a mixed keyed/unkeyed list is caught by a `debug_assert` only, and the erasure codemod skips some sites

**Observed**: a `FlexView` / `column()` / `row()` child list must be all-keyed
or all-unkeyed. Mixing `.keyed(..)` with `.child(..)` / `.flex(..)` is detected
by a `debug_assert!` on rebuild only
(`crates/frust-widgets/src/authoring.rs`'s `rebuild_children` documents the tripwire; like the
`debug_assert` noted in `list_view.rs`'s module doc it is inert in release builds), so in a release build a mixed list silently falls back to
positional reconciliation: keyed children lose identity across a reorder and
are rebuilt in place rather than relocated, with no diagnostic. The same
applies to a duplicate key set.

**Applies to**: any `FlexView` child list built with a mix of keyed and unkeyed
children, in release builds only. All-keyed and all-unkeyed lists are
unaffected. The erasure codemod also has documented blind spots: it skips,
with a note, a site where a local binding or fn shadows a builder name, and a
mixed keyed list; and a closure parameter typed `AnyView` whose `any()` call
the tool would drop is not rewritten safely, which the compiler catches as a
type error rather than a silent change.

**Why not fixed**: the rule is a documented contract (CODE_STANDARDS.md's
"Keyed lists are all-or-nothing, and keys must be unique": a mixed or
duplicate key set `debug_assert!`s and falls back to positional matching in
release, never panicking live), chosen so a live app never panics on a list
shape error. Turning it into a compile-time or always-on check needs a
typestate on the builder or a release-mode diagnostic channel, neither of
which is in scope. The codemod's skipped sites are reported (exit status 2) and
fixed by hand, and its one silent-risk case is compiler-caught.

**Evidence**: `docs/WIDGETS_CODE_STANDARDS.md` (keyed-list rule),
`crates/frust-widgets/src/authoring.rs` (`rebuild_children`'s `debug_assert`), and
`scripts/codemod/frust_any_codemod.py` (its skipped sites).

### `nav-swipe-depth-staleness` — `depth()`/`can_pop()`/`back_interest()` run eager, the route-state observable runs conservative, for the same in-flight interactive swipe

**Observed**: from the left-edge steal (`begin_interactive_pop`) to the settle-frame publish,
`NavigatorController::depth()`/`can_pop()`/`back_interest()` and the route-state observable
(`route_stack()`/`RouteObserver`) diverge in opposite directions rather than both lagging alike.
`begin_interactive_pop` pops the page out of the retained stack immediately, at steal, before the
drag paints a frame; `NavigatorView::rebuild`'s trailing `publish_state()` call is unconditional,
so every drag frame republishes `depth`/`can_pop`/`back_interest` against that already-popped
count — EAGER, ahead of the commit. The route-state observable's own publish is gated on the
transition's `interactive` flag and returns early while the drag holds, so it keeps reporting the
pre-swipe stack — CONSERVATIVE, behind the commit — until the settle-frame publish. Unbounded in
wall time because a finger can hold; a cancelled swipe makes the lagging observable's read
retroactively correct rather than something to retract.

**Applies to**: any consumer reading `depth`/`can_pop`/`back_interest`/the route-state observable
while an edge-swipe pop is in flight, in any app using the baseline `Navigator`/`Router`.

**Why accepted, not fixed**: the eager side has a real, non-cosmetic cost — at depth 2, a held
swipe already publishes `compute_back_interest(1, Pop) == false`, so a back press read mid-drag
claims no interest and escapes to the platform (activity finish on Android) even though releasing
below the commit point restores the page. A fix needs `depth`/`can_pop`/`back_interest` to also
gate on the transition's `interactive` flag the way the route-state observable's publish already
does — real follow-up work, not something dismissed as harmless. The route-state observable
itself was deliberately designed to publish only on settle (a committed-mutation contract, not a
live drag readout); frame-accurate drag chrome already has `NavigatorController::transition()`
(`is_pop`/`progress`/`interactive`) for that window. This is a pre-existing `depth`/`can_pop`/
`back_interest` gap the new observable documents rather than fixes.

**Evidence**: `crates/frust-widgets/src/nav/route_state.rs` module docs' Staleness contract;
`crates/frust-widgets/src/nav/navigator.rs`'s `depth`/`can_pop`/`back_interest` doc comments.

### `nav-back-wiring-order-case9` — an inner navigator's explicit `BackHandler`, wired before its outer host exists, loses the innermost-first tie-break

**Observed**: `Registrant::key` ranks `Role::Navigator` peers by raw wire sequence (`birth`), not
structural nesting depth. When an inner navigator's explicit `BackHandler` wires (and keeps
tracking) before its outer host's first view exists — the `Component::init` shape — it loses the
innermost-first back-press tie-break to the outer navigator instead of winning it, inverting the
documented "structurally innermost wins" rule for that one wiring order.

**Applies to**: an app that constructs a `BackHandler` for a nested navigator in `Component::init`,
ahead of the outer navigator's own first `build`. `shell_route`'s nested-navigator composition is
**not** affected: its inner navigator's own `navigator(...)` call is always mounted by the shell
page's builder, so it necessarily wires after the outer (enclosing) navigator already has a view —
the pathological order cannot arise from `shell_route` alone.

**Why accepted, not fixed**: pinned by an `#[ignore]`d test
(`wiring_order_does_not_flip_the_innermost_navigator_when_it_is_still_poppable`) as the acceptance
criterion for a future ranking fix (nesting depth instead of birth order); not blocking because the
only known reachable trigger is a hand-built `Component::init` pre-registration, not anything the
shipped `shell_route`/`navigator` composition produces.

**Evidence**: `crates/frust/src/back_glue.rs`'s `#[ignore]`d test and its inline design-claim
rationale (search `wiring_order_does_not_flip`).

Not affected: sibling navigators under an `IndexedStack` (only the selected child is reachable, so no
tie-break arises between siblings) and a `BackFallback` (it ranks after every navigator by role; wire
order only orders fallbacks among themselves).

### `nav-go-undelivered-results` — a `go` discards a queued push on a shell the new chain does not cross

**Observed**: `Router::go` fires `on_result` once with an empty result for each page it removes from a
navigator, and a navigator torn down with its host page delivers its queued and remaining results. One case gets nothing: a push still queued on a shell controller the new chain does not cross, whose queue the `go` discards.

**Applies to**: code that clears state only in `on_result` for a `push_for_result` issued on a `shell_route` controller and still queued when a `go` leaves that shell.

**Why accepted, not fixed**: the queued push never became a page, so there is no route to close.

**Evidence**: `forget_queued_outside` and `a_go_out_of_a_shell_discards_a_stale_push_before_a_push_back_in` in `crates/frust-widgets/src/nav/router.rs`.

### `nav-go-closes-routeless-overlays` — a `go` closes a dialog even over a page it keeps

**Observed**: a route-less page (a dialog or sheet pushed through the controller) has no key, so a `go`
removes it even when the page beneath it is retained, including a `go` to the current location.

**Applies to**: an app that navigates while an overlay is open and expects the overlay to stay,
including a `BackPolicy::Veto` overlay and a `go` from a deep link. A security gate (app lock, consent)
must be a route redirect, not an overlay. Flutter keeps pageless routes attached to a retained page;
frust has no such attachment.

**Why accepted, not fixed**: the stack after a `go` is exactly the matched chain, which is the contract
apps rely on to leave nothing below a finished flow.

**Evidence**: `a_go_within_the_shell_closes_a_page_pushed_over_it` in `crates/frust-widgets/src/nav/router.rs`.

### `transformed-subtree-semantics-aabb` — a transformed pod's semantics subtree is reported as its axis-aligned bounding box, not its exact shape

**Observed**: `ChildPod::semantics_child` reports a pod under a `set_transform` at the axis-aligned bounding box of the transformed child rect; descendants are offset from that box's corner unscaled and unrotated, so a rotated or non-uniformly-scaled subtree's accessibility bounds are an approximation rather than its true painted shape.

**Applies to**: any widget placed under `ChildPod::set_transform` with a rotation or non-uniform scale — in-tree, `pan_zoom`'s child pod (uniform scale only, so this is exact there in practice) and any future rotating container.

**Why accepted**: v1 scope for the transformed-pod seam — hit-testing and paint already map exactly through the inverse transform; only the semantics tree, which accesskit's own node model expects axis-aligned, takes the approximation.

**Trigger for removal**: an accesskit node shape richer than an axis-aligned rect, or a documented need for exact rotated-bounds accessibility reporting.

**Evidence**: `crates/frust-core/src/widget.rs`'s `ChildPod::semantics_child` doc comment.

### `secondary-contact-walk-overlay-fallback` — a captor inside a floated overlay surface is reached through the ordinary-delivery fallback, re-admitting ancestor visibility of the other contact

**Observed**: `ChildPod::walk_secondary`'s forward-only walk hands each container between the root and the captor an inert `InputEvent::Overlay` broadcast instead of its own pointer handling; when a container on the path does not forward that broadcast to its children (an overlay owner whose captured pod is a floated surface, which does not route an arbitrary-key broadcast to an arbitrary descendant), the walk falls back to delivering the real event to that one child directly — re-admitting that ancestor's ordinary pointer-handling visibility of the other contact for that configuration, the thing the forward-only walk otherwise exists to prevent.

**Applies to**: a capturing widget reached through a floated overlay surface (an overlay-hosted draggable or canvas) while another contact of the same gesture is live.

**Why accepted**: a pod cannot reach into its child widget's own pods, so the walk has no route into an overlay's content other than the broadcast channel every container already provides; closing the gap needs a route the overlay seam does not have today, not a bug in the routing shipped.

**Trigger for removal**: an explicit per-pod secondary-contact route, or a mutable child visitor the root can use to address an arbitrary descendant pod directly instead of riding the broadcast channel.

**Evidence**: `crates/frust-core/src/widget.rs`'s `ChildPod::walk_secondary`/`event_child` doc comments (the "On the path, above the captor" fallback case).

### `gesture-second-contact-needs-a-contact-captor` — a bare `GestureDetector` never hears a second finger

**Observed**: a `GestureDetector` with no contact-capturing widget below it (`pinch_detector`, `pan_zoom`) does not see a second pointer contact, so two resting fingers on it can still long-press. The cancel-on-second-contact rule (`on_tap_cancel`, no long press, tap or double tap) applies only when such a widget is below the detector.

**Applies to**: every platform; the `frust-widgets` `GestureDetector`.

**Why accepted**: the root drops non-claimant contacts unless a widget opts in. The detector cannot safely opt in itself, because an outer opt-in makes it the captor every other contact is delivered to, hiding them from a recogniser below it unless it re-delivers them (the documented forwarding rule). `ComponentWidget` forwards `capture_pointer` but not `capture_contacts`, so a hidden recogniser below a component boundary cannot be detected.

**Evidence**: the forwarding rule is documented in `docs/core/pointer-contacts-and-gestures.md` (*Multi-contact pointer routing*) and pinned by `crates/frust-widgets/tests/contact_forwarding.rs` (the outermost opt-in is the captor and receives other contacts; a captor may re-deliver a secondary contact with its own pointer id). `crates/frust-widgets/src/gesture.rs` tests `a_bare_detector_does_not_hear_a_second_finger`, `a_nested_pinch_keeps_its_second_finger_and_the_press_is_cancelled` and `a_pinch_behind_a_component_boundary_still_cancels_the_press_and_scales`; facade Tester test `a_bare_detector_never_hears_a_second_finger_so_the_press_runs_on` (`crates/frust/src/testing/gesture.rs`). A possible lift, not planned: mirror `contacts_requested` outward in `frust-core` `component.rs` the way `capture_pointer` is.

### `testing-text-runs-engine-clips` — `Tester::text_runs` sees only clips a widget declares, and no text-input runs

**Observed**: `text_runs` and `assert_no_text_overflow` read clips only from widgets that report `InspectDetail::Clip` (scroll, list and page views, viewports and their slivers, pan/zoom, the navigator). A clip pushed by any other widget (a design-system plugin widget, a rounded clip, a custom widget) is not consulted: a run it hides while inside its ancestors' boxes is not reported, and a run it legitimately keeps outside its own box reads as `outside_parent`. A `hidden` run (scrolled fully out of view) is not checked at all, so whether an over-wide or cut run is caught depends on the scroll position. Under `PanZoomWidget` the visibility judgement assumes an identity transform: inspect bounds ignore pan and zoom. `TextInput` now reports its own clip (`InspectDetail::Clip`), so a single-line field's clip is consulted like any other reporting widget's; its own text runs are still not reported.

**Applies to**: `frust::testing::Tester` text-run diagnostics, all hosts.

**Why accepted**: a clip exists only in the compiled scene unless its widget declares it through `inspect_detail`, and the viewports that lay content out past their box are the ones that do; a text input's text is laid out by its editor and does not report a run through `inspect_detail`. Both remaining gaps are outside the overflow class the API targets (a label cut or wider than its box).

**Evidence**: `crates/frust/src/testing/text.rs` (module docs), `crates/frust-core/src/tree.rs` (`InspectDetail::Clip`).

### `testing-back-press-shared-per-thread` — two Testers on one thread share one Back press

**Observed**: under the `test-support` feature a Back press is delivered to the back consumers on the thread that pushed it, so parallel tests on separate threads no longer see each other's presses. Two `Tester`s built on one thread still share the counter and the handles-back flag: a press pushed for one is seen by the other.

**Applies to**: a test that builds more than one `Tester` on a thread and pushes a Back press.

**Workaround**: keep one live Tester per thread when a test pushes a Back press, or drop the first before building the second.

**Why accepted**: the source is keyed by thread, not by Tester, and a Tester does not own it.

**Trigger for removal**: each Tester owns its Back source.

**Evidence**: `crates/frust-reactive/src/back.rs` (`push_back_press` docs and the `test-support` thread-locals).

### `back-press-per-thread-under-test-support` — the `test-support` feature makes the Back source per-thread for the whole build

**Observed**: with the `test-support` feature of `frust-reactive` enabled, the Back counter and the handles-back flag are thread-local for every consumer in that build, not only for tests. Cargo feature unification enables it for the whole build graph, so a binary built with it on (a test-support dev build of an app) reads a flag a shell thread wrote on another thread as `false`.

**Applies to**: builds that enable `test-support` outside a test harness; a shell that pushes a press or polls the flag from a thread other than the UI thread under such a build.

**Workaround**: keep `test-support` to dev-dependencies and test builds.

**Why accepted**: a thread-local source is what makes parallel tests independent; a release build does not enable the feature.

**Trigger for removal**: the per-thread source is selected at runtime rather than by feature.

**Evidence**: `crates/frust-reactive/src/back.rs` (`COUNTER_HERE`, `HANDLES_BACK_HERE`).

### `animation-driven-custom-layout-unsupported` — no supported way to drive a custom layout from an animation value

**Observed**: a widget that wants its own layout to follow an animation value (a size or offset that animates between layouts) has no supported route to the running driver: `PresenceWidget::driver()` returns the `Presence` for inspection only, and the animation vocabulary animates paint properties (opacity, scale, transform), not a custom `layout` input.

**Applies to**: custom widgets that need a layout driven by an animation value.

**Workaround**: animate a transform of an already laid-out child, or step app state and rebuild.

**Why accepted**: no layout-driving animation seam exists; the driver a `PresenceWidget` holds is exposed for inspection only.

**Trigger for removal**: a layout-driving animation seam is added.

**Evidence**: `crates/frust-widgets/src/motion/presence.rs` (`PresenceWidget::driver`).

### `long-press-global-position-lag` — a long press's `global_position` can lag an ancestor that moves without repainting the detector

**Observed**: `LongPressMoveDetails::global_position` and `LongPressEndDetails::global_position` are the window origin the detector last painted at plus the local position. When an ancestor moves while the detector is not repainted (a controller scroll during a live press under a repaint boundary), the value lags the true window position; under a scaled ancestor it is not exact.

**Applies to**: `on_long_press_move_update` and `on_long_press_end` consumers that map `global_position` to window space while an ancestor scrolls or scales.

**Workaround**: use `local_position` and `offset_from_origin`, which do not depend on the painted origin.

**Why accepted**: the detector reads the origin it last painted at, which is exact while nothing above it moves unpainted.

**Trigger for removal**: the detector learns its window origin at event time.

**Evidence**: `crates/frust-widgets/src/gesture.rs` (`LongPressMoveDetails`, `on_long_press_move_update` docs).

### `flex-baseline-v1-scope` — first-line baseline alignment covers plain text only

**Observed**: `CrossAxisAlignment::Baseline` on a `row` aligns only the first-line alphabetic baseline reported through `Widget::baseline`. There is no ideographic, hanging or last-line baseline, and no per-run baseline inside a rich-text line (one `rich_text` shares a single line baseline). Design-system labels and fields (Material, shadcn, beUI, Glyph, Cupertino) shape private text runs and report no baseline, so they top-align in a baseline row. A wrapper that does not forward the baseline (the pan-zoom view, item strip, strip sliver, switchers, presence, overlay portal, platform view, semantics label) hides its child's baseline and the child top-aligns. A multi-line `TextInput` reports its first line's baseline without its vertical scroll. `column` and `item_strip` treat `Baseline` as `Start`.

**Applies to**: rows that mix design-system labels or fields, or the non-forwarding containers, with baseline alignment.

**Workaround**: wrap the child in `with_baseline(offset, child)` with the known text offset, or use the baseline widget set's `Text` and `TextInput`.

**Why accepted**: the design-system catalogs own their text shaping and expose no baseline seam yet; one first-line alphabetic baseline covers the common label, number and unit row.

**Trigger for removal**: the design-system labels and fields report their text baseline, or more baseline kinds are added.

**Evidence**: `crates/frust/tests/baseline_row.rs` (`child_without_baseline_is_top_aligned`), `crates/frust-widgets/tests/baseline_forwarding.rs` (`NON_FORWARDERS`).

### `use-effect-root-component-registers-nothing` — `use_effect` in the root component's `init` does nothing

**Observed**: `use_effect` registers its effect with the component whose `init` is running, and the
effect runs in that component's `Housekeeping` pass. The app's root component is not hosted by a
`ComponentWidget`, so an effect registered in its `init` is dropped with a warning
(`an effect registered outside a hosted component's init is dropped`) and never runs.

**Applies to**: a `use_effect` call in the root component's `init`; so does one in `build` or an
event handler, which is outside any `init`.

**Workaround**: mount the component that needs the effect with `component(..)` and register the
effect in its `init`.

**Why accepted**: the effect needs a hosted component for its state, its owner and a drain point;
the root has none of the three, and the warning names the fix.

**Trigger for removal**: the root component is hosted like any other, or `use_effect` gains a
root-level drain.

**Evidence**: `crates/frust-core/src/effects.rs` (`register_effect`), `crates/frust/tests/use_effect.rs`.

### `edge-pan-os-takes-edge-swipes` — the operating system may take an edge swipe before `edge_pan`

**Observed**: Android's gesture navigation claims swipes from the left and right screen edges, and
iOS reserves the screen edges for its own system gestures. An `edge_pan` whose zone touches a screen
edge gets a `Cancel`, or nothing at all, for those swipes. Frust has no API to exclude a region from
the system gestures.

**Applies to**: `edge_pan` on Android and iOS with its zone at a screen edge.

**Why accepted**: the exclusion is a per-platform window API no caller has needed yet; a zone inset
from the screen edge, or a second route to the same action, is the workaround.

**Evidence**: `crates/frust-widgets/src/edge_pan.rs` module docs (*Platform limits*).

### `pop-timing-edge-swipe-settle` — the interactive edge-swipe settle ignores `pop_timing`

**Observed**: `TransitionSpec::pop_timing` times programmatic and staged pops. An edge-swipe pop that the user releases settles on the spring derived from the spec's `timing`, not on `pop_timing`.

**Applies to**: pages pushed with a spec that sets `with_pop_timing`, popped by the edge swipe.

**Workaround**: none needed for correctness; choose a push `timing` whose spring feels right for the swipe.

**Why accepted**: a settle continues the finger's velocity as a spring, which a duration and curve cannot do.

**Trigger for removal**: the settle can run a `Timing::Duration` from the released progress.

**Evidence**: `crates/frust-widgets/src/nav/transition.rs` (`TransitionSpec::pop_timing` docs).

### `hero-custom-preset-fades-with-morph-page` — a hero under a both-pages-crossfading `Custom` preset fades with its morph page

**Observed**: the hand-over from the morph to the destination hero happens only when the page that would paint the morph is fully transparent. Under a `PageTransition::Custom` preset that crossfades both pages at once, the hero fades with that page until it reaches alpha 0.

**Applies to**: `Custom` presets whose layers fade both pages together; the built-in presets are not affected.

**Workaround**: hard-split the fade so one page is transparent while the other ramps, as the split-crossfade presets do.

**Why accepted**: the alpha-0 rule is the one signal the navigator has for which page paints the hero.

**Trigger for removal**: a custom preset can declare which page owns the hero.

**Evidence**: `crates/frust-widgets/src/nav/hero.rs`, `crates/frust-widgets/src/nav/transition.rs`.
