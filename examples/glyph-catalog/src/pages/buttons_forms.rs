//! Buttons + Forms section — Reference §02 Buttons + §03 Form Controls.
//!
//! Every [`ButtonStyle`] (Primary/Secondary/Ghost/Danger/Icon), the `.small()`
//! padding scale, and the built-in press-feedback scale are demonstrated
//! alongside the baseline form controls (`text_input`, `checkbox`, `radio`,
//! `slider`) — **BASELINE widgets rendered under the Glyph theme** (they
//! aren't `frust_glyph::*` catalog components; they resolve their
//! colors/shapes from the active [`Theme`](frust::Theme) like any other
//! themed widget, which is how they read correctly here). The row's boolean
//! control is the one exception: it is `frust_glyph::toggle`, the Glyph
//! catalog's own authored toggle-spring switch (`plugins/glyph/src/toggle.rs`)
//! rather than a themed baseline widget — the row shows baseline form
//! controls plus the glyph toggle, side by side, under the Glyph theme.
//!
//! # Local interactive state (component-nested, not `CatalogState`)
//!
//! Every control on this page is a controlled component wired to a signal, so
//! this page hosts its own local [`Component`](frust::Component)
//! ([`ButtonsFormsScreen`]/[`ButtonsFormsState`]) instead of adding fields to
//! the shared [`CatalogState`] — the page-fn contract's `state: &CatalogState`
//! argument is unused here (`_state`) since none of this page's demos need the
//! shell's brightness/toast/nav handles. `ComponentView<C>` implements
//! `View<Outer>` for **any** outer state (`frust_core::component`'s doc), so
//! `component(ButtonsFormsScreen)` embeds directly as an `AnyView<CatalogState>`
//! with a state boundary the outer tree never sees. Nesting also matters for
//! signal freshness: unlike a bare `RwSignal::new(..)` created inline in a
//! free function (which would re-seed to its initial value on every
//! shell-level rebuild — a tab switch, a brightness toggle — since the whole
//! `home_page` closure re-runs), a `Component`'s `State` is retained by its
//! `ComponentWidget` across rebuilds and only re-seeded via `init` on first
//! mount.
//!
//! # `.loading(true)` demo — honest deviation from a self-toggling press
//!
//! `ButtonView::loading(true)` suppresses its own `on_press` (see
//! `button.rs`'s module docs) as part of reporting disabled semantics while
//! shown, so a button can never toggle itself back off by pressing it a
//! second time — the loading demo is instead driven by a paired checkbox. A timed auto-reset
//! would be possible with `frust::time::sleep`; the manual toggle is kept because it exercises
//! the same `.loading()` builder path interactively.
//!
//! # Disabled state
//!
//! `ButtonView::disabled(true)` suppresses `on_press`, blocks focus and dims the button
//! ([`disabled_demo_row`]).
//!
//! # `TextInputView::enabled(false)` / `.obscured(true)` and stretched button
//! label alignment
//!
//! [`disabled_vs_enabled_row`] pairs a `.enabled(false)` field against an
//! enabled one, both pre-filled so the dimmed-chrome contrast is visible
//! without typing (`TextInputView` — unlike `ButtonView` above — *does* carry
//! a dedicated `.enabled(..)` builder). The obscured demo pre-fills
//! `.obscured(true)` with real text so the bullet masking is visible at a
//! glance. [`stretched_button_row`] and [`vertical_alignment_row`] exercise
//! `ButtonView::label_alignment` (`button.rs`): the former shows the
//! stretch-aware *default* auto-centering a width-stretched button's label
//! with no explicit call (beside an unaffected natural-width button), the
//! latter shows that a height-stretched button's default never auto-centers
//! vertically — only an explicit `.label_alignment(Alignment::CENTER)` does.
//! No design-system catalog (`material`/`cupertino`/`glyph`) wraps
//! `TextInput`, so this page — run under the Glyph theme — is the only place
//! the baseline `TextInput`'s themed token resolution gets a design-language
//! look; Material/Cupertino disabled appearance is **not** covered here (see
//! `examples/huddle`'s four-way appearance toggle for that check).
//!
//! # Glyph key caps, search field and stepper
//!
//! Three Glyph catalog controls close the page: [`glyph_kbd`] key caps (one
//! cap, a chord of caps, a [`Chord`] formatted for this platform, both sizes
//! and the muted ink), a [`glyph_search_field`] (clearable, with a key-cap
//! hint in its trailing slot, Enter echoed below it) and a [`glyph_stepper`]
//! (whole-number steps over a bounded range, beside a disabled one).

