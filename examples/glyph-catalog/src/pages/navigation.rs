//! Navigation section — **filled by `c05`**: a standalone tabs demo with a
//! sliding indicator, a controlled segmented control, a breadcrumb whose taps
//! update a caption, a page-dots row, two `glyph_nav_bar` strips (CHAR items vs VECTOR items —
//! the box-drawing/tofu coverage story), a vertical `glyph_rail`, a chip tab
//! strip (`tab_chips`) whose chips close and reopen, and avatar size/accent
//! variants plus status dots and corner badges. The tabs, segmented control and
//! chip strip each repeat in the neutral selection tone, and a second chip
//! strip uses the detached style.
//!
//! # Local demo state (deliberately not `CatalogState`)
//!
//! Every controlled demo below (the tab index, the segment index, the
//! breadcrumb caption, the page-dots selection, the two nav-bar selections) is
//! genuinely page-local —
//! nothing any other section needs to read or drive — so it is **not** added
//! to [`crate::CatalogState`] (the page-fn contract fixes that struct;
//! growing it per section would defeat the point of a shared bundle). Instead
//! each demo caches its own [`RwSignal`] in a `thread_local!` `Cell`, created
//! once per process by [`demo_signal`] and self-healing if its owning
//! `Owner` was ever disposed and recreated — mirrors huddle's
//! `workspace_drawer::entrance_progress`/`thread::composer_for` precedent
//! (see either's module docs for the full rationale).
//!
//! # Char-vs-icon nav bar coverage story
//!
//! The reference build's bottom-nav icons are geometric-shape glyphs (▣ ◎ ◆
//! ◉) the bundled Glyph fonts (Space Mono / IBM Plex Mono) do **not** cover —
//! only Box Drawing (U+2500–257F) ships in the bundled coverage. A `Char`
//! item outside that coverage falls through to the platform's system-font
//! fallback: broad on desktop/Android, narrow on iOS, where an uncovered
//! codepoint renders as a tofu box (found on-device 2026-07-23, per
//! `frust_glyph::navbar`'s `NavItemGlyph` doc). The two strips below
//! demonstrate both ends of that story: the top bar uses `┌ ─ ╳`
//! (real bundled-font Box Drawing coverage, safe everywhere), the bottom bar
//! uses `glyph_nav_item_icon` — app-local **vector** glyphs (square, diamond,
//! a ringed dot) that render identical pixels on every platform, the way any
//! icon needing the Geometric Shapes look should ship.
//!
//! ## Why `IconSource`, not a hand-built `kurbo::BezPath`
//!
//! Huddle's `Tab::glyph_icon` (the task's cited precedent) builds its vector
//! icons from a `BezPath` directly — reached, like every custom widget now,
//! through `frust::authoring` (`docs/CODE_STANDARDS.md`'s State & Reactivity
//! Conventions). That is available here too, but this catalog deliberately
//! does **not** hand-roll a vector icon at all. The
//! same deterministic-vector-path outcome is reachable with no extra
//! dependency at all: [`frust::IconSource`] — the exact `{ d: &'static str,
//! design: f64 }` shape `scripts/gen_icons.py` emits for the vendored
//! Material Symbols set (`frust_widgets::icon`'s module docs) — implements
//! `Into<IconData>`, and its `d` field is a plain SVG path-data string
//! (`kurbo::BezPath::from_svg` parses it at `resolve()` time, entirely inside
//! `frust-widgets`). [`SQUARE_ICON`]/[`DIAMOND_ICON`]/[`RINGED_DOT_ICON`]
//! below hand-author that same `d` string as this file's own module-level
//! consts — no `kurbo` import needed here, matching every other page's
//! dependency footprint.

use std::cell::Cell;

