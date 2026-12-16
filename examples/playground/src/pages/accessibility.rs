//! A11y section: a fixture page for the assistive-technology device gates.
//!
//! Top to bottom, each item with a caption saying what assistive technology should announce:
//!
//! 1. a heading (`text(..).heading(1)`): "Accessibility fixtures, heading level 1";
//! 2. a labelled image (`Image(..).label(..)`): "Sample gradient, image";
//! 3. a merged cell (`semantics(..).merged(true)` with label, value and hint) over drawn
//!    content: ONE node, "Battery, 80 percent, Double tap to open details", with no separate
//!    child nodes;
//! 4. a tappable tile (`semantics(GestureDetector(..).on_tap(..)).button().label(..)`):
//!    "Increment tile, button"; activating it bumps the visible counter;
//! 5. a plain labelled group (not merged) around two buttons: the group "Two actions" and
//!    each button ("First action", "Second action") are separately reachable;
//! 6. a `hidden(true)` wrapper around a text: nothing is announced and the text is skipped;
//! 7. three sibling nodes that show how a label and a value are exposed together: a button
//!    with a label only ("Filters, button"), a button with the label "All, 8" and the value
//!    "Selected", and a node with the label "Volume" and the value "40 percent" and no role;
//! 8. a status line showing the tap counter.
//!
//! Below them, an "Adjustable controls" section the device gates step with a screen reader
//! (swipe up and down on iOS, volume keys or the slider gesture on Android, VO+arrows on
//! macOS). Each control is followed by a visible value line and a caption:
//!
//! 9. a baseline `slider(..).label("Brightness")` with no value text, so the platform
//!    speaks the percentage: "Brightness, 40 percent, slider";
//! 10. a baseline `slider` mapped onto -2.0..=+2.0 EV with a value text and a 0.05 EV
//!     step: "Exposure, +0.35 EV", one step up "+0.40 EV";
//! 11. `semantics(canvas(..)).slider()` over a painted hue strip, stepping 5 degrees
//!     through `on_increment` / `on_decrement`: "Hue, 210 degrees";
//! 12. one tone-curve `canvas` whose `.semantics(..)` declares three slider nodes,
//!     "Shadows", "Midtones" and "Highlights", each stepping by 1 through
//!     `on_semantics_action`;
//! 13. Material sliders: a discrete one (`divisions(10)`), a range slider (two thumb
//!     nodes in a group) and a disabled one (no step actions);
//! 14. a status line, "Last adjust: <control> <value>", naming the last control that moved.
//!
//! Last, an "Activation" section for the activation gates:
//!
//! 15. an "Arrow up" key, `semantics(GestureDetector(..).on_tap(..)).button().label(..)
//!     .on_click(..)`: a finger tap only shows a hint, while accessibility activation sends the
//!     key; a readout counts both and names the last one;
//! 16. a "Plain tile" that advertises no Click: activating it is whatever the platform falls
//!     back to, and a readout counts the taps it received;
//! 17. a "Letter E" key with two named custom actions, "Send É" and "Send È", next to
//!     its ordinary Click (which sends "E"): a screen reader lists the two actions (TalkBack's
//!     actions menu, VoiceOver's actions rotor), and a `Last key: E|É|È` readout names
//!     the one that ran;
//! 18. a selectable `rich_text(..)` sentence, for which the platform offers Copy and Select
//!     all as actions.
//!
//! After them, a "Floated surfaces" section for the floated-node gates:
//!
//! 19. "Float anchor", a labelled box, with an `overlay_portal` float placed 120 pt below it,
//!     away from the anchor and over other page content. The float holds two buttons, "Float
//!     one" and "Float two", and a status line counts the activations of each;
//! 20. "Under the float", a plain in-tree button the float covers, with its own counter: a
//!     finger on "Float one" must not report it;
//! 21. a check box "Show float" driving the float through `visible_when`;
//! 22. a `text_input` prefilled with "select me", with the caption "Select text to raise the
//!     toolbar" below it;
//! 23. "Cover", a button in an `overlay_portal` float drawn over three baseline controls that
//!     sit in the page flow: a check box "Covered check", a radio "Covered radio" and an icon
//!     button "Covered icon". Accessibility Click on each reaches the control and not the
//!     float; a finger tap at the same place reaches the float. A second radio "Other radio"
//!     lies outside the float, and a status line reads
//!     `Cover: N \u{b7} Check: on|off \u{b7} Radio: covered|other \u{b7} Icon: M`;
//! 24. a check box "Show cover" driving that float through `visible_when`.
//!
//! The Material `switch` carries no accessibility label, so "Show float" is a labelled check
//! box. Deep link: `frustplay://section/a11y`.

use std::cell::Cell;
use std::rc::Rc;

use frust::authoring::{Action, PaintCtx, PaintScene, Point, Rect, Role, SemanticsAction, Size};
use frust::{
    ButtonStyle, Color, Component, EdgeInsets, GestureDetector, Get, GetUntracked, Image, ImageFit,
    ImageSource, OverlayPlacement, OverlaySide, Padding, RwSignal, Set, SizedBox, Theme, Update,
    View, button, canvas, checkbox, colored_box, column, container, icon_button, icons,
    overlay_portal, radio, request_repaint, rich_text, row, semantics, slider, span, text,
    text_input, use_context,
};
use frust_material::SliderRange;

use crate::PlaygroundState;

/// Edge of the sample image, in pixels.
const IMAGE_PX: u32 = 8;

/// The exposure slider's range, in EV, either side of zero.
const EV_SPAN: f64 = 2.0;

/// One exposure step, in EV.
const EV_STEP: f64 = 0.05;

/// One hue step, in degrees.
const HUE_STEP: i32 = 5;

/// The tone-curve points, in declaration (and node index) order.
const TONE_NAMES: [&str; 3] = ["Shadows", "Midtones", "Highlights"];

/// The tone-curve canvas size.
const TONE_SIZE: Size = Size::new(280.0, 140.0);

