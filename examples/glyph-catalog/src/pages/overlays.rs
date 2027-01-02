//! Overlays section (reference §07): "Only one floating layer at a
//! time" — a confirmation dialog, the signature amber-ring command palette
//! (with a live substring filter), a grouped keyboard-first palette (icons,
//! glyphs, detail text, emphasised matches, key caps, a disabled row, a
//! controlled highlight, a preview pane, a footer and an empty state), the
//! Glyph modal bottom sheet (`frust_glyph::sheet`) holding the reference
//! build's own pane-picker demo, the modal side sheet on either edge
//! (`frust_glyph::side_sheet`), and an inline docked panel
//! (`frust_glyph::docked_panel`) that pushes or overlays its row, the same
//! docked panel pulled out by an edge-pan swipe from the leading edge, and
//! two popover tiles (`frust_glyph::glyph_popover`) anchored to their own
//! painted rect, plus one with a scrim over a grid of actions.
//!
//! # Demo state lives outside `CatalogState` (deliberate)
//!
//! [`page`] is a plain builder re-invoked on every rebuild of the whole app
//! (the section [`pattern_switcher`](frust::motion::switcher::pattern_switcher)
//! in `crate::home_page` re-runs [`pages::current`](crate::pages::current) each
//! time), so a *local* `RwSignal::new(..)` created inline here would reset to
//! its initial value on every single rebuild rather than persist. The command
//! palette's live query and every overlay's last-result caption need to
//! survive across those re-invocations, so — mirroring the Huddle showcase's
//! `workspace_drawer::entrance_progress` precedent — they live behind a
//! self-healing `thread_local!` cache ([`demo_state`]) instead of a new field
//! on the shared [`CatalogState`] (scoped to this page: `src/pages/overlays.rs`
//! only).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust::authoring::{KeyEvent, Modifiers};
use frust::{
    Axis, ButtonStyle, Color, Component, CrossAxisAlignment, EdgeInsets, FlexChild, FlexView, Get,
    GetUntracked, KeyEventResult, NavigatorController, Padding, PopResult, RwSignal, Set, SizedBox,
    Theme, View, button, column, component, edge_pan, icons, inflexible, row, text, use_context,
};
use frust_glyph::{
    BadgeVariant, GlyphDockMode, GlyphDockSide, GlyphKbdSize, GlyphPopoverHandle, GlyphSheetSide,
    PaletteItem, TabChipStyle, command_palette, glyph_dialog, glyph_docked, glyph_kbd,
    glyph_popover, glyph_sheet, glyph_side_sheet, section_header, show_command_palette,
    show_glyph_dialog, show_glyph_popover, show_glyph_sheet, show_glyph_side_sheet, tab_chip,
    tab_chips,
};

use super::anchor::{anchor_reporter, named_anchor};
use crate::CatalogState;

/// Muted subhead ink (Glyph dark `fg-muted`), matching the reference build's
/// `.subhead` treatment for each overlay's label.
/// Live-theme muted-text role (`on_surface_variant`) (falls back to the Glyph baseline pre-context, mirroring
/// `navigation.rs`'s `accent()` — hardcoded dark-only hexes broke AA under
/// the Light toggle).
fn subhead_ink() -> Color {
    use_context::<Theme>()
        .unwrap_or_else(frust_glyph::baseline)
        .scheme()
        .on_surface_variant
}
/// Result-caption ink (Glyph dark accent `#ffb627`) — the same amber used for
/// the app title in `crate::header_row`.
/// Live-theme accent-text role (`primary`) (falls back to the Glyph baseline pre-context, mirroring
/// `navigation.rs`'s `accent()` — hardcoded dark-only hexes broke AA under
/// the Light toggle).
fn caption_ink() -> Color {
    use_context::<Theme>()
        .unwrap_or_else(frust_glyph::baseline)
        .scheme()
        .primary
}
/// Pane-picker row glyph ink (matches [`CAPTION_INK`] — the reference sheet
/// demo's `.sheet-row .g` amber glyph column).
fn sheet_glyph_ink() -> Color {
    caption_ink()
}

/// The palette's + every overlay's last-result caption, bundled so a single
/// `thread_local!` cache (see the [module docs](self)) covers both signals.
/// `RwSignal` is a cheap `Copy` handle, so this whole struct is `Copy` too.
#[derive(Clone, Copy)]
struct OverlaysDemo {
    /// The command palette's controlled query text.
    query: RwSignal<String>,
    /// The last dialog/palette/sheet result, shown under the three buttons.
    caption: RwSignal<String>,
    /// The grouped palette's controlled query text.
    grouped_query: RwSignal<String>,
    /// The grouped palette's controlled highlight (an index into its
    /// filtered items).
    grouped_highlight: RwSignal<usize>,
    /// The roomy palette's controlled query text.
    roomy_query: RwSignal<String>,
    /// Whether the inline docked panel is open.
    dock_open: RwSignal<bool>,
    /// Whether the docked panel overlays its row (else it pushes it).
    dock_overlay: RwSignal<bool>,
    /// Whether the docked panel sits on the leading edge (else trailing).
    dock_leading: RwSignal<bool>,
    /// The last key the command palette's `on_key` hook saw.
    last_key: RwSignal<String>,
    /// Whether the edge-pan docked panel is open.
    edge_open: RwSignal<bool>,
    /// The edge-pan docked panel's controlled open fraction while a pan is
    /// in flight (`None` otherwise).
    edge_progress: RwSignal<Option<f64>>,
}

thread_local! {
    /// See [`demo_state`] and the [module docs](self)'s "Demo state lives
    /// outside `CatalogState`" note.
    static DEMO: Cell<Option<OverlaysDemo>> = const { Cell::new(None) };
}

/// The cached [`OverlaysDemo`] signals, created once per process and reused on
/// every subsequent `page` call — self-healing like
/// `huddle`'s `workspace_drawer::entrance_progress`: a stale cache entry
/// whose reactive `Owner` was disposed (a headless test re-entering after
/// teardown) is detected via `try_get_untracked()` and transparently
/// recreated rather than trusted blindly.
fn demo_state() -> OverlaysDemo {
    DEMO.with(|cell| {
        if let Some(demo) = cell.get()
            && demo.query.try_get_untracked().is_some()
        {
            return demo;
        }
        let demo = OverlaysDemo {
            query: RwSignal::new(String::new()),
            caption: RwSignal::new(String::new()),
            grouped_query: RwSignal::new(String::new()),
            grouped_highlight: RwSignal::new(0),
            roomy_query: RwSignal::new(String::new()),
            dock_open: RwSignal::new(true),
            dock_overlay: RwSignal::new(false),
            dock_leading: RwSignal::new(false),
            last_key: RwSignal::new(String::new()),
            edge_open: RwSignal::new(false),
            edge_progress: RwSignal::new(None),
        };
        cell.set(Some(demo));
        demo
    })
}

