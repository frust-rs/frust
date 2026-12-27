//! Content section — reference §06 Content + Data: `glyph_card`, the
//! stat-card grid, `glyph_list`, `section_header`s over list rows, the
//! sortable `glyph_table`, the `glyph_two_pane` settings scaffold, an
//! accordion trio, an `empty_state`, the `term_block` (staggered, with a
//! replay button), and a `tooltip` that opens on a mouse hover as well as a
//! long press. A few shape options follow the picker rows: transparent
//! rounded list rows, a stretched segmented control, and a custom card radius
//! and table frame. Pressable stat cards, a tighter card, list rows with matched
//! text and a larger section header sit beside the plain ones.
//!
//! Every demo below is purely local interactivity (which row was last
//! pressed, which accordion panel is open, the term block's replay epoch) —
//! nothing this page needs lives in [`CatalogState`], so rather than grow the
//! shared state (out of scope for this page — see `pages/mod.rs`'s page-fn
//! contract), the page hosts one nested [`frust::component`] owning its own
//! retained [`ContentDemoState`], per `docs/CODE_STANDARDS.md`'s "local state
//! lives in the retained `Component` element" rule.

use std::cell::Cell;
use std::time::Duration;

use frust::{
    ButtonStyle, Color, Component, EdgeInsets, Get, NavigatorController, Padding, PopResult,
    RwSignal, Set, SizedBox, Theme, View, WithUntracked, button, colored_box, column, component,
    icons, row, text, use_context,
};
use frust_glyph::{
    BadgeVariant, GlyphRowFill, GlyphRowSelected, StatDelta, TableSort, TableWidth, TermLine,
    accordion, badge, count_pill_n, empty_state, glyph_card, glyph_list, glyph_list_item,
    glyph_list_row, glyph_table, glyph_two_pane, menu_header, menu_item, pane_section, progress,
    section_header, segmented_control, show_glyph_menu, stat_card, status_dot, table_column,
    table_text, table_view, tag, term_block, tooltip,
};

use super::anchor::{anchor_reporter, named_anchor};
use crate::CatalogState;
use frust::authoring::{Rect, Size};

thread_local! {
    /// The last row-menu action. Lives outside [`ContentDemoState`] because the
    /// menu's result callback runs against the app's [`CatalogState`], not the
    /// nested component's state (self-healing like the other pages' caches).
    static ROW_ACTION: Cell<Option<RwSignal<String>>> = const { Cell::new(None) };
}

/// The cached row-menu action signal, recreated if its owner was disposed.
fn row_action() -> RwSignal<String> {
    ROW_ACTION.with(|cell| {
        if let Some(sig) = cell.get()
            && sig.try_with_untracked(|_| ()).is_some()
        {
            return sig;
        }
        let sig = RwSignal::new(String::new());
        cell.set(Some(sig));
        sig
    })
}

/// Section-heading accent color (mirrors the shell header's amber title in
/// `crate::header_row`).
/// Live-theme accent-text role (`primary`) (falls back to the Glyph baseline pre-context, mirroring
/// `navigation.rs`'s `accent()` — hardcoded dark-only hexes broke AA under
/// the Light toggle).
fn section_accent() -> Color {
    use_context::<Theme>()
        .unwrap_or_else(frust_glyph::baseline)
        .scheme()
        .primary
}

/// Gap between a section heading and its body, in logical px.
const HEADING_GAP: f64 = 10.0;
/// Gap between one section and the next, in logical px.
const SECTION_GAP: f64 = 28.0;
/// Gap between adjacent stat cards in the 4-up grid, in logical px.
const STAT_GAP: f64 = 10.0;

/// See the page-fn contract in [`crate::pages`]. Content has no shared signal
/// to read — it only mounts [`ContentDemo`]'s own retained local state.
pub fn page(state: &CatalogState) -> impl View<CatalogState> {
    component(ContentDemo {
        nav: state.nav.clone(),
    })
}

