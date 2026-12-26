//! Playground — the framework's plugin, native-capability, and general
//! testing showcase. It is deliberately **not** a design-system catalog
//! (`examples/glyph-catalog` owns that) and **not** a benchmark
//! (`benchmarks/` owns that): every section here exists to exercise a real
//! OS-facing capability — platform-view embedding, the camera plugin, native
//! platform controls, window-shape responsiveness, driving a real terminal
//! emulator, and the soft keyboard's IME seam — on a real device.
//!
//! This module is only the **shell**: the app state, the root [`navigator`]
//! (whose home page is a Material [`app_bar`](frust_material::app_bar) — a plug brand
//! mark, the "playground" title, and the brightness/reduce-motion/animations
//! toggles folded into its trailing actions — over a
//! [`pattern_switcher`](frust::motion::switcher::pattern_switcher) hosting one
//! of the [`pages::SECTION_LABELS`] section pages in a [`scroll_view`], the whole column inside one
//! [`safe_area`] and under a toast overlay), and the [`frust::app!`] entry
//! binding all three platforms. The section pages themselves live in
//! [`pages`] — each a `page(&PlaygroundState) -> impl View<PlaygroundState>`
//! (see `pages/mod.rs` for the page-fn contract).
//!
//! # Responsive navigation
//!
//! [`pages::SECTION_LABELS`] carries many destinations now — too many for a
//! single bottom nav bar to divide evenly without its labels wrapping (see
//! that constant's own doc). [`home_page`] picks between two shapes, the same
//! `use_context::<WindowMetrics>()` / named-breakpoint idiom
//! `pages::responsive` establishes (a missing context — the headless test
//! harness, or a shell that has not yet published one — falls back to the
//! narrow shape, same as that page):
//!
//! - **Narrow** (< [`NAV_WIDE_BREAKPOINT_PX`]): [`bottom_nav_bar`] shows the
//!   first [`pages::PRIMARY_NAV_COUNT`] sections plus a trailing "More"
//!   destination; pressing it opens [`more_overlay`], a full-section list
//!   overlay (dismissed by picking a section, or its own "Close" button).
//! - **Wide** (\u{2265} [`NAV_WIDE_BREAKPOINT_PX`]): [`side_rail`] replaces the
//!   bottom bar with an in-layout column listing every section, beside the
//!   page body (the `frust_material::navigation_rail` mounting contract's
//!   "Standard" shape) — nothing is ever behind an overflow menu at this
//!   width.
//!
//! Only that navigation chrome switches. The body is the same child at the same
//! position in both shapes, so a page keeps its state when a resize or a fold
//! crosses the breakpoint.
//!
//! [`bottom_nav_bar`] still rides the existing
//! [`navigation_bar`](frust_material::navigation_bar)/[`nav_item`](frust_material::nav_item)
//! chrome (neither needs an icon, so growing the label list costs nothing
//! there); [`side_rail`] and [`more_overlay`] are hand-rolled from baseline
//! [`button`]s instead of `frust_material::navigation_rail`/
//! `navigation_drawer` — those destinations carry a *mandatory* icon per
//! entry, and playground names no icon set for its sections (the
//! module docs' design-neutral charter: "Nothing in this app demonstrates a
//! design language"). [`pages::SECTION_LABELS`] stays the single source of
//! truth every shape reads from.
//!
//! Back-dismiss (a pushed overlay/page, then the root navigator) works with
//! **zero** app code — `frust::navigator` (imported below) auto-wires
//! Android/gesture back handling for the shared [`NavigatorController`].
//!
//! Deep links via `frustplay://section/<label>` route to a section through the
//! facade's [`deep_links()`](frust::deep_links) signal, so an external launcher
//! or smoke test can navigate to a section without UI interaction.
//!
//! # Mode B background
//!
//! The generated Android/iOS glue turns `FRUST_TRANSLUCENT_SURFACE`/
//! `translucentSurface` ON (playground is the framework's Mode B testbed —
//! see `pages::platform_views`'s module docs) — a process-wide, compile-time
//! choice, not one scoped to that one section. Under Mode B the frust
//! surface's own base clear turns alpha-0 (`frust-shell-*`'s per-frame
//! `base_color` swap), so **every** pixel no widget explicitly paints becomes
//! a window straight through to whatever sits behind the surface — not just
//! `platform_views`'s own deliberate slot. [`home_page`]'s root [`Stack`](frust::Stack)
//! therefore paints an explicit, surface-colored [`AppBackground`] as its
//! bottom-most layer, restoring every other section's opaque look; the
//! `platform_views` section's own slot is the one deliberate hole punched
//! through it.
//!
//! Run it with `cargo run` (desktop preview) or `frust run` (Android/iOS).

pub mod pages;

// The compile-time-loaded Fluent message catalog for the "i18n" section
// (`pages/i18n.rs`) — one `locales!` invocation per module (the macro's own
// contract), so this crate root is the app's only one. Expands, right here,
// to `pub fn locale_set()`, `pub fn engine()`, and `pub mod keys` — reached
// below as `locale_set()`/`crate::keys::…`. `pages/i18n.rs` reaches the
// `keys` module the same way (`crate::keys::…`); `engine()` itself is
// **not** used — it builds an ICU-function-free `Engine`, and the i18n
// page's FTL messages need `NUMBER`/`DATETIME` (see [`setup_i18n`]).
frust_i18n::locales!("locales");

// Installs the notification delegate while the app launches, so a tap that
// started the app reaches the Notifications page. Must be in the root module.
#[cfg(target_os = "ios")]
frust_notifications::ios_exports!();

// The Notifications page's headless handler, for background actions and pushes
// that arrive with no UI. Must be in the root module.
frust_notifications::background_handler!(pages::notifications::on_background);

use std::cell::Cell;
use std::rc::Rc;

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, Size, Widget,
};

use frust::motion::patterns::SharedAxis;
use frust::motion::switcher::pattern_switcher;
use frust::{
    Align, Alignment, Axis, Brightness, ButtonStyle, Color, Component, DeepLink, DragCoordinator,
    EdgeInsets, FlexView, Get, GetUntracked, GlassTier, MotionScheme, NavigatorController, Padding,
    PageTransition, PanZoomController, PanZoomTransform, RwSignal, ScrollController, ScrollInfo,
    ScrollSubscription, Set, SizedBox, Theme, TransitionSpec, Update, View, WindowMetrics, button,
    column, container, deep_links, either, icon, icons, inflexible, navigator, row, safe_area,
    scroll_view, set_app_theme, stack, text, use_context,
};
use frust_material::{app_bar, nav_item, navigation_bar};

use pages::{PRIMARY_NAV_COUNT, SECTION_LABELS};

/// The width breakpoint past which [`home_page`] shows [`side_rail`] instead
/// of [`bottom_nav_bar`] — the same M3 compact/medium window-size-class
/// cutoff `pages::responsive`'s own `WIDE_BREAKPOINT_PX` uses (one constant
/// per page/shell that needs it, not a shared breakpoint API — see that
/// page's own doc comment).
const NAV_WIDE_BREAKPOINT_PX: f64 = 600.0;

