//! The "Floats" section: the fixture for how an `overlay_portal` float behaves
//! while its page is covered by another route.
//!
//! Three bands sit on the page, each with a float above it:
//!
//! * **F1**: a row of three chips floated with the default behaviour. While
//!   the page is covered (by a sheet route or an opaque page) the float is
//!   neither painted nor hit-tested; it returns when the route pops.
//! * **F2**: the same row with `keep_when_covered(true)`: it stays drawn above
//!   a transparent route (the sheet) and its chips take taps there. Under an
//!   opaque page this page is not painted at rest, so F2 is not drawn there
//!   either; it can show during the push and pop transitions.
//! * **F3**: a float gated by `visible_when`, driven by the "Show F3" check
//!   box. The handler flips a shared cell and requests a repaint; nothing is
//!   rebuilt, so the float's content is built once and its build count, shown
//!   in the status block, stays at 1 however often the box is flipped.
//!
//! "Open sheet" pushes a transparent route (a scrim and a panel) on the root
//! navigator, "Push opaque page" an opaque one; both cover this page, which is
//! what the floats react to. The status block shows the taps per chip row, the
//! F3 content's build count and whether this page is reachable, read from the
//! [`PageReach`] captured while building.
//!
//! The Material `switch` carries no accessibility label, so the F3 control is
//! a labelled check box. Every control is found by its label: `F1 chip A/B/C`,
//! `F2 chip A/B/C`, `Show F3`, `Open sheet`, `Push opaque page`, and on the
//! pushed routes `Close sheet` and `Pop page`.

use std::cell::Cell;
use std::rc::Rc;

use frust::{
    Align, Alignment, ButtonStyle, Color, Component, EdgeInsets, NavigatorController,
    OverlayPlacement, OverlaySide, Padding, PageReach, SizedBox, Theme, View, button, checkbox,
    colored_box, column, container, overlay_portal, request_repaint, row, safe_area, stack, text,
    use_context,
};

use crate::PlaygroundState;

/// The height reserved above each band for its float, in logical px.
const FLOAT_ROOM: f64 = 52.0;

/// A band's height, in logical px.
const BAND_H: f64 = 44.0;

/// A band's width, in logical px.
const BAND_W: f64 = 280.0;

/// The chip letters of the F1 and F2 rows.
const CHIPS: [char; 3] = ['A', 'B', 'C'];

/// The section page: the Floats component, mounted on the section body.
pub fn page(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    frust::component(FloatsPage {
        nav: state.nav.clone(),
    })
}

/// The page's [`Component`]: it owns the tap counters and the F3 switch.
struct FloatsPage {
    nav: NavigatorController<PlaygroundState>,
}

/// What the page keeps between builds.
struct FloatsState {
    /// Taps on the F1 chips and on the F2 chips.
    taps: [u32; 2],
    /// The "Show F3" check box.
    show_f3: bool,
    /// What F3's `visible_when` predicate reads; set by the check box handler.
    f3_visible: Rc<Cell<bool>>,
    /// How many times F3's content was built (mounted).
    f3_builds: Rc<Cell<u32>>,
    /// The reach of this page, captured in build.
    reach: Option<PageReach>,
}

impl Component for FloatsPage {
    type State = FloatsState;

    fn init(&self) -> FloatsState {
        FloatsState {
            taps: [0; 2],
            show_f3: true,
            f3_visible: Rc::new(Cell::new(true)),
            f3_builds: Rc::new(Cell::new(0)),
            reach: None,
        }
    }