use frust::{
    ButtonStyle, Color, Component, CrossAxisAlignment, EdgeInsets, Get, GetUntracked, IconSource,
    NavigatorController, Padding, PopResult, RwSignal, Set, SizedBox, Theme, View, WithUntracked,
    button, column, component, icons, row, text, use_context,
};
use frust_glyph::{
    BadgeVariant, SelectionTone, TabChipStyle, glyph_rail, menu_header, menu_item, rail_item,
    show_glyph_menu, status_dot, tab_chip, tab_chips,
};

use super::anchor::{anchor_reporter, named_anchor};
use crate::CatalogState;
use frust::authoring::{Rect, Size};

// ---- Section chrome ---------------------------------------------------

/// Section-title accent — the live theme's `primary` role (falls back to the
/// Glyph baseline if no theme context has been provided yet, mirroring
/// huddle's `use_context::<Theme>().unwrap_or_else(Theme::m3_baseline)`
/// precedent — see e.g. `examples/huddle/src/lib.rs`).
fn accent() -> Color {
    use_context::<Theme>()
        .unwrap_or_else(frust_glyph::baseline)
        .scheme()
        .primary
}

/// A section heading: label + a little breathing room below it.
fn heading(label: &str) -> impl View<CatalogState> {
    column()
        .child(text(label.to_string()).size(15.0).color(accent()))
        .child(SizedBox(Some(0.0), Some(8.0)))
}

/// Vertical gap between demo blocks.
fn gap(px: f64) -> impl View<CatalogState> {
    SizedBox(Some(0.0), Some(px))
}

// ---- Local demo state (see module docs) --------------------------------

thread_local! {
    static TABS_SEL: Cell<Option<RwSignal<usize>>> = const { Cell::new(None) };
    static SEG_SEL: Cell<Option<RwSignal<usize>>> = const { Cell::new(None) };
    static CRUMB_CAPTION: Cell<Option<RwSignal<String>>> = const { Cell::new(None) };
    static PAGE_DOTS_SEL: Cell<Option<RwSignal<usize>>> = const { Cell::new(None) };
    static CHAR_NAV_SEL: Cell<Option<RwSignal<usize>>> = const { Cell::new(None) };
    static ICON_NAV_SEL: Cell<Option<RwSignal<usize>>> = const { Cell::new(None) };
    static RAIL_SEL: Cell<Option<RwSignal<usize>>> = const { Cell::new(None) };
    static CHIP_TABS: Cell<Option<RwSignal<Vec<String>>>> = const { Cell::new(None) };
    static CHIP_SEL: Cell<Option<RwSignal<Option<usize>>>> = const { Cell::new(None) };
    static CHIP_NEXT: Cell<Option<RwSignal<u32>>> = const { Cell::new(None) };
    static RAIL_SECONDARY_SEL: Cell<Option<RwSignal<Option<usize>>>> = const { Cell::new(None) };
    static CHIP_ACTION: Cell<Option<RwSignal<String>>> = const { Cell::new(None) };
}

/// Fetch (or lazily create) a page-local demo signal cached in a
/// `thread_local!` cell. Self-healing: a disposed signal (its owning `Owner`
/// gone — a reused test thread, say) is recreated rather than handed back to
/// panic on the next get/set, matching huddle's
/// `workspace_drawer::entrance_progress` precedent (see its module docs).
fn demo_signal<T: Send + Sync + 'static>(
    cell: &'static std::thread::LocalKey<Cell<Option<RwSignal<T>>>>,
    init: impl FnOnce() -> T,
) -> RwSignal<T> {
    cell.with(|cell| {
        if let Some(sig) = cell.get()
            && sig.try_with_untracked(|_| ()).is_some()
        {
            return sig;
        }
        let sig = RwSignal::new(init());
        cell.set(Some(sig));
        sig
    })
}

const DEFAULT_CRUMB_CAPTION: &str = "tap a crumb above";

