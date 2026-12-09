//! Workbench section: the workbench components composed into one small
//! tablet-style shell, offline and self-contained.
//!
//! Leading edge to trailing edge: a [`glyph_rail`] (an avatar with a status
//! dot and a corner badge on top, a hover tooltip on the settings mark at the
//! bottom); a toolbar holding a [`glyph_search_field`] with a key-cap hint
//! ([`glyph_kbd_for`]) and the inspector toggle; a sidebar of
//! [`section_header`]s over list rows carrying [`status_dot`]s and
//! [`count_pill`]s; a stage of [`tab_chips`] over a sortable [`glyph_table`]
//! and a font-size [`glyph_stepper`]; a [`glyph_docked`] inspector; and a
//! [`glyph_status_bar`] along the bottom.
//!
//! - Typing in the search field, Enter in it, or Mod+K opens the
//!   [`command_palette`] (grouped rows, key caps, a disabled row, a preview
//!   pane, a footer and an empty state). The palette takes the keyboard when
//!   it appears, so the keys after the opening one land in its own query
//!   field. Text that still reaches the search field while the palette is
//!   open is appended to [`WorkbenchState::palette_query`] (and the highlight
//!   recomputed), never discarded. The highlight is controlled through
//!   [`WorkbenchState::highlight`]; picking a row runs it. Every key cap on
//!   the page, the palette rows' included, is built from the same [`Chord`]
//!   values the page binds with `shortcuts`.
//! - **Run build** (or Mod+B) raises a sticky typed toast with two actions
//!   through the shell's [`toast_host_with`](frust_glyph::toast_host_with)
//!   overlay ([`CatalogState::raise_toast`]).
//! - The inspector pushes the content aside on a wide window. A row too
//!   narrow to keep [`MIN_CONTENT_WIDTH`] beside it (a phone) shows it as an
//!   overlay behind a scrim; `on_request_close` is set, so the scrim and
//!   Escape close it.
//!
//! The page lays out inside the bounded body the shell hands it
//! ([`super::owns_its_bounds`]): the rail and the status bar stay put, the
//! sidebar scrolls and the table scrolls its own rows. All state lives on
//! [`CatalogState::workbench`]; signals are written only from event handlers.

use frust::{
    ButtonStyle, Chord, Color, CrossAxisAlignment, EdgeInsets, Get, GetUntracked, IconSource,
    Padding, PopResult, RwSignal, Set, ShortcutScope, SizedBox, Theme, View, button, column, icons,
    row, scroll_view, shortcuts, text, use_context,
};
use frust_glyph::{
    BadgeVariant, GlyphDockMode, GlyphKbdSize, PaletteItem, TableSort, TableWidth, ToastVariant,
    avatar, command_palette, count_pill, count_pill_n, glyph_docked, glyph_kbd, glyph_kbd_chord,
    glyph_kbd_for, glyph_list_row, glyph_rail, glyph_search_field, glyph_status_bar, glyph_stepper,
    glyph_table, rail_item, section_header, show_command_palette, status_dot, status_segment,
    status_view, tab_chip, tab_chips, table_column, table_text, table_view, tooltip,
};

use crate::{CatalogState, TypedToast};

/// The inspector's width when open, in logical px.
pub const PANEL_WIDTH: f64 = 260.0;

/// The narrowest the content may get beside the pushed inspector; a row
/// narrower than this plus [`PANEL_WIDTH`] shows the inspector as an overlay.
pub const MIN_CONTENT_WIDTH: f64 = 440.0;

/// The rail's destinations, in order: `(label, icon, badge)`. The last one is
/// disabled.
const RAIL: [(&str, IconSource, &str); 4] = [
    ("Sessions", icons::HOME, "3"),
    ("Builds", icons::REFRESH, ""),
    ("Logs", icons::DESCRIPTION, ""),
    ("Archive", icons::ARCHIVE, ""),
];

/// The sidebar's sessions: `(name, detail, state, unread)`.
const SESSIONS: [(&str, &str, BadgeVariant, u32); 3] = [
    ("api-gateway", "main · 3 panes", BadgeVariant::Success, 3),
    (
        "web-client",
        "feature/nav · 2 panes",
        BadgeVariant::Warning,
        12,
    ),
    ("db-migrate", "detached", BadgeVariant::Error, 1),
];