use frust::{
    Alignment, ButtonStyle, Chord, Component, CrossAxisAlignment, EdgeInsets, Get, Padding,
    RwSignal, Set, SizedBox, View, button, checkbox, column, component, radio, row, slider, text,
    text_input,
};
// The Glyph catalog's own authored toggle — not a baseline `frust`/
// `frust-widgets` item, and not a themed stand-in for one either.
use frust_glyph::{
    GlyphKbdSize, SelectionTone, fab, glyph_kbd, glyph_kbd_chord, glyph_kbd_for,
    glyph_search_field, glyph_stepper, radio as glyph_radio, toggle,
};

use crate::CatalogState;

/// See the page-fn contract in [`crate::pages`]. Unused: every demo on this
/// page lives in its own nested [`ButtonsFormsScreen`] component state (see
/// the [module docs](self)).
pub fn page(_state: &CatalogState) -> impl View<CatalogState> {
    component(ButtonsFormsScreen)
}

/// Stateless configuration; all state lives in [`ButtonsFormsState`].
struct ButtonsFormsScreen;

/// Retained local state for every control on this page — one signal per
/// controlled component (see the [module docs](self) on why this lives here
/// rather than in [`CatalogState`]).
struct ButtonsFormsState {
    /// Drives the loading-demo button's `.loading(..)`; flipped by its paired
    /// checkbox (see the [module docs](self) `.loading(true)` section).
    loading: RwSignal<bool>,
    /// The prompt-style single-line `text_input`'s controlled value.
    input_value: RwSignal<String>,
    /// The multiline `text_input` (`.multiline(..)`)'s controlled value.
    textarea_value: RwSignal<String>,
    /// The `checkbox` demo's controlled checked state.
    checkbox_checked: RwSignal<bool>,
    /// The radio-pair demo's selected index (0 = Option A, 1 = Option B).
    radio_selected: RwSignal<usize>,
    /// The Glyph radio pair's selected index.
    glyph_radio_selected: RwSignal<usize>,
    /// The `toggle` demo's controlled on/off state.
    toggle_on: RwSignal<bool>,
    /// The `slider` demo's controlled value (`0.0..=1.0`), live-read out as a
    /// percentage beside it.
    slider_value: RwSignal<f64>,
    /// The disabled-vs-enabled `TextInput` pair's disabled-side value
    /// (`.enabled(false)` — see the [module docs](self)). Pre-seeded and
    /// effectively frozen: a disabled field refuses focus, so nothing ever
    /// writes back to this signal.
    disabled_input_value: RwSignal<String>,
    /// The disabled-vs-enabled pair's enabled-side value, for contrast.
    enabled_compare_value: RwSignal<String>,
    /// The `.obscured(true)` demo's value, pre-filled so the bullet masking
    /// is visible without typing (see the [module docs](self)).
    obscured_value: RwSignal<String>,
    /// The Glyph search field's controlled value.
    search_value: RwSignal<String>,
    /// The text the search field last submitted with Enter.
    search_submitted: RwSignal<String>,
    /// The Glyph stepper's value (whole numbers, 0..=10).
    stepper_value: RwSignal<f64>,
}

impl Component for ButtonsFormsScreen {
    type State = ButtonsFormsState;

    fn init(&self) -> ButtonsFormsState {
        ButtonsFormsState {
            loading: RwSignal::new(false),
            input_value: RwSignal::new(String::new()),
            textarea_value: RwSignal::new(String::new()),
            checkbox_checked: RwSignal::new(true),
            radio_selected: RwSignal::new(0),
            glyph_radio_selected: RwSignal::new(0),
            toggle_on: RwSignal::new(false),
            slider_value: RwSignal::new(0.4),
            disabled_input_value: RwSignal::new("Locked value".to_string()),
            enabled_compare_value: RwSignal::new("Editable value".to_string()),
            obscured_value: RwSignal::new("hunter2".to_string()),
            search_value: RwSignal::new(String::new()),
            search_submitted: RwSignal::new(String::new()),
            stepper_value: RwSignal::new(4.0),
        }
    }

