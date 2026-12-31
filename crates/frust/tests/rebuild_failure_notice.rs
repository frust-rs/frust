//! The facade's notice for a root whose build closure or view panicked, read from the retained
//! tree of a root that was poisoned on purpose. The expected panics still print through the
//! default hook.

use std::panic::{AssertUnwindSafe, catch_unwind};

use frust::accesskit::Role;
use frust::authoring::{
    BuildCtx, ChangeFlags, InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerButton,
    PointerEvent, PointerPhase,
};
use frust::{Component, RebuildFailure, RebuildStage, View, WindowEdgeInsets, WindowInsets};
use frust_core::{BoxConstraints, FrameTime, InspectDetail, RenderRoot, TextInspect, Widget};
use frust_scene::GlyphRun;
use frust_text::TextContext;
use kurbo::{Point, Rect, Size};
use peniko::Color;

const PHONE: Size = Size::new(390.0, 844.0);
const SMALL: Size = Size::new(200.0, 120.0);
const GROUND: Color = Color::from_rgb8(0x5A, 0x14, 0x14);

const WHILE_BUILDING: &str = "The UI panicked while building";
const WHILE_REBUILDING: &str = "The UI panicked while rebuilding";
const CLOSING_BUILD: &str = "Nothing was built. The log has the file and line. Restart the app.";
const CLOSING_REBUILD: &str =
    "The previous tree was torn down. The log has the file and line. Restart the app.";

/// The app state: what the next diff panics with, if anything.
#[derive(Default)]
struct App {
    panic_with: Option<String>,
}

struct Leaf;

impl Widget for Leaf {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

struct Page {
    panic_with: Option<String>,
}

impl Page {
    fn check(&self) {
        if let Some(message) = &self.panic_with {
            panic!("{message}");
        }
    }
}

impl View<App> for Page {
    type Element = Leaf;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Leaf {
        self.check();
        Leaf
    }
    fn rebuild(&self, _prev: &Self, _el: &mut Leaf, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        self.check();
        ChangeFlags::NONE
    }
}

fn page(app: &mut App) -> Page {
    Page {
        panic_with: app.panic_with.clone(),
    }
}

#[derive(Default)]
struct Painted {
    glyph_runs: usize,
    fills: Vec<(Point, Size, Color)>,
}

impl PaintScene for Painted {
    fn fill_rect(&mut self, origin: Point, size: Size, color: Color) {
        self.fills.push((origin, size, color));
    }
    fn fill_rounded_rect(&mut self, origin: Point, size: Size, _radius: f64, color: Color) {
        self.fills.push((origin, size, color));
    }
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
    fn draw_glyph_run(&mut self, _run: GlyphRun) {
        self.glyph_runs += 1;
    }
}

struct Poisoned {
    root: RenderRoot<App, Page>,
    app: App,
    text: TextContext,
    size: Size,
}

impl Poisoned {
    /// A root of `size` whose view panicked with `message` at `stage`, showing the notice.
    fn new(stage: RebuildStage, message: &str, size: Size, insets: WindowInsets) -> Self {
        frust::__install_rebuild_failure_notice();
        let mut root = RenderRoot::new();
        root.set_insets(insets);
        let mut app = App::default();
        if stage != RebuildStage::Build {
            root.rebuild(&mut page, &mut app);
        }
        app.panic_with = Some(message.to_string());
        let caught = catch_unwind(AssertUnwindSafe(|| root.rebuild(&mut page, &mut app)));
        assert!(caught.is_err(), "the view's panic reaches the caller");
        root.rebuild(&mut page, &mut app);
        let mut poisoned = Self {
            root,
            app,
            text: TextContext::new(),
            size,
        };
        poisoned.frame();
        poisoned
    }

    fn frame(&mut self) -> Painted {
        self.root.layout_with_text(self.size, &mut self.text);
        let mut painted = Painted::default();
        self.root.paint(&mut painted, FrameTime::ZERO);
        painted
    }

    /// Every laid-out text with its window bounds, in tree order.
    fn texts(&self) -> Vec<(TextInspect, Rect)> {
        self.root
            .inspect()
            .into_iter()
            .filter_map(|node| match node.detail {
                Some(InspectDetail::Text(text)) => Some((text, node.bounds)),
                _ => None,
            })
            .collect()
    }

    fn strings(&self) -> Vec<String> {
        self.texts().into_iter().map(|(t, _)| t.text).collect()
    }

    fn pointer(&mut self, phase: PointerPhase, y: f64) {
        let event = InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(self.size.width / 2.0, y),
            button: PointerButton::Primary,
        });
        self.root.event(&mut self.app, &event);
    }
}

#[test]
fn the_notice_fills_the_offered_size() {
    for size in [PHONE, SMALL] {
        let mut shown = Poisoned::new(RebuildStage::Rebuild, "boom", size, Default::default());
        let window = Rect::from_origin_size(Point::ZERO, size);
        assert_eq!(shown.root.inspect()[0].bounds, window);
        let painted = shown.frame();
        assert!(painted.fills.contains(&(Point::ZERO, size, GROUND)));
        assert!(painted.glyph_runs > 0);
        for (text, bounds) in shown.texts() {
            assert!(!text.overflows_width, "{}", text.text);
            assert!(bounds.x0 >= 16.0 && bounds.x1 <= size.width - 16.0);
        }
    }
}