/// The sidebar's recent builds: `(name, detail, state, note)`.
const BUILDS: [(&str, &str, BadgeVariant, &str); 2] = [
    ("release", "3m 12s", BadgeVariant::Success, "new"),
    ("nightly", "queued", BadgeVariant::Neutral, "2"),
];

/// The tabs the stage opens with.
const START_TABS: [&str; 4] = ["shell", "logs", "build", "notes"];

/// One process row of the stage's table.
struct Process {
    name: &'static str,
    pid: u32,
    cpu: f64,
    mem_mb: u32,
    state: BadgeVariant,
}

/// The table's rows, unsorted.
const PROCESSES: [Process; 6] = [
    Process {
        name: "cargo",
        pid: 4121,
        cpu: 82.5,
        mem_mb: 1210,
        state: BadgeVariant::Success,
    },
    Process {
        name: "rust-analyzer",
        pid: 3318,
        cpu: 41.0,
        mem_mb: 2048,
        state: BadgeVariant::Success,
    },
    Process {
        name: "frustd",
        pid: 2210,
        cpu: 12.3,
        mem_mb: 310,
        state: BadgeVariant::Warning,
    },
    Process {
        name: "sccache",
        pid: 1907,
        cpu: 3.1,
        mem_mb: 120,
        state: BadgeVariant::Success,
    },
    Process {
        name: "node",
        pid: 5531,
        cpu: 0.4,
        mem_mb: 96,
        state: BadgeVariant::Error,
    },
    Process {
        name: "zsh",
        pid: 812,
        cpu: 0.0,
        mem_mb: 8,
        state: BadgeVariant::Neutral,
    },
];

/// The table's sortable columns, by index: 0 name, 1 CPU, 2 memory.
const COLUMN_NAME: usize = 0;
const COLUMN_CPU: usize = 1;
const COLUMN_MEM: usize = 2;

/// The Workbench page's state, created once with [`CatalogState`]. Every
/// field is a `Copy` signal handle, so the struct is `Copy` too.
#[derive(Clone, Copy)]
pub struct WorkbenchState {
    /// The selected rail destination (an index into the rail).
    pub rail: RwSignal<usize>,
    /// The selected sidebar session (an index into the sessions).
    pub session: RwSignal<usize>,
    /// The open tabs' names, in order.
    pub tabs: RwSignal<Vec<String>>,
    /// The selected tab, `None` once every tab is closed.
    pub tab: RwSignal<Option<usize>>,
    /// How many scratch tabs the "+" action has opened (names stay unique).
    pub scratch: RwSignal<u32>,
    /// Whether the inspector is open.
    pub panel_open: RwSignal<bool>,
    /// The search field's text.
    pub search: RwSignal<String>,
    /// The palette's query.
    pub palette_query: RwSignal<String>,
    /// Whether the palette is pushed (guards a second push).
    pub palette_open: RwSignal<bool>,
    /// The palette's highlighted row (an index into the filtered items).
    pub highlight: RwSignal<usize>,
    /// What the last palette pick did, shown on the stage.
    pub picked: RwSignal<String>,
    /// The table's sort: a column and a direction.
    pub sort: RwSignal<Option<(usize, TableSort)>>,
    /// The selected table row (an index into the sorted rows).
    pub row: RwSignal<Option<usize>>,
    /// The editor font size the stepper sets, in points.
    pub font_size: RwSignal<f64>,
    /// How many builds have run (names the next build toast).
    pub builds: RwSignal<u32>,
}