    fn build(&self, state: &mut FloatsState) -> impl View<FloatsState> {
        let theme = use_context::<Theme>().unwrap_or_else(Theme::neutral);
        let scheme = theme.scheme();
        let accent = scheme.primary;
        let muted = scheme.on_surface_variant;
        let band_fill = scheme.secondary_container;
        let band_ink = scheme.on_secondary_container;
        let float_fill = scheme.surface_container_high;
        let outline = scheme.outline;

        if let Some(reach) = PageReach::capture() {
            state.reach = Some(reach);
        }
        let reachable = state.reach.as_ref().is_none_or(PageReach::is_reachable);

        let chip_row = |tag: &'static str, index: usize| {
            let mut chips = row::<FloatsState>().gap(8.0);
            for letter in CHIPS {
                chips = chips.child(
                    button(
                        format!("{tag} chip {letter}"),
                        move |state: &mut FloatsState| state.taps[index] += 1,
                    )
                    .style(ButtonStyle::Secondary)
                    .small(),
                );
            }
            container(Padding(EdgeInsets::all(6.0), chips))
                .fill(float_fill)
                .border(outline, 1.0)
                .radius(8.0)
        };
        let band = |label: &'static str| {
            container(Padding(
                EdgeInsets::all(12.0),
                text(label).size(12.0).color(band_ink),
            ))
            .fill(band_fill)
            .radius(8.0)
            .size(BAND_W, BAND_H)
        };

        let f1 = overlay_portal(band("F1 band: hides while covered"))
            .overlay(Some(chip_row("F1", 0)))
            .placement(OverlayPlacement::on(OverlaySide::Top));
        let f2 = overlay_portal(band("F2 band: keep_when_covered"))
            .overlay(Some(chip_row("F2", 1)))
            .placement(OverlayPlacement::on(OverlaySide::Top))
            .keep_when_covered(true);
        let f3_flag = Rc::clone(&state.f3_visible);
        let f3 = overlay_portal(band("F3 band: visible_when"))
            .overlay(Some(frust::component(F3Content {
                builds: Rc::clone(&state.f3_builds),
            })))
            .placement(OverlayPlacement::on(OverlaySide::Top))
            .visible_when(move || f3_flag.get());

        let toggle_flag = Rc::clone(&state.f3_visible);
        let sheet_nav = self.nav.clone();
        let page_nav = self.nav.clone();

        column::<FloatsState>()
            .gap(4.0)
            .child(
                text("Floats under covering routes")
                    .size(14.0)
                    .color(accent),
            )
            .child(
                text(
                    "Each band has a float above it. A covering route hides F1 and its taps; \
                     F2 stays above the sheet and takes taps there, but an opaque page hides \
                     it; F3 follows its switch without a rebuild.",
                )
                .size(12.0)
                .color(muted),
            )
            .child(SizedBox(None, Some(FLOAT_ROOM)))
            .child(f1)
            .child(SizedBox(None, Some(FLOAT_ROOM)))
            .child(f2)
            .child(SizedBox(None, Some(FLOAT_ROOM)))
            .child(f3)
            .child(SizedBox(None, Some(8.0)))
            .child(checkbox(
                state.show_f3,
                "Show F3",
                move |state: &mut FloatsState, on| {
                    state.show_f3 = on;
                    toggle_flag.set(on);
                    request_repaint();
                },
            ))
            .child(
                row::<FloatsState>()
                    .gap(8.0)
                    .child(
                        button("Open sheet", move |_state: &mut FloatsState| {
                            let host = sheet_nav.clone();
                            sheet_nav.push_transparent(move || {
                                frust::component(CoverPage {
                                    nav: host.clone(),
                                    opaque: false,
                                })
                            });
                        })
                        .style(ButtonStyle::Primary)
                        .small(),
                    )
                    .child(
                        button("Push opaque page", move |_state: &mut FloatsState| {
                            let host = page_nav.clone();
                            page_nav.push(move || {
                                frust::component(CoverPage {
                                    nav: host.clone(),
                                    opaque: true,
                                })
                            });
                        })
                        .style(ButtonStyle::Secondary)
                        .small(),
                    ),
            )
            .child(
                text(format!(
                    "Taps: F1 row {}, F2 row {}",
                    state.taps[0], state.taps[1]
                ))
                .size(12.0)
                .color(accent),
            )
            .child(frust::component(F3Status {
                builds: Rc::clone(&state.f3_builds),
            }))
            .child(
                text(format!(
                    "Page reachable: {}",
                    if reachable { "yes" } else { "no" }
                ))
                .size(12.0)
                .color(accent),
            )
    }
}

/// F3's float content. A component so that `init` runs exactly once, when the
/// content is mounted: it counts that in the shared cell, which a rebuild of
/// the page or a flip of the switch never touches.
struct F3Content {
    builds: Rc<Cell<u32>>,
}

impl Component for F3Content {
    /// The build count at mount.
    type State = u32;

    fn init(&self) -> u32 {
        self.builds.set(self.builds.get() + 1);
        self.builds.get()
    }