/// A titled section: an accent heading over `body`, with trailing space
/// before the next section.
fn section(title: &str, body: impl View<ContentDemoState>) -> impl View<ContentDemoState> {
    column()
        .child(text(title).size(15.0).color(section_accent()))
        .child(SizedBox(None, Some(HEADING_GAP)))
        .child(body)
        .child(SizedBox(None, Some(SECTION_GAP)))
}

/// [`ContentDemo`]'s retained local state (see the [module docs](self)): the
/// exclusively-open accordion panel, the last-pressed list row (echoed in a
/// caption), and a replay epoch that re-keys the term block to restart its
/// staggered reveal.
struct ContentDemoState {
    /// The single open accordion panel (0..3); pressing a header always
    /// opens *that* panel — one is open, never zero (the reference's "3
    /// items, 1 open" trio).
    open_accordion: usize,
    /// The index of the [`glyph_list`] row last pressed, if any.
    pressed_row: Option<usize>,
    /// Incremented by the Replay button; re-keying the term block on this
    /// value forces a fresh widget (and thus a fresh stagger controller) —
    /// the "re-key/rebuild to restart the stagger" semantics API.md notes.
    replay_epoch: u64,
    /// The picker row marked selected in the `glyph_list_row` demo.
    picked_device: usize,
    /// Whether the slotted accordion is open.
    slotted_open: bool,
    /// How many times the slotted accordion's trailing button was pressed.
    slot_presses: u32,
    /// The data table's sort (controlled): a column and a direction.
    table_sort: Option<(usize, TableSort)>,
    /// The data table's selected row (an index into the sorted rows).
    table_row: Option<usize>,
    /// The two-pane scaffold's selected section.
    pane: Option<usize>,
    /// How many times the section header's trailing button was pressed.
    header_presses: u32,
    /// The stretched segmented control's selected segment.
    range: usize,
    /// How many times the pressable stat card was pressed.
    stat_presses: u32,
}

/// The content page's own [`Component`] (see the [module docs](self)).
struct ContentDemo {
    /// The app navigator, so a row's menu can be pushed over the page.
    nav: NavigatorController<CatalogState>,
}

impl Component for ContentDemo {
    type State = ContentDemoState;

    fn init(&self) -> ContentDemoState {
        ContentDemoState {
            open_accordion: 1,
            pressed_row: None,
            replay_epoch: 0,
            picked_device: 0,
            slotted_open: true,
            slot_presses: 0,
            table_sort: None,
            table_row: None,
            pane: Some(0),
            header_presses: 0,
            range: 0,
            stat_presses: 0,
        }
    }

    fn build(&self, state: &mut ContentDemoState) -> impl View<ContentDemoState> {
        column()
            .child(section("Card", card_demo()))
            .child(section("Stat cards", stat_card_grid()))
            .child(section("Compact stat cards", compact_stat_cards()))
            .child(section(
                "Stat cards (detail and press)",
                column()
                    .child(
                        row()
                            .flex(
                                1,
                                stat_card("Storage", "62%")
                                    .sub("124 of 200 GB")
                                    .trailing(SizedBox(Some(48.0), None).child(progress(0.62))),
                            )
                            .child(SizedBox(Some(STAT_GAP), None))
                            .flex(
                                1,
                                stat_card("Runners", "5")
                                    .sub("2 busy")
                                    .chevron(true)
                                    .on_press(|state: &mut ContentDemoState| {
                                        state.stat_presses += 1
                                    }),
                            ),
                    )
                    .child(SizedBox(None, Some(6.0)))
                    .child(
                        text(format!(
                            "Runners card pressed {} times.",
                            state.stat_presses
                        ))
                        .size(11.0),
                    ),
            ))
            .child(section("List", list_demo(state)))
            .child(section(
                "List rows (picker)",
                picker_demo(state, self.nav.clone()),
            ))
            .child(section("List rows (transparent)", transparent_rows_demo()))
            .child(section(
                "List rows (matched text)",
                column()
                    .child(
                        text("Parts of a title that match a search for \u{201c}log\u{201d}")
                            .size(11.0),
                    )
                    .child(SizedBox(None, Some(6.0)))
                    .child(
                        glyph_list_row("log-catalog.rs")
                            .matches([0..3, 8..11])
                            .sub("src"),
                    )
                    .child(glyph_list_row("login log").matches([0..3, 6..9]).sub("var")),
            ))
            .child(section(
                "Segmented control (stretched)",
                stretched_segmented_demo(state),
            ))
            .child(section("Card radius", rounded_card_demo()))
            .child(section(
                "Card spacing",
                glyph_card()
                    .padding(14.0)
                    .slot_gap(4.0)
                    .title(text("Tighter card"))
                    .desc(text("14 px of padding and 4 px between the slots."))
                    .footer(tag("compact")),
            ))
            .child(section("Table frame", framed_table_demo()))
            .child(section("Section headers", section_header_demo(state)))
            .child(section(
                "Section header (size and colour)",
                column()
                    .child(
                        section_header("Pinned")
                            .count("1")
                            .caption_size(14.0)
                            .color(section_accent())
                            .min_height(24.0),
                    )
                    .child(glyph_list_row("Workstation").sub("Linux")),
            ))
            .child(section("Data table", table_demo(state)))
            .child(section("Two-pane settings", two_pane_demo(state)))
            .child(section("Accordion", accordion_demo(state)))
            .child(section(
                "Accordion header slots",
                slotted_accordion_demo(state),
            ))
            .child(section("Empty state", empty_state_demo()))
            .child(section("Terminal", term_demo(state)))
            .child(section("Tooltip", tooltip_demo()))
    }
}