impl WorkbenchState {
    /// The page's opening state: Sessions, the first session and tab, the
    /// inspector closed, the table unsorted, a 13 pt font.
    pub fn new() -> Self {
        Self {
            rail: RwSignal::new(0),
            session: RwSignal::new(0),
            tabs: RwSignal::new(START_TABS.iter().map(|t| t.to_string()).collect()),
            tab: RwSignal::new(Some(0)),
            scratch: RwSignal::new(0),
            panel_open: RwSignal::new(false),
            search: RwSignal::new(String::new()),
            palette_query: RwSignal::new(String::new()),
            palette_open: RwSignal::new(false),
            highlight: RwSignal::new(0),
            picked: RwSignal::new(String::new()),
            sort: RwSignal::new(None),
            row: RwSignal::new(None),
            font_size: RwSignal::new(13.0),
            builds: RwSignal::new(0),
        }
    }
}

impl Default for WorkbenchState {
    fn default() -> Self {
        Self::new()
    }
}

// ---- Theme reads -----------------------------------------------------------

/// The live theme, falling back to the Glyph baseline before a context exists.
fn theme() -> Theme {
    use_context::<Theme>().unwrap_or_else(frust_glyph::baseline)
}

/// Muted caption ink (`on_surface_variant`).
fn muted() -> Color {
    theme().scheme().on_surface_variant
}

/// Accent ink (`primary`).
fn accent() -> Color {
    theme().scheme().primary
}

// ---- Commands ----------------------------------------------------------------

/// The palette's chord, Mod+K (Cmd on Apple platforms, Ctrl elsewhere).
fn palette_chord() -> Chord {
    Chord::parse("Mod+K").expect("Mod+K is a valid chord")
}

/// The inspector chord, Mod+I.
fn inspector_chord() -> Chord {
    Chord::parse("Mod+I").expect("Mod+I is a valid chord")
}

/// The build chord, Mod+B.
fn build_chord() -> Chord {
    Chord::parse("Mod+B").expect("Mod+B is a valid chord")
}

/// The close-tab chord, Mod+W.
fn close_tab_chord() -> Chord {
    Chord::parse("Mod+W").expect("Mod+W is a valid chord")
}

/// Flip the inspector.
fn toggle_inspector(state: &mut CatalogState) {
    let open = state.workbench.panel_open;
    open.set(!open.get_untracked());
}

/// Raise the sticky build toast: a title, a message, an outlined and a filled
/// action. An action press lands in [`CatalogState::toast_note`].
fn run_build(state: &mut CatalogState) {
    let builds = state.workbench.builds;
    let n = builds.get_untracked() + 1;
    builds.set(n);
    state.raise_toast(TypedToast {
        id: format!("build-{n}"),
        title: Some(format!("Build #{n} finished")),
        message: "release · 3m 12s · all checks passed".to_string(),
        variant: ToastVariant::Success,
        sticky: true,
        actions: vec!["View logs".to_string()],
        primary: Some("Deploy".to_string()),
    });
}

/// Close tab `index`, keeping the selection on a neighbour.
fn close_tab(state: &mut CatalogState, index: usize) {
    let wb = state.workbench;
    let mut tabs = wb.tabs.get_untracked();
    if index >= tabs.len() {
        return;
    }
    tabs.remove(index);
    let selected = match wb.tab.get_untracked() {
        _ if tabs.is_empty() => None,
        Some(s) if s > index => Some(s - 1),
        Some(s) => Some(s.min(tabs.len() - 1)),
        None => None,
    };
    wb.tabs.set(tabs);
    wb.tab.set(selected);
}

/// Close the selected tab, if any.
fn close_selected_tab(state: &mut CatalogState) {
    if let Some(i) = state.workbench.tab.get_untracked() {
        close_tab(state, i);
    }
}

/// Open (or select) the tab called `name`.
fn open_tab(state: &mut CatalogState, name: String) {
    let wb = state.workbench;
    let mut tabs = wb.tabs.get_untracked();
    let index = match tabs.iter().position(|t| *t == name) {
        Some(i) => i,
        None => {
            tabs.push(name);
            tabs.len() - 1
        }
    };
    wb.tabs.set(tabs);
    wb.tab.set(Some(index));
}

/// Open a fresh scratch tab (the tab strip's "+" action).
fn open_scratch_tab(state: &mut CatalogState) {
    let scratch = state.workbench.scratch;
    let n = scratch.get_untracked() + 1;
    scratch.set(n);
    open_tab(state, format!("scratch {n}"));
}