/// The full, unfiltered command set (reference §07's `cmdk-item` rows plus a
/// few catalog-specific entries), each with a kbd-style trailing hint, in
/// three contiguous groups (so Tab and Shift+Tab jump between them).
fn all_palette_items() -> Vec<PaletteItem> {
    vec![
        PaletteItem::new("Create new session")
            .group("Session")
            .hint("↵"),
        PaletteItem::new("New session from layout…")
            .group("Session")
            .hint("⇧↵"),
        PaletteItem::new("Rename current session")
            .group("Session")
            .hint("⌘R"),
        PaletteItem::new("Toggle brightness")
            .group("Appearance")
            .hint("⌘B"),
        PaletteItem::new("Toggle reduced motion")
            .group("Appearance")
            .hint("⌘M"),
        PaletteItem::new("Jump to Foundations")
            .group("Navigate")
            .hint("⌘1"),
        PaletteItem::new("Jump to Feedback")
            .group("Navigate")
            .hint("⌘4"),
        PaletteItem::new("Open bottom sheet demo")
            .group("Navigate")
            .hint("⌘K"),
    ]
}

/// The live substring filter driving `on_query` — the app's job (v1: the
/// palette itself has no fuzzy engine, see `frust_glyph::command_palette`'s
/// module docs). Case-insensitive; an empty query returns every item.
fn filter_items(query: &str) -> Vec<PaletteItem> {
    if query.is_empty() {
        return all_palette_items();
    }
    let needle = query.to_lowercase();
    all_palette_items()
        .into_iter()
        .filter(|item| item.label.to_lowercase().contains(&needle))
        .collect()
}

/// A readable chord-and-key string for the palette's last-key readout.
fn describe_key(event: &KeyEvent) -> String {
    let m: Modifiers = event.modifiers;
    let mut out = String::new();
    for (held, name) in [
        (m.ctrl, "Ctrl+"),
        (m.alt, "Alt+"),
        (m.shift, "Shift+"),
        (m.meta, "Meta+"),
    ] {
        if held {
            out.push_str(name);
        }
    }
    match &event.key {
        frust::authoring::Key::Named(named) => out.push_str(&format!("{named:?}")),
        frust::authoring::Key::Character(text) => out.push_str(text),
    }
    out
}

/// A muted section subhead (mirrors the reference build's `.subhead`).
fn subhead(label: &str) -> impl View<CatalogState> {
    text(label.to_string()).size(11.5).color(subhead_ink())
}

/// The last-result caption row (empty until a dialog/palette/sheet closes).
fn caption_view(caption: &str) -> impl View<CatalogState> {
    text(caption.to_string()).size(12.5).color(caption_ink())
}

/// Wire the "Dialog with title slot" button: a dialog whose title row carries a
/// trailing small button (`title_trailing`) and an explicit `semantics_label`.
fn open_titled_dialog_button(nav: NavigatorController<CatalogState>) -> FlexChild<CatalogState> {
    inflexible(button(
        "Dialog with title slot",
        move |_: &mut CatalogState| {
            let close_nav = nav.clone();
            let action_nav = nav.clone();
            show_glyph_dialog(
                &nav,
                move || {
                    let close_nav = close_nav.clone();
                    let action_nav = action_nav.clone();
                    glyph_dialog()
                        .title("Session details")
                        .semantics_label("Session details dialog")
                        .title_trailing(
                            button("Close", move |_: &mut CatalogState| close_nav.pop())
                                .style(ButtonStyle::Ghost)
                                .small(),
                        )
                        .body("The title row hosts any view at its trailing edge.")
                        .action(
                            button("Done", move |_: &mut CatalogState| action_nav.pop()).small(),
                        )
                },
                |_: &mut CatalogState, _result: PopResult| {},
            );
        },
    ))
}

/// Wire the "Open dialog" button: `show_glyph_dialog` with the reference
/// build's own confirmation copy (§07's "Revoke observer-token?"), a ghost
/// Cancel + a danger Revoke action. Both actions pop immediately (bypassing
/// the dialog's own exit animation — the same immediacy `frust_glyph::dialog`'s
/// tests document for an action tap); the scrim/Escape path still plays the
/// widget's staged exit. The result lands in [`OverlaysDemo::caption`].
fn open_dialog_button(
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
) -> FlexChild<CatalogState> {
    inflexible(button("Open dialog", move |_: &mut CatalogState| {
        let cancel_nav = nav.clone();
        let confirm_nav = nav.clone();
        show_glyph_dialog(
            &nav,
            move || {
                glyph_dialog()
                    .title("Revoke observer-token?")
                    .body("Any device using this token loses access immediately. This can't be undone.")
                    .action(button("Cancel", {
                        let cancel_nav = cancel_nav.clone();
                        move |_: &mut CatalogState| cancel_nav.pop()
                    })
                    .style(ButtonStyle::Ghost)
                    .small())
                    .action(button("Revoke token", {
                        let confirm_nav = confirm_nav.clone();
                        move |_: &mut CatalogState| confirm_nav.pop_with_result(PopResult::of(true))
                    })
                    .style(ButtonStyle::Danger)
                    .small())
            },
            move |_: &mut CatalogState, result: PopResult| {
                let revoked = result.take::<bool>().unwrap_or(false);
                demo.caption.set(if revoked {
                    "Dialog: revoked observer-token".to_string()
                } else {
                    "Dialog: cancelled".to_string()
                });
            },
        );
    }))
}