fn tabs_selected() -> RwSignal<usize> {
    demo_signal(&TABS_SEL, || 0)
}
fn segmented_selected() -> RwSignal<usize> {
    demo_signal(&SEG_SEL, || 0)
}
fn breadcrumb_caption() -> RwSignal<String> {
    demo_signal(&CRUMB_CAPTION, || DEFAULT_CRUMB_CAPTION.to_string())
}
fn page_dots_selected() -> RwSignal<usize> {
    demo_signal(&PAGE_DOTS_SEL, || 0)
}
fn char_nav_selected() -> RwSignal<usize> {
    demo_signal(&CHAR_NAV_SEL, || 0)
}
fn icon_nav_selected() -> RwSignal<usize> {
    demo_signal(&ICON_NAV_SEL, || 0)
}
fn rail_selected() -> RwSignal<usize> {
    demo_signal(&RAIL_SEL, || 0)
}
fn chip_tabs() -> RwSignal<Vec<String>> {
    demo_signal(&CHIP_TABS, || {
        ["main.rs", "lib.rs", "Cargo.toml"]
            .iter()
            .map(|t| t.to_string())
            .collect()
    })
}
fn chip_selected() -> RwSignal<Option<usize>> {
    demo_signal(&CHIP_SEL, || Some(0))
}
fn chip_next() -> RwSignal<u32> {
    demo_signal(&CHIP_NEXT, || 1)
}
/// The rail's secondary group's own selection (independent of the main one).
fn rail_secondary_selected() -> RwSignal<Option<usize>> {
    demo_signal(&RAIL_SECONDARY_SEL, || None)
}
/// The last chip-menu action, echoed in a status line.
fn chip_action() -> RwSignal<String> {
    demo_signal(&CHIP_ACTION, String::new)
}

// ---- App-local vector icons (square / diamond / ringed dot) -----------
//
// Hand-authored SVG path data over a 10x10 design box, in the exact
// `IconSource { d, design }` shape `frust::icons` generates for the vendored
// Material Symbols set (see the module docs' "Why `IconSource`" section).
// Nonzero-fill rings pair an outer subpath with an oppositely-wound inner
// subpath — the same ring-via-opposite-winding technique
// `frust_glyph::navbar`'s huddle-side precedent uses, just expressed
// as SVG path data instead of `kurbo::BezPath` calls.

/// A square outline (outer ring minus an inner square hole).
const SQUARE_ICON: IconSource = IconSource {
    d: "M 0.5 0.5 L 9.5 0.5 L 9.5 9.5 L 0.5 9.5 Z M 1.8 1.8 L 1.8 8.2 L 8.2 8.2 L 8.2 1.8 Z",
    design: 10.0,
};

/// A filled diamond.
const DIAMOND_ICON: IconSource = IconSource {
    d: "M 5 0.2 L 9.8 5 L 5 9.8 L 0.2 5 Z",
    design: 10.0,
};

/// A circle outline with a filled center dot (two arcs per ring/dot circle —
/// the standard "two semicircle arcs" SVG circle idiom, opposite sweep flags
/// between the outer ring and its inner hole to keep the hole's winding
/// opposite the outer's under the nonzero fill rule).
const RINGED_DOT_ICON: IconSource = IconSource {
    d: "M 0.4 5 A 4.6 4.6 0 0 1 9.6 5 A 4.6 4.6 0 0 1 0.4 5 Z \
        M 1.8 5 A 3.2 3.2 0 0 0 8.2 5 A 3.2 3.2 0 0 0 1.8 5 Z \
        M 3.4 5 A 1.6 1.6 0 0 1 6.6 5 A 1.6 1.6 0 0 1 3.4 5 Z",
    design: 10.0,
};

// ---- Demo blocks --------------------------------------------------------

/// A standalone 3-tab strip (moving underline indicator) — independent of
/// the shell's own section tabs.
fn tabs_demo() -> impl View<CatalogState> {
    let sig = tabs_selected();
    let selected = sig.get();
    let labels = vec![
        "Overview".to_string(),
        "Activity".to_string(),
        "Settings".to_string(),
    ];
    frust_glyph::tabs(
        labels,
        selected,
        move |_state: &mut CatalogState, idx: usize| sig.set(idx),
    )
}