// ---------------------------------------------------------------------------
// Deep-link routing — pure parse/plan functions plus the small root-mounted
// `deep_link_router` component that applies them (see module docs' third
// paragraph and the [`deep_link_router`] doc comment below).
// ---------------------------------------------------------------------------

/// The scheme+host prefix every routed deep link starts with; anything else
/// (a different scheme, a different host) is not a section deep link and is
/// ignored — see [`parse_section_deep_link`].
const SECTION_DEEP_LINK_PREFIX: &str = "frustplay://section/";

/// Extract the `<label>` segment from a `frustplay://section/<label>[/...]`
/// URL. Tolerates a trailing slash (and any further path/query/fragment,
/// unchanged from the original inline parser) by taking everything up to the
/// first `/`, `?`, or `#`. Returns `None` for a non-matching scheme/host or an
/// empty label — this crate does not percent-decode the label (the original
/// inline parser did not either, and `SECTION_LABELS` are all plain ASCII
/// words that never need it).
fn parse_section_deep_link(url: &str) -> Option<&str> {
    let rest = url.strip_prefix(SECTION_DEEP_LINK_PREFIX)?;
    let label = rest.split(['/', '?', '#']).next().unwrap_or("");
    if label.is_empty() { None } else { Some(label) }
}

/// The effect a delivered [`DeepLink`] resolves to, as decided by
/// [`plan_deep_link`] — applied by [`deep_link_router`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum DeepLinkAction {
    /// Navigate to `index` (a valid [`pages::section_index_for`] result);
    /// `auto_run_db_smoke` is true exactly when `index` is the DB section, so
    /// the DB page auto-runs its smoke test once on arrival.
    GoToSection {
        index: usize,
        auto_run_db_smoke: bool,
    },
    /// The link named a `frustplay://section/<label>` URL, but `<label>`
    /// matched no [`pages::SECTION_LABELS`] entry — carries the raw label for
    /// the toast/log message.
    UnknownLabel(String),
}

/// Decide what (if anything) a delivered `link` should do, given the
/// sequence of the last delivery already applied. Dedupes on
/// [`DeepLink::sequence`] — a monotonic per-delivery counter — rather than
/// comparing URL text, so two deliveries of an *identical* URL are still two
/// separate applications, while a rebuild re-observing the same delivery is a
/// no-op. Returns `None` when the delivery was already applied, or when the
/// URL is not a `frustplay://section/<label>` link at all (silently ignored,
/// matching the original inline parser: a link this app does not route is
/// not this router's business).
fn plan_deep_link(link: &DeepLink, last_applied: Option<u64>) -> Option<DeepLinkAction> {
    if last_applied == Some(link.sequence) {
        return None;
    }
    let label = parse_section_deep_link(&link.url)?;
    match pages::section_index_for(label) {
        Some(index) => {
            let db_index = pages::section_index_for("db").unwrap_or(usize::MAX);
            Some(DeepLinkAction::GoToSection {
                index,
                auto_run_db_smoke: index == db_index,
            })
        }
        None => Some(DeepLinkAction::UnknownLabel(label.to_string())),
    }
}

/// A small root-mounted component, sited beside [`toast_overlay`] in
/// [`home_page`]'s layer stack, that owns the deep-link seam end to end: the
/// single TRACKED read of `frust::deep_links().latest.get()` (the same
/// idiom `pages/url_launcher.rs`'s page uses — `frust-reactive` has no effect
/// API, so a `TrackedScope` re-running this builder on change *is* the
/// reactive seam), planning via [`plan_deep_link`], applying the result to
/// `state`, and recording the delivery's sequence in
/// [`PlaygroundState::last_applied_sequence`] so a later rebuild that
/// re-observes the same delivery is a no-op. Renders nothing (a zero-size
/// [`SizedBox`]) — it exists purely for its side effect on `state`.
fn deep_link_router(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    if let Some(link) = deep_links().latest.get() {
        let last_applied = state.last_applied_sequence.get();
        if let Some(action) = plan_deep_link(&link, last_applied) {
            match action {
                DeepLinkAction::GoToSection {
                    index,
                    auto_run_db_smoke,
                } => {
                    state.section.set(index);
                    state.reverse.set(false);
                    if auto_run_db_smoke {
                        state.auto_run_db_smoke.set(true);
                    }
                    log::info!(
                        "playground deep-link: section {} -> {}",
                        SECTION_LABELS[index],
                        index
                    );
                }
                DeepLinkAction::UnknownLabel(label) => {
                    state.toasts.update(|queue| {
                        queue.push(format!("Unknown section '{label}' in deep link"))
                    });
                    log::warn!("playground deep-link: section {} unknown", label);
                }
            }
        }
        state.last_applied_sequence.set(Some(link.sequence));
    }
    SizedBox(Some(0.0), Some(0.0))
}

// ---------------------------------------------------------------------------
// AppBackground — the Mode B root background layer (see the module docs'
// "Mode B background" section)
// ---------------------------------------------------------------------------

/// A full-bleed background fill — a hand-rolled `View`/`Widget` pair reached
/// entirely through `frust::authoring` (`examples/huddle::ui::fill_box::FillBox`
/// is the identical pattern, built the same way). Needed because no facade widget
/// paints an unconditional "fill available space" rect: `Image`/`SizedBox`
/// only tighten a child when the INCOMING constraint is already tight, and
/// [`Stack`](frust::Stack) hands every child a LOOSE (min-zero) constraint, so a naive
/// background child would collapse to zero size. Declaring a large
/// (larger-than-any-real-viewport) intrinsic size and letting
/// [`BoxConstraints::constrain`] clamp it into whatever the `Stack` hands
/// down is the trick — see [`AppBackgroundWidget::layout`].
struct AppBackground(Color);

/// The retained widget for an [`AppBackground`].
struct AppBackgroundWidget(Color);

/// Declared larger than any real viewport (logical px) so
/// [`BoxConstraints::constrain`] always clamps it down to the incoming max —
/// see [`AppBackground`]'s doc comment.
const BACKGROUND_INTRINSIC: f64 = 1.0e7;

impl<State: 'static> View<State> for AppBackground {
    type Element = AppBackgroundWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> AppBackgroundWidget {
        AppBackgroundWidget(self.0)
    }

    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut AppBackgroundWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.0 = self.0;
        ChangeFlags::PAINT
    }
}

impl Widget for AppBackgroundWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(BACKGROUND_INTRINSIC, BACKGROUND_INTRINSIC))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        scene.fill_rect(ctx.origin(), ctx.size(), self.0);
    }
}