/// Wire the "Command palette" button: `show_command_palette` over the
/// filtered [`all_palette_items`] (three groups: Tab and Shift+Tab jump
/// between them), streaming `on_query` into [`OverlaysDemo::query`] (a write
/// the palette's own re-invoked `build` closure reads back, re-filtering
/// live) and popping with the selected index on `on_select_with` (the same
/// immediate-pop-bypasses-exit-animation pattern the dialog's actions use):
/// the caption reads "opened <item>", or "pinned <item>" with Alt held.
/// `on_key` logs the last key the palette saw into [`OverlaysDemo::last_key`].
fn open_palette_button(
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
) -> FlexChild<CatalogState> {
    inflexible(button("Command palette", move |_: &mut CatalogState| {
        demo.query.set(String::new());
        let select_nav = nav.clone();
        show_command_palette(
            &nav,
            move || {
                let query = demo.query.get();
                let items = filter_items(&query);
                let select_nav = select_nav.clone();
                command_palette(
                    items,
                    move |_: &mut CatalogState, next_query: String| {
                        demo.query.set(next_query);
                    },
                    // Replaced by `on_select_with` below; kept as the required
                    // constructor argument.
                    |_: &mut CatalogState, _index: usize| {},
                )
                .query(query)
                .placeholder("Type a command or search…")
                .on_select_with(
                    move |_: &mut CatalogState, index: usize, modifiers: Modifiers| {
                        select_nav.pop_with_result(PopResult::of((index, modifiers.alt)));
                    },
                )
                .on_key(move |_: &mut CatalogState, event: &KeyEvent| {
                    demo.last_key.set(describe_key(event));
                    KeyEventResult::Ignored
                })
            },
            move |_: &mut CatalogState, result: PopResult| {
                let caption = match result.take::<(usize, bool)>() {
                    Some((index, pinned)) => {
                        let query = demo.query.get_untracked();
                        match filter_items(&query).get(index) {
                            Some(item) => {
                                let verb = if pinned { "pinned" } else { "opened" };
                                format!("Palette: {verb} {}", item.label)
                            }
                            None => "Palette: dismissed".to_string(),
                        }
                    }
                    None => "Palette: dismissed".to_string(),
                };
                demo.caption.set(caption);
            },
        );
    }))
}

/// The grouped palette's rows: an ungrouped row first, then Sessions, Panes
/// and Files. Each group's rows are contiguous, so display order equals item
/// order.
fn grouped_entries() -> Vec<PaletteItem> {
    vec![
        PaletteItem::new("Reopen last session").icon(icons::REFRESH),
        PaletteItem::new("api-gateway")
            .group("Sessions")
            .glyph("$")
            .detail("main · 3 panes"),
        PaletteItem::new("web-client")
            .group("Sessions")
            .glyph("$")
            .detail("feature/nav"),
        PaletteItem::new("Split pane right")
            .group("Panes")
            .icon(icons::PANE_MARK)
            .hint_keys(vec!["⌘".to_string(), "D".to_string()]),
        PaletteItem::new("Zoom pane")
            .group("Panes")
            .icon(icons::FULLSCREEN_EXPAND)
            .hint_keys(vec!["⌘".to_string(), "⇧".to_string(), "Z".to_string()]),
        PaletteItem::new("Close pane")
            .group("Panes")
            .icon(icons::CLOSE)
            .detail("needs an open pane")
            .enabled(false),
        PaletteItem::new("Cargo.toml")
            .group("Files")
            .glyph("#")
            .hint("⌘P"),
    ]
}

/// The grouped rows matching `query` (case-insensitive substring of the
/// label), each with its match emphasised.
fn grouped_items(query: &str) -> Vec<PaletteItem> {
    let needle = query.to_ascii_lowercase();
    grouped_entries()
        .into_iter()
        .filter_map(|item| {
            if needle.is_empty() {
                return Some(item);
            }
            // ASCII lowering keeps byte offsets, so the range indexes `label`.
            let at = item.label.to_ascii_lowercase().find(&needle)?;
            let found = at..at + needle.len();
            Some(item.matches(vec![found]))
        })
        .collect()
}

/// The first enabled row of `items` (0 when there is none).
fn first_enabled(items: &[PaletteItem]) -> usize {
    items.iter().position(|i| i.enabled).unwrap_or(0)
}

/// The grouped palette's footer: the keys it answers to.
fn grouped_footer() -> impl View<CatalogState> {
    let hint = |s: &str| text(s.to_string()).size(11.0).color(subhead_ink());
    row()
        .child(glyph_kbd("↑↓").size(GlyphKbdSize::Small))
        .child(SizedBox(Some(6.0), None))
        .child(hint("move"))
        .child(SizedBox(Some(14.0), None))
        .child(glyph_kbd("↵").size(GlyphKbdSize::Small))
        .child(SizedBox(Some(6.0), None))
        .child(hint("run"))
        .cross_axis(CrossAxisAlignment::Center)
}

/// Wire the "Grouped palette" button: the keyboard-first palette — groups,
/// leading icons and glyphs, detail text, the query's matches emphasised,
/// key caps, a disabled row, a controlled highlight (ArrowUp/ArrowDown move
/// it, [`OverlaysDemo::grouped_highlight`] holds it), a preview pane for the
/// highlighted row, a footer, an empty state, a fixed width and a height cap.
fn open_grouped_palette_button(
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
) -> FlexChild<CatalogState> {
    inflexible(button("Grouped palette", move |_: &mut CatalogState| {
        demo.grouped_query.set(String::new());
        demo.grouped_highlight
            .set(first_enabled(&grouped_items("")));
        let select_nav = nav.clone();
        show_command_palette(
            &nav,
            move || {
                let query = demo.grouped_query.get();
                let items = grouped_items(&query);
                let highlight = demo
                    .grouped_highlight
                    .get()
                    .min(items.len().saturating_sub(1));
                let (title, detail) = items
                    .get(highlight)
                    .map(|i| (i.label.clone(), i.detail.clone().unwrap_or_default()))
                    .unwrap_or_default();
                let labels: Vec<String> = items.iter().map(|i| i.label.clone()).collect();
                let select_nav = select_nav.clone();
                command_palette(
                    items,
                    move |_: &mut CatalogState, next: String| {
                        demo.grouped_highlight
                            .set(first_enabled(&grouped_items(&next)));
                        demo.grouped_query.set(next);
                    },
                    move |_: &mut CatalogState, index: usize| {
                        if let Some(label) = labels.get(index) {
                            select_nav.pop_with_result(PopResult::of(label.clone()));
                        }
                    },
                )
                .query(query)
                .placeholder("Sessions, panes, files…")
                .highlighted(highlight)
                .on_highlight(move |_: &mut CatalogState, index: usize| {
                    demo.grouped_highlight.set(index)
                })
                .width(600.0)
                .max_height(380.0)
                .preview(Padding(
                    EdgeInsets::all(12.0),
                    column()
                        .child(text(title).size(14.0).color(caption_ink()))
                        .child(SizedBox(None, Some(6.0)))
                        .child(text(detail).size(12.0).color(subhead_ink())),
                ))
                .preview_width(180.0)
                .footer(grouped_footer())
                .empty(text("Nothing matches.".to_string()).size(12.5))
            },
            move |_: &mut CatalogState, result: PopResult| {
                let caption = match result.take::<String>() {
                    Some(label) => format!("Grouped palette: {label}"),
                    None => "Grouped palette: dismissed".to_string(),
                };
                demo.caption.set(caption);
            },
        );
    }))
}