/// A controlled 3-segment pill group.
fn segmented_demo() -> impl View<CatalogState> {
    let sig = segmented_selected();
    let selected = sig.get();
    let segments = vec![
        "List".to_string(),
        "Grid".to_string(),
        "Compact".to_string(),
    ];
    frust_glyph::segmented_control(
        segments,
        selected,
        move |_state: &mut CatalogState, idx: usize| sig.set(idx),
    )
    // Count pills after the first two labels; the third has none.
    .counts(vec![Some(12), Some(3)])
}

/// A 3-crumb breadcrumb (last crumb current, non-link); tapping a link crumb
/// updates the caption beneath it.
fn breadcrumb_demo() -> impl View<CatalogState> {
    let caption_sig = breadcrumb_caption();
    let crumbs = vec![
        frust_glyph::crumb::<CatalogState>("catalog").on_tap(move |_s: &mut CatalogState| {
            caption_sig.set("→ catalog".to_string());
        }),
        frust_glyph::crumb::<CatalogState>("sections").on_tap(move |_s: &mut CatalogState| {
            caption_sig.set("→ sections".to_string());
        }),
        frust_glyph::crumb::<CatalogState>("navigation"),
    ];
    let caption = caption_sig.get();
    column()
        .child(frust_glyph::breadcrumb(crumbs))
        .child(gap(6.0))
        .child(text(caption).size(11.0))
}

/// A decorative 5-page indicator (page 3 current), then the same row made
/// tappable: a tap moves the highlight and the caption beneath it.
fn page_dots_demo() -> impl View<CatalogState> {
    let sig = page_dots_selected();
    let selected = sig.get();
    column()
        .child(frust_glyph::page_dots::<CatalogState>(5, 2))
        .child(gap(8.0))
        .child(
            frust_glyph::page_dots::<CatalogState>(5, selected)
                .on_tap(move |_state: &mut CatalogState, idx: usize| sig.set(idx)),
        )
        .child(gap(6.0))
        .child(text(format!("page {} of 5", selected + 1)).size(11.0))
}

/// The CHAR-item nav bar: box-drawing glyphs the bundled fonts actually cover
/// (see the module docs' coverage story).
fn char_nav_bar_demo() -> impl View<CatalogState> {
    let sig = char_nav_selected();
    let selected = sig.get();
    let items = vec![
        frust_glyph::glyph_nav_item("┌", "frame"),
        frust_glyph::glyph_nav_item("─", "stream"),
        frust_glyph::glyph_nav_item("╳", "close"),
    ];
    frust_glyph::glyph_nav_bar(
        items,
        selected,
        move |_state: &mut CatalogState, idx: usize| sig.set(idx),
    )
}

/// The VECTOR-item nav bar: deterministic app-local icon paths (see the
/// module docs' coverage story).
fn icon_nav_bar_demo() -> impl View<CatalogState> {
    let sig = icon_nav_selected();
    let selected = sig.get();
    let items = vec![
        frust_glyph::glyph_nav_item_icon(SQUARE_ICON, "square"),
        frust_glyph::glyph_nav_item_icon(DIAMOND_ICON, "diamond"),
        frust_glyph::glyph_nav_item_icon(RINGED_DOT_ICON, "dot"),
    ];
    frust_glyph::glyph_nav_bar(
        items,
        selected,
        move |_state: &mut CatalogState, idx: usize| sig.set(idx),
    )
}