/// The app's whole reactive surface, bundled so it can be cloned into the
/// navigator's home-page builder (which takes no state argument) and passed by
/// reference to every section page. Every field is `Copy`/`Clone` and
/// `'static`, so [`PlaygroundState`] itself is `Clone` — the handle the shell
/// hands to [`pages::current`] and to overlay pushes.
///
/// All fields are reactive so a write from an event handler (a nav-bar tap, an
/// app-bar toggle, a page's toast trigger) wakes the shell and re-runs the
/// home-page builder.
#[derive(Clone)]
pub struct PlaygroundState {
    /// Light/Dark, driven by the app-bar brightness toggle. Rebuilds the theme
    /// via [`apply_theme`] and `set_app_theme`.
    pub brightness: RwSignal<Brightness>,
    /// The OS/accessibility reduced-motion flag, driven by the app-bar toggle;
    /// mapped into `MotionScheme::reduce_motion` by [`apply_theme`] so every
    /// transition pattern collapses to a short linear crossfade.
    pub reduce_motion: RwSignal<bool>,
    /// The selected section index (0..4); written by the bottom navigation bar.
    pub section: RwSignal<usize>,
    /// Whether the section [`pattern_switcher`] plays its next switch in
    /// reverse (a "back" move), computed from the nav-bar tap index delta.
    pub reverse: RwSignal<bool>,
    /// The FIFO toast queue rendered by [`toast_overlay`]; a page pushes a
    /// message by appending to it.
    pub toasts: RwSignal<Vec<String>>,
    /// The shared navigator controller, so overlay pages (dialogs, sheets) can
    /// push onto the same root stack this shell mounts.
    pub nav: NavigatorController<PlaygroundState>,
    /// The app-bar animations on/off toggle (default on). OFF means "every demo
    /// renders its settled state — no frame requests anywhere": the toggle
    /// is **app-forced reduce motion + demo stop**, not a parallel
    /// mechanism — [`apply_theme`] ORs it into the same
    /// `MotionScheme::reduce_motion` push the app-bar reduce-motion toggle
    /// drives, so every convention-following widget collapses for free.
    pub animations_enabled: RwSignal<bool>,
    /// The [`DeepLink::sequence`] of the last delivery [`deep_link_router`]
    /// applied, guarding against re-applying the same delivery on an
    /// unrelated rebuild. `None` means no delivery has been applied yet.
    /// Compared against `sequence` rather than the URL text so two
    /// deliveries of an identical URL are still two applications (see
    /// [`plan_deep_link`]). A plain `Cell` (not `Rc`-wrapped): only
    /// [`deep_link_router`] ever touches it, and it always runs against the
    /// same `state` [`home_page`] was itself called with — never the
    /// second-level clone made for a section page (see `auto_run_db_smoke`'s
    /// doc comment just below for the case where that distinction matters).
    pub last_applied_sequence: Cell<Option<u64>>,
    /// Flag set by [`deep_link_router`] on a deep-link arrival targeting the
    /// DB section; consumed once by the DB page to auto-run its smoke test.
    /// Initialized false; set true by the router, cleared by the page
    /// function after spawning (debug builds only — see
    /// `pages/database.rs::page`).
    ///
    /// `Rc<Cell<bool>>`, not a bare `Cell`: [`PlaygroundState`] is cloned by
    /// value (`#[derive(Clone)]` above), and `home_page` clones it *again*
    /// (`let handles = state.clone();`) before handing that second clone to
    /// `pages::current`/`database::page` — a bare `Cell<bool>` would clone
    /// its *current value*, not its identity, so a write from
    /// [`deep_link_router`] (using `home_page`'s own `state`) would be
    /// invisible to `database::page` (reading the second-level clone). The
    /// other reactive fields above dodge this because `RwSignal` is `Copy`
    /// over an opaque signal id, not a value — cloning it clones a
    /// reference, not the referent. `Rc` reproduces exactly that sharing for
    /// a value nothing needs to *track*, without paying for an unused
    /// signal subscription.
    pub auto_run_db_smoke: Rc<Cell<bool>>,
    /// Whether the narrow-width bottom nav bar's "More" overlay
    /// ([`more_overlay`]) is open; written by [`bottom_nav_bar`]'s "More"
    /// press and by every destination/"Close" press inside the overlay
    /// itself. Shell-level nav state, not a page's own — lives beside
    /// [`PlaygroundState::section`] for the same reason.
    pub more_open: RwSignal<bool>,
    /// The "Graph" section's selected node index (`pages::graph_canvas`), or
    /// `None` before any node has been tapped. One of the two minimal
    /// additions that section's own state needed — see
    /// [`PlaygroundState::graph_transform`]'s doc for the other.
    pub graph_selected: RwSignal<Option<usize>>,
    /// The "Glass" section's surface count (1..=8, `pages::glass`).
    pub glass_count: RwSignal<usize>,
    /// The "Glass" section's selected per-frame backdrop cap, as applied by
    /// `set_max_backdrops_per_frame`.
    pub glass_cap: RwSignal<usize>,
    /// The "Glass" section's selected glass tier.
    pub glass_tier: RwSignal<GlassTier>,
    /// The "Graph" section's live pan/zoom transform, published by its
    /// `PanZoomView::on_transform` callback and read back by the page's own
    /// scale/offset readout — the second of the two minimal state additions
    /// that section needed (see [`PlaygroundState::graph_selected`]).
    pub graph_transform: RwSignal<PanZoomTransform>,
    /// The "Graph" section's `PanZoomController` handle, so its "Fit" button
    /// (built fresh every rebuild, like every other page) still drives the
    /// *same* attached controller every time — the identical
    /// clone-shares-one-`Rc` shape [`PlaygroundState::nav`] already uses for
    /// `NavigatorController`, not a reactive signal (a controller command is
    /// recorded, not tracked — see `frust::PanZoomController`'s own doc).
    pub graph_controller: PanZoomController,
    /// The "Scroll" section's `ScrollController` handle, attached to its
    /// keyed `ListView` — the same clone-shares-one-`Rc` shape
    /// [`PlaygroundState::graph_controller`] uses, so the section's buttons
    /// (built fresh every rebuild) still drive the one attached surface.
    pub scroll_controller: ScrollController,
    /// The "Scroll" section's live offset/max-offset readout, published by
    /// [`PlaygroundState::scroll_controller`]'s `on_change` listener
    /// (installed once in [`PlaygroundState::new`]) rather than read
    /// directly in `build` — that listener runs with no `&mut State` (it may
    /// fire during layout or paint), so it writes this signal instead of
    /// mutating state directly, and the page's own readout just reads it
    /// like any other signal.
    pub scroll_readout: RwSignal<(f64, f64)>,
    /// Keeps [`PlaygroundState::scroll_controller`]'s `on_change` listener
    /// subscribed for the app's lifetime; dropping it would unsubscribe (see
    /// [`ScrollSubscription`]'s own doc). `Rc`-wrapped, not bare, for the
    /// same reason as [`PlaygroundState::auto_run_db_smoke`]:
    /// [`PlaygroundState`] is cloned by value (`#[derive(Clone)]` above), and
    /// a bare [`ScrollSubscription`] isn't `Clone` at all — `Rc` is what
    /// lets every clone of the state share the one subscription without
    /// requiring it to be.
    pub scroll_subscription: Rc<ScrollSubscription>,
    /// The "Scroll" section's second `ScrollController`, attached to its
    /// exact-extent `ListView` — the clone-shares-one-handle shape
    /// [`PlaygroundState::scroll_controller`] uses, so its row-jump buttons
    /// drive the one attached surface.
    pub exact_scroll_controller: ScrollController,
    /// The first and last rows the exact-extent list reports on screen, `None`
    /// until its first `on_visible_range` delivery. A signal rather than a
    /// plain field so the handler's write wakes the shell like every other
    /// field here.
    pub exact_visible_range: RwSignal<Option<(usize, usize)>>,
    /// The "Scroll" section's parameter-strip `ScrollController`, attached to its
    /// `item_strip` — the clone-shares-one-handle shape
    /// [`PlaygroundState::scroll_controller`] uses.
    pub strip_controller: ScrollController,
    /// The strip chip last tapped (its index); it is the one drawn selected.
    pub strip_selected: RwSignal<usize>,
    /// Whether the strip snaps a chip to the centre on release.
    pub strip_snap: RwSignal<bool>,
    /// Whether the strip pads its ends so the first and last chips can centre.
    pub strip_pad_ends: RwSignal<bool>,
    /// The "Drag" section's shared [`DragCoordinator`], ambient over all
    /// three of that section's demos (kanban board, reorderable list,
    /// desktop file drop) — type-gating on each target's own payload keeps
    /// the three sessions from ever being offered to each other (see
    /// `pages::drag_drop`'s module docs). Lives here, not behind that page's
    /// own `local_sig!` signals, for the same clone-shares-one-handle reason
    /// [`PlaygroundState::scroll_controller`] does.
    pub drag_coordinator: DragCoordinator,
    /// The "Drag" section's kanban board: three columns of cards, in column
    /// order (`0` = Todo, `1` = Doing, `2` = Done — see
    /// `pages::drag_drop`'s own `COLUMN_LABELS`). Lives here rather than a
    /// page-local signal because a drop actually *moves* a card between
    /// containers; everything else that page needs (the reorder order, the
    /// dropped-file list) is read-mostly and stays page-local.
    pub kanban_columns: RwSignal<Vec<Vec<pages::drag_drop::KanbanCard>>>,
    /// One [`ScrollController`] per kanban column (index-aligned with
    /// [`PlaygroundState::kanban_columns`]), each attached to that column's
    /// own scroll surface and driven by its [`frust::auto_scroll_zone`] —
    /// the same clone-shares-one-handle shape
    /// [`PlaygroundState::scroll_controller`] uses, just three of them
    /// instead of one.
    pub kanban_scroll_controllers: Vec<ScrollController>,
    /// The "Slivers" section's `ScrollController`, attached to its
    /// `custom_scroll_view` (`pages::slivers`) — the clone-shares-one-handle
    /// shape [`PlaygroundState::scroll_controller`] uses, so the page's jump
    /// buttons and a headless test drive the one attached surface.
    pub slivers_controller: ScrollController,
    /// The "Tabs" section's per-tab navigators, selection, and home-tab back
    /// fallback (`pages::tabs`) — clone-shares-one-handle like the controllers
    /// above, so the fallback built once here stays the one the page wraps.
    pub tabs: pages::tabs::TabsState,
    /// The "Shortcuts" section's palette, pane, tab and focus-row state
    /// (`pages::shortcuts`) — `Copy` signal handles, so the page and a headless
    /// test read and drive the same values.
    pub shortcuts: pages::shortcuts::ShortcutsState,
    /// The "Photos" section's library-change watch (`pages::photos`): the live
    /// `ChangeSubscription` its Watch press takes out and the wake-up count its
    /// callback bumps. Kept here rather than in the page's own state so a watch
    /// outlives a switch to another section; clone-shares-one-handle like the
    /// controllers above.
    pub photo_watch: pages::photos::LibraryWatch,
    /// The "A11y" section's tap counter and adjustable-control values (`pages::accessibility`).
    pub a11y: pages::accessibility::A11yState,
    /// The "Forms" section's fields, focus report and full-width navigator (`pages::forms`).
    pub forms: pages::forms::FormsState,
    /// The "Gate" section's run counter and failure toggle (`pages::start_gate`).
    pub start_gate: pages::start_gate::GateState,
}