/// Wire a side-sheet button: a trailing settings sheet with a sticky footer
/// and a 360 px cap, or (`leading`) a navigation drawer that a drag toward
/// its edge closes.
fn open_side_sheet_button(
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
    leading: bool,
) -> FlexChild<CatalogState> {
    let label = if leading { "Drawer" } else { "Side sheet" };
    inflexible(button(label, move |_: &mut CatalogState| {
        let close_nav = nav.clone();
        show_glyph_side_sheet(
            &nav,
            move || {
                let close_nav = close_nav.clone();
                let body = Padding(
                    EdgeInsets::all(16.0),
                    column()
                        .child(section_header::<CatalogState>("Panes").count("4"))
                        .child(SizedBox(None, Some(8.0)))
                        .child(
                            text(if leading {
                                "Drag the drawer toward its edge to close it."
                            } else {
                                "The panel is capped at 360 px; the scrim, Escape and back close it."
                            })
                            .size(12.5),
                        ),
                );
                let sheet = glyph_side_sheet(
                    if leading {
                        "Workspaces"
                    } else {
                        "Pane settings"
                    },
                    body,
                );
                if leading {
                    sheet
                        .side(GlyphSheetSide::Leading)
                        .max_width(300.0)
                        .drag_to_close(true)
                } else {
                    sheet
                        .max_width(360.0)
                        .footer(button("Done", move |_: &mut CatalogState| close_nav.pop()).small())
                }
            },
            move |_: &mut CatalogState, _result: PopResult| {
                demo.caption.set(format!("{label}: closed"));
            },
        );
    }))
}

/// The inline docked panel: a content box with the panel pinned to one edge,
/// toggled open, switched between Push and Overlay and between edges. Its
/// `on_request_close` is set, so in Overlay (and in a Push row too narrow for
/// it) the scrim and Escape close it.
fn docked_demo(demo: OverlaysDemo) -> impl View<CatalogState> {
    let open = demo.dock_open.get();
    let overlay = demo.dock_overlay.get();
    let leading = demo.dock_leading.get();
    let content = Padding(
        EdgeInsets::all(12.0),
        column()
            .child(text("Content".to_string()).size(13.0).color(caption_ink()))
            .child(SizedBox(None, Some(6.0)))
            .child(
                text(if overlay {
                    "Overlay: the panel lies over this edge; tap the scrim to close it."
                } else {
                    "Push: this content narrows beside the panel."
                })
                .size(12.0),
            ),
    );
    let panel = Padding(
        EdgeInsets::all(12.0),
        text("Inspector rows go here.".to_string()).size(12.0),
    );
    let docked = glyph_docked(content, panel)
        .open(open)
        .width(200.0)
        .side(if leading {
            GlyphDockSide::Leading
        } else {
            GlyphDockSide::Trailing
        })
        .mode(if overlay {
            GlyphDockMode::Overlay
        } else {
            GlyphDockMode::Push
        })
        .scrim(overlay)
        .min_content_width(160.0)
        .on_request_close(move |_: &mut CatalogState| demo.dock_open.set(false))
        .header(Padding(
            EdgeInsets::symmetric(12.0, 8.0),
            text("Docked panel".to_string())
                .size(12.5)
                .color(caption_ink()),
        ))
        .semantics_label("Docked panel demo");
    column()
        .child(
            row()
                .child(
                    button(
                        if open { "Hide panel" } else { "Show panel" },
                        move |_: &mut CatalogState| {
                            demo.dock_open.set(!demo.dock_open.get_untracked())
                        },
                    )
                    .small(),
                )
                .child(SizedBox(Some(8.0), None))
                .child(
                    button(
                        if overlay { "Push" } else { "Overlay" },
                        move |_: &mut CatalogState| {
                            demo.dock_overlay.set(!demo.dock_overlay.get_untracked())
                        },
                    )
                    .style(ButtonStyle::Secondary)
                    .small(),
                )
                .child(SizedBox(Some(8.0), None))
                .child(
                    button(
                        if leading { "Dock right" } else { "Dock left" },
                        move |_: &mut CatalogState| {
                            demo.dock_leading.set(!demo.dock_leading.get_untracked())
                        },
                    )
                    .style(ButtonStyle::Secondary)
                    .small(),
                ),
        )
        .child(SizedBox(None, Some(8.0)))
        .child(SizedBox(None, Some(200.0)).child(docked))
}