/// Three avatars: default size/accent, a larger custom accent, and a small
/// override-everything variant; then three with a status dot (one with a
/// custom dot colour) and one with a corner badge.
fn avatars_demo() -> impl View<CatalogState> {
    column()
        .child(
            row()
                .child(frust_glyph::avatar("ed").size(28.0))
                .child(SizedBox(Some(12.0), None))
                .child(frust_glyph::avatar("mk").size(40.0))
                .child(SizedBox(Some(12.0), None))
                .child(
                    frust_glyph::avatar("ai")
                        .size(52.0)
                        .accent(Color::from_rgb8(0x39, 0x49, 0xAB)),
                ),
        )
        .child(gap(12.0))
        .child(
            row()
                .child(
                    frust_glyph::avatar("on")
                        .size(40.0)
                        .status(BadgeVariant::Success),
                )
                .child(SizedBox(Some(16.0), None))
                .child(
                    frust_glyph::avatar("aw")
                        .size(40.0)
                        .status(BadgeVariant::Warning)
                        .corner_badge("3"),
                )
                .child(SizedBox(Some(16.0), None))
                .child(
                    frust_glyph::avatar("cu")
                        .size(40.0)
                        .status(BadgeVariant::Info)
                        .status_color(Color::from_rgb8(0x9b, 0x6b, 0xff)),
                ),
        )
        .child(gap(6.0))
        .child(
            text("Status dots ring the bottom corner; a corner badge counts at the top.")
                .size(11.0),
        )
}

/// The rail's secondary group: `(label, icon)`.
const RAIL_SECONDARY_ITEMS: [(&str, IconSource); 2] =
    [("Settings", icons::SETTINGS), ("About", icons::INFO)];

/// The rail's destinations: `(label, icon, badge)`; an empty badge draws a
/// dot, and the last item is disabled.
const RAIL_ITEMS: [(&str, IconSource, &str); 4] = [
    ("Inbox", icons::NOTIFICATIONS, "4"),
    ("Search", icons::SEARCH, ""),
    ("Starred", icons::STAR, ""),
    ("Locked", icons::LOCK, ""),
];

/// A vertical navigation rail beside a caption naming the selection: an
/// avatar in the leading slot, a settings mark in the trailing slot.
fn rail_demo() -> impl View<CatalogState> {
    let sig = rail_selected();
    let selected = sig.get();
    let secondary_sig = rail_secondary_selected();
    let secondary_selected = secondary_sig.get();
    let secondary_items = RAIL_SECONDARY_ITEMS
        .iter()
        .map(|(label, icon)| rail_item::<CatalogState>(*label).icon(*icon))
        .collect();
    let items = RAIL_ITEMS
        .iter()
        .enumerate()
        .map(|(i, (label, icon, badge))| {
            let item = rail_item::<CatalogState>(*label).icon(*icon);
            let item = if i < 2 { item.badge(*badge) } else { item };
            item.enabled(i + 1 < RAIL_ITEMS.len())
        })
        .collect();
    let rail = glyph_rail(items)
        .selected(Some(selected))
        .on_select(move |_state: &mut CatalogState, i| sig.set(i))
        .secondary(secondary_items)
        .secondary_selected(secondary_selected)
        .secondary_label("Rail secondary group")
        .on_secondary_select(move |_state: &mut CatalogState, i| secondary_sig.set(Some(i)))
        .leading(frust_glyph::avatar("ws").size(32.0))
        .trailing(text("⚙").size(16.0));
    row()
        .child(SizedBox(None, Some(300.0)).child(rail))
        .child(SizedBox(Some(16.0), None))
        .child(
            column()
                .child(text(format!("selected: {}", RAIL_ITEMS[selected].0)).size(12.0))
                .child(gap(6.0))
                .child(
                    text("Up/Down move between items with focus; Locked is disabled.").size(11.0),
                )
                .child(gap(6.0))
                .child(
                    text(format!(
                        "secondary: {}",
                        secondary_selected
                            .map(|i| RAIL_SECONDARY_ITEMS[i].0)
                            .unwrap_or("none")
                    ))
                    .size(12.0),
                ),
        )
        .cross_axis(CrossAxisAlignment::Start)
}