impl PlaygroundState {
    /// Construct the initial state: section 0, dark, motion on, an empty toast
    /// queue, and a fresh navigator controller.
    pub fn new() -> Self {
        let scroll_controller = ScrollController::new();
        let scroll_readout: RwSignal<(f64, f64)> = RwSignal::new((0.0, 0.0));
        let scroll_subscription = Rc::new(scroll_controller.on_change(move |info: ScrollInfo| {
            scroll_readout.set((info.offset, info.max_offset));
        }));
        PlaygroundState {
            brightness: RwSignal::new(Brightness::Dark),
            reduce_motion: RwSignal::new(false),
            section: RwSignal::new(0),
            reverse: RwSignal::new(false),
            toasts: RwSignal::new(Vec::new()),
            nav: NavigatorController::new(),
            animations_enabled: RwSignal::new(true),
            last_applied_sequence: Cell::new(None),
            auto_run_db_smoke: Rc::new(Cell::new(false)),
            more_open: RwSignal::new(false),
            graph_selected: RwSignal::new(None),
            glass_count: RwSignal::new(4),
            glass_cap: RwSignal::new(frust::max_backdrops_per_frame()),
            glass_tier: RwSignal::new(GlassTier::Bar),
            graph_transform: RwSignal::new(PanZoomTransform::IDENTITY),
            graph_controller: PanZoomController::new(),
            scroll_controller,
            scroll_readout,
            scroll_subscription,
            exact_scroll_controller: ScrollController::new(),
            exact_visible_range: RwSignal::new(None),
            strip_controller: ScrollController::new(),
            strip_selected: RwSignal::new(0),
            strip_snap: RwSignal::new(true),
            strip_pad_ends: RwSignal::new(true),
            drag_coordinator: DragCoordinator::new(),
            kanban_columns: RwSignal::new(pages::drag_drop::initial_kanban_columns()),
            kanban_scroll_controllers: vec![
                ScrollController::new(),
                ScrollController::new(),
                ScrollController::new(),
            ],
            slivers_controller: ScrollController::new(),
            tabs: pages::tabs::TabsState::new(),
            shortcuts: pages::shortcuts::ShortcutsState::new(),
            photo_watch: pages::photos::LibraryWatch::default(),
            a11y: pages::accessibility::A11yState::new(),
            forms: pages::forms::FormsState::new(),
            start_gate: pages::start_gate::GateState::new(),
        }
    }
}

impl Default for PlaygroundState {
    fn default() -> Self {
        Self::new()
    }
}

