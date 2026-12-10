# Limitations: Scroll physics

Scroll views, physics, overscroll, paging and nested scroll arbitration.

### `scroll-view-no-external-offset-seam` — the programmatic-scroll seam exists; only the `message_scroller` ports and beUI's `scroll_to` remain to migrate onto `ScrollController`

**Observed**: the baseline programmatic-scroll seam now exists (`ScrollController`: an
offset-write path usable outside event dispatch, applied at the attached surface's next layout or
paint, plus a published-snapshot read) and `frust-shadcn`'s `scroll_area` is already migrated onto
it — its thumb drags through `jump_to` once a controller is attached. `frust-shadcn`'s
`message_scroller` and `frust-beui`'s `message_scroller` (same registry slug, ported
independently, same seam rationale recorded in both module docs) have not migrated: each still
owns its own offset field, wheel/drag consumption, and fling/glide physics in parallel with
`ScrollView`'s — two independent scroll-gesture implementations whose feel (slop thresholds, wheel
line height, decay curves) must be kept consistent with the baseline by hand. `frust-beui`'s
`scroll_to` is the same gap from the write side: it still ports only upstream's *animation* (an
eased offset ramp), publishing each frame's value into a caller-owned signal rather than driving a
`ScrollController`.

**Applies to**: `frust-shadcn`'s and `frust-beui`'s `message_scroller`; `frust-beui`'s `scroll_to`.
A baseline `ScrollView` feel/physics tuning has no mechanism to propagate into either
`message_scroller` copy and will silently drift. Neither port gets overscroll rubber-band or
pull-to-refresh either. A keyed variable-extent `ListView` now has a live-edge mode
(`.stick_to_end(true)`, with `on_stick_change`, `ListViewWidget::is_stuck_to_end` and
`ScrollController::jump_to_end`/`animate_to_end`) on the baseline surface, which is what migrating a
port would bring along with the baseline's overscroll and refresh.