/// Inset of the tone curve's 0..=100 band from the canvas's top and bottom edges.
const TONE_PAD: f64 = 14.0;

/// Edge of a tone-curve handle's accessibility rect, centred on the drawn handle.
const TONE_HIT: f64 = 32.0;

/// Width given to each slider fixture.
const CONTROL_W: f64 = 280.0;

/// The "A11y" section's state, owned by [`PlaygroundState`].
#[derive(Clone)]
pub struct A11yState {
    /// How many times the tappable tile was activated.
    pub taps: RwSignal<u32>,
    /// The sample gradient, built once so the image keeps one identity.
    image: ImageSource,
    /// The baseline Brightness slider, `0.0..=1.0`.
    brightness: RwSignal<f64>,
    /// The Exposure slider, in EV (`-2.0..=+2.0`).
    exposure: RwSignal<f64>,
    /// The Hue strip, in degrees (`0..=360`).
    hue: RwSignal<i32>,
    /// The tone-curve points, `0..=100`, in [`TONE_NAMES`] order.
    tone: RwSignal<[i32; 3]>,
    /// The discrete Material slider, `0.0..=1.0` in tenths.
    rating: RwSignal<f64>,
    /// The Material range slider's two thumbs.
    span: RwSignal<SliderRange>,
    /// The status line: the last control that moved and its new value.
    last_adjust: RwSignal<String>,
    /// How many times the "Arrow up" key was sent by accessibility activation.
    key_sends: RwSignal<u32>,
    /// How many times a finger tap on the "Arrow up" key only showed its hint.
    hints_shown: RwSignal<u32>,
    /// What reached the key last: `none`, `activation` or `tap`.
    last_key: RwSignal<&'static str>,
    /// How many taps the "Plain tile" received.
    plain_taps: RwSignal<u32>,
    /// What the "Letter E" key sent last: `none`, `E`, `É` or `È`.
    letter: RwSignal<&'static str>,
}

impl A11yState {
    /// Fresh state: no taps, the sample gradient, and each adjustable control at the value
    /// its caption names.
    pub fn new() -> Self {
        let mut pixels = Vec::with_capacity((IMAGE_PX * IMAGE_PX * 4) as usize);
        for y in 0..IMAGE_PX {
            for x in 0..IMAGE_PX {
                pixels.extend_from_slice(&[(x * 32) as u8, (y * 32) as u8, 160, 255]);
            }
        }
        A11yState {
            taps: RwSignal::new(0),
            image: ImageSource::from_rgba8(pixels, IMAGE_PX, IMAGE_PX),
            brightness: RwSignal::new(0.4),
            exposure: RwSignal::new(0.35),
            hue: RwSignal::new(210),
            tone: RwSignal::new([25, 50, 75]),
            rating: RwSignal::new(0.3),
            span: RwSignal::new(SliderRange::new(0.2, 0.8)),
            last_adjust: RwSignal::new("none".to_string()),
            key_sends: RwSignal::new(0),
            hints_shown: RwSignal::new(0),
            last_key: RwSignal::new("none"),
            plain_taps: RwSignal::new(0),
            letter: RwSignal::new("none"),
        }
    }
}

impl Default for A11yState {
    fn default() -> Self {
        Self::new()
    }
}

/// The caption line under an item: what assistive technology should announce.
fn caption<State: 'static>(content: &str) -> impl View<State> + use<State> {
    let muted = use_context::<Theme>()
        .unwrap_or_else(frust_material::baseline)
        .scheme()
        .on_surface_variant;
    column()
        .child(
            text(format!("Announces: {content}"))
                .size(11.0)
                .color(muted),
        )
        .child(SizedBox(None, Some(16.0)))
}

/// A solid tile of `color`, `width` by `height`.
fn tile(color: Color, width: f64, height: f64) -> impl View<PlaygroundState> + use<> {
    colored_box::<PlaygroundState>()
        .fill(color)
        .radius(8.0)
        .size_centered(width, height)
}

/// See the page-fn contract in [`crate::pages`].
pub fn page(state: &PlaygroundState) -> impl View<PlaygroundState> {
    let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
    let scheme = theme.scheme();
    let taps = state.a11y.taps;
    let count = taps.get();

    let image = SizedBox(Some(64.0), Some(64.0)).child(
        Image(state.a11y.image.clone())
            .fit(ImageFit::Contain)
            .label("Sample gradient"),
    );

    let cell = semantics(tile(scheme.tertiary_container, 160.0, 48.0))
        .label("Battery")
        .value("80 percent")
        .hint("Double tap to open details")
        .merged(true);

    let tappable_tile = semantics(
        GestureDetector(
            container(text("Tap to count").size(13.0))
                .fill(scheme.primary_container)
                .radius(8.0)
                .size_centered(160.0, 48.0),
        )
        .on_tap(move |_state: &mut PlaygroundState| taps.update(|n| *n += 1)),
    )
    .button()
    .label("Increment tile");

    let group = semantics(
        row()
            .child(
                button("One", |_state: &mut PlaygroundState| {})
                    .style(ButtonStyle::Secondary)
                    .small(),
            )
            .child(SizedBox(Some(8.0), None))
            .child(
                button("Two", |_state: &mut PlaygroundState| {})
                    .style(ButtonStyle::Secondary)
                    .small(),
            ),
    )
    .label("Two actions");

    let hidden = semantics(text("Decorative text, hidden from assistive technology").size(12.0))
        .hidden(true);

    let label_only = semantics(tile(scheme.secondary_container, 160.0, 40.0))
        .label("Filters")
        .button();
    let label_and_value = semantics(tile(scheme.secondary_container, 160.0, 40.0))
        .label("All, 8")
        .value("Selected")
        .button();
    let no_role = semantics(tile(scheme.tertiary_container, 160.0, 40.0))
        .label("Volume")
        .value("40 percent");

    Padding(
        EdgeInsets::all(16.0),
        column()
            .child(text("Accessibility fixtures").size(20.0).heading(1))
            .child(caption("\"Accessibility fixtures, heading level 1\""))
            .child(image)
            .child(SizedBox(None, Some(4.0)))
            .child(caption("\"Sample gradient, image\""))
            .child(cell)
            .child(SizedBox(None, Some(4.0)))
            .child(caption(
                "\"Battery, 80 percent, Double tap to open details\" as one node; the \
                 drawn box is not a separate stop",
            ))
            .child(tappable_tile)
            .child(SizedBox(None, Some(4.0)))
            .child(caption(
                "\"Increment tile, button\"; activating it adds one to the counter below",
            ))
            .child(group)
            .child(SizedBox(None, Some(4.0)))
            .child(caption(
                "the group \"Two actions\" and, inside it, the buttons \"One\" and \"Two\" \
                 as separate stops",
            ))
            .child(hidden)
            .child(SizedBox(None, Some(4.0)))
            .child(caption("nothing: the text above is skipped"))
            .child(label_only)
            .child(SizedBox(None, Some(4.0)))
            .child(caption("\"Filters, button\""))
            .child(label_and_value)
            .child(SizedBox(None, Some(4.0)))
            .child(caption(
                "the label \"All, 8\", the value \"Selected\" and the button role, all three",
            ))
            .child(no_role)
            .child(SizedBox(None, Some(4.0)))
            .child(caption("the label \"Volume\" and the value \"40 percent\""))
            .child(text(format!("Taps: {count}")).size(14.0))
            .child(SizedBox(None, Some(24.0)))
            .child(adjustable(state))
            .child(SizedBox(None, Some(24.0)))
            .child(activation(state))
            .child(SizedBox(None, Some(24.0)))
            .child(frust::component(FloatedSurfaces))
            .child(SizedBox(None, Some(24.0)))
            .child(frust::component(CoveredControls)),
    )
}