#[test]
fn both_stages_show_the_heading_the_message_and_the_closing_text() {
    for (stage, heading, closing) in [
        (RebuildStage::Build, WHILE_BUILDING, CLOSING_BUILD),
        (RebuildStage::Rebuild, WHILE_REBUILDING, CLOSING_REBUILD),
    ] {
        let shown = Poisoned::new(stage, "the page broke", PHONE, Default::default());
        assert_eq!(shown.strings(), [heading, "the page broke", closing]);
    }
}

#[test]
fn the_text_stays_inside_the_safe_area() {
    let insets = WindowInsets {
        view_padding: WindowEdgeInsets {
            left: 0.0,
            top: 40.0,
            right: 0.0,
            bottom: 30.0,
        },
        ..WindowInsets::default()
    };
    let shown = Poisoned::new(RebuildStage::Rebuild, "boom", PHONE, insets);
    let texts = shown.texts();
    assert_eq!(texts[0].1.y0, 40.0 + 16.0);
    assert!(texts.iter().all(|(_, b)| b.y1 <= PHONE.height - 30.0));
}

#[test]
fn a_long_message_is_cut_and_the_content_scrolls() {
    let mut shown = Poisoned::new(
        RebuildStage::Rebuild,
        &"x".repeat(5_000),
        SMALL,
        Default::default(),
    );
    let (message, before) = shown.texts().remove(1);
    assert_eq!(message.text, format!("{}...", "x".repeat(1024)));
    assert!(message.lines > 1 && !message.overflows_width);
    assert!(before.height() > SMALL.height);

    shown.pointer(PointerPhase::Down, 100.0);
    shown.pointer(PointerPhase::Move, 70.0);
    shown.pointer(PointerPhase::Move, 20.0);
    shown.pointer(PointerPhase::Up, 20.0);
    shown.frame();
    let (_, after) = shown.texts().remove(1);
    assert!(after.y0 < before.y0, "{} -> {}", before.y0, after.y0);
}

#[test]
fn assistive_technology_reads_the_heading_and_the_message_as_static_text() {
    let shown = Poisoned::new(
        RebuildStage::Rebuild,
        "the page broke",
        PHONE,
        Default::default(),
    );
    let update = shown.root.semantics();
    let labels: Vec<&str> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Label)
        .filter_map(|(_, node)| node.value())
        .collect();
    assert!(labels.contains(&WHILE_REBUILDING), "{labels:?}");
    assert!(labels.contains(&"the page broke"), "{labels:?}");
}

#[test]
fn a_view_that_panics_on_a_rebuild_leaves_the_panic_message_on_screen() {
    frust::__install_rebuild_failure_notice();
    let mut root = RenderRoot::new();
    let mut app = App::default();
    let mut text = TextContext::new();
    root.rebuild(&mut page, &mut app);
    root.rebuild(&mut page, &mut app);
    app.panic_with = Some("index out of bounds: the len is 0".to_string());
    let caught = catch_unwind(AssertUnwindSafe(|| root.rebuild(&mut page, &mut app)));
    assert!(caught.is_err());
    assert_eq!(
        root.rebuild_failure().map(|f: &RebuildFailure| f.during),
        Some(RebuildStage::Rebuild)
    );

    root.rebuild(&mut page, &mut app);
    root.layout_with_text(PHONE, &mut text);
    let mut painted = Painted::default();
    root.paint(&mut painted, FrameTime::ZERO);
    assert!(painted.glyph_runs > 0);
    let shown = root.inspect().into_iter().any(|node| {
        matches!(node.detail, Some(InspectDetail::Text(t)) if t.text == "index out of bounds: the len is 0")
    });
    assert!(shown);
}

struct BrokenRoot;

impl Component for BrokenRoot {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        if true {
            panic!("the root component broke");
        }
        frust::text("never shown")
    }
}

/// The build closure here is the one `app!` generates, `__frust_root_build` over the component.
#[test]
fn a_root_component_that_panics_on_its_first_build_shows_the_notice() {
    frust::__install_rebuild_failure_notice();
    let mut build = |state: &mut ()| frust::__frust_root_build(&BrokenRoot, state);
    let mut root = RenderRoot::new();
    let caught = catch_unwind(AssertUnwindSafe(|| root.rebuild(&mut build, &mut ())));
    assert!(caught.is_err(), "the component's panic reaches the caller");

    root.rebuild(&mut build, &mut ());
    root.layout_with_text(PHONE, &mut TextContext::new());
    let shown: Vec<String> = root
        .inspect()
        .into_iter()
        .filter_map(|node| match node.detail {
            Some(InspectDetail::Text(text)) => Some(text.text),
            _ => None,
        })
        .collect();
    assert_eq!(
        shown,
        [WHILE_BUILDING, "the root component broke", CLOSING_BUILD]
    );
}