/// A chip tab strip: numbered chips, a leading mark and a status dot on the
/// first, every chip closable, and a trailing "+" that opens a new one.
/// A long-press or secondary click on a chip opens a headed `glyph_menu`
/// (the chip callbacks report an index, not a rect): a secondary click opens
/// it at the click, the strip's painted rect offset by the reported local
/// position, and a long press opens it under the strip. The chosen action
/// lands in the status line.
fn tab_chips_demo(nav: NavigatorController<CatalogState>) -> impl View<CatalogState> {
    let tabs_sig = chip_tabs();
    let sel_sig = chip_selected();
    let next_sig = chip_next();
    let action_sig = chip_action();
    let tabs = tabs_sig.get();
    let strip_anchor = named_anchor("tab-chips", 0);
    let menu_anchor = strip_anchor.clone();
    let click_anchor = strip_anchor.clone();
    let open_menu = move |index: usize, anchor: Rect| {
        let Some(name) = chip_tabs().get_untracked().get(index).cloned() else {
            return;
        };
        let header = name.clone();
        let result_name = name;
        show_glyph_menu(
            &nav,
            anchor,
            move || {
                vec![
                    menu_header(header.clone()),
                    menu_item("Rename"),
                    menu_item("Duplicate"),
                ]
            },
            move |_: &mut CatalogState, result: PopResult| {
                action_sig.set(match result.take::<usize>() {
                    Some(1) => format!("{result_name}: Rename"),
                    Some(2) => format!("{result_name}: Duplicate"),
                    _ => format!("{result_name}: menu dismissed"),
                });
            },
        );
    };
    let secondary_open = open_menu.clone();
    let action = action_sig.get();
    let selected = sel_sig.get();
    let chips = tabs
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let chip = tab_chip::<CatalogState>(name.clone()).closable(true);
            if i == 0 {
                chip.leading(text("$").size(12.0))
                    .status(status_dot(BadgeVariant::Warning).size(6.0))
            } else {
                chip
            }
        })
        .collect();
    let caption = match selected.and_then(|i| tabs.get(i)) {
        Some(tab) => format!("open: {tab} ({} tabs)", tabs.len()),
        None => "every tab is closed; + opens one".to_string(),
    };
    column()
        .child(anchor_reporter(
            tab_chips(chips)
                .selected(selected)
                .on_long_press(move |_state: &mut CatalogState, i| open_menu(i, menu_anchor.get()))
                .on_secondary_tap(move |_state: &mut CatalogState, i, details| {
                    // `local_position` is strip-local: offset it by the
                    // strip's painted origin to get a window-space point.
                    let at = click_anchor.get().origin() + details.local_position.to_vec2();
                    secondary_open(i, Rect::from_origin_size(at, Size::ZERO));
                })
                .on_select(move |_state: &mut CatalogState, i| sel_sig.set(Some(i)))
                .on_close(move |_state: &mut CatalogState, i| {
                    let mut tabs = tabs_sig.get_untracked();
                    if i >= tabs.len() {
                        return;
                    }
                    tabs.remove(i);
                    let next = match sel_sig.get_untracked() {
                        _ if tabs.is_empty() => None,
                        Some(s) if s > i => Some(s - 1),
                        Some(s) => Some(s.min(tabs.len() - 1)),
                        None => None,
                    };
                    tabs_sig.set(tabs);
                    sel_sig.set(next);
                })
                .trailing_action(
                    button("+", move |_state: &mut CatalogState| {
                        let n = next_sig.get_untracked();
                        next_sig.set(n + 1);
                        let mut tabs = tabs_sig.get_untracked();
                        tabs.push(format!("untitled-{n}"));
                        let last = tabs.len() - 1;
                        tabs_sig.set(tabs);
                        sel_sig.set(Some(last));
                    })
                    .style(ButtonStyle::Ghost)
                    .small(),
                )
                .show_index(true),
            strip_anchor,
        ))
        .child(gap(6.0))
        .child(text(caption).size(11.0))
        .child(gap(4.0))
        .child(
            text(if action.is_empty() {
                "long-press or right-click a chip for its menu".to_string()
            } else {
                format!("last action: {action}")
            })
            .size(11.0),
        )
}