/// How far below the anchor the float is drawn, in logical px.
const FLOAT_OFFSET: f64 = 120.0;

/// The page room between the anchor and "Under the float": inside the float's drawn place.
const UNDER_GAP: f64 = 128.0;

/// The "Floated surfaces" section: see items 19 to 22 of the [module docs](self).
struct FloatedSurfaces;

/// What the section keeps between builds.
struct FloatedState {
    /// Activations of "Float one", "Float two" and "Under the float".
    counts: [u32; 3],
    /// The "Show float" check box.
    show: bool,
    /// What the float's `visible_when` predicate reads; set by the check box handler.
    visible: Rc<Cell<bool>>,
    /// The text field's content.
    field: String,
}

impl Component for FloatedSurfaces {
    type State = FloatedState;

    fn init(&self) -> FloatedState {
        FloatedState {
            counts: [0; 3],
            show: true,
            visible: Rc::new(Cell::new(true)),
            field: "select me".to_string(),
        }
    }

    fn build(&self, state: &mut FloatedState) -> impl View<FloatedState> {
        let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
        let scheme = theme.scheme();
        let muted = scheme.on_surface_variant;

        let anchor = semantics(
            container(text("Float anchor").size(13.0))
                .fill(scheme.tertiary_container)
                .radius(8.0)
                .size_centered(160.0, 48.0),
        )
        .label("Float anchor");

        let surface = container(Padding(
            EdgeInsets::all(6.0),
            row::<FloatedState>()
                .gap(8.0)
                .child(
                    button("Float one", |state: &mut FloatedState| state.counts[0] += 1)
                        .style(ButtonStyle::Primary)
                        .small(),
                )
                .child(
                    button("Float two", |state: &mut FloatedState| state.counts[1] += 1)
                        .style(ButtonStyle::Primary)
                        .small(),
                ),
        ))
        .fill(scheme.surface_container_high)
        .border(scheme.outline, 1.0)
        .radius(8.0);
        let flag = Rc::clone(&state.visible);
        let floated = overlay_portal(anchor)
            .overlay(Some(surface))
            .placement(OverlayPlacement::on(OverlaySide::Bottom).offset(FLOAT_OFFSET))
            .visible_when(move || flag.get());

        let toggle = Rc::clone(&state.visible);
        let [one, two, under] = state.counts;
        column::<FloatedState>()
            .child(text("Floated surfaces").size(16.0).heading(2))
            .child(caption("\"Floated surfaces, heading level 2\""))
            .child(floated)
            .child(SizedBox(None, Some(UNDER_GAP)))
            .child(
                button("Under the float", |state: &mut FloatedState| {
                    state.counts[2] += 1
                })
                .style(ButtonStyle::Secondary)
                .small(),
            )
            .child(SizedBox(None, Some(8.0)))
            .child(checkbox(
                state.show,
                "Show float",
                move |state: &mut FloatedState, on| {
                    state.show = on;
                    toggle.set(on);
                    request_repaint();
                },
            ))
            .child(
                text(format!(
                    "Float one: {one} \u{b7} Float two: {two} \u{b7} Under the float: {under}"
                ))
                .size(14.0),
            )
            .child(caption(
                "\"Float one, button\" and \"Float two, button\" are published at their drawn \
                 place 120 pt below \"Float anchor\"; \"Under the float\" is still in the \
                 tree while the float covers it, and activating it through accessibility raises \
                 its own counter",
            ))
            .child(
                text_input(
                    state.field.clone(),
                    |state: &mut FloatedState, next: String| state.field = next,
                )
                .placeholder("Selectable text"),
            )
            .child(SizedBox(None, Some(4.0)))
            .child(
                text("Select text to raise the toolbar")
                    .size(11.0)
                    .color(muted),
            )
    }
}

/// Room between the cover's anchor and the first covered control, which is also how far below
/// the anchor the cover float starts, so the float's top meets the first control's top.
const COVER_GAP: f64 = 8.0;

/// Height of the cover float: it holds the centre of each covered control and ends above
/// "Other radio".
const COVER_H: f64 = 100.0;