// ---- The palette -------------------------------------------------------------

/// Every palette row, grouped: Sessions, then Commands, then Files. Each
/// group's rows are contiguous, so display order equals item order.
fn palette_entries() -> Vec<PaletteItem> {
    let mut items: Vec<PaletteItem> = SESSIONS
        .iter()
        .map(|(name, detail, _, _)| {
            PaletteItem::new(*name)
                .group("Sessions")
                .glyph("$")
                .detail(*detail)
        })
        .collect();
    items.extend([
        PaletteItem::new("Toggle inspector")
            .group("Commands")
            .icon(icons::PANE_MARK)
            .hint_keys(vec![inspector_chord().display()]),
        PaletteItem::new("Run build")
            .group("Commands")
            .icon(icons::REFRESH)
            .hint_keys(vec![build_chord().display()]),
        PaletteItem::new("Close tab")
            .group("Commands")
            .icon(icons::CLOSE)
            .hint_keys(vec![close_tab_chord().display()]),
        PaletteItem::new("Archive session")
            .group("Commands")
            .icon(icons::ARCHIVE)
            .detail("read-only")
            .enabled(false),
        PaletteItem::new("src/lib.rs")
            .group("Files")
            .glyph("#")
            .detail("glyph-catalog"),
        PaletteItem::new("README.md")
            .group("Files")
            .glyph("#")
            .detail("glyph-catalog"),
    ]);
    items
}

