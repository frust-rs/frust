# Limitations: List views, slivers and retained layers

Keyed lists, slivers, card switcher, retained pages and backdrop blur.

### `list-view-anchor-same-frame-both-sides` — a same-frame mutation on both sides of a keyed `ListView`'s anchor can leave the scroll position uncorrected for one frame

**Observed**: a keyed `ListView` re-anchors its scroll offset with an anchor-shift probe that tests
only two candidate index shifts. A frame that mutates rows on both sides of the anchor (e.g. a
prepend above and an append below) can miss that probe, leaving the scroll position uncorrected for
that frame, a visible jump. Any pending measured-anchor correction is discarded rather than
committed into geometry it can no longer explain.

**Applies to**: keyed `ListView` (`ListView::builder_keyed`) rows when one frame mutates both sides
of the anchor row. Fixed for `sliver_list`, whose anchoring goes through `locate_key` (a scan up to
64 items, `KEY_SCAN_RADIUS`, either side of the anchor's previous index shifted by the frame's net
count change) and the viewport's correction loop: a two-sided mutation is anchored
exactly when the anchor row moved by no more than that radius.

**Why accepted**: the cost is one frame's scroll position, never a misattached measurement or a
leaked row entry. Correcting every two-sided mutation would re-key all `item_count` items, the O(N)
work the keyed design exists to avoid.

**Trigger for removal**: a two-sided correction that does not re-key every item (see the
`list_view.rs` module doc, *Cache hygiene*), or a device report of the jump in a real app.