/// Width of the cover float and of the covered controls' column.
const COVER_W: f64 = 220.0;

/// The "Covered controls" section: see items 23 and 24 of the [module docs](self).
struct CoveredControls;

/// What the section keeps between builds.
struct CoveredState {
    /// Activations of the "Cover" button.
    cover: u32,
    /// The "Covered check" check box.
    check: bool,
    /// Whether "Covered radio" (and not "Other radio") is the selected one.
    covered_radio: bool,
    /// Activations of "Covered icon".
    icon: u32,
    /// The "Show cover" check box.
    show: bool,
    /// What the float's `visible_when` predicate reads; set by the check box handler.
    visible: Rc<Cell<bool>>,
}

impl Component for CoveredControls {
    type State = CoveredState;

    fn init(&self) -> CoveredState {
        CoveredState {
            cover: 0,
            check: false,
            covered_radio: false,
            icon: 0,
            show: true,
            visible: Rc::new(Cell::new(true)),
        }
    }

    fn build(&self, state: &mut CoveredState) -> impl View<CoveredState> {
        let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
        let scheme = theme.scheme();

        let anchor = semantics(
            container(text("Cover anchor").size(13.0))
                .fill(scheme.tertiary_container)
                .radius(8.0)
                .size_centered(COVER_W, 32.0),
        )
        .label("Cover anchor");
        let cover = SizedBox(Some(COVER_W), Some(COVER_H)).child(
            button("Cover", |state: &mut CoveredState| state.cover += 1)
                .style(ButtonStyle::Primary),
        );
        let flag = Rc::clone(&state.visible);
        let floated = overlay_portal(anchor)
            .overlay(Some(cover))
            .placement(OverlayPlacement::on(OverlaySide::Bottom).offset(COVER_GAP))
            .visible_when(move || flag.get());

        let toggle = Rc::clone(&state.visible);
        let on_off = if state.check { "on" } else { "off" };
        let which = if state.covered_radio {
            "covered"
        } else {
            "other"
        };
        column::<CoveredState>()
            .child(text("Covered controls").size(16.0).heading(2))
            .child(caption("\"Covered controls, heading level 2\""))
            .child(floated)
            .child(SizedBox(None, Some(COVER_GAP)))
            .child(checkbox(
                state.check,
                "Covered check",
                |state: &mut CoveredState, on| state.check = on,
            ))
            .child(SizedBox(None, Some(8.0)))
            .child(
                radio(state.covered_radio, "Covered radio")
                    .on_select(|state: &mut CoveredState| state.covered_radio = true),
            )
            .child(SizedBox(None, Some(8.0)))
            .child(icon_button(
                icons::SEARCH,
                "Covered icon",
                |state: &mut CoveredState| state.icon += 1,
            ))
            .child(SizedBox(None, Some(8.0)))
            .child(
                radio(!state.covered_radio, "Other radio")
                    .on_select(|state: &mut CoveredState| state.covered_radio = false),
            )
            .child(SizedBox(None, Some(8.0)))
            .child(checkbox(
                state.show,
                "Show cover",
                move |state: &mut CoveredState, on| {
                    state.show = on;
                    toggle.set(on);
                    request_repaint();
                },
            ))
            .child(
                text(format!(
                    "Cover: {} \u{b7} Check: {on_off} \u{b7} Radio: {which} \u{b7} Icon: {}",
                    state.cover, state.icon
                ))
                .size(14.0),
            )
            .child(caption(
                "\"Covered check\", \"Covered radio\" and \"Covered icon\" lie under the \
                 \"Cover\" button: activating one through accessibility changes its own readout \
                 and leaves Cover at 0, while a finger on the same place raises Cover",
            ))
    }
}

/// A visible value line: what the gate runner compares the spoken value against.
fn readout(content: String) -> impl View<PlaygroundState> + use<> {
    column()
        .child(text(content).size(14.0))
        .child(SizedBox(None, Some(4.0)))
}

/// A control at the fixture width.
fn sized<V: View<PlaygroundState>>(control: V) -> impl View<PlaygroundState> {
    SizedBox(Some(CONTROL_W), None).child(control)
}

/// A whole-number percentage of a `0.0..=1.0` value.
fn percent(value: f64) -> i64 {
    (value * 100.0).round() as i64
}

/// `value` rounded to hundredths, without a negative zero (which would print as `-0.00`).
fn hundredths(value: f64) -> f64 {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// The spoken and shown exposure value, for example `+0.35 EV`.
fn ev_text(ev: f64) -> String {
    format!("{ev:+.2} EV")
}

/// The colour of `degrees` on a hue wheel, at high saturation.
fn hue_color(degrees: f64) -> Color {
    let sector = degrees.rem_euclid(360.0) / 60.0;
    let chroma = 0.85;
    let x = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let channel = |c: f64| ((c + 0.1) * 255.0).round() as u8;
    Color::from_rgb8(channel(r), channel(g), channel(b))
}

/// The centre of tone-curve point `index` at `value` (`0..=100`) in a canvas of `size`.
fn tone_point(index: usize, value: i32, size: Size) -> Point {
    let x = size.width * (index as f64 + 1.0) / 4.0;
    let band = size.height - 2.0 * TONE_PAD;
    Point::new(x, TONE_PAD + band * (1.0 - f64::from(value) / 100.0))
}

/// The hue strip's paint closure: the spectrum in 36 bands, and a marker at `hue` degrees.
fn paint_hue_strip(hue: i32) -> impl Fn(&mut dyn PaintScene, Size, &PaintCtx) + 'static {
    move |scene: &mut dyn PaintScene, size: Size, _ctx: &PaintCtx| {
        let bands = 36;
        let band_w = size.width / f64::from(bands);
        for i in 0..bands {
            let degrees = 360.0 * (f64::from(i) + 0.5) / f64::from(bands);
            scene.fill_rect(
                Point::new(band_w * f64::from(i), 0.0),
                Size::new(band_w + 0.5, size.height),
                hue_color(degrees),
            );
        }
        let marker_x = size.width * f64::from(hue) / 360.0;
        scene.fill_rect(
            Point::new((marker_x - 2.0).max(0.0), 0.0),
            Size::new(4.0, size.height),
            Color::WHITE,
        );
    }
}