/// A leading-side Overlay docked panel driven by a swipe in from the left
/// edge: the demo is wrapped in an [`edge_pan`] on the leading edge whose
/// updates feed the panel's controlled `progress` (`Some(p)` while the finger
/// is down, so the panel follows it with no animation), whose release settles
/// `open` (past half, or a fast fling) and hands the extent back with
/// `progress(None)`, and whose cancel just clears the progress. A button
/// toggles the same panel.
fn edge_pan_dock_demo(demo: OverlaysDemo) -> impl View<CatalogState> {
    const PANEL_W: f64 = 200.0;
    let open = demo.edge_open.get();
    let progress = demo.edge_progress.get();
    let content = Padding(
        EdgeInsets::all(12.0),
        column()
            .child(text("Content".to_string()).size(13.0).color(caption_ink()))
            .child(SizedBox(None, Some(6.0)))
            .child(
                text("Drag in from the left edge of this box to pull the panel out.".to_string())
                    .size(12.0),
            ),
    );
    let panel = Padding(
        EdgeInsets::all(12.0),
        text("Edge-pan panel rows go here.".to_string()).size(12.0),
    );
    let docked = glyph_docked(content, panel)
        .open(open)
        .width(PANEL_W)
        .side(GlyphDockSide::Leading)
        .mode(GlyphDockMode::Overlay)
        .scrim(true)
        .progress(progress)
        .on_request_close(move |_: &mut CatalogState| demo.edge_open.set(false))
        .header(Padding(
            EdgeInsets::symmetric(12.0, 8.0),
            text("Edge-pan panel".to_string())
                .size(12.5)
                .color(caption_ink()),
        ))
        .semantics_label("Edge-pan docked panel demo");
    let pan = edge_pan(SizedBox(None, Some(200.0)).child(docked))
        .extent(PANEL_W as f32)
        // Off while the panel is open, so a leading-zone drag on an open
        // panel reaches its content instead of being claimed.
        .enabled(!open)
        // The pan only opens the panel: progress is travel since Down, so
        // from an open panel it would start near 0 and snap the extent shut.
        .on_update(move |_: &mut CatalogState, update| {
            if !demo.edge_open.get_untracked() {
                demo.edge_progress.set(Some(f64::from(update.progress)));
            }
        })
        .on_end(move |_: &mut CatalogState, end| {
            if !demo.edge_open.get_untracked() {
                demo.edge_open
                    .set(end.progress >= 0.5 || end.velocity > 600.0);
            }
            demo.edge_progress.set(None);
        })
        .on_cancel(move |_: &mut CatalogState| demo.edge_progress.set(None));
    column()
        .child(
            button(
                if open {
                    "Hide edge-pan panel"
                } else {
                    "Show edge-pan panel"
                },
                move |_: &mut CatalogState| demo.edge_open.set(!demo.edge_open.get_untracked()),
            )
            .small(),
        )
        .child(SizedBox(None, Some(8.0)))
        .child(pan)
}

/// A tile whose press opens a [`glyph_popover`] anchored to the tile's own
/// painted window rectangle (via [`anchor_reporter`]), holding two lines of
/// text and a button that closes it through the popover's handle. The panel
/// opens below the tile and flips above it when there is no room below.
fn popover_tile(
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
    index: usize,
    label: &'static str,
) -> impl View<CatalogState> {
    let anchor = named_anchor("popover-tile", index);
    let tile_anchor = anchor.clone();
    let tile = button(label, move |_: &mut CatalogState| {
        let rect = tile_anchor.get();
        let handle: Rc<RefCell<Option<GlyphPopoverHandle>>> = Rc::new(RefCell::new(None));
        let content_handle = handle.clone();
        let opened = show_glyph_popover(
            &nav,
            move || {
                let close_handle = content_handle.clone();
                glyph_popover(
                    rect,
                    Padding(
                        EdgeInsets::all(4.0),
                        column()
                            .child(text("Build 412 passed".to_string()).size(13.0))
                            .child(SizedBox(None, Some(4.0)))
                            .child(text("Ran in 38 s on 3 devices".to_string()).size(12.0))
                            .child(SizedBox(None, Some(8.0)))
                            .child(
                                button("Close popover", move |_: &mut CatalogState| {
                                    if let Some(handle) = close_handle.borrow().as_ref() {
                                        handle.close();
                                    }
                                })
                                .small(),
                            ),
                    ),
                )
                .semantics_label("Build details popover")
            },
            move |_: &mut CatalogState, _result: PopResult| {
                demo.caption.set(format!("Popover ({label}): closed"));
            },
        );
        *handle.borrow_mut() = Some(opened);
    })
    .style(ButtonStyle::Secondary);
    anchor_reporter(tile, anchor)
}

/// The pane-picker rows from the motion reference build's own bottom-sheet
/// demo (glyph-motion.html §06) — reused here as content, not the transition
/// itself (the motion page owns the motion-pattern showcase).
const SHEET_ROWS: [(&str, &str); 4] = [
    ("▣", "Split pane right"),
    ("▤", "Split pane down"),
    ("⛶", "Zoom current pane"),
    ("×", "Close pane"),
];

/// One pane-picker row: a small amber glyph marker + its label.
fn sheet_row(glyph: &str, label: &str) -> FlexChild<CatalogState> {
    inflexible(
        row()
            .child(text(glyph.to_string()).size(13.0).color(sheet_glyph_ink()))
            .child(SizedBox(Some(12.0), None))
            .child(text(label.to_string()).size(12.5)),
    )
}

/// The sheet's chip labels, unique on the page.
const SHEET_CHIPS: [&str; 3] = ["editor", "monitor", "follow"];

/// A detached chip strip on the sheet's own panel, which is where the selected
/// chip has to stand out.
struct SheetTabChips;

impl Component for SheetTabChips {
    /// The selected chip.
    type State = usize;

    fn init(&self) -> usize {
        0
    }

    fn build(&self, selected: &mut usize) -> impl View<usize> {
        tab_chips(SHEET_CHIPS.map(tab_chip::<usize>).into())
            .style(TabChipStyle::Detached)
            .selected(Some(*selected))
            .on_select(|selected: &mut usize, i| *selected = i)
    }
}

/// The sheet's content: a heading, the four pane-picker rows, a detached chip
/// strip, and a Close button that pops the navigator — in addition to the
/// sheet's own scrim tap/handle drag/Escape/back dismiss vectors.
fn sheet_body(nav: NavigatorController<CatalogState>) -> impl View<CatalogState> {
    let mut children: Vec<FlexChild<CatalogState>> = vec![
        inflexible(text("Pane picker".to_string()).size(13.5)),
        inflexible(SizedBox(None, Some(12.0))),
    ];
    children.extend(SHEET_ROWS.iter().map(|(g, label)| sheet_row(g, label)));
    children.push(inflexible(SizedBox(None, Some(8.0))));
    children.push(inflexible(component(SheetTabChips)));
    children.push(inflexible(SizedBox(None, Some(8.0))));
    children.push(inflexible(
        button("Close", move |_: &mut CatalogState| nav.pop())
            .style(ButtonStyle::Ghost)
            .small(),
    ));
    Padding(
        EdgeInsets::all(16.0),
        FlexView::new(Axis::Vertical, children),
    )
}