/// Force the app-wide theme from the current app-bar toggle flags: a
/// [`ThemeBuilder`](frust::ThemeBuilder) over [`frust_material::baseline`] with
/// the chosen brightness and the reduced-motion flag mapped into its
/// [`MotionScheme`]. Called from all three toggles so the flags
/// always compose (never clobber each other) — `reduce_motion` here is
/// already the *effective* flag (see [`effective_reduce_motion`]), not the
/// raw reduce-motion toggle.
pub(crate) fn apply_theme(brightness: Brightness, reduce_motion: bool) {
    let theme = Theme::builder(frust_material::baseline())
        .brightness(brightness)
        .map_motion(move |m: MotionScheme| MotionScheme { reduce_motion, ..m })
        .build();
    set_app_theme(theme);
}

/// The theme's effective reduced-motion flag: ON if either the reduce-motion
/// toggle is set, or the animations-off toggle is set. This is the "cheapest
/// sound wiring" the animations toggle reuses rather than inventing a parallel
/// mechanism (see [`PlaygroundState::animations_enabled`]'s doc comment) —
/// every toggle handler recomputes this from the two raw flags and feeds it
/// into [`apply_theme`].
pub(crate) fn effective_reduce_motion(reduce_motion: bool, animations_enabled: bool) -> bool {
    reduce_motion || !animations_enabled
}

/// The root [`app_bar`](frust_material::app_bar): a plug brand mark, the "playground"
/// title, and the brightness/reduce-motion/animations toggles folded into its
/// trailing actions.
fn playground_app_bar(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    let brightness = state.brightness.get();
    let reduce_motion = state.reduce_motion.get();
    let animations_enabled = state.animations_enabled.get();

    let brightness_label = match brightness {
        Brightness::Dark => "\u{25d0}",
        Brightness::Light => "\u{25d1}",
    };
    let motion_label = if reduce_motion {
        "\u{23f8}"
    } else {
        "\u{25b6}"
    };
    let animations_label = if animations_enabled {
        "\u{25f5}"
    } else {
        "\u{23f9}"
    };

    // Live accent-text role — resolves per-brightness (a fixed accent color
    // can fail AA on the light surface).
    let accent = frust::use_context::<frust::Theme>()
        .unwrap_or_else(frust_material::baseline)
        .scheme()
        .primary;

    let brand = icon(icons::PLUG).size(20.0).color(accent);

    let brightness_btn = button(brightness_label, |state: &mut PlaygroundState| {
        let next = match state.brightness.get_untracked() {
            Brightness::Dark => Brightness::Light,
            Brightness::Light => Brightness::Dark,
        };
        state.brightness.set(next);
        apply_theme(
            next,
            effective_reduce_motion(
                state.reduce_motion.get_untracked(),
                state.animations_enabled.get_untracked(),
            ),
        );
    });

    let motion_btn = button(motion_label, |state: &mut PlaygroundState| {
        let next = !state.reduce_motion.get_untracked();
        state.reduce_motion.set(next);
        apply_theme(
            state.brightness.get_untracked(),
            effective_reduce_motion(next, state.animations_enabled.get_untracked()),
        );
    });

    let animations_btn = button(animations_label, |state: &mut PlaygroundState| {
        let next = !state.animations_enabled.get_untracked();
        state.animations_enabled.set(next);
        apply_theme(
            state.brightness.get_untracked(),
            effective_reduce_motion(state.reduce_motion.get_untracked(), next),
        );
    });

    app_bar::<PlaygroundState>("playground")
        .leading(brand)
        .actions((brightness_btn, motion_btn, animations_btn))
}

/// Bottom-center inset of the toast strip from the safe-area edge (logical
/// px).
const TOAST_MARGIN_PX: f64 = 16.0;

/// A minimal bottom-center FIFO toast strip: one muted line per pending
/// message, mounted only when the queue is non-empty so an empty queue costs
/// the tree nothing.
///
/// Hand-rolled from baseline widgets on purpose — the framework's only
/// shipped toast host belongs to a design-system catalog, and playground is
/// deliberately design-system-neutral (module docs). A page raises a toast by
/// appending to [`PlaygroundState::toasts`] from an event handler.
fn toast_overlay(pending: &[String]) -> impl View<PlaygroundState> + use<> {
    let ink = frust::use_context::<Theme>()
        .unwrap_or_else(frust_material::baseline)
        .scheme()
        .on_surface_variant;
    let lines = pending
        .iter()
        .map(|message| inflexible(text(message.clone()).size(12.0).color(ink)))
        .collect();
    Align(
        Alignment::new(0.0, 1.0),
        Padding(
            EdgeInsets::all(TOAST_MARGIN_PX),
            FlexView::new(Axis::Vertical, lines),
        ),
    )
}

/// The narrow-width bottom nav bar: the first [`PRIMARY_NAV_COUNT`]
/// [`SECTION_LABELS`] plus a trailing "More" destination that opens
/// [`more_overlay`] instead of navigating directly. `section` is the live
/// selected index (any value — an overflow section has no primary slot of
/// its own, see below).
fn bottom_nav_bar(section: usize) -> impl View<PlaygroundState> {
    let mut items: Vec<_> = SECTION_LABELS[..PRIMARY_NAV_COUNT]
        .iter()
        .map(|label| nav_item::<PlaygroundState>(*label))
        .collect();
    items.push(nav_item::<PlaygroundState>("More"));
    // An overflow section (index >= PRIMARY_NAV_COUNT) highlights the
    // trailing "More" slot instead of a primary one of its own — the usual
    // "More" tab behavior in a primary/overflow nav bar.
    let selected = if section < PRIMARY_NAV_COUNT {
        section
    } else {
        PRIMARY_NAV_COUNT
    };
    navigation_bar(items, selected, |state: &mut PlaygroundState, index| {
        if index < PRIMARY_NAV_COUNT {
            let current = state.section.get_untracked();
            // A move to an earlier section reads as "back": the switcher
            // plays its shared-axis slide in reverse.
            state.reverse.set(index < current);
            state.section.set(index);
        } else {
            state.more_open.set(true);
        }
    })
}

/// [`side_rail`]'s fixed column width, in logical px.
const SIDE_RAIL_WIDTH_PX: f64 = 180.0;

/// The wide-width side rail: every [`SECTION_LABELS`] destination as a
/// vertically stacked button inside a fixed-width, scrollable column, the
/// live selection highlighted via [`ButtonStyle::Primary`]. See the module
/// docs' "Responsive navigation" section for why this is hand-rolled rather
/// than `frust_material::navigation_rail`.
fn side_rail(section: usize) -> impl View<PlaygroundState> {
    let items = SECTION_LABELS
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let style = if index == section {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Secondary
            };
            inflexible(
                button(*label, move |state: &mut PlaygroundState| {
                    let current = state.section.get_untracked();
                    state.reverse.set(index < current);
                    state.section.set(index);
                })
                .style(style)
                .small(),
            )
        })
        .collect();
    SizedBox::<PlaygroundState>(Some(SIDE_RAIL_WIDTH_PX), None).child(scroll_view(Padding(
        EdgeInsets::all(8.0),
        FlexView::new(Axis::Vertical, items),
    )))
}