/// The tone curve's paint closure: a line from the bottom-left corner through the three
/// points to the top-right one, and a handle on each point. `colors` is the background, the
/// line and the handles.
fn paint_tone_curve(
    values: [i32; 3],
    colors: [Color; 3],
) -> impl Fn(&mut dyn PaintScene, Size, &PaintCtx) + 'static {
    let [track, ink, handle] = colors;
    move |scene: &mut dyn PaintScene, size: Size, _ctx: &PaintCtx| {
        scene.fill_rounded_rect(Point::ZERO, size, 8.0, track);
        let mut from = Point::new(0.0, size.height - TONE_PAD);
        for (index, &value) in values.iter().enumerate() {
            let to = tone_point(index, value, size);
            scene.stroke_line(from, to, 2.0, ink);
            from = to;
        }
        scene.stroke_line(from, Point::new(size.width, TONE_PAD), 2.0, ink);
        for (index, &value) in values.iter().enumerate() {
            let at = tone_point(index, value, size);
            scene.fill_rounded_rect(
                Point::new(at.x - 8.0, at.y - 8.0),
                Size::new(16.0, 16.0),
                8.0,
                handle,
            );
        }
    }
}

/// The "Activation" section: see items 15 and 16 of the [module docs](self).
fn activation(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
    let scheme = theme.scheme();
    let a11y = &state.a11y;
    let (sends, hints, last_key, plain) = (
        a11y.key_sends,
        a11y.hints_shown,
        a11y.last_key,
        a11y.plain_taps,
    );

    let key_tile = container(text("Arrow up").size(13.0))
        .fill(scheme.primary_container)
        .radius(8.0)
        .size_centered(160.0, 48.0);
    let key = semantics(
        GestureDetector(key_tile).on_tap(move |_state: &mut PlaygroundState| {
            hints.update(|n| *n += 1);
            last_key.set("tap");
        }),
    )
    .button()
    .label("Arrow up")
    .hint("Hold or drag to repeat")
    .on_click(move |_state: &mut PlaygroundState| {
        sends.update(|n| *n += 1);
        last_key.set("activation");
    });

    let plain_tile = container(text("Plain tile").size(13.0))
        .fill(scheme.secondary_container)
        .radius(8.0)
        .size_centered(160.0, 48.0);
    let plain_node = semantics(GestureDetector(plain_tile).on_tap(
        move |_state: &mut PlaygroundState| {
            plain.update(|n| *n += 1);
        },
    ))
    .label("Plain tile");

    let letter = a11y.letter;
    let letter_tile = container(text("Letter E").size(13.0))
        .fill(scheme.primary_container)
        .radius(8.0)
        .size_centered(160.0, 48.0);
    let letter_key = semantics(letter_tile)
        .button()
        .label("Letter E")
        .on_click(move |_state: &mut PlaygroundState| letter.set("E"))
        .custom_action(1, "Send É", move |_state: &mut PlaygroundState| {
            letter.set("É")
        })
        .custom_action(2, "Send È", move |_state: &mut PlaygroundState| {
            letter.set("È")
        });

    let selectable =
        rich_text([span("Frust selectable text: the quick brown fox.")]).selectable(true);

    column()
        .child(text("Activation").size(16.0).heading(2))
        .child(caption("\"Activation, heading level 2\""))
        .child(key)
        .child(SizedBox(None, Some(4.0)))
        .child(readout(format!(
            "Key sends: {} \u{b7} Hints shown: {} \u{b7} Last: {}",
            sends.get(),
            hints.get(),
            last_key.get()
        )))
        .child(caption(
            "\"Arrow up, button\"; double-tap sends the key; a finger tap only shows the hint",
        ))
        .child(plain_node)
        .child(SizedBox(None, Some(4.0)))
        .child(readout(format!("Plain tile taps: {}", plain.get())))
        .child(caption(
            "\"Plain tile\" with no Click advertised; activation is whatever the platform \
             falls back to",
        ))
        .child(letter_key)
        .child(SizedBox(None, Some(4.0)))
        .child(readout(format!("Last key: {}", letter.get())))
        .child(caption(
            "\"Letter E, button, actions available: Send É, Send È\"",
        ))
        .child(selectable)
        .child(SizedBox(None, Some(4.0)))
        .child(caption(
            "\"Selectable text: Copy and Select all are offered as actions\"",
        ))
}