    fn build(&self, state: &mut u32) -> impl View<u32> {
        let theme = use_context::<Theme>().unwrap_or_else(Theme::neutral);
        let scheme = theme.scheme();
        container(Padding(
            EdgeInsets::all(10.0),
            text(format!("F3 float (content built {state}x)"))
                .size(12.0)
                .color(scheme.on_surface),
        ))
        .fill(scheme.surface_container_high)
        .border(scheme.outline, 1.0)
        .radius(8.0)
    }
}

/// The status line for F3's build count. A component so its text is read when
/// the line is built, after F3's content (earlier in the column) was mounted.
struct F3Status {
    builds: Rc<Cell<u32>>,
}

impl Component for F3Status {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let theme = use_context::<Theme>().unwrap_or_else(Theme::neutral);
        text(format!("F3 content builds: {}", self.builds.get()))
            .size(12.0)
            .color(theme.scheme().primary)
    }
}

/// The route the buttons push: a scrim and a panel with a close button when
/// transparent, a full surface with a pop button when opaque.
struct CoverPage {
    nav: NavigatorController<PlaygroundState>,
    opaque: bool,
}

impl Component for CoverPage {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let theme = use_context::<Theme>().unwrap_or_else(Theme::neutral);
        let scheme = theme.scheme();
        let nav = self.nav.clone();
        let (title, label) = if self.opaque {
            ("An opaque page covers the Floats page", "Pop page")
        } else {
            ("A sheet covers the Floats page", "Close sheet")
        };
        let backdrop: Color = if self.opaque {
            scheme.surface
        } else {
            scheme.on_surface.with_alpha(0.4)
        };
        let panel = container(Padding(
            EdgeInsets::all(16.0),
            column::<()>()
                .gap(8.0)
                .child(text(title).size(13.0).color(scheme.on_surface))
                .child(
                    button(label, move |_state: &mut ()| nav.pop())
                        .style(ButtonStyle::Primary)
                        .small(),
                ),
        ))
        .fill(scheme.surface_container_high)
        .radius(16.0);
        stack::<()>()
            .child(colored_box().fill(backdrop).expand())
            .child(safe_area(Align(Alignment::BOTTOM_LEFT, panel)))
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::sync::Arc;

    use frust::authoring::PaintScene;
    use frust::{Brightness, Color, Theme, provide_context};
    use frust_core::{
        FrameTime, InputEvent, PointerButton, PointerEvent, PointerPhase, RenderRoot,
    };
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use kurbo::{Point, Size};
    use reactive_graph::owner::Owner;

    use super::*;

    const PHONE: Size = Size::new(390.0, 844.0);

    /// The "Taps: ..." status line of the page.
    fn taps(root: &RenderRoot<PlaygroundState, impl View<PlaygroundState>>) -> String {
        root.semantics()
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .find(|value| value.starts_with("Taps:"))
            .expect("the page publishes its tap line")
            .to_string()
    }

    /// How many published nodes are labelled `{tag} chip ...`.
    fn chips(root: &RenderRoot<PlaygroundState, impl View<PlaygroundState>>, tag: &str) -> usize {
        let prefix = format!("{tag} chip ");
        root.semantics()
            .nodes
            .iter()
            .filter(|(_, node)| node.label().is_some_and(|l| l.starts_with(&prefix)))
            .count()
    }

