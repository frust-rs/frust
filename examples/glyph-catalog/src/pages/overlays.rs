//! Overlays section (reference §07): "Only one floating layer at a
//! time" — a confirmation dialog, the signature amber-ring command palette
//! (with a live substring filter), a grouped keyboard-first palette (icons,
//! glyphs, detail text, emphasised matches, key caps, a disabled row, a
//! controlled highlight, a preview pane, a footer and an empty state), the
//! Glyph modal bottom sheet (`frust_glyph::sheet`) holding the reference
//! build's own pane-picker demo, the modal side sheet on either edge
//! (`frust_glyph::side_sheet`), and an inline docked panel
//! (`frust_glyph::docked_panel`) that pushes or overlays its row.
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

use std::cell::Cell;

use frust::{
    Axis, ButtonStyle, Color, CrossAxisAlignment, EdgeInsets, FlexChild, FlexView, Get,
    GetUntracked, NavigatorController, Padding, PopResult, RwSignal, Set, SizedBox, Theme, View,
    button, column, icons, inflexible, row, text, use_context,
};
use frust_glyph::{
    GlyphDockMode, GlyphDockSide, GlyphKbdSize, GlyphSheetSide, PaletteItem, command_palette,
    glyph_dialog, glyph_docked, glyph_kbd, glyph_sheet, glyph_side_sheet, section_header,
    show_command_palette, show_glyph_dialog, show_glyph_sheet, show_glyph_side_sheet,
};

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
    /// Whether the inline docked panel is open.
    dock_open: RwSignal<bool>,
    /// Whether the docked panel overlays its row (else it pushes it).
    dock_overlay: RwSignal<bool>,
    /// Whether the docked panel sits on the leading edge (else trailing).
    dock_leading: RwSignal<bool>,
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
            dock_open: RwSignal::new(true),
            dock_overlay: RwSignal::new(false),
            dock_leading: RwSignal::new(false),
        };
        cell.set(Some(demo));
        demo
    })
}

/// The full, unfiltered command set (reference §07's `cmdk-item` rows plus a
/// few catalog-specific entries), each with a kbd-style trailing hint.
fn all_palette_items() -> Vec<PaletteItem> {
    vec![
        PaletteItem::new("Create new session").hint("↵"),
        PaletteItem::new("New session from layout…").hint("⇧↵"),
        PaletteItem::new("Rename current session").hint("⌘R"),
        PaletteItem::new("Toggle brightness").hint("⌘B"),
        PaletteItem::new("Toggle reduced motion").hint("⌘M"),
        PaletteItem::new("Jump to Foundations").hint("⌘1"),
        PaletteItem::new("Jump to Feedback").hint("⌘4"),
        PaletteItem::new("Open bottom sheet demo").hint("⌘K"),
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
/// filtered [`all_palette_items`], streaming `on_query` into
/// [`OverlaysDemo::query`] (a write the palette's own re-invoked `build`
/// closure reads back, re-filtering live) and popping with the selected
/// index on `on_select` (the same immediate-pop-bypasses-exit-animation
/// pattern the dialog's actions use).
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
                    move |_: &mut CatalogState, index: usize| {
                        select_nav.pop_with_result(PopResult::of(index));
                    },
                )
                .query(query)
                .placeholder("Type a command or search…")
            },
            move |_: &mut CatalogState, result: PopResult| {
                let caption = match result.take::<usize>() {
                    Some(index) => {
                        let query = demo.query.get_untracked();
                        match filter_items(&query).get(index) {
                            Some(item) => format!("Palette: {}", item.label),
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

/// The sheet's content: a heading, the four pane-picker rows, and a Close
/// button that pops the navigator — in addition to the sheet's own scrim
/// tap/handle drag/Escape/back dismiss vectors.
fn sheet_body(nav: NavigatorController<CatalogState>) -> impl View<CatalogState> {
    let mut children: Vec<FlexChild<CatalogState>> = vec![
        inflexible(text("Pane picker".to_string()).size(13.5)),
        inflexible(SizedBox(None, Some(12.0))),
    ];
    children.extend(SHEET_ROWS.iter().map(|(g, label)| sheet_row(g, label)));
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

/// See the page-fn contract in [`crate::pages`].
pub fn page(state: &CatalogState) -> impl View<CatalogState> {
    let demo = demo_state();
    let caption = demo.caption.get();
    let nav = state.nav.clone();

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
        inflexible(SizedBox(None, Some(24.0))),
        inflexible(subhead("command palette")),
        inflexible(SizedBox(None, Some(8.0))),
        open_palette_button(demo, nav.clone()),
        inflexible(SizedBox(None, Some(8.0))),
        open_grouped_palette_button(demo, nav.clone()),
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
    ];

    if !caption.is_empty() {
        children.push(inflexible(SizedBox(None, Some(20.0))));
        children.push(inflexible(caption_view(&caption)));
    }

    Padding(
        EdgeInsets::all(16.0),
        FlexView::new(Axis::Vertical, children),
    )
}