/// The "Adjustable controls" section: see items 9 to 14 of the [module docs](self).
fn adjustable(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
    let scheme = theme.scheme();
    let a11y = &state.a11y;
    let last = a11y.last_adjust;

    let brightness = a11y.brightness;
    let brightness_value = brightness.get();
    let brightness_slider = slider(
        brightness_value,
        move |_state: &mut PlaygroundState, v: f64| {
            let v = hundredths(v);
            brightness.set(v);
            last.set(format!("Brightness {} percent", percent(v)));
        },
    )
    .label("Brightness");

    let exposure = a11y.exposure;
    let ev = exposure.get();
    let exposure_slider = slider(
        (ev + EV_SPAN) / (2.0 * EV_SPAN),
        move |_state: &mut PlaygroundState, v: f64| {
            let ev = hundredths(v * 2.0 * EV_SPAN - EV_SPAN);
            exposure.set(ev);
            last.set(format!("Exposure {}", ev_text(ev)));
        },
    )
    .label("Exposure")
    .step(EV_STEP / (2.0 * EV_SPAN))
    .value_text(ev_text(ev));

    let hue = a11y.hue;
    let hue_value = hue.get();
    let step_hue = move |delta: i32| {
        let next = (hue.get_untracked() + delta).clamp(0, 360);
        hue.set(next);
        last.set(format!("Hue {next} degrees"));
    };
    let hue_strip = canvas(paint_hue_strip(hue_value))
        .size(Size::new(CONTROL_W, 40.0))
        .repaint_key(hue_value);
    let hue_control = semantics(hue_strip)
        .slider()
        .label("Hue")
        .value(format!("{hue_value} degrees"))
        .numeric_value(f64::from(hue_value), 0.0, 360.0)
        .step(f64::from(HUE_STEP))
        .on_increment(move |_state: &mut PlaygroundState| step_hue(HUE_STEP))
        .on_decrement(move |_state: &mut PlaygroundState| step_hue(-HUE_STEP));

    let tone = a11y.tone;
    let tone_values = tone.get();
    let tone_curve = canvas(paint_tone_curve(
        tone_values,
        [
            scheme.surface_container_high,
            scheme.outline,
            scheme.primary,
        ],
    ))
    .size(TONE_SIZE)
    .semantics(move |nodes, size| {
        for (index, (&name, &value)) in TONE_NAMES.iter().zip(tone_values.iter()).enumerate() {
            let at = tone_point(index, value, size);
            let half = TONE_HIT / 2.0;
            let rect = Rect::new(at.x - half, at.y - half, at.x + half, at.y + half);
            nodes.node(Role::Slider, rect, |node| {
                node.set_label(name);
                node.set_value(value.to_string());
                node.set_numeric_value(f64::from(value));
                node.set_min_numeric_value(0.0);
                node.set_max_numeric_value(100.0);
                node.set_numeric_value_step(1.0);
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            });
        }
    })
    .on_semantics_action(
        move |_state: &mut PlaygroundState, index: usize, routed: &SemanticsAction| {
            let delta = match routed.action {
                Action::Increment => 1,
                Action::Decrement => -1,
                _ => return false,
            };
            let Some(&name) = TONE_NAMES.get(index) else {
                return false;
            };
            let mut values = tone.get_untracked();
            values[index] = (values[index] + delta).clamp(0, 100);
            let value = values[index];
            tone.set(values);
            last.set(format!("{name} {value}"));
            true
        },
    )
    .repaint_key(tone_values);

    let rating = a11y.rating;
    let rating_value = rating.get();
    let tenths = (rating_value * 10.0).round() as i64;
    let rating_slider =
        frust_material::slider(rating_value, move |_state: &mut PlaygroundState, v: f64| {
            rating.set(v);
            last.set(format!("Rating {} of 10", (v * 10.0).round() as i64));
        })
        .divisions(10)
        .label(format!("{tenths} of 10"));

    let span = a11y.span;
    let span_value = span.get();
    let span_slider = frust_material::range_slider(
        span_value,
        move |_state: &mut PlaygroundState, next: SliderRange| {
            span.set(next);
            last.set(format!(
                "Range {} to {} percent",
                percent(next.start),
                percent(next.end)
            ));
        },
    )
    .semantic_labels("Range start", "Range end");

    let disabled_slider =
        frust_material::slider(0.5, |_state: &mut PlaygroundState, _v: f64| {}).enabled(false);

    let [shadows, midtones, highlights] = tone_values;
    column()
        .child(text("Adjustable controls").size(16.0).heading(2))
        .child(caption("\"Adjustable controls, heading level 2\""))
        .child(caption(
            "on macOS, VoiceOver speaks the percent of the range for a control with a value \
             text, not the text",
        ))
        .child(sized(brightness_slider))
        .child(readout(format!(
            "Brightness: {} percent",
            percent(brightness_value)
        )))
        .child(caption(
            "\"Brightness, 40 percent, slider\"; one step is 5 percent",
        ))
        .child(sized(exposure_slider))
        .child(readout(format!("Exposure: {}", ev_text(ev))))
        .child(caption(
            "\"Exposure, +0.35 EV\"; one step up reads \"+0.40 EV\" (VoiceOver on macOS \
             speaks the percent of the range instead)",
        ))
        .child(hue_control)
        .child(SizedBox(None, Some(4.0)))
        .child(readout(format!("Hue: {hue_value} degrees")))
        .child(caption(
            "\"Hue, 210 degrees, slider\"; one step is 5 degrees, and it stops at 0 and 360 \
             (VoiceOver on macOS speaks the percent of the range instead, 58.3%)",
        ))
        .child(tone_curve)
        .child(SizedBox(None, Some(4.0)))
        .child(readout(format!(
            "Shadows: {shadows}  Midtones: {midtones}  Highlights: {highlights}"
        )))
        .child(caption(
            "three sliders in one drawing, \"Shadows, 25\", \"Midtones, 50\" and \
             \"Highlights, 75\", each reached at its handle; one step is 1 and moves only \
             that point (VoiceOver on macOS speaks the percent of the range instead, 50% for \
             Midtones)",
        ))
        .child(text("Material discrete").size(12.0))
        .child(sized(rating_slider))
        .child(readout(format!("Rating: {tenths} of 10")))
        .child(caption(
            "a slider with the value \"3 of 10\"; one step is one division, \"4 of 10\" \
             (VoiceOver on macOS speaks the percent of the range instead)",
        ))
        .child(text("Material range").size(12.0))
        .child(sized(span_slider))
        .child(readout(format!(
            "Range: {} to {} percent",
            percent(span_value.start),
            percent(span_value.end)
        )))
        .child(caption(
            "two sliders, \"Range start, 20 percent\" and \"Range end, 80 percent\"; one step \
             is 5 percent, and neither thumb passes the other",
        ))
        .child(text("Material disabled").size(12.0))
        .child(sized(disabled_slider))
        .child(readout("Disabled: 50 percent".to_string()))
        .child(caption(
            "a slider at 50 percent that is dimmed (unavailable); stepping it does nothing",
        ))
        .child(text(format!("Last adjust: {}", last.get())).size(14.0))
}