/// Wire the "Bottom sheet" button: [`show_glyph_sheet`] holding
/// [`sheet_body`] — the reference build's pane-picker sheet demo, now on the
/// Glyph modal bottom sheet catalog widget (`frust_glyph::sheet`) rather
/// than a bespoke `glyph_card` pushed through the raw
/// [`PageTransition::SlideUp`](frust::PageTransition::SlideUp) navigator
/// primitive — that raw approach had no scrim/dimming of its own at all;
/// this widget supplies one that fades independently of the panel's own
/// slide (see the widget's module docs).
fn open_sheet_button(
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
) -> FlexChild<CatalogState> {
    inflexible(button("Bottom sheet", move |_: &mut CatalogState| {
        let body_nav = nav.clone();
        show_glyph_sheet(
            &nav,
            move || glyph_sheet(sheet_body(body_nav.clone())),
            move |_: &mut CatalogState, _result: PopResult| {
                demo.caption.set("Sheet: closed".to_string());
            },
        );
    }))
}

/// A button opening a dialog whose panel may grow to 640 px.
struct WideDialogButton {
    nav: NavigatorController<CatalogState>,
}

impl Component for WideDialogButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _: &mut ()) -> impl View<()> {
        let nav = self.nav.clone();
        button("Wide dialog", move |_: &mut ()| {
            let close_nav = nav.clone();
            show_glyph_dialog(
                &nav,
                move || {
                    let close_nav = close_nav.clone();
                    glyph_dialog()
                        .max_width(640.0)
                        .title("Release notes")
                        .body(
                            "This panel grows to 640 px before its text wraps, in place of the \
                             default 480. A narrower window still wins, so on a phone it keeps \
                             the usual margin.",
                        )
                        .action(button("Done", move |_: &mut CatalogState| close_nav.pop()).small())
                },
                |_: &mut CatalogState, _result: PopResult| {},
            );
        })
    }
}

/// A button opening a palette with 44 px rows, a fixed top edge, dividers
/// between sections, its own prompt, a toned caption and mark, and a title too
/// long for its row.
struct RoomyPaletteButton {
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
}

impl Component for RoomyPaletteButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _: &mut ()) -> impl View<()> {
        let demo = self.demo;
        let nav = self.nav.clone();
        button("Roomy palette", move |_: &mut ()| {
            demo.roomy_query.set(String::new());
            let select_nav = nav.clone();
            show_command_palette(
                &nav,
                move || {
                    let query = demo.roomy_query.get();
                    let needle = query.to_lowercase();
                    let mut items = vec![
                        PaletteItem::new("Restart gateway")
                            .group("Needs attention")
                            .group_tone(BadgeVariant::Warning)
                            .icon(icons::WARNING)
                            .mark_tone(BadgeVariant::Warning),
                        PaletteItem::new(
                            "Compare the staging and production configuration of every service \
                             that changed since the last release",
                        )
                        .group("Services")
                        .icon(icons::DESCRIPTION)
                        .hint("↵"),
                        PaletteItem::new("Open logs")
                            .group("Services")
                            .icon(icons::SEARCH),
                    ];
                    items.retain(|item| item.label.to_lowercase().contains(&needle));
                    let labels: Vec<String> = items.iter().map(|i| i.label.clone()).collect();
                    let select_nav = select_nav.clone();
                    command_palette(
                        items,
                        move |_: &mut CatalogState, next: String| demo.roomy_query.set(next),
                        move |_: &mut CatalogState, index: usize| {
                            if let Some(label) = labels.get(index) {
                                select_nav.pop_with_result(PopResult::of(label.clone()));
                            }
                        },
                    )
                    .query(query)
                    .placeholder("Find an action")
                    .row_height(44.0)
                    .top_offset(72.0)
                    .section_dividers(true)
                    .prompt("run")
                },
                move |_: &mut CatalogState, result: PopResult| {
                    demo.caption.set(match result.take::<String>() {
                        Some(label) => format!("Roomy palette: {label}"),
                        None => "Roomy palette: dismissed".to_string(),
                    });
                },
            );
        })
    }
}

/// The action popover's entries, row by row.
const POPOVER_ACTIONS: [[&str; 2]; 3] =
    [["Copy", "Share"], ["Rename", "Move"], ["Archive", "Export"]];

/// A button opening a popover over a scrim, holding a two-column grid of
/// actions.
struct ActionGridButton {
    demo: OverlaysDemo,
    nav: NavigatorController<CatalogState>,
}

impl Component for ActionGridButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _: &mut ()) -> impl View<()> {
        let demo = self.demo;
        let nav = self.nav.clone();
        let anchor = named_anchor("action-grid", 0);
        let button_anchor = anchor.clone();
        anchor_reporter(
            button("Actions with scrim", move |_: &mut ()| {
                let rect = button_anchor.get();
                let cell_nav = nav.clone();
                show_glyph_popover(
                    &nav,
                    move || {
                        let cell = |label: &'static str| {
                            let nav = cell_nav.clone();
                            button(label, move |_: &mut CatalogState| {
                                nav.pop_with_result(PopResult::of(label))
                            })
                            .style(ButtonStyle::Secondary)
                        };
                        let mut grid = column().gap(8.0);
                        for [left, right] in POPOVER_ACTIONS {
                            grid =
                                grid.child(row().gap(8.0).flex(1, cell(left)).flex(1, cell(right)));
                        }
                        glyph_popover(rect, grid)
                            .scrim(true)
                            .max_width(260.0)
                            .semantics_label("Actions popover")
                    },
                    move |_: &mut CatalogState, result: PopResult| {
                        demo.caption.set(match result.take::<&'static str>() {
                            Some(label) => format!("Action: {label}"),
                            None => "Action: none".to_string(),
                        });
                    },
                );
            })
            .style(ButtonStyle::Secondary),
            anchor,
        )
    }
}