/// The rows matching `query` (a case-insensitive substring of the label),
/// each with its match emphasised. An empty query keeps every row.
pub fn palette_items(query: &str) -> Vec<PaletteItem> {
    let needle = query.to_ascii_lowercase();
    palette_entries()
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

/// Run the palette row labelled `label`.
fn run_pick(state: &mut CatalogState, label: &str) {
    match label {
        "Toggle inspector" => toggle_inspector(state),
        "Run build" => run_build(state),
        "Close tab" => close_selected_tab(state),
        _ => {
            if let Some(i) = SESSIONS.iter().position(|(name, ..)| *name == label) {
                state.workbench.session.set(i);
                state.workbench.rail.set(0);
            } else {
                open_tab(state, label.to_string());
            }
        }
    }
    state
        .workbench
        .picked
        .set(format!("Ran \u{201c}{label}\u{201d}"));
}

/// The palette's footer: the keys it answers to.
fn palette_footer() -> impl View<CatalogState> {
    let hint = |s: &str| text(s.to_string()).size(11.0).color(muted());
    row()
        .child(glyph_kbd_chord(vec!["↑".to_string(), "↓".to_string()]).size(GlyphKbdSize::Small))
        .child(SizedBox(Some(6.0), None))
        .child(hint("move"))
        .child(SizedBox(Some(14.0), None))
        .child(glyph_kbd("↵").size(GlyphKbdSize::Small))
        .child(SizedBox(Some(6.0), None))
        .child(hint("open"))
        .child(SizedBox(Some(14.0), None))
        .child(glyph_kbd("esc").size(GlyphKbdSize::Small))
        .child(SizedBox(Some(6.0), None))
        .child(hint("close"))
        .cross_axis(CrossAxisAlignment::Center)
}

/// The preview pane for the highlighted row.
fn palette_preview(item: Option<&PaletteItem>) -> impl View<CatalogState> {
    let (title, group, detail) = match item {
        Some(item) => (
            item.label.clone(),
            item.group.clone().unwrap_or_default(),
            item.detail.clone().unwrap_or_default(),
        ),
        None => (String::new(), String::new(), String::new()),
    };
    Padding(
        EdgeInsets::all(12.0),
        column()
            .child(text(group).size(11.0).color(muted()))
            .child(SizedBox(None, Some(4.0)))
            .child(text(title).size(14.0).color(accent()))
            .child(SizedBox(None, Some(6.0)))
            .child(text(detail).size(12.0)),
    )
}

/// Text that reached the search field while the palette is open: append it to
/// the palette's query and recompute the highlight, so it is never dropped.
fn append_to_palette_query(state: &mut CatalogState, text: &str) {
    let wb = state.workbench;
    let mut query = wb.palette_query.get_untracked();
    query.push_str(text);
    wb.highlight.set(first_enabled(&palette_items(&query)));
    wb.palette_query.set(query);
}

/// Push the palette seeded with `query`, unless it is already open. Its rows
/// filter live on the query; a pick pops with the row's label, which
/// [`run_pick`] runs.
pub fn open_palette(state: &mut CatalogState, query: String) {
    let wb = state.workbench;
    if wb.palette_open.get_untracked() {
        return;
    }
    wb.palette_open.set(true);
    wb.highlight.set(first_enabled(&palette_items(&query)));
    wb.palette_query.set(query);
    let nav = state.nav.clone();
    let select_nav = nav.clone();
    show_command_palette(
        &nav,
        move || {
            let query = wb.palette_query.get();
            let items = palette_items(&query);
            let highlight = wb.highlight.get().min(items.len().saturating_sub(1));
            let preview = palette_preview(items.get(highlight));
            let picked: Vec<String> = items.iter().map(|i| i.label.clone()).collect();
            let select_nav = select_nav.clone();
            command_palette(
                items,
                move |_: &mut CatalogState, next: String| {
                    wb.highlight.set(first_enabled(&palette_items(&next)));
                    wb.palette_query.set(next);
                },
                move |_: &mut CatalogState, index: usize| {
                    if let Some(label) = picked.get(index) {
                        select_nav.pop_with_result(PopResult::of(label.clone()));
                    }
                },
            )
            .query(query)
            .placeholder("Jump to a session, command or file…")
            .highlighted(highlight)
            .on_highlight(move |_: &mut CatalogState, index: usize| wb.highlight.set(index))
            .width(640.0)
            .max_height(420.0)
            .preview(preview)
            .preview_width(200.0)
            .footer(palette_footer())
            .empty(text("No matches. Try \u{201c}build\u{201d}.").size(12.0))
        },
        move |state: &mut CatalogState, result: PopResult| {
            wb.palette_open.set(false);
            if let Some(label) = result.take::<String>() {
                run_pick(state, &label);
            }
        },
    );
}

// ---- The panes -----------------------------------------------------------------

/// The rail: four destinations (one disabled) between an avatar and a
/// settings mark with a hover tooltip.
fn rail_view(wb: WorkbenchState) -> impl View<CatalogState> {
    let items = RAIL
        .iter()
        .enumerate()
        .map(|(i, (label, icon, badge))| {
            let mut item = rail_item::<CatalogState>(*label).icon(*icon);
            if !badge.is_empty() || i == 1 {
                // An empty badge draws a dot: Builds has news.
                item = item.badge(*badge);
            }
            item.enabled(i + 1 < RAIL.len())
        })
        .collect();
    glyph_rail(items)
        .selected(Some(wb.rail.get()))
        .on_select(|state: &mut CatalogState, i| state.workbench.rail.set(i))
        .leading(
            avatar("ws")
                .size(32.0)
                .status(BadgeVariant::Success)
                .corner_badge("2"),
        )
        .trailing(
            tooltip(
                frust::icon_button(
                    icons::SETTINGS,
                    "Workbench settings",
                    |_: &mut CatalogState| {},
                ),
                "Workbench settings",
            )
            .hover(true),
        )
}

/// One sidebar session row: a status dot, the name and detail, an unread
/// count pill.
fn session_row(wb: WorkbenchState, i: usize) -> impl View<CatalogState> {
    let (name, detail, state, unread) = SESSIONS[i];
    glyph_list_row::<CatalogState>(name)
        .sub(detail)
        .leading(status_dot(state).halo(i == wb.session.get()))
        .trailing(count_pill_n(unread).max(9).muted(i != wb.session.get()))
        .selected(i == wb.session.get())
        .on_press(move |state: &mut CatalogState| state.workbench.session.set(i))
}

/// The sidebar: a Sessions group and a Builds group, each under a section
/// header with a count. Scrolls on its own.
fn sidebar_view(wb: WorkbenchState) -> impl View<CatalogState> {
    let mut list = column().child(
        section_header::<CatalogState>("Sessions")
            .count(SESSIONS.len().to_string())
            .trailing(
                button("New", |state: &mut CatalogState| open_scratch_tab(state))
                    .style(ButtonStyle::Ghost)
                    .small(),
            ),
    );
    for i in 0..SESSIONS.len() {
        list = list.child(session_row(wb, i));
    }
    list = list.child(SizedBox(None, Some(8.0))).child(
        section_header::<CatalogState>("Builds")
            .count(BUILDS.len().to_string())
            .divider(true),
    );
    for (name, detail, state, note) in BUILDS {
        list = list.child(
            glyph_list_row::<CatalogState>(name)
                .sub(detail)
                .leading(status_dot(state).ring(state == BadgeVariant::Neutral))
                .trailing(count_pill(note).variant(BadgeVariant::Accent)),
        );
    }
    scroll_view(list)
}

/// The search toolbar: the palette's search field (with its key-cap hint),
/// the inspector toggle and Run build.
fn toolbar_view(wb: WorkbenchState) -> impl View<CatalogState> {
    let search = glyph_search_field(
        wb.search.get(),
        |state: &mut CatalogState, value: String| {
            if value.is_empty() {
                state.workbench.search.set(value);
            } else {
                // Typing opens the palette with what was typed (or, with the
                // palette already open, extends its query); the field
                // empties, ready for the next search.
                state.workbench.search.set(String::new());
                if state.workbench.palette_open.get_untracked() {
                    append_to_palette_query(state, &value);
                } else {
                    open_palette(state, value);
                }
            }
        },
    )
    .placeholder("Search sessions, commands, files")
    .semantics_label("Workbench search")
    .on_submit(|state: &mut CatalogState, value: String| open_palette(state, value))
    .trailing(
        glyph_kbd_for(&palette_chord())
            .size(GlyphKbdSize::Small)
            .muted(true),
    );
    Padding(
        EdgeInsets::symmetric(12.0, 8.0),
        row()
            .flex(1, search)
            .child(SizedBox(Some(8.0), None))
            .child(
                button("Toggle inspector", |state: &mut CatalogState| {
                    toggle_inspector(state)
                })
                .style(ButtonStyle::Secondary)
                .small(),
            )
            .child(SizedBox(Some(8.0), None))
            .child(button("Run build", |state: &mut CatalogState| run_build(state)).small())
            .cross_axis(CrossAxisAlignment::Center),
    )
}

/// The table's row order under `sort`: indices into [`PROCESSES`].
fn sorted_rows(sort: Option<(usize, TableSort)>) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..PROCESSES.len()).collect();
    if let Some((column, direction)) = sort {
        rows.sort_by(|&a, &b| {
            let (a, b) = (&PROCESSES[a], &PROCESSES[b]);
            let order = match column {
                COLUMN_CPU => a.cpu.total_cmp(&b.cpu),
                COLUMN_MEM => a.mem_mb.cmp(&b.mem_mb),
                _ => a.name.cmp(b.name),
            };
            match direction {
                TableSort::Ascending => order,
                TableSort::Descending => order.reverse(),
            }
        });
    }
    rows
}