/// A `glyph_card` with all three slots: title, description, and a footer
/// pairing a status badge with a small secondary button.
fn card_demo() -> impl View<ContentDemoState> {
    glyph_card()
        .title(text("Deploy pipeline"))
        .desc(text(
            "Builds, tests, and ships the release artifact on every push to main.",
        ))
        .footer(
            row()
                .child(badge("stable", BadgeVariant::Success).dot(true))
                .child(SizedBox(Some(8.0), None))
                .child(
                    button("Details", |_: &mut ContentDemoState| {})
                        .style(ButtonStyle::Secondary)
                        .small(),
                ),
        )
}

/// A 4-up `stat_card` grid mixing an [`StatDelta::Up`] and a
/// [`StatDelta::Down`] delta alongside two plain readouts.
fn stat_card_grid() -> impl View<ContentDemoState> {
    row()
        .flex(1, stat_card("Sessions", "1,284"))
        .child(SizedBox(Some(STAT_GAP), None))
        .flex(
            1,
            stat_card("Uptime", "99.98%").delta(StatDelta::Up, "0.4%"),
        )
        .child(SizedBox(Some(STAT_GAP), None))
        .flex(1, stat_card("Errors", "12").delta(StatDelta::Down, "3"))
        .child(SizedBox(Some(STAT_GAP), None))
        .flex(1, stat_card("Latency", "42ms"))
}

/// Compact stat cards: `value_size(18.0)` and `padding(8.0)` shrink the
/// readout and the card's inset for a dense strip.
fn compact_stat_cards() -> impl View<ContentDemoState> {
    row()
        .flex(1, stat_card("Queue", "7").value_size(18.0).padding(8.0))
        .child(SizedBox(Some(STAT_GAP), None))
        .flex(1, stat_card("Workers", "4").value_size(18.0).padding(8.0))
        .child(SizedBox(Some(STAT_GAP), None))
        .flex(
            1,
            stat_card("Retries", "2")
                .value_size(18.0)
                .padding(8.0)
                .delta(StatDelta::Down, "1"),
        )
}