    /// A tap at `point`, press and release.
    fn tap(root: &mut RenderRoot<PlaygroundState, impl View<PlaygroundState>>, point: Point) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            root.event(
                &mut PlaygroundState::new(),
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: point,
                    button: PointerButton::Primary,
                }),
            );
        }
    }

    /// A scene that keeps the origin of every filled rect.
    #[derive(Default)]
    struct Fills(Vec<Point>);

    impl PaintScene for Fills {
        fn fill_rect(&mut self, origin: Point, _size: Size, _color: Color) {
            self.0.push(origin);
        }
        fn fill_rounded_rect(&mut self, origin: Point, _size: Size, _radius: f64, _color: Color) {
            self.0.push(origin);
        }
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
        fn push_layer(&mut self, _origin: Point, _size: Size, _alpha: f32) {}
        fn pop_layer(&mut self) {}
        fn push_transform(&mut self, _transform: kurbo::Affine) {}
        fn pop_transform(&mut self) {}
    }

    /// The centre of the published node labelled `label`, read from its bounds so
    /// the tap lands on the chip whatever the platform's font metrics.
    fn centre_of(
        root: &RenderRoot<PlaygroundState, impl View<PlaygroundState>>,
        label: &str,
    ) -> Point {
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .unwrap_or_else(|| panic!("a node labelled {label}"));
        let b = node.bounds().expect("the node has bounds");
        Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0)
    }

    /// Whether `fills` holds a rect with its origin in `[from, to)` vertically,
    /// which only a float paints there (the rooms hold no page content).
    fn painted_between(fills: &Fills, from: f64, to: f64) -> bool {
        fills.0.iter().any(|p| p.y >= from && p.y < to)
    }

    #[test]
    fn a_covering_route_hides_f1_and_keeps_f2() {
        let _ = ReactiveRuntime::init(Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let theme = Theme::builder(frust_material::baseline())
            .brightness(Brightness::Light)
            .build();
        provide_context(theme.clone());
        let mut state = PlaygroundState::new();
        let nav = state.nav.clone();
        let mut root = RenderRoot::new();
        root.set_theme(Box::new(theme));
        let mut tcx = TextContext::new();
        let mut now = 0u64;
        // One frame; the rects it filled.
        let mut frame =
            |root: &mut RenderRoot<PlaygroundState, _>, state: &mut PlaygroundState| -> Fills {
                now += 16;
                let mut build = |state: &mut PlaygroundState| {
                    let host = state.clone();
                    frust::navigator(&host.nav.clone(), move || page(&host))
                };
                root.rebuild(&mut build, state);
                let tcx: &mut dyn Any = &mut tcx;
                root.layout_with_text(PHONE, tcx);
                let mut fills = Fills::default();
                root.paint(&mut fills, FrameTime::from_nanos(now * 1_000_000));
                fills
            };

        let open = frame(&mut root, &mut state);
        assert!(painted_between(&open, 60.0, 112.0), "F1 is painted");
        assert!(painted_between(&open, 161.0, 213.0), "F2 is painted");
        // Where a float's first chip sits, read while both rows are published.
        let f1_spot = centre_of(&root, "F1 chip A");
        let f2_spot = centre_of(&root, "F2 chip A");
        tap(&mut root, f1_spot);
        tap(&mut root, f2_spot);
        frame(&mut root, &mut state);
        assert_eq!(taps(&root), "Taps: F1 row 1, F2 row 1");
        assert!(
            root.semantics()
                .nodes
                .iter()
                .any(|(_, n)| n.value() == Some("F3 content builds: 1")),
            "F3's content is built once, however often the page rebuilds"
        );

        nav.push_transparent(|| frust::text("covering route"));
        frame(&mut root, &mut state);
        let covered = frame(&mut root, &mut state);
        assert!(!painted_between(&covered, 60.0, 112.0), "F1 is not painted");
        assert!(painted_between(&covered, 161.0, 213.0), "F2 is painted");
        assert_eq!(chips(&root, "F2"), 3, "F2's chips are read above the sheet");
        assert_eq!(chips(&root, "F1"), 0, "F1's are not");
        tap(&mut root, f1_spot);

        nav.pop();
        frame(&mut root, &mut state);
        let popped = frame(&mut root, &mut state);
        assert!(painted_between(&popped, 60.0, 112.0), "F1 is back");
        assert!(painted_between(&popped, 161.0, 213.0), "F2 is painted");
        assert_eq!(
            taps(&root),
            "Taps: F1 row 1, F2 row 1",
            "the tap on the covered F1 was not counted"
        );

        tap(&mut root, f1_spot);
        frame(&mut root, &mut state);
        assert_eq!(
            taps(&root),
            "Taps: F1 row 2, F2 row 1",
            "popped: F1 takes taps"
        );

        // A full tap on an F2 chip under the transparent route completes: the
        // release reaches the chip on the covered page. The covered page's main
        // tree is not published, so the count is read once the route pops.
        nav.push_transparent(|| frust::text("covering route"));
        frame(&mut root, &mut state);
        let covered = frame(&mut root, &mut state);
        assert!(painted_between(&covered, 161.0, 213.0), "F2 is painted");
        tap(&mut root, f2_spot);
        frame(&mut root, &mut state);
        assert!(!root.is_pointer_captured(), "the tap's release ends it");
        nav.pop();
        frame(&mut root, &mut state);
        frame(&mut root, &mut state);
        assert_eq!(
            taps(&root),
            "Taps: F1 row 2, F2 row 2",
            "the F2 chip tapped under the transparent route counted"
        );
    }
}