/// The process table: sortable name, CPU and memory columns, a status-dot
/// column, controlled sort and selection.
fn table_view_for(wb: WorkbenchState) -> impl View<CatalogState> {
    let sort = wb.sort.get();
    let rows = sorted_rows(sort);
    let keys = rows.clone();
    glyph_table(
        vec![
            table_column("Process")
                .width(TableWidth::Min(96.0))
                .sortable(true),
            table_column("CPU %")
                .width(TableWidth::Fixed(64.0))
                .numeric()
                .sortable(true),
            table_column("Mem")
                .width(TableWidth::Fixed(72.0))
                .numeric()
                .sortable(true),
            table_column("").width(TableWidth::Fixed(28.0)),
        ],
        rows.len(),
        move |row, column| {
            let p = &PROCESSES[rows[row]];
            match column {
                COLUMN_NAME => table_text(p.name),
                COLUMN_CPU => table_text(format!("{:.1}", p.cpu)).muted(p.cpu < 1.0),
                COLUMN_MEM => table_text(format!("{} MB", p.mem_mb)),
                _ => table_view(status_dot(p.state).label(format!("{} state", p.name))),
            }
        },
    )
    .sort(sort)
    .on_sort(|state: &mut CatalogState, column, direction| {
        state.workbench.sort.set(Some((column, direction)));
        state.workbench.row.set(None);
    })
    .selected(wb.row.get())
    .on_select(|state: &mut CatalogState, row| state.workbench.row.set(Some(row)))
    .row_key(move |row| u64::from(PROCESSES[keys[row]].pid))
    .striped(true)
}