/// Headless drive of the Activation section through the real rebuild, layout, paint and event
/// pipeline, with no window and no GPU.
#[cfg(test)]
mod tests {
    use std::any::Any;

    use frust::AnyView;
    use frust::authoring::{ActionData, NodeId, PaintScene, Size};
    use frust_core::{
        FrameTime, InputEvent, PointerButton, PointerEvent, PointerPhase, RenderRoot,
    };
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use kurbo::Point;
    use peniko::Color;
    use reactive_graph::owner::Owner;

    use super::*;
    use crate::pages;

    /// A paint target that records nothing: the tests read state and layout, not pixels.
    struct Blank;

    impl PaintScene for Blank {
        fn fill_rect(&mut self, _: Point, _: Size, _: Color) {}
        fn draw_text(&mut self, _: Point, _: &str) {}
    }

    /// The page mounted alone in a window tall enough to show all of it.
    struct Harness {
        root: RenderRoot<PlaygroundState, AnyView<PlaygroundState>>,
        state: PlaygroundState,
        tcx: TextContext,
        t_ms: u64,
        _owner: Owner,
    }

    impl Harness {
        fn new() -> Self {
            let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
            let owner = Owner::new();
            owner.set();
            let mut harness = Harness {
                root: RenderRoot::new(),
                state: PlaygroundState::new(),
                tcx: TextContext::new(),
                t_ms: 0,
                _owner: owner,
            };
            harness.frames(3);
            harness
        }

        /// `count` frames of 16 ms each: rebuild, layout, paint.
        fn frames(&mut self, count: usize) {
            let index = pages::section_index_for("a11y").expect("a11y is a known section");
            let mut logic = |s: &mut PlaygroundState| pages::current(index, s);
            for _ in 0..count {
                self.t_ms += 16;
                self.root.rebuild(&mut logic, &mut self.state);
                let tcx_any: &mut dyn Any = &mut self.tcx;
                self.root
                    .layout_with_text(Size::new(390.0, 4000.0), tcx_any);
                self.root
                    .paint(&mut Blank, FrameTime::from_nanos(self.t_ms * 1_000_000));
            }
        }