/// See the page-fn contract in [`crate::pages`].
pub fn page(state: &CatalogState) -> impl View<CatalogState> {
    let demo = demo_state();
    let caption = demo.caption.get();
    let nav = state.nav.clone();
    let nav_for_popover = state.nav.clone();

    let mut children: Vec<FlexChild<CatalogState>> = vec![
        inflexible(
            text(
                "Only one floating layer at a time. The command palette is the fastest path \
                 through the app for anyone comfortable typing."
                    .to_string(),
            )
            .size(12.5),
        ),
        inflexible(SizedBox(None, Some(20.0))),
        inflexible(subhead("confirmation modal")),
        inflexible(SizedBox(None, Some(8.0))),
        open_dialog_button(demo, nav.clone()),
        inflexible(SizedBox(None, Some(8.0))),
        open_titled_dialog_button(nav.clone()),
        inflexible(SizedBox(None, Some(8.0))),
        inflexible(component(WideDialogButton { nav: nav.clone() })),
        inflexible(SizedBox(None, Some(24.0))),
        inflexible(subhead("command palette")),
        inflexible(SizedBox(None, Some(8.0))),
        open_palette_button(demo, nav.clone()),
        inflexible(SizedBox(None, Some(8.0))),
        open_grouped_palette_button(demo, nav.clone()),
        inflexible(SizedBox(None, Some(8.0))),
        inflexible(component(RoomyPaletteButton {
            demo,
            nav: nav.clone(),
        })),
        inflexible(SizedBox(None, Some(24.0))),
        inflexible(subhead("bottom sheet")),
        inflexible(SizedBox(None, Some(8.0))),
        open_sheet_button(demo, nav.clone()),
        inflexible(SizedBox(None, Some(24.0))),
        inflexible(subhead("side sheet and drawer")),
        inflexible(SizedBox(None, Some(8.0))),
        open_side_sheet_button(demo, nav.clone(), false),
        inflexible(SizedBox(None, Some(8.0))),
        open_side_sheet_button(demo, nav, true),
        inflexible(SizedBox(None, Some(24.0))),
        inflexible(subhead("docked panel")),
        inflexible(SizedBox(None, Some(8.0))),
        inflexible(docked_demo(demo)),
        inflexible(SizedBox(None, Some(24.0))),
        inflexible(subhead("docked panel, swiped in from the leading edge")),
        inflexible(SizedBox(None, Some(8.0))),
        inflexible(edge_pan_dock_demo(demo)),
        inflexible(SizedBox(None, Some(24.0))),
        inflexible(subhead("popover")),
        inflexible(SizedBox(None, Some(8.0))),
        inflexible(popover_tile(
            demo,
            nav_for_popover.clone(),
            0,
            "Details tile",
        )),
        inflexible(SizedBox(None, Some(8.0))),
        inflexible(component(ActionGridButton {
            demo,
            nav: nav_for_popover.clone(),
        })),
    ];

    if !caption.is_empty() {
        children.push(inflexible(SizedBox(None, Some(20.0))));
        children.push(inflexible(caption_view(&caption)));
    }
    let last_key = demo.last_key.get();
    if !last_key.is_empty() {
        children.push(inflexible(SizedBox(None, Some(6.0))));
        children.push(inflexible(caption_view(&format!(
            "Palette last key: {last_key}"
        ))));
    }
    // Last on the page, so scrolled to the end it sits at the window's bottom
    // edge and its popover flips above it.
    children.push(inflexible(SizedBox(None, Some(20.0))));
    children.push(inflexible(subhead(
        "popover near the bottom edge (flips up)",
    )));
    children.push(inflexible(SizedBox(None, Some(8.0))));
    children.push(inflexible(popover_tile(
        demo,
        nav_for_popover,
        1,
        "Bottom tile",
    )));

    Padding(
        EdgeInsets::all(16.0),
        FlexView::new(Axis::Vertical, children),
    )
}

#[cfg(test)]
mod tests {
    //! The edge-pan dock demo's pan is off while its panel is open, so a
    //! leading-zone drag on an open panel reaches the panel content.
    //! Every page's overlay demo opens from its own control and shows its
    //! entries.

    use std::any::Any;

    use frust::authoring::Point;
    use frust::{AnyView, any, navigator};
    use frust::{GetUntracked, Set};
    use frust_core::{
        FrameTime, InputEvent, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot,
    };
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use kurbo::Size;
    use reactive_graph::owner::Owner;

    use super::{OverlaysDemo, SHEET_CHIPS, demo_state, edge_pan_dock_demo};
    use crate::CatalogState;