/// A `glyph_list` of 4 rows (glyph box, title, sub, meta, chevron), plus a
/// caption echoing the last-pressed row index.
fn list_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    let caption = match state.pressed_row {
        Some(i) => format!("Row {i} pressed."),
        None => "Tap a row to see it announced here.".to_string(),
    };

    column()
        .child(
            glyph_list(vec![
                glyph_list_item("$", "deploy")
                    .sub("main → production")
                    .meta("2m ago")
                    .chevron(true),
                glyph_list_item("#", "rollback")
                    .sub("v0.44.0 → v0.43.2")
                    .meta("1h ago")
                    .chevron(true),
                glyph_list_item("~", "migrate")
                    .sub("schema v12")
                    .meta("3h ago")
                    .chevron(true),
                glyph_list_item("!", "alert")
                    .sub("latency spike")
                    .meta("6h ago")
                    .chevron(true),
            ])
            .on_press(|state: &mut ContentDemoState, i| state.pressed_row = Some(i)),
        )
        .child(SizedBox(None, Some(6.0)))
        .child(text(caption).size(11.0))
}

/// Picker-style `glyph_list_row`s: a colour-swatch leading view, a `tag` in the
/// trailing slot of the first row, and the selected mark on the picked row.
/// The first two rows also open a headed menu on a long press or a secondary
/// click (anchored at the row's own painted rect); a plain press still
/// selects the row. The chosen action shows in a status line.
fn picker_demo(
    state: &ContentDemoState,
    nav: NavigatorController<CatalogState>,
) -> impl View<ContentDemoState> {
    let picked = state.picked_device;
    let devices = [
        ("Pixel 5", "Android 14", Color::from_rgb8(0x3d, 0xdc, 0x84)),
        (
            "iPhone 13 mini",
            "iOS 18",
            Color::from_rgb8(0x5a, 0xa9, 0xff),
        ),
        ("Desktop", "macOS", Color::from_rgb8(0xff, 0xb6, 0x27)),
    ];
    let action_sig = row_action();
    let mut list = column();
    for (i, (title, sub, swatch)) in devices.into_iter().enumerate() {
        let mut item = glyph_list_row::<ContentDemoState>(title)
            .sub(sub)
            .leading(colored_box().fill(swatch).radius(4.0).size(20.0, 20.0))
            .selected(picked == i)
            .on_press(move |state: &mut ContentDemoState| state.picked_device = i);
        if i == 0 {
            item = item.trailing(tag::<ContentDemoState>("default"));
        }
        let anchor = named_anchor("picker-row", i);
        if i < 2 {
            let open_menu = {
                let nav = nav.clone();
                move |anchor: Rect| {
                    let header = title.to_string();
                    show_glyph_menu(
                        &nav,
                        anchor,
                        move || {
                            vec![
                                menu_header(header.clone()),
                                menu_item("Set as default"),
                                menu_item("Forget device"),
                            ]
                        },
                        move |_: &mut CatalogState, result: PopResult| {
                            action_sig.set(match result.take::<usize>() {
                                Some(1) => format!("{title}: Set as default"),
                                Some(2) => format!("{title}: Forget device"),
                                _ => format!("{title}: menu dismissed"),
                            });
                        },
                    );
                }
            };
            let secondary_open = open_menu.clone();
            let long_anchor = anchor.clone();
            let click_anchor = anchor.clone();
            item = item
                .on_long_press(move |_: &mut ContentDemoState| open_menu(long_anchor.get()))
                .on_secondary_tap(move |_: &mut ContentDemoState, details| {
                    // `local_position` is row-local: offset it by the row's
                    // painted origin to get a window-space point.
                    let at = click_anchor.get().origin() + details.local_position.to_vec2();
                    secondary_open(Rect::from_origin_size(at, Size::ZERO));
                });
        }
        list = list.child(anchor_reporter(item, anchor));
    }
    let action = action_sig.get();
    list.child(SizedBox(None, Some(6.0))).child(
        text(if action.is_empty() {
            "long-press or right-click the first two rows for a menu".to_string()
        } else {
            format!("last row action: {action}")
        })
        .size(11.0),
    )
}

/// Transparent rounded `glyph_list_row`s: no background of their own, one
/// selected with the filled style and one with the tinted style.
fn transparent_rows_demo() -> impl View<ContentDemoState> {
    let row_of = |title: &str| {
        glyph_list_row::<ContentDemoState>(title)
            .fill(GlyphRowFill::None)
            .corner_radius(10.0)
    };
    column()
        .child(
            row_of("Production")
                .selected(true)
                .selected_style(GlyphRowSelected::Filled),
        )
        .child(
            row_of("Staging")
                .selected(true)
                .selected_style(GlyphRowSelected::Tinted),
        )
        .child(row_of("Preview"))
}