/// The narrow-width "More" destination's overlay (see the module docs'
/// "Responsive navigation" section): a bottom-anchored, opaque list of every
/// [`SECTION_LABELS`] destination plus a "Close" row. Tapping a destination
/// navigates to it and dismisses the overlay; tapping "Close" dismisses it
/// without navigating. Mounted as a top [`Stack`](frust::Stack) layer by [`home_page`] only
/// while [`PlaygroundState::more_open`] is set.
fn more_overlay() -> impl View<PlaygroundState> {
    let background = frust::use_context::<Theme>()
        .unwrap_or_else(frust_material::baseline)
        .scheme()
        .surface_container_high;
    let mut rows: Vec<_> = SECTION_LABELS
        .iter()
        .enumerate()
        .map(|(index, label)| {
            inflexible(
                button(*label, move |state: &mut PlaygroundState| {
                    let current = state.section.get_untracked();
                    state.reverse.set(index < current);
                    state.section.set(index);
                    state.more_open.set(false);
                })
                .style(ButtonStyle::Secondary)
                .small(),
            )
        })
        .collect();
    rows.push(inflexible(
        button("Close", |state: &mut PlaygroundState| {
            state.more_open.set(false)
        })
        .style(ButtonStyle::Primary)
        .small(),
    ));
    // The list scrolls inside the space the safe area leaves (below the top
    // inset, above the bottom one) and is only as tall as its rows when they
    // fit: `shrink_wrap` makes the viewport `min(content, bound)` tall, the
    // bound being what `Align` hands down. The panel stays bottom-aligned.
    safe_area(Align(
        Alignment::new(0.0, 1.0),
        container(Padding(
            EdgeInsets::all(16.0),
            scroll_view(FlexView::new(Axis::Vertical, rows)).shrink_wrap(true),
        ))
        .fill(background),
    ))
}

/// The navigator's home page: the root app bar over the pattern-switched
/// section body in a scroll view, with [`bottom_nav_bar`] or [`side_rail`]
/// beside/under it depending on window width (see the module docs'
/// "Responsive navigation" section), all inside one [`safe_area`] and over an
/// [`AppBackground`] base layer (see the module docs' "Mode B background"
/// section). Re-run on every rebuild (the navigator re-invokes its page
/// builder), so the signal reads here subscribe the shell to
/// section/brightness/toast/more-open changes.
fn home_page(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    let section = state.section.get();
    let reverse = state.reverse.get();
    let pending = state.toasts.get();
    let more_open = state.more_open.get();

    let wide = use_context::<WindowMetrics>()
        .map(|metrics| metrics.size.width >= NAV_WIDE_BREAKPOINT_PX)
        .unwrap_or(false);

    // The pattern switcher swaps the section body whenever `section` (its key)
    // changes, playing an M3 shared-axis-X slide in the tap-derived direction.
    let handles = state.clone();
    let body = pattern_switcher(
        section,
        SharedAxis::X,
        scroll_view(pages::current(section, &handles)).dismiss_keyboard_on_drag(true),
    )
    .reverse(reverse);

    let theme = frust::use_context::<Theme>().unwrap_or_else(frust_material::baseline);
    let background_color = theme.scheme().surface;
    let bar_color = theme.scheme().surface_container;

    // One skeleton at every width, so the body keeps its place in the tree (and
    // with it the page's scroll offset, routes, focus and field text) when a
    // resize or a fold crosses the breakpoint. Only the rail and the bar switch,
    // each with a zero-size stand-in; everything around the body differs in its
    // settings alone.
    //
    // The body must be the FLEXIBLE element of both the row and the column: an
    // `inflexible` body would size its container to the body's own intrinsic
    // extent, so the viewport would never be smaller than the content and
    // scrolling would never engage.
    let rail = either(wide, || side_rail(section), || SizedBox(Some(0.0), None));
    let bar = either(
        wide,
        || SizedBox(None, Some(0.0)),
        || bottom_nav_bar(section),
    );
    let content = row().child(rail).flex(1, column().flex(1, body).child(bar));
    let page = stack()
        .child(AppBackground(background_color))
        .child(column().child(playground_app_bar(state)).flex(1, content));

    // One safe area around the whole column: unlike a design-system app bar
    // that consumes the top window inset itself, the M3 `app_bar` above is a
    // plain 64dp row, so the shell owns every edge's inset here.
    //
    // At wide width nothing sits on the bottom edge, so that safe area consumes
    // the bottom inset too, and the inner one below covers no edge.
    //
    // At narrow width the bottom edge belongs to the keyboard: the inner,
    // bottom-only safe area with `keyboard(true)` holds the page and the
    // navigation bar above the soft keyboard (bottom padding is
    // `max(system inset, keyboard)`), so the scroll body ends at the keyboard's
    // top edge and the content does not slide when the keyboard opens. That area
    // consumes the bottom inset, so the bar inside it stays at its bare band;
    // the system-inset strip it leaves below is filled with the bar's own
    // container colour by the layer underneath, so the bar's fill runs through
    // the bottom system inset. With the keyboard up the bar sits directly above
    // the keyboard.
    let held_above_keyboard = safe_area(page)
        .top(false)
        .left(false)
        .right(false)
        .bottom(!wide)
        .keyboard(!wide);
    let under_page = if wide { background_color } else { bar_color };
    let shell = safe_area(
        stack()
            .child(AppBackground(under_page))
            .child(held_above_keyboard),
    )
    .bottom(wide);

    // `AppBackground` is the BOTTOM-most layer (see the module docs' "Mode B
    // background" section above): under the ON `FRUST_TRANSLUCENT_SURFACE`/
    // `translucentSurface` mobile glue, an unpainted pixel anywhere in
    // `shell` would otherwise be a window straight through the surface, not
    // just `platform_views`'s own deliberate slot.
    stack()
        .child(AppBackground(background_color))
        .child(shell)
        .child(deep_link_router(state))
        .when(!pending.is_empty(), |layers| {
            layers.child(toast_overlay(&pending))
        })
        .when(!wide && more_open, |layers| layers.child(more_overlay()))
}