    fn pointer(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(x, y),
            button: PointerButton::Primary,
        })
    }

    /// Build the demo with the panel `open` or closed, then drag from the
    /// leading zone well past touch slop; returns the owner keeping the signals alive, the demo
    /// signals and whether the pan was in flight mid-drag.
    fn drag_leading_zone(open: bool) -> (Owner, OverlaysDemo, bool) {
        let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let demo = demo_state();
        demo.edge_open.set(open);
        demo.edge_progress.set(None);
        let mut tcx = TextContext::new();
        let mut state = CatalogState::new();
        let mut root: RenderRoot<CatalogState, AnyView<CatalogState>> = RenderRoot::new();
        // erasure: keep the RenderRoot root type is AnyView, shared by every page test
        let mut logic = |_: &mut CatalogState| any(edge_pan_dock_demo(demo));
        root.rebuild(&mut logic, &mut state);
        let tcx_any: &mut dyn Any = &mut tcx;
        root.layout_with_text(Size::new(390.0, 600.0), tcx_any);

        // The pan wraps a 200px-tall box at the top of the demo column,
        // below a toggle button; drag through the middle of the box.
        let y = 100.0;
        root.event(&mut state, &pointer(PointerPhase::Down, 4.0, y));
        root.event(&mut state, &pointer(PointerPhase::Move, 40.0, y));
        root.event(&mut state, &pointer(PointerPhase::Move, 90.0, y));
        let progress_mid_drag = demo.edge_progress.get_untracked().is_some();
        root.event(&mut state, &pointer(PointerPhase::Up, 90.0, y));
        (owner, demo, progress_mid_drag)
    }

    #[test]
    fn open_panel_leading_drag_is_not_claimed() {
        let (_owner, demo, panned) = drag_leading_zone(true);
        assert!(!panned, "an open panel's edge pan must not claim the drag");
        assert!(demo.edge_open.get_untracked(), "the panel stays open");
        assert_eq!(demo.edge_progress.get_untracked(), None);
    }

    #[test]
    fn closed_panel_leading_drag_drives_progress() {
        let (_owner, _demo, panned) = drag_leading_zone(false);
        assert!(panned, "a closed panel's edge pan must claim the drag");
    }

    /// Paints nowhere: a paint pass is still what reports anchor rects and
    /// advances enter transitions.
    struct NullScene;

    impl PaintScene for NullScene {
        fn fill_rect(&mut self, _: Point, _: Size, _: peniko::Color) {}
        fn draw_text(&mut self, _: Point, _: &str) {}
    }

    /// Mount `section` under a navigator, let `before` push a page of its own,
    /// press each of `presses` in turn, then require every one of `expected`
    /// to be on screen.
    fn check_opens(
        section: usize,
        before: fn(&mut CatalogState),
        presses: &[&str],
        expected: &[&str],
    ) {
        let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let mut tcx = TextContext::new();
        let mut state = CatalogState::new();
        let nav = state.nav.clone();
        let mut root: RenderRoot<CatalogState, AnyView<CatalogState>> = RenderRoot::new();
        let mut logic = move |_: &mut CatalogState| {
            let page_nav = nav.clone();
            // erasure: keep the RenderRoot root type is AnyView, shared by every page test
            any(navigator(&nav, move || {
                let mut page_state = CatalogState::new();
                page_state.nav = page_nav.clone();
                crate::pages::current(section, &page_state)
            }))
        };
        let mut t_ms = 0;
        // Frames far enough apart that every transition lands. Returns the
        // centre of the first node whose label or value contains a needle.
        let mut settle = |root: &mut RenderRoot<CatalogState, AnyView<CatalogState>>,
                          state: &mut CatalogState| {
            for _ in 0..6 {
                t_ms += 2_000;
                root.rebuild(&mut logic, state);
                let tcx_any: &mut dyn Any = &mut tcx;
                root.layout_with_text(Size::new(900.0, 4000.0), tcx_any);
                root.paint(&mut NullScene, FrameTime::from_nanos(t_ms * 1_000_000));
            }
            let nodes = root.semantics().nodes;
            move |needle: &str| {
                nodes.iter().find_map(|(_, n)| {
                    let hit = n.label().is_some_and(|l| l.contains(needle))
                        || n.value().is_some_and(|v| v.contains(needle));
                    let b = n.bounds().filter(|_| hit)?;
                    Some(Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0))
                })
            }
        };
        let _ = settle(&mut root, &mut state);
        before(&mut state);
        let mut find = settle(&mut root, &mut state);
        for press in presses {
            let at = find(press).unwrap_or_else(|| panic!("nothing labelled {press:?}"));
            root.event(&mut state, &pointer(PointerPhase::Down, at.x, at.y));
            root.event(&mut state, &pointer(PointerPhase::Up, at.x, at.y));
            find = settle(&mut root, &mut state);
        }
        for needle in expected {
            assert!(find(needle).is_some(), "{presses:?} must show {needle:?}");
        }
    }

    #[test]
    fn overlay_option_demos_open() {
        // The navigator listens for back presses, which other tests raise.
        let _back = crate::tests::back_press_lock();
        let here = |_: &mut CatalogState| {};
        check_opens(5, here, &["Wide dialog"], &["Release notes"]);
        check_opens(
            5,
            here,
            &["Roomy palette"],
            &["Restart gateway", "Compare the staging", "Open logs"],
        );
        check_opens(
            5,
            here,
            &["Actions with scrim"],
            &["Actions popover", "Copy", "Export"],
        );
        check_opens(
            5,
            here,
            &["Actions with scrim", "Archive"],
            &["Action: Archive"],
        );
        check_opens(2, here, &["3 problems"], &["Problems popover"]);
        check_opens(
            8,
            here,
            &["Current host, edge-1", "build-box"],
            &["Current host, build-box"],
        );
        check_opens(
            8,
            crate::pages::appbar::open_overflow,
            &["View options"],
            &["Line numbers", "Minimap", "Sort by, Name"],
        );
    }

    #[test]
    fn selecting_a_chip_in_the_sheet_updates_the_selection() {
        // The navigator listens for back presses, which other tests raise.
        let _back = crate::tests::back_press_lock();
        let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let mut tcx = TextContext::new();
        let mut state = CatalogState::new();
        let nav = state.nav.clone();
        let mut root: RenderRoot<CatalogState, AnyView<CatalogState>> = RenderRoot::new();
        let mut logic = move |_: &mut CatalogState| {
            let page_nav = nav.clone();
            // erasure: keep the RenderRoot root type is AnyView, shared by every page test
            any(navigator(&nav, move || {
                let mut page_state = CatalogState::new();
                page_state.nav = page_nav.clone();
                crate::pages::current(5, &page_state)
            }))
        };
        let mut t_ms = 0;
        // Frames far enough apart that every transition lands.
        let mut settle = |root: &mut RenderRoot<CatalogState, AnyView<CatalogState>>,
                          state: &mut CatalogState| {
            for _ in 0..6 {
                t_ms += 2_000;
                root.rebuild(&mut logic, state);
                let tcx_any: &mut dyn Any = &mut tcx;
                root.layout_with_text(Size::new(900.0, 4000.0), tcx_any);
                root.paint(&mut NullScene, FrameTime::from_nanos(t_ms * 1_000_000));
            }
            root.semantics().nodes
        };
        let tap = |root: &mut RenderRoot<CatalogState, AnyView<CatalogState>>,
                   state: &mut CatalogState,
                   at: Point| {
            root.event(state, &pointer(PointerPhase::Down, at.x, at.y));
            root.event(state, &pointer(PointerPhase::Up, at.x, at.y));
        };
        macro_rules! node {
            ($nodes:expr, $label:expr) => {{
                let (_, node) = $nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some($label))
                    .unwrap_or_else(|| panic!("nothing labelled {:?}", $label));
                let b = node.bounds().expect("node bounds");
                let centre = Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0);
                (node.is_selected() == Some(true), centre)
            }};
        }

        let nodes = settle(&mut root, &mut state);
        tap(&mut root, &mut state, node!(nodes, "Bottom sheet").1);
        let nodes = settle(&mut root, &mut state);
        let before = SHEET_CHIPS.map(|label| node!(nodes, label));
        assert_eq!(before.map(|(selected, _)| selected), [true, false, false]);

        tap(&mut root, &mut state, before[2].1);
        let nodes = settle(&mut root, &mut state);
        let after = SHEET_CHIPS.map(|label| node!(nodes, label).0);
        assert_eq!(after, [false, false, true]);
    }
}