/// A `segmented_control` that fills the page width at an explicit height.
fn stretched_segmented_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    segmented_control(
        vec!["Hour".to_string(), "Day".to_string(), "Week".to_string()],
        state.range,
        |state: &mut ContentDemoState, i| state.range = i,
    )
    .height(40.0)
    .stretch(true)
}

/// A `glyph_card` with its own corner radius in place of the theme's.
fn rounded_card_demo() -> impl View<ContentDemoState> {
    glyph_card::<ContentDemoState>()
        .radius(20.0)
        .title(text("Rounded card"))
        .desc(text("This card sets a 20 px corner radius."))
}

/// A small `glyph_table` with an outer border and rounded corners that clip
/// the header.
fn framed_table_demo() -> impl View<ContentDemoState> {
    SizedBox(None, Some(120.0)).child(
        glyph_table::<ContentDemoState>(
            vec![
                table_column("Key").width(TableWidth::Flex(1.0)),
                table_column("Value").width(TableWidth::Flex(1.0)),
            ],
            3,
            |row, column| {
                let cells = [("branch", "main"), ("target", "release"), ("jobs", "6")];
                let (key, value) = cells[row];
                table_text(if column == 0 { key } else { value })
            },
        )
        .border(true)
        .corner_radius(12.0),
    )
}

/// `section_header`s heading two groups of list rows: one with a count and a
/// trailing button, one with a leading dot, a divider and mixed case.
fn section_header_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    column()
        .child(
            section_header::<ContentDemoState>("Devices")
                .count("3")
                .trailing(
                    button("Add", |state: &mut ContentDemoState| {
                        state.header_presses += 1
                    })
                    .style(ButtonStyle::Ghost)
                    .small(),
                ),
        )
        .child(
            glyph_list_row::<ContentDemoState>("Pixel 5")
                .leading(status_dot(BadgeVariant::Success))
                .trailing(count_pill_n(2)),
        )
        .child(
            glyph_list_row::<ContentDemoState>("iPhone 13 mini")
                .leading(status_dot(BadgeVariant::Warning))
                .trailing(count_pill_n(14).max(9)),
        )
        .child(
            section_header::<ContentDemoState>("Recently removed")
                .uppercase(false)
                .leading(status_dot(BadgeVariant::Neutral).size(6.0))
                .divider(true),
        )
        .child(glyph_list_row::<ContentDemoState>("Desktop").sub("macOS"))
        .child(SizedBox(None, Some(6.0)))
        .child(
            text(format!(
                "Add pressed {} times; the header itself takes no press.",
                state.header_presses
            ))
            .size(11.0),
        )
}

/// One row of the data-table demo: `(service, region, p95 ms, requests, state)`.
const SERVICES: [(&str, &str, u32, u32, BadgeVariant); 6] = [
    ("gateway", "eu-west", 42, 18_204, BadgeVariant::Success),
    ("auth", "eu-west", 18, 9_311, BadgeVariant::Success),
    ("search", "us-east", 131, 4_120, BadgeVariant::Warning),
    ("billing", "us-east", 77, 860, BadgeVariant::Success),
    ("media", "ap-south", 410, 2_975, BadgeVariant::Error),
    ("cron", "eu-west", 5, 48, BadgeVariant::Neutral),
];

/// The data table's row order under `sort`: indices into [`SERVICES`].
fn sorted_services(sort: Option<(usize, TableSort)>) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..SERVICES.len()).collect();
    if let Some((column, direction)) = sort {
        rows.sort_by(|&a, &b| {
            let (a, b) = (SERVICES[a], SERVICES[b]);
            let order = match column {
                2 => a.2.cmp(&b.2),
                3 => a.3.cmp(&b.3),
                _ => a.0.cmp(b.0),
            };
            match direction {
                TableSort::Ascending => order,
                TableSort::Descending => order.reverse(),
            }
        });
    }
    rows
}