        fn pointer(&mut self, phase: PointerPhase, at: Point) {
            self.root.event(
                &mut self.state,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: at,
                    button: PointerButton::Primary,
                }),
            );
        }

        /// The node with `role` and `label`: its id, whether it advertises Click, and the
        /// centre of its bounds.
        fn node(&self, role: Role, label: &str) -> (NodeId, bool, Point) {
            let update = self.root.semantics();
            let (id, node) = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == role && n.label() == Some(label))
                .unwrap_or_else(|| panic!("no {role:?} node labelled {label}"));
            let b = node.bounds().expect("the node has bounds");
            (
                *id,
                node.supports_action(Action::Click),
                Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0),
            )
        }
    }

    #[test]
    fn activation_sends_the_key_and_a_finger_tap_only_shows_the_hint() {
        let mut h = Harness::new();
        let a11y = h.state.a11y.clone();
        let (id, clickable, centre) = h.node(Role::Button, "Arrow up");
        assert!(clickable, "the key advertises Click");

        let outcome = h
            .root
            .perform_accessibility_action(&mut h.state, id, Action::Click);
        assert!(outcome.handled, "{outcome:?}");
        h.frames(3);
        assert_eq!(a11y.key_sends.get_untracked(), 1);
        assert_eq!(a11y.hints_shown.get_untracked(), 0);
        assert_eq!(a11y.last_key.get_untracked(), "activation");

        h.pointer(PointerPhase::Down, centre);
        h.pointer(PointerPhase::Up, centre);
        h.frames(3);
        assert_eq!(a11y.key_sends.get_untracked(), 1);
        assert_eq!(a11y.hints_shown.get_untracked(), 1);
        assert_eq!(a11y.last_key.get_untracked(), "tap");
    }

    #[test]
    fn the_letter_key_offers_two_custom_actions_and_each_sets_the_readout() {
        let mut h = Harness::new();
        let a11y = h.state.a11y.clone();
        let (id, clickable, _) = h.node(Role::Button, "Letter E");
        assert!(clickable, "the key still advertises Click");
        let offered: Vec<(i32, String)> = h
            .root
            .semantics()
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .expect("the key is published")
            .1
            .custom_actions()
            .iter()
            .map(|a| (a.id, a.description.to_string()))
            .collect();
        assert_eq!(
            offered,
            vec![(1, "Send É".to_string()), (2, "Send È".to_string())]
        );

        let outcome = h.root.perform_accessibility_action_with_data(
            &mut h.state,
            id,
            Action::CustomAction,
            Some(ActionData::CustomAction(2)),
        );
        assert!(outcome.handled, "{outcome:?}");
        h.frames(3);
        assert_eq!(a11y.letter.get_untracked(), "È");
    }

    #[test]
    fn the_plain_tile_advertises_no_click() {
        let h = Harness::new();
        let update = h.root.semantics();
        let plain = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Plain tile"))
            .expect("the plain tile is published");
        assert!(!plain.1.supports_action(Action::Click));
    }

    /// The bounds of the node with `role` and `label`, if it is published.
    fn bounds_of(h: &Harness, role: Role, label: &str) -> Option<kurbo::Rect> {
        h.root
            .semantics()
            .nodes
            .iter()
            .find(|(_, n)| n.role() == role && n.label() == Some(label))
            .map(|(_, n)| {
                let b = n.bounds().expect("the node has bounds");
                kurbo::Rect::new(b.x0, b.y0, b.x1, b.y1)
            })
    }

    #[test]
    fn the_float_buttons_are_published_where_they_are_drawn_and_only_while_shown() {
        let mut h = Harness::new();
        // A show, hide or move is republished one frame after the paint that changed it.
        h.frames(2);
        let anchor = {
            let update = h.root.semantics();
            let (_, node) = update
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some("Float anchor"))
                .expect("the anchor is published");
            let b = node.bounds().expect("the anchor has bounds");
            kurbo::Rect::new(b.x0, b.y0, b.x1, b.y1)
        };
        for name in ["Float one", "Float two"] {
            let b = bounds_of(&h, Role::Button, name)
                .unwrap_or_else(|| panic!("{name} is published while the float is shown"));
            assert!(
                b.y0 >= anchor.y1 + FLOAT_OFFSET,
                "{name} is drawn away from its anchor: {b:?} vs {anchor:?}"
            );
        }

        let (check, _, _) = h.node(Role::CheckBox, "Show float");
        let outcome = h
            .root
            .perform_accessibility_action(&mut h.state, check, Action::Click);
        assert!(outcome.handled, "{outcome:?}");
        h.frames(4);
        for name in ["Float one", "Float two"] {
            assert!(
                bounds_of(&h, Role::Button, name).is_none(),
                "{name} is gone once the float is hidden"
            );
        }
        assert!(
            bounds_of(&h, Role::Button, "Under the float").is_some(),
            "the covered button is reachable again"
        );
    }

    #[test]
    fn a_tap_on_a_float_button_counts_it_and_not_the_button_under_it() {
        let mut h = Harness::new();
        h.frames(2);
        let (_, _, one) = h.node(Role::Button, "Float one");
        h.pointer(PointerPhase::Down, one);
        h.pointer(PointerPhase::Up, one);
        h.frames(3);
        let line = h
            .root
            .semantics()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value().map(str::to_string))
            .find(|v| v.starts_with("Float one:"))
            .expect("the status line is published");
        assert_eq!(
            line,
            "Float one: 1 \u{b7} Float two: 0 \u{b7} Under the float: 0"
        );
    }

    #[test]
    fn an_accessibility_click_on_the_covered_button_counts_it_and_neither_float_button() {
        let mut h = Harness::new();
        h.frames(2);
        let (under, advertises, _) = h.node(Role::Button, "Under the float");
        assert!(
            advertises,
            "the covered button is in the tree and clickable"
        );
        let outcome = h
            .root
            .perform_accessibility_action(&mut h.state, under, Action::Click);
        assert!(outcome.handled, "{outcome:?}");
        h.frames(3);
        let line = h
            .root
            .semantics()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value().map(str::to_string))
            .find(|v| v.starts_with("Float one:"))
            .expect("the status line is published");
        assert_eq!(
            line,
            "Float one: 0 \u{b7} Float two: 0 \u{b7} Under the float: 1"
        );
    }

    /// The page's status line starting with `prefix`.
    fn status(h: &Harness, prefix: &str) -> String {
        h.root
            .semantics()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value().map(str::to_string))
            .find(|v| v.starts_with(prefix))
            .unwrap_or_else(|| panic!("no status line starting {prefix}"))
    }

    const COVERED: [(Role, &str); 3] = [
        (Role::CheckBox, "Covered check"),
        (Role::RadioButton, "Covered radio"),
        (Role::Button, "Covered icon"),
    ];

    #[test]
    fn the_cover_float_contains_the_centre_of_each_covered_control() {
        let mut h = Harness::new();
        h.frames(2);
        let cover = bounds_of(&h, Role::Button, "Cover").expect("the cover is published");
        for (role, name) in COVERED {
            let (_, advertises, centre) = h.node(role, name);
            assert!(advertises, "{name} advertises Click");
            assert!(
                cover.contains(kurbo::Point::new(centre.x, centre.y)),
                "{name} centre {centre:?} lies under {cover:?}"
            );
        }
        let (_, _, other) = h.node(Role::RadioButton, "Other radio");
        assert!(!cover.contains(kurbo::Point::new(other.x, other.y)));
    }

    #[test]
    fn an_accessibility_click_on_a_covered_control_changes_its_readout_not_the_cover() {
        let mut h = Harness::new();
        h.frames(2);
        for (role, name) in COVERED {
            let (id, _, _) = h.node(role, name);
            let outcome = h
                .root
                .perform_accessibility_action(&mut h.state, id, Action::Click);
            assert!(outcome.handled, "{name}: {outcome:?}");
            h.frames(3);
        }
        assert_eq!(
            status(&h, "Cover:"),
            "Cover: 0 \u{b7} Check: on \u{b7} Radio: covered \u{b7} Icon: 1"
        );
    }

    #[test]
    fn a_tap_at_a_covered_control_raises_the_cover_and_leaves_the_control() {
        let mut h = Harness::new();
        h.frames(2);
        for (n, (role, name)) in COVERED.into_iter().enumerate() {
            let (_, _, centre) = h.node(role, name);
            h.pointer(PointerPhase::Down, centre);
            h.pointer(PointerPhase::Up, centre);
            h.frames(3);
            assert_eq!(
                status(&h, "Cover:"),
                format!(
                    "Cover: {} \u{b7} Check: off \u{b7} Radio: other \u{b7} Icon: 0",
                    n + 1
                ),
                "after a tap on {name}"
            );
        }
    }

    #[test]
    fn with_the_cover_hidden_its_node_is_gone_and_a_tap_reaches_the_control() {
        let mut h = Harness::new();
        h.frames(2);
        let (show, _, _) = h.node(Role::CheckBox, "Show cover");
        let outcome = h
            .root
            .perform_accessibility_action(&mut h.state, show, Action::Click);
        assert!(outcome.handled, "{outcome:?}");
        h.frames(4);
        assert!(bounds_of(&h, Role::Button, "Cover").is_none());
        for (role, name) in COVERED {
            let (_, _, centre) = h.node(role, name);
            h.pointer(PointerPhase::Down, centre);
            h.pointer(PointerPhase::Up, centre);
            h.frames(3);
        }
        assert_eq!(
            status(&h, "Cover:"),
            "Cover: 0 \u{b7} Check: on \u{b7} Radio: covered \u{b7} Icon: 1"
        );
    }
}