    fn build(&self, state: &mut ButtonsFormsState) -> impl View<ButtonsFormsState> {
        // Tracked reads: a later write from any control below wakes this
        // component's own rebuild (never the outer CatalogState tree).
        let loading = state.loading.get();
        let input_value = state.input_value.get();
        let textarea_value = state.textarea_value.get();
        let checkbox_checked = state.checkbox_checked.get();
        let radio_selected = state.radio_selected.get();
        let glyph_radio_selected = state.glyph_radio_selected.get();
        let toggle_on = state.toggle_on.get();
        let slider_value = state.slider_value.get();
        let disabled_input_value = state.disabled_input_value.get();
        let enabled_compare_value = state.enabled_compare_value.get();
        let obscured_value = state.obscured_value.get();
        let search_value = state.search_value.get();
        let search_submitted = state.search_submitted.get();
        let stepper_value = state.stepper_value.get();

        let content = column()
            .child(heading("Buttons"))
            .child(caption(
                "Every ButtonStyle, .small(), and the 0.96 press-feedback scale (try clicking one).",
            ))
            .child(spacer(8.0))
            .child(button_styles_row())
            .child(spacer(12.0))
            .child(caption("Small (.small()):"))
            .child(spacer(4.0))
            .child(small_buttons_row())
            .child(spacer(16.0))
            .child(caption(
                "Loading demo — toggled by the checkbox, not by pressing the button itself: .loading(true) suppresses on_press while shown (see the module docs).",
            ))
            .child(spacer(4.0))
            .child(loading_demo_row(loading))
            .child(spacer(16.0))
            .child(caption(
                "Disabled — .disabled(true) dims the button, suppresses on_press and blocks focus.",
            ))
            .child(spacer(4.0))
            .child(disabled_demo_row())
            .child(spacer(16.0))
            .child(caption(
                "Stretched label alignment (.label_alignment — task 08): the wide CTA below has no explicit call and still centers its label, because the stretch-aware default auto-centers on width-only stretch; the natural-width button beside it is unaffected either way.",
            ))
            .child(spacer(4.0))
            .child(stretched_button_row())
            .child(spacer(12.0))
            .child(caption(
                "Height stretch never auto-centers by default (contrast the top-pinned label on the left) — only an explicit .label_alignment(Alignment::CENTER) centers both axes (right).",
            ))
            .child(spacer(4.0))
            .child(vertical_alignment_row())
            .child(spacer(16.0))
            .child(caption(
                "Floating action button (frust_glyph::fab — 46 px regular, .mini(true) 40 px, .disabled(true) dimmed; each carries a .tooltip() accessible name; presses are no-ops here):",
            ))
            .child(spacer(4.0))
            .child(fab_row())
            .child(spacer(24.0))
            .child(heading("Form Controls"))
            .child(caption(
                "BASELINE widgets (text_input/checkbox/radio/slider) rendered under the Glyph theme — not frust_glyph::* catalog components, but themed the same way. The toggle below is the exception: a frust_glyph::toggle catalog widget.",
            ))
            .child(spacer(12.0))
            .child(caption("Text input (prompt-style placeholder):"))
            .child(spacer(4.0))
            .child(text_input(input_value, |s: &mut ButtonsFormsState, v: String| {
                    s.input_value.set(v)
                })
                .placeholder("> type a command"))
            .child(spacer(12.0))
            .child(caption("Multiline textarea (.multiline(4)):"))
            .child(spacer(4.0))
            .child(text_input(textarea_value, |s: &mut ButtonsFormsState, v: String| {
                    s.textarea_value.set(v)
                })
                .placeholder("Write a longer note...")
                .multiline(4))
            .child(spacer(12.0))
            .child(caption(
                "Disabled vs enabled (.enabled(false)): both pre-filled so the dimmed chrome/content on the left is visible without typing; the disabled field also refuses focus.",
            ))
            .child(spacer(4.0))
            .child(disabled_vs_enabled_row(disabled_input_value, enabled_compare_value))
            .child(spacer(12.0))
            .child(caption(
                "Obscured / password mode (.obscured(true)): pre-filled with real text, masked with bullets; the underlying value is untouched.",
            ))
            .child(spacer(4.0))
            .child(text_input(obscured_value, |s: &mut ButtonsFormsState, v: String| {
                    s.obscured_value.set(v)
                })
                .obscured(true))
            .child(spacer(12.0))
            .child(checkbox(
                checkbox_checked,
                "Enable notifications",
                |s: &mut ButtonsFormsState, v: bool| s.checkbox_checked.set(v),
            ))
            .child(spacer(12.0))
            .child(caption("Radio pair:"))
            .child(spacer(4.0))
            .child(radio_pair_row(radio_selected))
            .child(spacer(12.0))
            .child(caption(
                "Glyph radios (frust_glyph::radio): the accent tone, the neutral tone, and a disabled one that keeps its mark.",
            ))
            .child(spacer(4.0))
            .child(
                row()
                    .child(
                        glyph_radio(glyph_radio_selected == 0, |s: &mut ButtonsFormsState| {
                            s.glyph_radio_selected.set(0)
                        })
                        .label("Accent"),
                    )
                    .child(hspacer(16.0))
                    .child(
                        glyph_radio(glyph_radio_selected == 1, |s: &mut ButtonsFormsState| {
                            s.glyph_radio_selected.set(1)
                        })
                        .label("Neutral")
                        .selection_tone(SelectionTone::Neutral),
                    )
                    .child(hspacer(16.0))
                    .child(
                        glyph_radio(true, |_: &mut ButtonsFormsState| {})
                            .label("Disabled")
                            .disabled(true),
                    )
                    .cross_axis(CrossAxisAlignment::Center),
            )
            .child(spacer(12.0))
            .child(caption(
                "Toggle (frust_glyph::toggle — a spring-driven knob travel plus a fading track/border color, both independently timed — toggle it):",
            ))
            .child(spacer(4.0))
            .child(toggle(toggle_on, |s: &mut ButtonsFormsState, v: bool| {
                s.toggle_on.set(v)
            }))
            .child(spacer(16.0))
            .child(caption("Slider with live value readout:"))
            .child(spacer(4.0))
            .child(slider_row(slider_value))
            .child(spacer(24.0))
            .child(heading("Key caps"))
            .child(caption(
                "frust_glyph::glyph_kbd: one cap, a chord of caps, a Chord shown the way this platform writes it, the small size and the muted ink.",
            ))
            .child(spacer(8.0))
            .child(key_caps_row())
            .child(spacer(16.0))
            .child(caption(
                "Search field (frust_glyph::glyph_search_field): clearable, a key-cap hint in the trailing slot; Enter is echoed below.",
            ))
            .child(spacer(4.0))
            .child(
                glyph_search_field(search_value, |s: &mut ButtonsFormsState, v: String| {
                    s.search_value.set(v)
                })
                .placeholder("Filter devices")
                .clearable(true)
                .trailing(glyph_kbd("/").size(GlyphKbdSize::Small).muted(true))
                .on_submit(|s: &mut ButtonsFormsState, v: String| s.search_submitted.set(v)),
            )
            .child(spacer(4.0))
            .child(caption(&if search_submitted.is_empty() {
                "Press Enter to submit.".to_string()
            } else {
                format!("Submitted \u{201c}{search_submitted}\u{201d}.")
            }))
            .child(spacer(16.0))
            .child(caption(
                "Stepper (frust_glyph::glyph_stepper): whole-number steps from 0 to 10, minus disabled at 0 and plus at 10; hold a button to repeat. A disabled stepper beside it.",
            ))
            .child(spacer(4.0))
            .child(stepper_row(stepper_value));

        Padding(EdgeInsets::all(16.0), content)
    }
}