/// A `glyph_table`: sortable service, latency and request columns, a muted
/// region column and a status-dot column, with controlled sort and selection.
fn table_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    let rows = sorted_services(state.table_sort);
    let keys = rows.clone();
    let selected = state
        .table_row
        .and_then(|row| rows.get(row))
        .map(|&i| SERVICES[i].0);
    let caption = match selected {
        Some(name) => format!("Selected {name}. Press a header to sort."),
        None => "Press a row to select it, a header to sort.".to_string(),
    };
    column()
        .child(
            SizedBox(None, Some(220.0)).child(
                glyph_table(
                    vec![
                        table_column("Service")
                            .width(TableWidth::Min(90.0))
                            .sortable(true),
                        table_column("Region").width(TableWidth::Flex(1.0)),
                        table_column("p95 ms")
                            .width(TableWidth::Fixed(64.0))
                            .numeric()
                            .sortable(true),
                        table_column("Requests")
                            .width(TableWidth::Fixed(84.0))
                            .numeric()
                            .sortable(true),
                        table_column("").width(TableWidth::Fixed(28.0)),
                    ],
                    rows.len(),
                    move |row, column| {
                        let (name, region, p95, requests, state) = SERVICES[rows[row]];
                        match column {
                            0 => table_text(name),
                            1 => table_text(region).muted(true),
                            2 => table_text(p95.to_string()),
                            3 => table_text(requests.to_string()),
                            _ => table_view(status_dot(state).label(format!("{name} health"))),
                        }
                    },
                )
                .sort(state.table_sort)
                .on_sort(|state: &mut ContentDemoState, column, direction| {
                    state.table_sort = Some((column, direction));
                    state.table_row = None;
                })
                .selected(state.table_row)
                .on_select(|state: &mut ContentDemoState, row| state.table_row = Some(row))
                .row_key(move |row| keys[row] as u64)
                .striped(true),
            ),
        )
        .child(SizedBox(None, Some(6.0)))
        .child(text(caption).size(11.0))
}

/// `glyph_two_pane`: a sections list beside the selected section's detail on
/// a wide window, one pane at a time (with a back row) below 640 px.
fn two_pane_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    let sections = vec![
        pane_section("Appearance")
            .group("General")
            .icon(icons::PALETTE)
            .detail("Dark"),
        pane_section("Notifications")
            .group("General")
            .icon(icons::NOTIFICATIONS)
            .badge("2"),
        pane_section("Keys")
            .group("Security")
            .icon(icons::LOCK)
            .detail("3 keys"),
        pane_section("Sessions")
            .group("Security")
            .glyph("$")
            .detail("1 active"),
    ];
    let titles = ["Appearance", "Notifications", "Keys", "Sessions"];
    let detail_text = match state.pane.and_then(|i| titles.get(i)) {
        Some(title) => format!("{title} settings live here."),
        None => String::new(),
    };
    SizedBox(None, Some(260.0)).child(
        glyph_two_pane(
            sections,
            Padding(EdgeInsets::all(16.0), text(detail_text).size(13.0)),
        )
        .selected(state.pane)
        .on_select(|state: &mut ContentDemoState, i| state.pane = Some(i))
        .on_back(|state: &mut ContentDemoState| state.pane = None)
        .list_width(200.0)
        .empty_detail(Padding(
            EdgeInsets::all(16.0),
            text("Pick a section.").size(13.0),
        )),
    )
}