/// Builds the app-scoped [`frust_i18n::I18n`] handle the "i18n" section
/// (`pages/i18n.rs`) reads via `frust_i18n::use_i18n()`, and provides it
/// through Frust's reactive context.
///
/// Called from [`PlaygroundApp::init`] — a root `Component::init` runs under
/// the shell's own root `Owner` (`frust-core::component::Component::init`'s
/// own doc), which is exactly the "ambient reactive owner"
/// [`frust_i18n::I18n::new`]'s own doc asks a caller to construct under, the
/// same call site `clean-signals-frust`'s `provide_controller` precedent
/// uses.
///
/// Registers the ICU-backed `NUMBER`/`DATETIME` Fluent functions
/// ([`frust_i18n::fmt::with_icu_functions`]) on the `LocaleSet` **before**
/// building the [`frust_i18n::Engine`] — `locales/*/main.ftl`'s
/// `order-total`/`last-visit` messages need them. That is why this builds
/// its own `Engine` from [`locale_set`] rather than using the macro's own
/// generated `engine()`: that one is built unconfigured (no ICU functions),
/// on first use, behind a `OnceLock` — see [`crate`]'s `locales!` doc
/// comment.
fn setup_i18n() {
    let set = frust_i18n::fmt::with_icu_functions(locale_set());
    let engine = frust_i18n::Engine::new(set)
        .expect("`locales!` validated every embedded source at compile time");
    // Never fails the app: an empty/undetectable system locale list still
    // negotiates against the engine's own fallback (`en`) — see
    // `frust_i18n::I18n::from_engine`'s doc.
    let requested = frust_i18n::system_locales().unwrap_or_default();
    frust_i18n::provide_i18n(frust_i18n::I18n::from_engine(engine, &requested));
}

/// The root [`Component`]. This example's `frust::app!` call below seeds
/// Material 3 as the app's starting theme via its `setup = { .. }` block
/// (`frust::set_default_theme`, run before any shell construction) — a
/// shell's own built-in fallback is [`Theme::neutral()`], and playground
/// wants a real, design-language-neutral-enough baseline behind its plugin
/// demos; `init` additionally provides the app-scoped [`frust_i18n::I18n`]
/// handle (see [`setup_i18n`]) before wiring the reactive
/// [`PlaygroundState`].
#[derive(Default)]
pub struct PlaygroundApp;

impl Component for PlaygroundApp {
    type State = PlaygroundState;

    fn init(&self) -> PlaygroundState {
        setup_i18n();
        PlaygroundState::new()
    }

    fn build(&self, state: &mut PlaygroundState) -> impl View<PlaygroundState> {
        // Tracked read of the locale (inside `provide_localized_strings`):
        // every language switch rebuilds this component and re-provides the
        // localized theme, which every Material widget below reads when its
        // view is created.
        if let Some(i18n) = frust_i18n::use_i18n() {
            frust_material_i18n::provide_localized_strings(&i18n);
        }
        // Clone the reactive handle into the navigator's stateless home-page
        // builder; the controller is shared so overlay pages push onto this
        // same stack.
        //
        // `frust::navigator` (not `frust_widgets::navigator`) — the facade
        // wrapper auto-wires Android/gesture back handling for `state.nav`,
        // so back-dismiss (overlay → pop → app exit at the root) works with
        // zero app-side back code.
        let handles = state.clone();
        navigator(&state.nav, move || home_page(&handles))
            .transition(TransitionSpec::duration(PageTransition::M3SharedAxisX))
    }
}

/// The desktop menu: one "Demo" submenu that is the Shortcuts page's menu fixture.
///
/// Each app item is bound on the page with `on_menu`; the chords cover a plain
/// native chord, the text-field precedence probe, a non-native chord and the
/// disabled and chord-less cases.
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub fn demo_menu() -> frust::MenuSpec {
    use frust::{MenuItemSpec, MenuSpec};
    let demo = MenuSpec::new()
        .with_item(MenuItemSpec::item("demo.palette", "Palette").with_shortcut("Mod+Shift+P"))
        .with_item(MenuItemSpec::item("demo.count", "Count").with_shortcut("Mod+J"))
        .with_item(MenuItemSpec::item("demo.copy", "Copy probe").with_shortcut("Mod+C"))
        .with_item(MenuItemSpec::item("demo.help", "Help").with_shortcut("?"))
        .with_item(
            MenuItemSpec::item("demo.disabled", "Disabled")
                .with_shortcut("Mod+D")
                .disabled(),
        )
        .with_item(MenuItemSpec::item("demo.nochord", "No chord"));
    MenuSpec::new().with_item(MenuItemSpec::submenu("Demo", demo))
}

// The generated app's sole entry point: one line binds
// `PlaygroundApp` to all three platforms — the Android JNI exports
// (`target_os = "android"` only), the iOS C-ABI exports (self-gated to
// `target_os = "ios"`), and (on desktop) the hidden `__frust_main` that
// `main.rs` calls. The `setup` block seeds the Material 3 baseline as the
// app's starting theme before any shell reads the default-theme slot — a
// shell's own fallback is `Theme::neutral()`.
frust::app!(
    PlaygroundApp,
    // Asks for `SHADER_F16` (adapter-conditioned) for the "GPU pass" section's
    // readout. On Android, requesting a feature the adapter offers forfeits the
    // shell's pre-init device fast path (docs/LIMITATIONS.md
    // `gpu-feature-request-forfeits-android-preinit`): the shell builds a fresh
    // device at launch instead.
    gpu_features = { frust::gpu::wgpu::Features::SHADER_F16 },
    desktop = {
        frust::DesktopConfig::new()
            .with_persist_window_state(true)
            .with_min_size(Size::new(480.0, 320.0))
            .with_max_size(Size::new(3840.0, 2160.0))
            .with_menu_spec(demo_menu())
    },
    setup = {
        frust::set_default_theme(frust_material::baseline());
        frust_network_image::NetworkImages::install();
        let _ = frust_background_task::install();
    }
);

#[cfg(test)]
mod deep_link_tests {
    use super::*;

    fn link(url: &str, sequence: u64) -> DeepLink {
        DeepLink {
            url: url.to_string(),
            sequence,
        }
    }

    #[test]
    fn happy_path_db_label_navigates_and_auto_runs_smoke() {
        let db_index = pages::section_index_for("db").expect("db is a known section");
        let action = plan_deep_link(&link("frustplay://section/db", 1), None);
        assert_eq!(
            action,
            Some(DeepLinkAction::GoToSection {
                index: db_index,
                auto_run_db_smoke: true,
            })
        );
    }

    #[test]
    fn happy_path_other_label_navigates_without_auto_run() {
        let camera_index = pages::section_index_for("camera").expect("camera is a known section");
        let action = plan_deep_link(&link("frustplay://section/camera", 1), None);
        assert_eq!(
            action,
            Some(DeepLinkAction::GoToSection {
                index: camera_index,
                auto_run_db_smoke: false,
            })
        );
    }

    #[test]
    fn unknown_label_yields_unknown_label_action() {
        let action = plan_deep_link(&link("frustplay://section/nonexistent", 1), None);
        assert_eq!(
            action,
            Some(DeepLinkAction::UnknownLabel("nonexistent".to_string()))
        );
    }

    #[test]
    fn wrong_scheme_or_host_is_ignored() {
        assert_eq!(
            plan_deep_link(&link("https://section/db", 1), None),
            None,
            "wrong scheme"
        );
        assert_eq!(
            plan_deep_link(&link("frustplay://other/db", 1), None),
            None,
            "wrong host"
        );
    }