**Evidence**: `crates/frust-widgets/src/list_view.rs` (module doc, *Cache hygiene*, the "Two acknowledged
gaps" paragraph); [widgets/list-view.md](../widgets/list-view.md) (*Two row-identity models*) and
[widgets/slivers.md](../widgets/slivers.md) (*Correction-based anchoring*).

### `list-view-removed-offscreen-row-keeps-height-entry` — a row removed outside a keyed `ListView`'s materialised window keeps its measured height entry

**Observed**: a keyed variable-extent `ListView` (`.estimated_item_extent(px)`) records each visited row's measured height by key. A row removed from the data while it lies outside the materialised window keeps its entry: noticing it would mean re-keying all `item_count` items, the O(N) work the keyed design exists to avoid. The measured cache is bounded only by the keys a session has visited (one `f64` and an index per visited row), and an LRU cap is a named deferral. The module docs say the gap costs accuracy in an already-estimated total, never a misattached measurement.

**Applies to**: keyed `ListView`s in variable-extent mode whose rows are removed while scrolled well away from them, for example a long transcript whose oldest rows are dropped while the reader is at the newest; a removal at the tail shrinks `item_count` and is reclaimed (`list_view.rs`, *Cache hygiene*).

**Why accepted**: finding the removed row costs a pass over every key on each reconciled frame; a row that leaves while it is in or near the window is dropped by the departing-row probe, so only far removals are affected.

**Trigger for removal**: an LRU cap on the measured cache, or a removal probe that does not re-key every item.

**Evidence**: (2026-12-16) `crates/frust-widgets/src/list_view.rs` module docs (*Cache hygiene*: "Two acknowledged gaps", the visited-key bound and the LRU deferral); read from the docs and the code, not a device observation.

### `sliver-v1-scope` — the sliver viewport ships a deliberately narrow v1

**Observed**: `custom_scroll_view` and the sliver family lay out and scroll forward-growing content
only, with these gaps:

- forward growth only: no reverse growth and no `center` anchor sliver;
- no overlap absorber or `NestedScrollView`-style coordination between a header and an inner scroller;
- no snapping persistent headers, and no stretch or expansion past `max_extent` during overscroll;
- a floating header reveals only under a drag or fling (the viewport reports Idle for a wheel step,
  a controller `jump_to` or `animate_to`, as Flutter's pointer-scroll does);
- header and content rebuild one frame after the geometry that drove them (paint requests the frame
  and the next rebuild calls `build`), so a resizing header's content lags by one frame;
- a gap above row 0 wider than the scroll position (rows above measured shorter than estimated) in a
  `sliver_list` closes with a visible shift, as in Flutter;
- a horizontal viewport needs a bounded height;
- a plain `custom_scroll_view` ignores `scroll_to_item` (only a keyed `ListView` or an `item_strip`
  resolves keys); a controller `animate_to` ignores a scroll-offset correction (absolute target, as
  in Flutter);
- the shared core is built per axis and follows an axis change on rebuild; only the stretch
  overscroll transform is still transposed for a horizontal viewport. `SliverConstraints` has no
  constructor (needed before it could become `#[non_exhaustive]`).

**Applies to**: apps composing a `custom_scroll_view` that need any behavior above.

**Why accepted**: the v1 covers the common collapsing-header, lazy list and grid compositions; each
gap needs protocol work (a second growth direction, an overlap absorber) not worth carrying before a
real consumer asks.

**Trigger for removal**: each bullet is deleted when it lands, the entry when the last one does.

**Evidence**: `crates/frust-widgets/src/viewport.rs`, `crates/frust-widgets/src/slivers/` module
docs; [widgets/slivers.md](../widgets/slivers.md).

### `retained-pages-budget-refusals` — a retained page is a budgeted, refusable cache; every refusal paints plain

**Observed**: the retained store (`frust-engine::cache::retained`) keeps page textures within a byte
budget tiered by adapter family (`FRUST_ENGINE_RETAINED_BUDGET_MB` overrides). A body is refused —
rendered inline, its key absent from the ledger — when the compiler marked it unretainable (under a
rounded or path clip mask; it draws a punch, an external texture, a shader quad or a `BackdropBlur`;
a stray pop cut it; it is not wholly inside the viewport and every scissor), when it is empty, draws
outside its rect, exceeds the texture ceiling or the whole budget, or reuses a key within a frame. A
`DrawRetained` the store cannot serve refuses the frame (`EngineError::RetainedKeyMissing`); the
shell repaints it without pages. Widget-side limits: navigator pages at rest paint plain (only a
transition's seed frame records the leaving page, and a slide's entering page paints plain); bodies
using paint side channels (IME, platform view, input shield, overlay, selection toolbar, hero) paint
every frame and hero pages never draw a page; a page moved by a fractional translation composites up
to half a pixel off the inline frame (translation rounds to whole device pixels); a boundary inside a
clipping container cannot see that clip, so it may record a body the engine then refuses to retain.

**Applies to**: apps using `repaint_boundary`, `AnimatedOpacity::cached`, navigator or switcher
transitions.

**Why accepted**: a refusal degrades to an inline, page-less paint for that frame, never to a wrong
pixel: "key absent from the ledger" also holds for an already-resident key whose re-record was refused,
nested or unrendered (its page is evicted), and the paint serial stops a dropped scene passing an older
page off as the latest recording. The one leftover case is a key drawn and refused-on-re-record in the
same frame, which keeps the drawn page; hover and focus transitions re-record every boundary once; the kill switches `FRUST_NO_RETAINED_LAYERS` and `FRUST_ENGINE_NO_LAYERS` revert wholesale.

**Trigger for removal**: a boundary that sees its enclosing clip, and subpixel-exact page placement.

**Evidence**: `docs/RENDER_ARCHITECTURE.md` (`cache::retained`); `crates/frust-widgets/src/repaint_boundary.rs`.

### `retained-ledger-single-renderer` — the retained ledger slot and repaint flag are process-global

**Observed**: the published ledger slot and the repaint-owed flag are process-global. A second renderer in one process (a second desktop window, iOS multi-scene, several web canvases) would publish over the first and is not detected. A `RenderRoot` replaced in-process while the renderer lives restarts its paint serials at 1, a narrow window in which the ledger's `frame` can exceed the new serials.

**Applies to**: multi-window, multi-scene or multi-canvas hosts using retained layers.

**Why accepted**: every shell hosts one renderer today; a wrong page needs both a second renderer and colliding keys.

**Trigger for removal**: a shell hosting a second renderer per process; key the slot and flag per renderer.

**Evidence**: `crates/frust-shell-common/src/render_split.rs`.

### `retained-stale-ledger-eviction-thrash` — an eviction between a ledger publish and the next scene refuses the whole frame

**Observed**: an eviction, shrink or clear landing between a ledger publish and the UI's next scene makes that scene's `DrawRetained` fail. The engine refuses the whole frame (`EngineError::RetainedKeyMissing`, nothing presented), clears every retained page, and the shell repaints against the empty ledger. Near the budget (`RetainedBudget`: 32 MiB on a phone, about three full-screen pages; 64 MiB on the `mobile_large` tier) this can recur, and each refusal is only debug-logged.

**Applies to**: mobile apps with several full-screen retained pages near the budget. See `retained-pages-budget-refusals` for the other refusals.

**Why accepted**: the result is a correct but slower frame, never a wrong pixel.

**Trigger for removal**: device evidence of repeated refusal thrash, or a scene that echoes the ledger generation it was built against, so only the offending key is refused.

**Evidence**: `crates/frust-engine/src/cache/retained.rs` module docs and `RetainedBudget`; `EngineRenderer::take_retained_refusal` in `crates/frust-engine/src/renderer.rs`.

### `backdrop-blur-bound` — `BackdropBlur` has five limits

**Observed**: (1) no backdrop inside a translucent (isolated) layer, a retained body or a suppressed
layer — it is dropped, not blurred, so on a fading page glass loses its blur for the length of the fade; (2) at most the per-frame cap, more refuses the whole frame
(`EngineError::TooManyBackdrops`, never a degraded render): `MAX_BACKDROPS_PER_FRAME` (4) by
default, an app sets it with `set_max_backdrops_per_frame` (process-wide, clamped to
`1..=BACKDROP_CAP_CEILING`, 16); only a backdrop whose blur region reaches the frame target counts, and one inside a layer below full opacity (dropped, per item 1) does not,
so glass in the warm band a `Flex` inside a `ScrollView` paints one viewport beyond the visible
area does not count, but the up-front test ignores retained corrections and clip coverage and can
over-count a backdrop the frame later drops inside a clipped or retained region, and, when a retained body's layer brackets are unbalanced, stops exempting backdrops under translucent layers for the rest of the scene, so those are counted too and the frame is refused only if the total then exceeds the cap; (3) pixels beyond the frame border read as
transparent, so a blur at the edge fades; (4) a region past the page ceiling is refused; (5) a
fragment-sampled copy of an sRGB target loses precision. The CPU oracle blurs its own canvas and is
exact only for device σ <= 2; the `unit-backdrop-blur` golden compares with the clip rim eroded.
On the direct present arm a frame carrying a backdrop renders via an intermediate and pays one
present copy (T400: ≈0.239 ms/frame at 1080x2400, ≈0.189 ms at 1920x1080).

**Cost of raising the cap** (delivered fps, 600 frames per cell, N sigma-12 `glass_surface`s at cap N
over animated stripes; GPU timestamps do not capture blur work on these devices, so fps is the
signal): Pixel 5 (Adreno 620, 90 Hz, split thread) 0 surfaces 89.8, 4: 83.3, 6: 57.2, 8: 44.7, 4 at
sigma 24: 67.4 — about +2.6 ms of frame interval per backdrop past 4, linear, and sigma 24 costs about
one extra sigma-12 backdrop; iPhone 13 mini (60 Hz, single thread) 60 through 6, 53.5 at 8 (its
split arm is pacing-capped at 40 fps even with no surfaces, so it is not cited); Mac M4 (120 Hz)
120 through 8. A frame over the cap is refused, never slow. Cost scales with sigma as well as count,
so the default stays 4 and an app targeting stronger hardware raises it.

**Applies to**: frosted-glass style chrome.

**Why accepted**: the schedule serves one blurred copy per backdrop at the frame's root; nesting inside
layers needs the general scheduler.

**Trigger for removal**: the general scheduler, or a measured need above the 16 ceiling.

**Evidence**: `docs/RENDER_ARCHITECTURE.md` (`schedule::build_frame`); golden `unit-backdrop-blur`
(cpu, engine-metal-macos and engine-vulkan-nvidia-t400); backdrop-cap device gate, 2026-11-05,
commit aea75586e (Pixel 5, iPhone 13 mini, Mac M4).

### `cupertino-glass-intent-not-sigma` — the iOS-27 glass scale carries radius-family blur values, not sigma

**Observed**: `frust_cupertino::glass::ios27()` sets `blur_radius_intent` to 75 (chrome), 45 (bar)
and 15 (control), the mined kit's radius-family numbers. `glass_surface` reads the field as a Gaussian
sigma in logical px (CSS `blur(Npx)` is sigma N), so under Cupertino it blurs far more heavily than
the design intends and the engine clamps the largest values to its maximum sigma. Cost also scales
with sigma (see `backdrop-blur-bound`).

**Applies to**: `glass_surface` (and any widget passing the intent to `PaintScene::backdrop_blur`)
under the Cupertino theme; other design systems author their own sigma.

**Why accepted**: the correct sigmas have not been re-derived from the kit; rewriting the numbers
without that source would swap one guess for another.

**Trigger for removal**: re-derive the three tiers as sigma in `plugins/cupertino/src/glass.rs`
and compare against the kit.

**Evidence**: `plugins/cupertino/src/glass.rs` (`ios27`), `crates/frust-theme/src/glass.rs`
(`GlassMaterial::blur_radius_intent`), `crates/frust-widgets/src/glass_surface.rs`.

### `card-switcher-blocking-bounded` — the card switcher blocks input only within its own bounds

**Observed**: while open (or animating), `card_switcher` swallows pointer input to the shrunken live
child and the stage, but only inside the pattern's own bounds; chrome laid out outside it (an app bar,
a bottom bar hosted around the pattern) stays interactive. Focus-routed input (Key, IME,
EditCommand) is suspended while open: the open flip clears the live child's focus
(`CardSwitcherWidget::suspend_child` saves and clears its focus link) and the close flip restores it,
and focus-routed events reach only a pod that `holds_live_focus()`. `InputEvent::Shortcut` is a
broadcast, though, and `CardSwitcherWidget::event` forwards every broadcast to the live child
regardless of `engaged()`, so a shortcut registered by the live page still fires while the stage is
open.

**Applies to**: apps that place the pattern below app chrome rather than around the whole shell page.

**Why accepted**: the pattern is a paint-and-input stage over one child, not a window-level modal;
wrapping the whole shell page gives full blocking.

**Evidence**: `crates/frust-widgets/src/motion/card_switcher.rs` module docs (*Input blocking*
paragraph), `blocked_pointer`, `suspend_child` (open) / the close-flip restore, and the broadcast
branch of `CardSwitcherWidget::event` in the same file; `InputEvent::is_broadcast` and
`is_focus_routed` in `crates/frust-core/src/event/input.rs`; `holds_live_focus` in
`crates/frust-core/src/widget.rs`.

### `card-switcher-peers-no-semantics` — the card switcher's peer cards are absent from the accessibility tree

**Observed**: `CardSwitcherWidget::semantics` emits the live child and, while open, the live-label,
dots and action-bar slots, but never the peer faces or their labels. Peer selection is therefore
pointer-only, and the blocked live child's controls stay in the tree while the stage is open.

**Applies to**: screen-reader and switch-access users of `card_switcher`.

**Why accepted**: v1 scope; peer semantics and hiding the blocked child are follow-up work.

**Evidence**: `crates/frust-widgets/src/motion/card_switcher.rs` (`fn semantics`) and the dots
`Role::Status` node in `plugins/glyph/src/page_dots.rs`.

### `card-switcher-tap-only-selection` — peer cards are selected by tap only; the strip has no wheel, vertical or nested-claim behaviour

**Observed**: a fling on the peer strip never selects a card; selection is a tap that the strip did not
take over, and taps during a centring tween are ignored (every pointer event is swallowed until the
callback fires). Wheel input does not scroll the strip, the strip registers no nested scroll claim, and
v1 has no vertical gesture (e.g. swipe-up to dismiss a card).

**Applies to**: any app using `card_switcher` or the Glyph skin; desktop wheel users must tap or drag.

**Why accepted**: tap-only selection keeps the centring tween and the `expanding` handshake
single-writer; the missing gestures are v1 scope, not a design gap.

**Evidence**: `crates/frust-widgets/src/motion/card_switcher.rs` module docs (tap rules, strip), the strip's
`forward_wheel`, and the `CardSwitcherView::expanding` / `on_select` docs (the selection handshake).

### `card-switcher-android-strip-ends-clamp` — on Android the card strip's ends stop dead

**Observed**: the peer strip runs `PageSnap::extent(stride)` over `default_physics()`, so on Android
(`Clamping` + `Stretch`) the first and last card stop dead at the ends and no stretch is drawn on the
strip, while iOS and desktop (`Bouncing` + `Translate`) rubber-band. Matches the platform default
elsewhere in the framework; found at the Pixel 5 / iPhone 13 mini / desktop gate.

**Applies to**: Android builds of `card_switcher` and the Glyph skin.

**Why accepted**: it is the platform-adaptive default the scroll surfaces already ship; naming a
physics on the strip would diverge from it.

**Evidence**: `crates/frust-widgets/src/motion/card_switcher.rs` module docs (strip physics);
`crates/frust-widgets/src/physics/mod.rs` `default_physics` / `default_overscroll_effect`;
`PageSnap::extent` in `crates/frust-widgets/src/physics/page_snap.rs`.

### `list-stick-to-end-jump-away-pulled-back` — a programmatic jump away from a stuck list is pulled back when the end next moves

**Observed**: on a `stick_to_end` list that is stuck, `ScrollController::jump_to` or `scroll_to_item` away from the end lands, and
the list stays stuck: `is_stuck_to_end` stays `true` and no `on_stick_change` fires, because only a user's move releases it.
The next layout that finds the end moved (a row grew or arrived, the viewport changed) pins the content back to the end,
so the jump is undone without a user action.

**Applies to**: keyed variable-extent `ListView` with `stick_to_end(true)`, while stuck.

**Workaround**: turn `stick_to_end` off before navigating away programmatically; turning it back on sticks only a list
already within the release threshold of the end.

**Why accepted**: a programmatic command never releases by design (growth and commands must not unstick a list the user
has not left); a command that means to leave the end needs the mode switched off first.

**Trigger for removal**: a controller command that leaves the end and releases the list, or a ruling that a jump releases.

**Evidence**: (2026-11-22) `crates/frust-widgets/src/list_view.rs` ("Stick to end" module section: "A `jump_to` or `scroll_to_item` away while stuck lands, and is pinned back by the next layout that finds the end moved"); a Phase review finding; `crates/frust-widgets/tests/list_stick_to_end.rs`. Headless tests only.

### `list-stick-to-end-fling-from-overscroll-loses-momentum` — a fling back from an overscrolled end of a stuck list loses its momentum

**Observed**: when a user pulls a stuck list past its end and releases with velocity back toward the content, the fling does
not carry its momentum: the end pin is held while any post-release motion is live and the fling's simulation fixes its
bounds at release, so the momentum is lost (per a Phase review finding).

**Applies to**: keyed variable-extent `ListView` with `stick_to_end(true)`, a release from beyond the end (bouncing
overscroll physics).

**Workaround**: none; a second drag scrolls on normally.

**Why accepted**: the stuck list's end is the fixed anchor and the settle is the safe outcome; carrying momentum back through
the pin needs the fling simulation to be re-bounded as the end moves.

**Trigger for removal**: a fling that keeps its momentum when released from an overscrolled end of a stuck list.

**Evidence**: (2026-11-22) a Phase review finding; `crates/frust-widgets/src/list_view.rs` ("Stick to end", release and re-stick paragraph); established from the code path and headless tests, not a device observation.

### `list-view-leading-buffer-edit-not-anchored` — a keyed `ListView` does not correct rows edited just above the viewport

**Observed**: a keyed exact-extent `ListView` keeps its anchor row in place when rows change above the viewport, but rows inserted into the gap between the window's first buffered row (the leading buffer is 2 rows) and the viewport-top row, or the one row in that gap removed, go uncorrected. The scroll offset stays put and the content moves by their summed extent: up on removal, down on insert, however many rows were inserted. Removing the row that holds the top edge itself is likewise uncorrected: the next row takes its on-screen place. An edit at the window's first row or anywhere above it is corrected. The same probe serves the estimated keyed mode, so it is expected there too, but it was not observed there.

**Applies to**: keyed `ListView`s (`builder_keyed`) that are not stuck to their end; for example a message
deleted just off-screen. A list under `stick_to_end` that is stuck anchors on its end instead of the
viewport-top row, so the gap does not apply while it is stuck.

**Workaround**: none in the framework. An app can compensate with `ScrollController::jump_to` by the summed extent of the rows edited.

**Why accepted**: it predates the exact-extent mode, the anchor probe only confirms rows by the first surviving window row (it cannot see a row it never materialized), and changing the probe affects all three extent modes. A removal is bounded to one row's extent, but a batch insert just above the screen moves the content by the whole batch.

**Evidence**: originates from a phase review finding of the exact-extent `ListView` work (2026-11-11); established from the code path and headless tests, not from a device observation: `crates/frust-widgets/src/list_view.rs` (`apply_exact_anchor_shift`, `anchor_shift_items`) and `crates/frust-widgets/tests/list_item_extent.rs` (`a_single_row_edit_inside_the_leading_buffer_is_not_corrected`, `two_rows_inserted_in_the_leading_gap_move_the_content_by_their_sum`, `removing_the_row_holding_the_top_edge_falls_back_to_a_row_above`, `editing_the_windows_first_row_is_corrected`).

### `container-fill-brush-uniform-radius` — a non-solid `ContainerView::fill_brush` rounds every corner to the largest radius

**Observed**: with unequal corner radii, a non-solid `fill_brush` (a gradient or an image brush) paints all four corners at the largest of the four radii, because the scene's brush fill takes one uniform radius. The border and a solid fill keep their per-corner radii, so a gradient fill can poke past a border that is rounded less at some corner. Brush coordinates are also only partly box-local: a gradient is placed in the box's own coordinates (the origin is its top-left), but an image brush stays in scene space.

**Applies to**: apps that set `.fill_brush(..)` together with a per-corner `.radius(CornerRadii::new(..))` whose corners differ, or that give `fill_brush` an image brush.

**Workaround**: use equal corner radii with a gradient or image brush, or a solid fill where per-corner radii are needed. Position an image brush in scene coordinates.

**Why accepted**: the scene's brush fill takes a single uniform radius. A per-corner brush fill needs a new scene call, and the uniform case is the common one for a header or card gradient.

**Evidence**: (2026-12-08) `crates/frust-widgets/src/container.rs` (`ContainerView::fill_brush` doc; the non-solid arm of the paint fill uses `resolved.largest()` and `localize_brush`), read from the code, not a device observation.