**Why accepted**: migrating each is per-catalog follow-up work now that the seam exists and is
proven (`scroll_area`'s thumb drag), not a missing framework capability; each parallel
implementation was the honest v1 route and is tested on its own terms.

**Evidence**: `crates/frust-widgets/src/scroll_controller.rs` (`ScrollController`'s record/drain/
publish contract); `plugins/shadcn/src/components/scroll_area.rs` (migrated: `.controller()` plus
the thumb's `jump_to`-driven drag); `plugins/shadcn/src/components/message_scroller.rs` and
`plugins/beui/src/agents/message_scroller.rs` (still their own offset/fling/glide state machines);
`plugins/beui/src/components/scroll_animation.rs` (`scroll_to` still animates a signal it does not
apply to a surface).

**Note**: unrelated to this gap, a `ScrollController::scroll_to_item` animated onto a keyed row
whose rows ahead were never measured can end with a small correction snap once the real extents are
known — the settle-and-correct pass nudges to the re-resolved position rather than retargeting the
animation mid-flight (see WIDGETS_ARCHITECTURE.md's *Virtualized ListView*).

### `scrollbar-vertical-pointer-only` — the baseline scrollbar is vertical, pointer-driven and invisible to semantics

**Observed**: `.scrollbar(ScrollbarStyle)` exists only on the vertical `ScrollView` and `ListView`; horizontal surfaces and `CustomScrollView` take no bar. The bar is reached by pointer alone — no keyboard focus or keys — and contributes no semantics node of its own. A `ListView` can show one blank frame after a large thumb jump, as after any controller jump applied at paint, before the next rebuild re-windows its rows.

**Applies to**: apps opting into the baseline scrollbar on any platform.

**Why accepted**: the bar is an opt-in visual indicator and pointer affordance over surfaces that already scroll by touch, wheel and `ScrollController`; a horizontal or sliver bar and keyboard/semantics exposure are separate work.

**Trigger for removal**: a horizontal or `CustomScrollView` bar, a keyboard or semantics surface for the bar, or a `ListView` that re-windows within the jump's frame.

**Evidence**: `crates/frust-widgets/src/scrollbar.rs` (module doc); `crates/frust-widgets/src/scroll_core.rs` (`route_pointer`); `examples/playground/README.md` (scrollbar gate row).

### `scroll-physics-stretch-affine-approx` — `OverscrollEffect::Stretch` is an affine approximation, not Android's shader

**Observed**: `OverscrollEffect::Stretch` paints a whole-viewport, scroll-axis-only affine scale
about the held edge (`stretch_about_edge`/`stretch_intensity`, `scroll.rs`) — the same approximation
Flutter's own non-Impeller `StretchingOverscrollIndicator` makes of Android 12's overscroll shader,
not the shader itself. A single affine scale cannot reproduce the shader's per-pixel falloff, and
release motion rides the widgets' existing settle decay (`SETTLE_DECAY`) rather than Android's own
release spring (ω = 24.657, ζ = 0.98), which is not ported. Roughly 60-70% visual fidelity to the
real effect.

**Applies to**: any surface painting under `OverscrollEffect::Stretch` — Android's platform-adaptive
default today; reachable on any platform as an explicit `.overscroll_effect(Stretch)`.

**Why accepted**: the same approximation Flutter itself ships (non-Impeller); a per-pixel shader
port is a materially larger render-path change than the physics seam this stretch effect rides on.

**Evidence**: `crates/frust-widgets/src/scroll.rs` module docs' *Overscroll visuals*
(`stretch_about_edge`/`stretch_intensity`, the accepted-fidelity note and the ω/ζ citation).

### `scroll-physics-shadcn-carousel-unmigrated` — two catalog carousels still hand-roll their own scroll engines, neither on `crate::physics`

**Observed**: `plugins/shadcn/src/components/carousel.rs` (the shadcn/ui Carousel port) implements
its own drag capture, snap-to-nearest-item settle, and flick detection directly — it does not sit on
`crate::physics::ScrollPhysics`/`Simulation`, `ScrollView`, or `ListView`. It predates and is
untouched by the scroll-physics seam. `plugins/material/src/carousel/` (the M3E hero/contained/
uncontained carousel, BSD-3-Clause-derived from Flutter's `CarouselView`) is a second, independent
occurrence of the same pattern: its own weighted-slot layout (`layout.rs`) plus its own release/snap
math (`physics.rs`'s `snap_offset`/`SETTLE_DURATION` ramp, advanced by hand from the shell frame
clock) drive drag capture and settle directly, with no dependency on `crate::physics`, `ScrollView`,
or `ListView` either — it was ported after shadcn's carousel and made the identical v1 choice
independently rather than adopting shadcn's engine or waiting on a shared one.

**Applies to**: `frust-shadcn`'s `carousel()` and `frust_material`'s `carousel`/`extended_carousel`;
each one's feel (snap timing, flick threshold, settle curve) is tuned and tested independently of
every other scroll surface in the framework — including each other — and neither can pick up a
`ScrollPhysics` change, including `PageSnap` or `SnapPoints` (the snap physics they could now compose over),
automatically.

**Why accepted**: `PageSnap` (`crates/frust-widgets/src/physics/page_snap.rs`) now ships the page/
fixed-extent snap on the `ScrollPhysics` chaining seam, but neither carousel has been moved onto it, and
neither upstream's scroll engine (embla for shadcn, M3E's
own weighted-carousel math for material) has a frust-side package to wrap — both ports' own module
docs record the re-implementation as a deliberate v1 choice. Migrating either onto the physics seam
is future work on top of `PageSnap`/`SnapPoints`; the two hand-rolled engines are not required to converge
with each other first.

**Evidence**: `plugins/shadcn/src/components/carousel.rs` module docs (*Drag, and what ends it*,
*Motion*); `plugins/material/src/carousel/mod.rs` module docs ("Snapping, and the velocity that
picks the target") and `plugins/material/src/carousel/physics.rs` module docs ("Ramp shape: a
duration, not a spring") — no `crate::physics`/`ScrollView`/`ListView` dependency in either carousel.

### `page-view-eager-children` — `page_view` builds and keeps every page alive; no builder, no `keepPage`

**Observed**: `page_view` takes its pages up front: every page is built, laid out and kept alive
(paint and semantics skip pages outside the viewport). There is no `PageView.builder`-style lazy
constructor, no `keepPage`, no `PageView.custom`/`reverse`/`allowImplicitScrolling`, and an unbounded
main axis lays pages out at zero extent. `on_page_changed` fires once the page has settled, not
mid-drag as Flutter's does.

**Applies to**: any app using `page_view` for many or heavy pages (a long feed, full-screen live
screens that each keep their own state — those are a navigator or `IndexedStack` job).

**Why accepted**: v1 targets small swipeable sets (onboarding, carousels); a lazy page sliver is
additive follow-up work on the same crate-private page sliver.

**Evidence**: `crates/frust-widgets/src/page_view.rs` module docs (*v1 limits*).

### `glyph-fab-no-keyboard-activation` — the Glyph `fab` takes no keyboard focus and cannot be activated by key

**Observed**: `frust_glyph::fab` is pointer- and semantics-activatable (`Role::Button`) but is not a Tab
stop and does not answer Enter/Space; press feedback is an instant fill tint.

**Applies to**: keyboard-only desktop users of `fab`.

**Why accepted**: the fab shipped for the touch switcher flow; focus and key activation are
follow-up work.

**Evidence**: `plugins/glyph/src/fab.rs` (no focus or key handling in `FabWidget`).

### `scroll-physics-claim-down-snapshot` — nested-scroll arbitration is a `Down`-time snapshot with no mid-gesture handback

**Observed**: the ambient inner-scroll claim (`InnerScrollState`, `scroll.rs`) is written once, as a
nested scrollable reports itself while its host forwards the gesture's `Down`, and the outer's own
defer decision (`deferring`) is sticky for the rest of that gesture. Content that becomes scrollable
mid-drag (e.g. new rows load in) or an inner surface reaching an edge it wasn't at on `Down` never
changes the arbitration outcome; a gesture the outer already took over can never hand it back to a
newly-eligible inner, and vice versa. `.yield_drag_at_edge()` on `ScrollView`/`ListView` narrows this for one case, an enclosing same-axis `GestureDetector`: it too is decided once at the `Down` (`takes_at_down`), so it hands nothing back mid-gesture either.

**Applies to**: any nested-scrollable layout using the baseline `ScrollView`/`ListView`'s built-in
arbitration; a single stationary `Down`-time state decides the whole gesture.

**Why accepted**: the same Down-time-snapshot tradeoff the navigator's own edge-swipe arming already
lives with (the `swipe_claim` stack of `WidgetLocals`) — arbitrating once at `Down` is what
keeps the takeover decision a single read rather than a per-`Move` re-evaluation; the fix is a
strictly larger seam (a live-updating claim), not a bug in the one shipped.

**Evidence**: `crates/frust-widgets/src/thread_state.rs`'s `scroll_claim` field of `WidgetLocals` and `scroll.rs`'s `InnerScrollState` module docs
(*Nested scrolling: innermost wins*); the `deferring`/`inner_at_down` fields of `ScrollSurfaceCore`
in `scroll_core.rs`.

### `scroll-physics-rubber-band-legacy-path-and-easeback` — `RubberBand` keeps the pre-seam fling/settle path, and its ease-back is now path-dependent

**Observed**: `RubberBand::create_ballistic_simulation` always returns `None` by design, so a
`RubberBand`-installed surface still runs both widgets' pre-seam hand-rolled fling/settle code
rather than the generic `Simulation`-driven ballistic path every other physics uses — unifying the
two is recorded, unstarted follow-up work, not a behavior-preserving detail of the extraction.
Separately, under the surfaces' per-move drag convention (every `Move` mapped against the *live*
position), a pull-and-return within one gesture no longer lands exactly at rest: `RubberBand` has no
easing/tensioning split of its own, so it resists the past-edge part of a *returning* delta too,
leaving the surface slightly scrolled after the finger comes all the way back.

**Applies to**: any app opting into `.physics(RubberBand::new())`; every shipped one-shot pull
number (refresh trigger, stretch intensity) is unchanged — only a pull-and-return within a single
gesture lands off-rest.

**Why accepted**: `RubberBand` exists to preserve the exact pre-seam feel where the mapping is
linear, not to gain the generic ballistic driver — unifying it is future work. The ease-back delta
is the one place the new per-move convention and the old whole-excursion one genuinely part ways,
pinned rather than papered over.

**Evidence**: `crates/frust-widgets/src/physics/rubber_band.rs` module docs (*What lives here, and
what deliberately does not*, *Under the surfaces' per-move drag convention*) and its
`per_move_deltas_telescope_to_the_pre_seam_pull` test.

### `scroll-physics-min-fling-ladder-disagreement` — a release below a physics' fling minimum still glides, on the legacy fallback's own threshold

**Observed**: a release velocity below the installed physics' `min_fling_velocity()` (e.g. below
`Bouncing`'s 100 px/s) makes `create_ballistic_simulation` decline, but the release does not simply
stop — it falls through to the widgets' legacy fling path, which is gated on its own, lower, pinned
`FLING_STOP` threshold (30 px/s) instead. A release between the two (e.g. 60 px/s under `Bouncing`)
therefore still glides, just on the legacy curve rather than the physics' own.

**Applies to**: any physics whose `min_fling_velocity()` sits above `FLING_STOP`, on a release that
lands strictly between the two thresholds — today `Bouncing` (100 px/s minimum) is the shipped case.

**Why accepted**: the two ladders serve different purposes — the physics' minimum gates its own
ballistic simulation, `FLING_STOP` gates the separate legacy fallback that every non-simulation-
returning physics (and any in-range release) still runs — and the disagreement is pinned by a test
rather than silently drifting; closing the gap is a product-feel call (should a sub-minimum release
glide at all), not a bug fix.

**Evidence**: `crates/frust-widgets/src/scroll.rs`'s `default_min_fling_gate_is_one_hundred` test.

### `scroll-physics-stationary-hold-momentum-not-ported` — a finger that pauses before releasing still carries momentum

**Observed**: Flutter's `ScrollDragController.end` drops carried momentum a third way beyond the
sign/magnitude gate — `_maybeLoseMomentum` — when the finger held still before letting go. Both
widgets' `fling_start_velocity` port only the sign and magnitude guards; a press that stalls live
motion, pauses, then releases slowly in the same direction still adds the interrupted motion's
momentum here.

**Applies to**: any release that interrupts an in-flight fling/ballistic, pauses, and then lets go
in the same direction the interrupted motion was travelling.

**Why accepted**: a smaller, explicitly recorded gap rather than an unnoticed one — the sign and
magnitude guards are the load-bearing pair (they prevent a flick back the other way from inheriting
momentum it should cancel); the stall guard is a refinement on top, not ported.

**Evidence**: `crates/frust-widgets/src/scroll_core.rs`'s `fling_start_velocity` doc comment
(*Accepted gap*).

### `scroll-ios-trackpad-no-momentum` — a trackpad scroll on iPadOS stops where the fingers lift

**Observed**: the iOS shell turns a wheel or two-finger trackpad scroll into per-callback deltas
and its recogniser ends at lift-off. The core scroll event has no phase that could carry a fling, so
the momentum a native `UIScrollView` adds after the fingers lift is not delivered.

**Applies to**: iPadOS (and iOS) with a trackpad or Magic Mouse; Android wheel scroll is unaffected.

**Why accepted**: carrying UIKit's momentum needs a scroll phase in the core event, a separate
decision; the scroll itself, its direction and its deltas are correct.

**Evidence**: `FrustView.swift`'s `pointerScrolled` doc comment.

### `scroll-physics-ballistic-early-stop-conservatism` — a partial boundary rejection or inward velocity still pumps to `is_done`

**Observed**: `ballistic_is_pinned_outward` (both widgets) only ends a simulation early when the
physics rejects the *whole* excess and the curve's velocity still points further out of range; a
*partial* rejection or an inward velocity each keep the simulation running the rest of its frames,
even though most such cases can never bring the offset back on screen either. Separately in
`ListView`, `max_offset` is a converging estimate in variable-extent mode, so a fling stopped
against an under-estimated end stays stopped rather than resuming once later row measurements push
the real end further out.

**Applies to**: any ballistic release ending near a boundary under a non-fully-rejecting physics
(the `Bouncing` family); the `max_offset` caveat applies only to a keyed `ListView` with
`.estimated_item_extent(px)` set.

**Why accepted**: deliberately conservative rather than guessed at — a physics whose rejection
merely rounds to the excess, or an edge spring released outward that crosses back within a few
frames, both need the simulation still running; only the fully-rejected-and-still-outward case is
one-way for every curve in `crate::physics::simulation`. The `ListView` estimate case is a strictly
smaller version of the same tradeoff windowed virtualization already accepts elsewhere.

**Evidence**: `crates/frust-widgets/src/scroll_core.rs`'s `ballistic_is_pinned_outward` doc comment.

### `detent-sheet-handle-only` — a sheet drags by its content only through a flagged same-axis scroll, with no mid-gesture hand-off

**Observed**: `DetentController` is a headless driver. A sheet whose content is a same-axis `ScrollView`/`ListView` built with `.yield_drag_at_edge()` and wrapped in a `GestureDetector` gets the drags that would only pull the content past its edge: a finger-down drag with the content at its top, or a finger-up drag at its end. What remains: once the scroll has taken a drag (mid-content, moving at the `Down`, or displaced) it keeps the whole gesture, so content scrolled to its top mid-drag does not hand over to the sheet until the next `Down`; the yield is same-axis only; a detector separated from the flagged scroll by another scroll surface sees the flagged scroll's press-time report only when that surface's own report is unregistered (its content fits, or its physics refuses drags), and never sees the flagged scroll's `took_drag` mark (see `scroll-physics-yield-took-drag-not-forwarded`); and an unflagged scroll still takes a same-axis drag before a sheet below or around it keeps it, unless the detector opts in with `defer_to_nested_drags()`, which stands it down for a scroll below that can take a vertical drag. The playground sheet therefore still lives on a full-screen pushed route and moves only by its grab handle.

**Applies to**: draggable sheets built on `DetentController` whose content scrolls and should hand off to the sheet within one gesture, or that sit behind a second scroll surface.

**Why accepted**: the arbitration is the `Down`-time snapshot recorded in `scroll-physics-claim-down-snapshot`; a mid-gesture hand-off needs the larger live-claim seam, not a change to the controller.

**Evidence**: `crates/frust-widgets/src/scroll.rs` module docs (*Yielding at an edge*); `examples/playground/src/pages/sheet.rs` module docs; `examples/playground/tests/resting_sheet.rs`.

### `scroll-physics-nested-drag-claim-press-snapshot` — the nested drag claim is read once at the press, and second contacts do not take part

**Observed**: `GestureDetectorView::defer_to_nested_drags()` reads the `claim_drag` axes collected while the primary `Down` is forwarded. A claimant that claims and then long-presses, or never drags, still keeps the opted-in detector out for that press. A second contact neither claims nor is considered.

**Applies to**: opted-in detectors around controls that claim on press (sliders, custom widgets calling `claim_drag`).

**Why accepted**: a mid-gesture handback needs the live-claim seam recorded in `scroll-physics-claim-down-snapshot`; the press-time claim keeps the opt-in a pure read of the `Down` forward.

**Removal trigger**: retire this entry when the claim becomes a live per-contact cell that a scroll surface and a detector re-read during the gesture, so a claimant that stops dragging hands the press back and a second contact can claim.

**Evidence**: `crates/frust-widgets/src/drag_claim.rs` module docs; `crates/frust-widgets/tests/nested_drag_stand_down.rs`.

### `scroll-physics-nested-drag-claim-no-opt-in-fitting-scroll` — without an opted-in detector above, a fitting `Bouncing` or `RubberBand` scroll still takes the press from a control inside it

**Observed**: a scroll whose content fits, on `Bouncing` or `RubberBand` physics, takes the press to rubber-band and cancels a same-axis control inside it (a slider, a drag row). Under a detector built with `defer_to_nested_drags()` the surface leaves the press to that control instead; with no such detector above, the default is unchanged.

**Applies to**: short `Bouncing` scrolls (the default physics except on Android) that hold a same-axis drag control and sit under no opted-in detector.

**Why accepted**: the stand-down is part of the opt-in's contract, and changing the default would alter rubber-banding for every short scroll in every app.

**Evidence**: `crates/frust-widgets/src/scroll_core.rs` (`leaves_press_to_claimant`); `crates/frust-widgets/tests/nested_drag_stand_down.rs` (`a_fitting_bouncing_scroll_under_a_plain_outer_takes_the_press`).

### `scroll-physics-fitting-scroll-press-decision` — a fitting scroll decides at the press whether it leaves the press to its content

**Observed**: the decision to stand out of a press is taken at the primary `Down` and stored. A surface whose content grows during the press stays out until the next press, and a control that claims on press and never drags leaves a fitting scroll without its rubber-band for that press.

**Applies to**: fitting scrolls under an opted-in detector whose content changes size mid-press, or that hold a control that claims without dragging.

**Why accepted**: same snapshot as `scroll-physics-claim-down-snapshot`; each press is decided afresh, so the effect lasts one press.

**Evidence**: `crates/frust-widgets/src/scroll_core.rs` (`takes_no_drag_at_down`, `pointer_down`); `crates/frust-widgets/tests/nested_drag_stand_down.rs` (`a_fitting_bouncing_scroll_decides_every_press_afresh`).

### `scroll-physics-nested-drag-claim-unopted-middle-detector` — a same-axis detector with no opt-in between an opted-in detector and a fitting scroll drags together with the control inside the scroll

**Observed**: with an opted-in detector above, a same-axis drag detector without the opt-in between it and a fitting scroll, and a same-axis control inside that scroll, the middle detector and the control both start a drag, and the opted-in outer detector stays out.

**Applies to**: nested drag detectors where only the outermost opted in.

**Why accepted**: a detector's default is that it and its child both act; the opt-in is per detector and is not inherited by a detector below it.

**Evidence**: `crates/frust-widgets/tests/nested_drag_stand_down.rs` (`a_non_opted_middle_detector_still_starts_when_the_outer_defers_to_a_nested_claimant`).

### `scroll-physics-nested-scroll-report-hand-up` — a scroll surface whose own report is unregistered hands up the press-time report of a scroll nested inside it

**Observed**: a scroll surface whose own press-time report is unregistered (its content fits on default physics, or its physics refuses the press) hands up the report of a scroll nested inside it, so an enclosing scroll defers to that nested scroll. This holds with no detector involved and changed the default for scroll-in-scroll. A drag over an inner scroll that is mid-content moves only the inner scroll and the outer offset stays 0. A finger-up drag over an inner scroll at its end, a direction it cannot consume, leaves the inner scroll where it is and moves the enclosing scroll.

**Applies to**: a long scroll around a scroll whose content fits (or whose physics refuses the press) around a long scroll; the tests cover `Clamping` physics on all three surfaces only.

**Why accepted**: the hand-up is what lets the innermost scroll that can take a drag win through a surface that has nothing to scroll; a drag the inner scroll cannot consume then passes to the enclosing scroll, which takes it.

**Evidence**: `crates/frust-widgets/src/scroll_core.rs` (`pointer_down`); `crates/frust-widgets/tests/nested_scroll_report.rs` (`a_drag_over_an_inner_scroll_mid_content_moves_only_the_inner_scroll`, `a_drag_the_inner_scroll_cannot_consume_moves_the_outer_scroll`).

### `scroll-physics-yield-took-drag-not-forwarded` — a yielding scroll's `took_drag` mark is not forwarded through a surface between it and the detector

**Observed**: a `yield_drag_at_edge` scroll that takes a drag writes the `took_drag` mark into the press's nearest scroll-claim cell, and a scroll surface between it and a detector does not forward that mark to the detector. In the pinned case (a press at the flagged scroll's top, a drag into its content, then a reversal back past the press point) the detector stays out anyway, because it stood down once at the slop crossing from the press-time report handed up through that surface and stays out for the rest of the press. Whether any reachable gesture lets the missing mark start the detector has neither been found nor ruled out.

**Applies to**: a flagged scroll inside a second scroll surface under a drag detector.

**Why accepted**: forwarding the mark needs the live-claim seam recorded in `scroll-physics-claim-down-snapshot`, because the mark is written mid-gesture and a `Down`-time snapshot cannot carry it.

**Evidence**: `crates/frust-widgets/src/scroll.rs` module docs (*Yielding at an edge*); `crates/frust-widgets/src/gesture.rs` (`vertical_defers_to_scroll`); `crates/frust-widgets/tests/scroll_edge_yield.rs` (`a_reversal_through_another_surface_never_starts_the_detector_either`, which pins the stand-down and not the forwarding of the mark).

### `scroll-physics-nested-drag-claim-vertical-only` — the opt-in's scroll rule is vertical-only

**Observed**: the scroll rule of `defer_to_nested_drags()` covers vertical drags only: an opted-in detector's horizontal recognizer does not defer to a horizontal pager or scroll, and both act.

**Applies to**: opted-in detectors with a horizontal drag around horizontal scrolls or pagers.

**Why accepted**: the claim is a direction-free press snapshot; closing this needs per-direction live claims.

**Evidence**: `crates/frust-widgets/tests/nested_cross_axis_scroll.rs`; `crates/frust-widgets/tests/nested_drag_stand_down.rs`.

### `scroll-physics-nested-drag-claim-one-way-yield-hides-claim` — a `yield_drag_at_edge` scroll that yields one direction hides its content's own-axis claim

**Observed**: a flagged scroll that yields one direction still hides the own-axis claim of a control inside it, so that control and the detector both drag in the yielded direction.

**Applies to**: opted-in detectors around a flagged scroll holding a same-axis control.

**Why accepted**: the claim carries no direction, so the surface cannot pass it up for one direction only.

**Evidence**: `crates/frust-widgets/src/scroll_core.rs` (`pointer_down`); `crates/frust-widgets/tests/nested_drag_stand_down.rs`.

### `scroll-physics-nested-drag-claim-undeclared-drags` — only some drag-taking widgets declare a drag claim

**Observed**: only `GestureDetector`, `pan_zoom`, the core, Material, shadcn and beUI sliders and custom `claim_drag` callers declare a claim; every other drag-taking widget (`edge_pan`, `draggable`, `card_switcher`, a scrollbar thumb and the rest) declares none, so an opted-in detector does not stand down for it.

**Applies to**: opted-in detectors around those widgets.

**Why accepted**: each widget needs its own audit of when it will really drag; custom widgets can declare through `claim_drag`.

**Evidence**: `crates/frust-widgets/src/drag_claim.rs` module docs.

### `scroll-detent-semantics-bounds-at-rest` — accessibility bounds of content inside a moving detent or scroll surface refresh when the motion comes to rest, not during it

**Observed**: a `DetentController` panel or a scroll surface moves its content in paint and events,
outside a rebuild, so the published accessibility tree keeps the positions of the last frame it was
pushed on. Both raise `request_semantics_refresh` when a drag, settle, fling or controller motion
ends, so the bounds catch up at rest. While the motion runs, a screen reader or an automation query
reads the pre-motion bounds.

**Applies to**: assistive technology and drive queries that read node bounds of content inside a
moving sheet or scroll surface mid-motion; a widget whose geometry moves in paint without raising
the refresh has the same lag.

**Why accepted**: republishing the tree every frame of a motion costs far more than the one refresh
at rest, and an accessibility client acts on a node once the surface has settled.

**Evidence**: `crates/frust-widgets/src/motion/detent.rs` (`request_semantics_refresh` at drag end,
settle end and placement); `crates/frust-widgets/src/scroll_core.rs` (`ScrollSurface` doc and the
pump's rest edge); `crates/frust-core/src/repaint.rs`.

### `detent-feel-constants-untuned` — the detent resistance and projection constants are community-approximate and not tuned on a device

**Observed**: a rubber-banded drag resists at the scroll code's `OVERSCROLL_RESISTANCE` (0.5, flat,
not depth-aware) and a projected release extrapolates over `DEFAULT_FLING_PROJECTION` (about
0.499 s, the scroll friction asymptote). Both are community approximations of the platform feel. The
resting sheet is headless-tested, but the by-hand judgement of how a drag and a fling feel on an
iPhone and an Android phone has not been done.

**Applies to**: authors using `Overdrag::RubberBand` or `ReleaseTargeting::projected()`; a sheet may
resist or land differently from the platform's own.

**Why accepted**: the constants are shared with the scroll code so the two agree; tuning them
needs a device judgement that is owed, and `ReleaseTargeting::Projected { seconds }` already lets an
app choose its own projection time.

**Evidence**: `crates/frust-widgets/src/motion/detent.rs` (`DEFAULT_FLING_PROJECTION` docs,
`Overdrag::RubberBand`); `examples/playground/README.md` (Sheet section manual checks).

### `detent-no-baseline-resting-sheet` — the baseline widget set has no resting sheet

**Observed**: the baseline set has no resting-sheet widget: `DetentController` is the headless
driver and the only consumer is the playground's `pages/sheet.rs`, a custom `Widget`. The shadcn and
Material modal hosts use `Detents` alone and dismiss on close.

**Applies to**: apps wanting a never-dismissed bottom sheet; they write the widget and its
accessibility handle themselves.

**Why accepted**: the controller shipped first so the widget's drag, release and settle conventions
could be checked on a phone before a widget fixes them.

**Evidence**: `examples/playground/src/pages/sheet.rs`; `crates/frust-widgets/src/motion/detent.rs`.