    #[test]
    fn trailing_slash_after_label_still_resolves() {
        let db_index = pages::section_index_for("db").expect("db is a known section");
        let action = plan_deep_link(&link("frustplay://section/db/", 1), None);
        assert_eq!(
            action,
            Some(DeepLinkAction::GoToSection {
                index: db_index,
                auto_run_db_smoke: true,
            })
        );
    }

    #[test]
    fn repeated_identical_url_with_new_sequence_is_applied_again() {
        let db_index = pages::section_index_for("db").expect("db is a known section");
        let first = link("frustplay://section/db", 1);
        let first_action = plan_deep_link(&first, None);
        assert!(first_action.is_some(), "first delivery must apply");

        // Same URL text, but a NEW sequence — must be applied again even
        // though `last_applied` now reflects the first delivery.
        let second = link("frustplay://section/db", 2);
        let second_action = plan_deep_link(&second, Some(first.sequence));
        assert_eq!(
            second_action,
            Some(DeepLinkAction::GoToSection {
                index: db_index,
                auto_run_db_smoke: true,
            }),
            "an identical URL with a new sequence must be applied again"
        );
    }

    #[test]
    fn same_sequence_is_not_reapplied() {
        let delivered = link("frustplay://section/db", 5);
        let action = plan_deep_link(&delivered, Some(delivered.sequence));
        assert_eq!(
            action, None,
            "a delivery whose sequence matches `last_applied` must be a no-op"
        );
    }

    #[test]
    fn native_library_deep_link_resolves_to_its_section() {
        let label = parse_section_deep_link("frustplay://section/NativeLib").unwrap();
        assert_eq!(pages::section_index_for(label), Some(31));
        let action = plan_deep_link(&link("frustplay://section/NativeLib", 1), None);
        assert_eq!(
            action,
            Some(DeepLinkAction::GoToSection {
                index: 31,
                auto_run_db_smoke: false,
            })
        );
    }

    #[test]
    fn assets_deep_link_resolves_to_its_section() {
        let label = parse_section_deep_link("frustplay://section/Assets").unwrap();
        assert_eq!(pages::section_index_for(label), Some(32));
        let action = plan_deep_link(&link("frustplay://section/Assets", 1), None);
        assert_eq!(
            action,
            Some(DeepLinkAction::GoToSection {
                index: 32,
                auto_run_db_smoke: false,
            })
        );
    }

    #[test]
    fn parse_section_deep_link_rejects_empty_label() {
        assert_eq!(parse_section_deep_link("frustplay://section/"), None);
    }
}

/// Headless layout check of [`home_page`]'s narrow shape under window insets: the bottom
/// navigation bar's glyph origins pin where the page body ends (the bar sits directly under it).
#[cfg(test)]
mod keyboard_layout_tests {
    use super::*;
    use frust::authoring::WindowEdgeInsets as CoreInsets;
    use frust::authoring::WindowInsets;
    use frust::component;
    use frust_core::{FrameTime, RenderRoot};
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use kurbo::Point;
    use kurbo::{BezPath, Rect};
    use peniko::{Brush, Color};
    use reactive_graph::owner::Owner;

    const PHONE_W: f64 = 390.0;
    const PHONE_H: f64 = 844.0;
    /// `NavBarSize::Medium` band height.
    const BAR_BAND: f64 = 80.0;
    /// Label block top offset inside a single-line bar item (see `tests/smoke.rs`).
    const LABEL_TOP_OFFSET: f64 = 50.0;

    #[derive(Default)]
    struct Origins(Vec<Point>);

    impl PaintScene for Origins {
        fn fill_rect(&mut self, _: Point, _: Size, _: Color) {}
        fn draw_text(&mut self, _: Point, _: &str) {}
        fn fill_rounded_rect(&mut self, _: Point, _: Size, _: f64, _: Color) {}
        fn fill_rounded_rect_brush(&mut self, _: Point, _: Size, _: f64, _: &Brush) {}
        fn draw_glyph_run(&mut self, run: frust_scene::GlyphRun) {
            let t = run.transform.translation();
            self.0.push(Point::new(t.x, t.y));
        }
        fn draw_image(&mut self, _: &peniko::ImageData, _: Rect) {}
        fn fill_path(&mut self, _: Point, _: &BezPath, _: &Brush) {}
        fn stroke_path(&mut self, _: Point, _: &BezPath, _: f64, _: &Brush) {}
        fn stroke_line(&mut self, _: Point, _: Point, _: f64, _: Color) {}
        fn draw_scene_texture(&mut self, _: u64, _: Rect) {}
    }

    /// Mounts the shell at phone size under the given bottom insets and returns every painted
    /// glyph run's block origin.
    fn painted_origins(view_padding_bottom: f64, view_insets_bottom: f64) -> Vec<Point> {
        let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let mut tcx = TextContext::new();
        let mut root: RenderRoot<(), _> = RenderRoot::new();
        root.set_insets(WindowInsets::new(
            CoreInsets {
                bottom: view_padding_bottom,
                ..CoreInsets::default()
            },
            CoreInsets {
                bottom: view_insets_bottom,
                ..CoreInsets::default()
            },
        ));
        let mut logic = |_s: &mut ()| component(PlaygroundApp);
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let tcx_any: &mut dyn std::any::Any = &mut tcx;
        root.layout_with_text(Size::new(PHONE_W, PHONE_H), tcx_any);
        let mut scene = Origins::default();
        root.paint(&mut scene, FrameTime::from_nanos(0));
        scene.0
    }

    /// Whether a glyph run's block origin lies at exactly `y` inside the first bar slot.
    fn has_label_at(origins: &[Point], y: f64) -> bool {
        let slot_w = PHONE_W / (PRIMARY_NAV_COUNT + 1) as f64;
        origins
            .iter()
            .any(|p| p.x < slot_w && (p.y - y).abs() < 0.5)
    }

    #[test]
    fn bar_keeps_its_place_without_a_keyboard_and_rides_the_keyboard_top() {
        let label_y = |bottom_of_bar: f64| bottom_of_bar - BAR_BAND + LABEL_TOP_OFFSET;
        // No keyboard: the bar still spans the bottom inset (band + 34), as before.
        let down = painted_origins(34.0, 0.0);
        assert!(
            has_label_at(&down, label_y(PHONE_H - 34.0)),
            "keyboard down: the bar label sits one band above the system inset"
        );
        // Keyboard up (bottom view padding 34, keyboard 340): the body ends at the keyboard's
        // top and the bar sits directly above the keyboard, so nothing slid down.
        let up = painted_origins(34.0, 340.0);
        assert!(
            has_label_at(&up, label_y(PHONE_H - 340.0)),
            "keyboard up: the bar label sits one band above the keyboard"
        );
        assert!(
            !has_label_at(&up, label_y(PHONE_H - 34.0)),
            "keyboard up: the bar is not left behind at the system inset"
        );
    }
}