/// A tab strip in the neutral selection tone.
struct NeutralTabs;

impl Component for NeutralTabs {
    /// The selected tab.
    type State = usize;

    fn init(&self) -> usize {
        0
    }

    fn build(&self, selected: &mut usize) -> impl View<usize> {
        column()
            .child(text("Neutral tone: selection leaves the accent free.").size(11.0))
            .child(SizedBox(None, Some(6.0)))
            .child(
                frust_glyph::tabs(
                    vec!["Files".to_string(), "Changes".to_string()],
                    *selected,
                    |selected: &mut usize, i| *selected = i,
                )
                .selection_tone(SelectionTone::Neutral),
            )
    }
}

/// Segmented controls: the neutral tone, an active label colour of its own,
/// and a disabled one. The first two share a selection.
struct SegmentedOptions;

impl Component for SegmentedOptions {
    /// The selected segment.
    type State = usize;

    fn init(&self) -> usize {
        0
    }

    fn build(&self, selected: &mut usize) -> impl View<usize> {
        let label_color = use_context::<Theme>()
            .unwrap_or_else(frust_glyph::baseline)
            .scheme()
            .tertiary;
        let segments = || vec!["Day".to_string(), "Week".to_string(), "Month".to_string()];
        column()
            .child(text("Neutral tone").size(11.0))
            .child(SizedBox(None, Some(4.0)))
            .child(
                frust_glyph::segmented_control(segments(), *selected, |s: &mut usize, i| *s = i)
                    .selection_tone(SelectionTone::Neutral),
            )
            .child(SizedBox(None, Some(10.0)))
            .child(text("Active label colour").size(11.0))
            .child(SizedBox(None, Some(4.0)))
            .child(
                frust_glyph::segmented_control(segments(), *selected, |s: &mut usize, i| *s = i)
                    .active_label_color(label_color),
            )
            .child(SizedBox(None, Some(10.0)))
            .child(text("Disabled").size(11.0))
            .child(SizedBox(None, Some(4.0)))
            .child(
                frust_glyph::segmented_control(segments(), 1, |s: &mut usize, i| *s = i)
                    .disabled(true),
            )
    }
}

/// A chip strip in the neutral tone whose one- and two-character labels sit
/// centred in chips at least 44 px wide.
struct ShortTabChips;

impl Component for ShortTabChips {
    /// The selected chip.
    type State = usize;

    fn init(&self) -> usize {
        0
    }

    fn build(&self, selected: &mut usize) -> impl View<usize> {
        let chips = ["1", "2", "sh", "db"].map(tab_chip::<usize>);
        column()
            .child(text("Neutral tone, chips at least 44 px wide").size(11.0))
            .child(SizedBox(None, Some(6.0)))
            .child(
                tab_chips(chips.into())
                    .selected(Some(*selected))
                    .on_select(|selected: &mut usize, i| *selected = i)
                    .min_chip_width(44.0)
                    .selection_tone(SelectionTone::Neutral),
            )
    }
}

/// The detached chip style: bordered chips with a gap between them, the
/// selected one marked by a faint fill and a border in the accent colour.
struct DetachedTabChips;

/// The detached strip's chip labels, unique on the page.
const DETACHED_CHIPS: [&str; 3] = ["diff", "build log", "preview"];

impl Component for DetachedTabChips {
    /// The selected chip.
    type State = usize;

    fn init(&self) -> usize {
        0
    }