/// An accordion whose header carries a leading box, a count and a trailing
/// button. The button sits outside the toggle area: pressing it bumps the
/// counter and never opens or closes the group.
fn slotted_accordion_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    column()
        .child(
            accordion(
                "Build queue",
                text("Three builds are waiting for a free runner."),
            )
            .open(state.slotted_open)
            .on_toggle(|state: &mut ContentDemoState| state.slotted_open = !state.slotted_open)
            .leading(
                colored_box()
                    .fill(Color::from_rgb8(0xff, 0xb6, 0x27))
                    .radius(3.0)
                    .size(14.0, 14.0),
            )
            .count("3")
            .trailing(
                button("Bump", |state: &mut ContentDemoState| {
                    state.slot_presses += 1
                })
                .style(ButtonStyle::Secondary)
                .small(),
            ),
        )
        .child(SizedBox(None, Some(6.0)))
        .child(
            text(format!(
                "Bump pressed {} times; the trailing button never toggles the group.",
                state.slot_presses
            ))
            .size(11.0),
        )
}

/// An accordion trio, one panel open at a time — the built-in height
/// animation plays on every toggle.
fn accordion_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    let open = state.open_accordion;
    column()
        .child(accordion_item(
            0,
            open,
            "What is Glyph?",
            "A terminal-native design language: monospace type, amber accent, minimal chrome.",
        ))
        .child(SizedBox(None, Some(8.0)))
        .child(accordion_item(
            1,
            open,
            "Reduced motion",
            "Every transition collapses to a 120ms linear crossfade when the OS \
             accessibility flag is on.",
        ))
        .child(SizedBox(None, Some(8.0)))
        .child(accordion_item(
            2,
            open,
            "Data table",
            "glyph_table has a fixed header over a virtualized body, with \
             controlled sort and selection (see the Data table section above).",
        ))
}

/// One accordion panel at `index`, open iff `index == open`. Pressing its
/// header always opens *that* panel (an exclusive group never collapses to
/// zero open).
fn accordion_item(
    index: usize,
    open: usize,
    title: &str,
    body: &str,
) -> impl View<ContentDemoState> {
    accordion(title, text(body)).open(open == index).on_toggle(
        move |state: &mut ContentDemoState| {
            state.open_accordion = index;
        },
    )
}

/// An `empty_state` panel with a glyph, title/description, and a CTA button.
fn empty_state_demo() -> impl View<ContentDemoState> {
    empty_state(
        "No deployments yet",
        "Trigger your first deploy to see activity here.",
    )
    .glyph("▪")
    .action(button("Deploy now", |_: &mut ContentDemoState| {}).style(ButtonStyle::Primary))
}

/// A staggered `term_block` plus a Replay button. Per API.md's semantics, a
/// staggered reveal restarts only on a fresh widget build — so the block is
/// wrapped in a single [`keyed`] flex child, re-keyed by
/// [`ContentDemoState::replay_epoch`] on every press (a full teardown +
/// rebuild, never a content-diff `rebuild`).
fn term_demo(state: &ContentDemoState) -> impl View<ContentDemoState> {
    let lines = vec![
        TermLine::prompt("frust build apk --release"),
        TermLine::output("Compiling glyph-catalog v0.1.0"),
        TermLine::output("Finished release [optimized] target(s) in 38.2s"),
        TermLine::comment("# staggered per-line reveal — replays below"),
    ];

    column()
        .child(column().keyed(state.replay_epoch, term_block(lines).staggered(true)))
        .child(SizedBox(None, Some(8.0)))
        .child(
            button("Replay", |state: &mut ContentDemoState| {
                state.replay_epoch += 1;
            })
            .small(),
        )
}

/// A `tooltip` wrapping a small button target — a mouse resting on it for
/// 300 ms opens it as well as a long press — plus a caption on its
/// brightness-invariant ink (unlike every other themed color on this page,
/// `GlyphInk` never swaps between light and dark).
fn tooltip_demo() -> impl View<ContentDemoState> {
    column()
        .child(
            tooltip(
                button("Hover or hold me", |_: &mut ContentDemoState| {})
                    .style(ButtonStyle::Secondary)
                    .small(),
                "Hover or long-press to peek",
            )
            .hover(true)
            .hover_delay(Duration::from_millis(300)),
        )
        .child(SizedBox(None, Some(6.0)))
        .child(
            text(
                "Tooltip ink stays fixed (GlyphInk) — it never swaps with the page's \
             light/dark brightness, unlike every other color on this page.",
            )
            .size(11.0),
        )
}