/// Key caps: a single cap, a chord, a platform-formatted [`Chord`], the small
/// size and the muted ink.
fn key_caps_row() -> impl View<ButtonsFormsState> {
    let palette = Chord::parse("Mod+Shift+P").expect("Mod+Shift+P is a valid chord");
    row()
        .child(glyph_kbd("Esc"))
        .child(hspacer(10.0))
        .child(glyph_kbd_chord(vec!["⌘".to_string(), "K".to_string()]))
        .child(hspacer(10.0))
        .child(glyph_kbd_for(&palette))
        .child(hspacer(10.0))
        .child(glyph_kbd("Tab").size(GlyphKbdSize::Small))
        .child(hspacer(10.0))
        .child(glyph_kbd("F5").muted(true))
        .cross_axis(CrossAxisAlignment::Center)
}

/// A live stepper over 0..=10 in whole steps, and a disabled one.
fn stepper_row(value: f64) -> impl View<ButtonsFormsState> {
    row()
        .child(
            glyph_stepper(value)
                .range(0.0, 10.0)
                .step(1.0)
                .unit("x")
                .on_change(|s: &mut ButtonsFormsState, v: f64| s.stepper_value.set(v)),
        )
        .child(hspacer(16.0))
        .child(
            glyph_stepper::<ButtonsFormsState>(12.0)
                .unit("pt")
                .enabled(false),
        )
        .cross_axis(CrossAxisAlignment::Center)
}