/// The stage: the tab chips, a caption naming where you are, the table and
/// the font-size stepper.
fn stage_view(state: &CatalogState) -> impl View<CatalogState> {
    let wb = state.workbench;
    let tabs = wb.tabs.get();
    let selected = wb.tab.get();
    let chips = tabs
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let chip = tab_chip::<CatalogState>(name.clone()).closable(true);
            if i == 0 {
                chip.status(status_dot(BadgeVariant::Success).size(6.0))
            } else {
                chip
            }
        })
        .collect();
    let strip = tab_chips(chips)
        .selected(selected)
        .on_select(|state: &mut CatalogState, i| state.workbench.tab.set(Some(i)))
        .on_close(close_tab)
        .trailing_action(
            button("+", |state: &mut CatalogState| open_scratch_tab(state))
                .style(ButtonStyle::Ghost)
                .small(),
        )
        .show_index(true);

    let place = match selected.and_then(|i| tabs.get(i)) {
        Some(tab) => format!("{} · {tab}", RAIL[wb.rail.get()].0),
        None => format!("{} · no open tabs", RAIL[wb.rail.get()].0),
    };
    let mut notes = wb.picked.get();
    let toast_note = state.toast_note.get();
    if !toast_note.is_empty() {
        if !notes.is_empty() {
            notes.push_str(" · ");
        }
        notes.push_str(&format!("toast {toast_note}"));
    }

    let font = wb.font_size.get();
    let stepper_row = row()
        .child(text("Editor font").size(12.0).color(muted()))
        .child(SizedBox(Some(10.0), None))
        .child(
            glyph_stepper::<CatalogState>(font)
                .range(10.0, 24.0)
                .step(1.0)
                .unit("pt")
                .on_change(|state: &mut CatalogState, value| state.workbench.font_size.set(value)),
        )
        .cross_axis(CrossAxisAlignment::Center);

    column()
        .child(strip)
        .child(Padding(
            EdgeInsets::symmetric(12.0, 6.0),
            column()
                .child(text(place).size(13.0).color(accent()))
                .child(text(notes).size(11.0).color(muted())),
        ))
        .flex(1, table_view_for(wb))
        .child(Padding(EdgeInsets::symmetric(12.0, 8.0), stepper_row))
        .cross_axis(CrossAxisAlignment::Stretch)
}

/// The inspector: the selected session's details and the page's shortcuts.
fn inspector_view(wb: WorkbenchState) -> impl View<CatalogState> {
    let (name, detail, state, unread) = SESSIONS[wb.session.get()];
    let line = |label: &str, value: String| {
        row()
            .child(text(label.to_string()).size(12.0).color(muted()))
            .child(SizedBox(Some(8.0), None))
            .child(text(value).size(12.0))
    };
    let shortcut = |chord: Chord, what: &str| {
        row()
            .child(glyph_kbd_for(&chord).size(GlyphKbdSize::Small))
            .child(SizedBox(Some(8.0), None))
            .child(text(what.to_string()).size(12.0))
            .cross_axis(CrossAxisAlignment::Center)
    };
    scroll_view(
        column()
            .child(section_header::<CatalogState>("Session").divider(true))
            .child(Padding(
                EdgeInsets::symmetric(16.0, 8.0),
                column()
                    .child(
                        row()
                            .child(status_dot(state).halo(true))
                            .child(SizedBox(Some(8.0), None))
                            .child(text(name).size(14.0).color(accent()))
                            .cross_axis(CrossAxisAlignment::Center),
                    )
                    .child(SizedBox(None, Some(6.0)))
                    .child(line("where", detail.to_string()))
                    .child(line("unread", unread.to_string())),
            ))
            .child(section_header::<CatalogState>("Shortcuts").divider(true))
            .child(Padding(
                EdgeInsets::symmetric(16.0, 8.0),
                column()
                    .child(shortcut(palette_chord(), "command palette"))
                    .child(SizedBox(None, Some(6.0)))
                    .child(shortcut(inspector_chord(), "toggle the inspector"))
                    .child(SizedBox(None, Some(6.0)))
                    .child(shortcut(build_chord(), "run a build"))
                    .child(SizedBox(None, Some(6.0)))
                    .child(shortcut(close_tab_chord(), "close the selected tab")),
            )),
    )
}