    fn build(&self, selected: &mut usize) -> impl View<usize> {
        column()
            .child(text("Detached chips").size(11.0))
            .child(SizedBox(None, Some(6.0)))
            .child(
                tab_chips(DETACHED_CHIPS.map(tab_chip::<usize>).into())
                    .style(TabChipStyle::Detached)
                    .selected(Some(*selected))
                    .on_select(|selected: &mut usize, i| *selected = i),
            )
    }
}

/// See the page-fn contract in [`crate::pages`].
pub fn page(state: &CatalogState) -> impl View<CatalogState> {
    Padding(
        EdgeInsets::all(16.0),
        column()
            .child(heading("Tabs"))
            .child(tabs_demo())
            .child(gap(12.0))
            .child(component(NeutralTabs))
            .child(gap(20.0))
            .child(heading("Segmented Control"))
            .child(segmented_demo())
            .child(gap(12.0))
            .child(component(SegmentedOptions))
            .child(gap(20.0))
            .child(heading("Breadcrumb"))
            .child(breadcrumb_demo())
            .child(gap(20.0))
            .child(heading("Page dots"))
            .child(page_dots_demo())
            .child(gap(20.0))
            .child(heading("Nav Bar — chars vs. icons"))
            .child(
                text(
                    "Box-drawing chars (bundled-font coverage) above; \
                     deterministic vector icons (no font-fallback dependency) below."
                        .to_string(),
                )
                .size(11.0),
            )
            .child(gap(8.0))
            .child(char_nav_bar_demo())
            .child(gap(8.0))
            .child(icon_nav_bar_demo())
            .child(gap(20.0))
            .child(heading("Navigation rail"))
            .child(rail_demo())
            .child(gap(20.0))
            .child(heading("Tab chips"))
            .child(tab_chips_demo(state.nav.clone()))
            .child(gap(12.0))
            .child(component(ShortTabChips))
            .child(gap(12.0))
            .child(component(DetachedTabChips))
            .child(gap(20.0))
            .child(heading("Avatars"))
            .child(avatars_demo()),
    )
}

#[cfg(test)]
mod tests {
    use std::any::Any;

    use frust_core::{InputEvent, PointerButton, PointerEvent, PointerPhase, RenderRoot};
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use kurbo::{Point, Size};
    use reactive_graph::owner::Owner;

    use frust::{AnyView, any};

    use super::{DETACHED_CHIPS, page};
    use crate::CatalogState;

    #[test]
    fn selecting_a_detached_chip_updates_the_selection() {
        let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
        let ambient = Owner::new();
        ambient.set();
        let mut tcx = TextContext::new();
        let mut state = CatalogState::new();
        let mut root: RenderRoot<CatalogState, AnyView<CatalogState>> = RenderRoot::new();
        // erasure: keep the RenderRoot root type is AnyView, shared by every page test
        let mut logic = |s: &mut CatalogState| any(page(s));
        let mut frame = |root: &mut RenderRoot<_, _>, state: &mut CatalogState| {
            root.rebuild(&mut logic, state);
            let tcx_any: &mut dyn Any = &mut tcx;
            root.layout_with_text(Size::new(390.0, 3000.0), tcx_any);
            // Each detached chip's selected state and window centre.
            let nodes = root.semantics().nodes;
            DETACHED_CHIPS.map(|label| {
                let (_, node) = nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .unwrap_or_else(|| panic!("the page carries a chip {label:?}"));
                let b = node.bounds().expect("chip bounds");
                let centre = Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0);
                (node.is_selected() == Some(true), centre)
            })
        };

        let before = frame(&mut root, &mut state);
        assert_eq!(before.map(|(selected, _)| selected), [true, false, false]);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            root.event(
                &mut state,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: before[2].1,
                    button: PointerButton::Primary,
                }),
            );
        }
        let after = frame(&mut root, &mut state);
        assert_eq!(after.map(|(selected, _)| selected), [false, false, true]);
    }
}