/// A section heading.
fn heading(label: &str) -> impl View<ButtonsFormsState> {
    text(label).size(20.0)
}

/// A small explanatory caption line.
fn caption(label: &str) -> impl View<ButtonsFormsState> {
    text(label).size(11.0)
}

/// A vertical spacer of `height` logical px.
fn spacer(height: f64) -> impl View<ButtonsFormsState> {
    SizedBox(None, Some(height))
}

/// A horizontal spacer of `width` logical px.
fn hspacer(width: f64) -> impl View<ButtonsFormsState> {
    SizedBox(Some(width), None)
}

/// Every [`ButtonStyle`] variant, side by side (display-only, no-op presses).
fn button_styles_row() -> impl View<ButtonsFormsState> {
    row()
        .child(button("Primary", |_: &mut ButtonsFormsState| {}))
        .child(hspacer(8.0))
        .child(button("Secondary", |_: &mut ButtonsFormsState| {}).style(ButtonStyle::Secondary))
        .child(hspacer(8.0))
        .child(button("Ghost", |_: &mut ButtonsFormsState| {}).style(ButtonStyle::Ghost))
        .child(hspacer(8.0))
        .child(button("Danger", |_: &mut ButtonsFormsState| {}).style(ButtonStyle::Danger))
        .child(hspacer(8.0))
        .child(button("+", |_: &mut ButtonsFormsState| {}).style(ButtonStyle::Icon))
        .cross_axis(CrossAxisAlignment::Center)
}

/// The FAB demo: regular, mini and disabled side by side (display-only,
/// no-op presses).
fn fab_row() -> impl View<ButtonsFormsState> {
    row()
        .child(fab(frust::icons::ADD, |_: &mut ButtonsFormsState| {}).tooltip("Add"))
        .child(hspacer(16.0))
        .child(
            fab(frust::icons::ADD, |_: &mut ButtonsFormsState| {})
                .mini(true)
                .tooltip("Add (mini)"),
        )
        .child(hspacer(16.0))
        .child(
            fab(frust::icons::ADD, |_: &mut ButtonsFormsState| {})
                .disabled(true)
                .tooltip("Add (disabled)"),
        )
        .cross_axis(CrossAxisAlignment::Center)
}

/// A `.small()` Primary + Secondary pair.
fn small_buttons_row() -> impl View<ButtonsFormsState> {
    row()
        .child(button("Small primary", |_: &mut ButtonsFormsState| {}).small())
        .child(hspacer(8.0))
        .child(
            button("Small secondary", |_: &mut ButtonsFormsState| {})
                .style(ButtonStyle::Secondary)
                .small(),
        )
        .cross_axis(CrossAxisAlignment::Center)
}