/// The inspector's header row: a title and a close button.
fn inspector_header() -> impl View<CatalogState> {
    Padding(
        EdgeInsets::symmetric(12.0, 6.0),
        row()
            .flex(1, text("Inspector").size(13.0).color(accent()))
            .child(
                button("Close", |state: &mut CatalogState| {
                    state.workbench.panel_open.set(false)
                })
                .style(ButtonStyle::Ghost)
                .small(),
            )
            .cross_axis(CrossAxisAlignment::Center),
    )
}

/// The status bar: a filled mode segment, the session and tab count (dropped
/// first when narrow), and the font size (press to reset) plus the palette's
/// key cap trailing.
fn status_bar_view(wb: WorkbenchState) -> impl View<CatalogState> {
    let (name, _, state, _) = SESSIONS[wb.session.get()];
    let tabs = wb.tabs.get().len();
    glyph_status_bar(vec![
        status_segment::<CatalogState>("WORKBENCH").filled(BadgeVariant::Accent),
        status_segment(name)
            .leading(status_dot(state).size(6.0))
            .priority(2),
        status_segment(format!("{tabs} tabs"))
            .muted(true)
            .priority(1),
    ])
    .trailing(vec![
        status_segment(format!("{} pt", wb.font_size.get()))
            .on_press(|state: &mut CatalogState| state.workbench.font_size.set(13.0))
            .min_width(40.0),
        status_view(
            glyph_kbd_for(&palette_chord())
                .size(GlyphKbdSize::Small)
                .muted(true),
        ),
    ])
}

/// See the page-fn contract in [`crate::pages`]. The page fills the bounded
/// body the shell hands it (see the [module docs](self)).
pub fn page(state: &CatalogState) -> impl View<CatalogState> {
    let wb = state.workbench;
    let content = column()
        .child(toolbar_view(wb))
        .flex(
            1,
            row()
                .flex(2, sidebar_view(wb))
                .flex(3, stage_view(state))
                .cross_axis(CrossAxisAlignment::Stretch),
        )
        .cross_axis(CrossAxisAlignment::Stretch);
    let docked = glyph_docked(content, inspector_view(wb))
        .open(wb.panel_open.get())
        .width(PANEL_WIDTH)
        .mode(GlyphDockMode::Push)
        .min_content_width(MIN_CONTENT_WIDTH)
        .on_request_close(|state: &mut CatalogState| state.workbench.panel_open.set(false))
        .header(inspector_header())
        .semantics_label("Inspector panel");
    let body = column()
        .flex(
            1,
            row()
                .child(rail_view(wb))
                .flex(1, docked)
                .cross_axis(CrossAxisAlignment::Stretch),
        )
        .child(status_bar_view(wb))
        .cross_axis(CrossAxisAlignment::Stretch);
    shortcuts(body)
        .bind(
            palette_chord(),
            "Open the command palette",
            ShortcutScope::Local,
            |state: &mut CatalogState| open_palette(state, String::new()),
        )
        .bind(
            inspector_chord(),
            "Toggle the inspector",
            ShortcutScope::Local,
            toggle_inspector,
        )
        .bind(
            build_chord(),
            "Run a build",
            ShortcutScope::Local,
            run_build,
        )
        .bind(
            close_tab_chord(),
            "Close the selected tab",
            ShortcutScope::Local,
            close_selected_tab,
        )
}