/// The loading demo: a checkbox driving a Primary button's `.loading(..)`.
fn loading_demo_row(loading: bool) -> impl View<ButtonsFormsState> {
    row()
        .child(checkbox(
            loading,
            "Loading",
            |s: &mut ButtonsFormsState, v: bool| s.loading.set(v),
        ))
        .child(hspacer(12.0))
        .child(button("Save changes", |_: &mut ButtonsFormsState| {}).loading(loading))
        .cross_axis(CrossAxisAlignment::Center)
}

/// A Secondary button shown with `.disabled(true)`.
fn disabled_demo_row() -> impl View<ButtonsFormsState> {
    button("Unavailable", |_: &mut ButtonsFormsState| {})
        .style(ButtonStyle::Secondary)
        .disabled(true)
}

/// Stretch-aware default from `ButtonView::label_alignment`: a
/// button forced wider than its natural content ([`SizedBox`]-wrapped)
/// auto-centers its label with *no* explicit `.label_alignment(..)` call,
/// beside a natural-width button that's unaffected — there's no free space
/// for any alignment fraction to distribute into.
fn stretched_button_row() -> impl View<ButtonsFormsState> {
    row()
        .child(
            SizedBox(Some(220.0), None).child(button("Continue", |_: &mut ButtonsFormsState| {})),
        )
        .child(hspacer(12.0))
        .child(button("Continue", |_: &mut ButtonsFormsState| {}))
        .cross_axis(CrossAxisAlignment::Center)
}

/// Contrasts the default vs an explicit `Alignment::CENTER` on a button
/// stretched on *both* axes (`SizedBox(width, height)`, both tightened): the
/// default's y-component stays top-pinned even when x auto-centers
/// (`ButtonView::label_alignment`'s module docs — height stretch never
/// auto-centers), so an explicit call is the only way to also center
/// vertically.
fn vertical_alignment_row() -> impl View<ButtonsFormsState> {
    row()
        .child(
            SizedBox(Some(160.0), Some(64.0))
                .child(button("Default", |_: &mut ButtonsFormsState| {})),
        )
        .child(hspacer(12.0))
        .child(SizedBox(Some(160.0), Some(64.0)).child(
            button("Centered", |_: &mut ButtonsFormsState| {}).label_alignment(Alignment::CENTER),
        ))
        .cross_axis(CrossAxisAlignment::Center)
}

/// The disabled-vs-enabled `TextInput` pair (`.enabled(false)`):
/// same style, one refuses focus and dims its chrome/content, the other is
/// untouched — both pre-filled so the contrast is visible at a glance.
fn disabled_vs_enabled_row(
    disabled_value: String,
    enabled_value: String,
) -> impl View<ButtonsFormsState> {
    row()
        .child(
            text_input(disabled_value, |s: &mut ButtonsFormsState, v: String| {
                s.disabled_input_value.set(v)
            })
            .enabled(false),
        )
        .child(hspacer(12.0))
        .child(text_input(
            enabled_value,
            |s: &mut ButtonsFormsState, v: String| s.enabled_compare_value.set(v),
        ))
        .cross_axis(CrossAxisAlignment::Center)
}

/// Two mutually-exclusive radios, `selected` = the currently-chosen index.
fn radio_pair_row(selected: usize) -> impl View<ButtonsFormsState> {
    row()
        .child(
            radio(selected == 0, "Option A")
                .on_select(|s: &mut ButtonsFormsState| s.radio_selected.set(0)),
        )
        .child(hspacer(16.0))
        .child(
            radio(selected == 1, "Option B")
                .on_select(|s: &mut ButtonsFormsState| s.radio_selected.set(1)),
        )
        .cross_axis(CrossAxisAlignment::Center)
}

/// The slider plus its live percentage readout.
fn slider_row(value: f64) -> impl View<ButtonsFormsState> {
    row()
        .child(slider(value, |s: &mut ButtonsFormsState, v: f64| {
            s.slider_value.set(v)
        }))
        .child(hspacer(12.0))
        .child(text(format!("{:.0}%", value * 100.0)).size(13.0))
        .cross_axis(CrossAxisAlignment::Center)
}
