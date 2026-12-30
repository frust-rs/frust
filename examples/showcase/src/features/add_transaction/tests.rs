//! The Add page as `routing.rs` pushes it, with either way to choose the date.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust::accesskit::Role;
use frust::authoring::scene::Command;
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsCtx, Widget, build_child, rebuild_child, route_event_single,
    teardown_child, visit_children,
};
use frust::kurbo::{Size, Vec2};
use frust::peniko::Brush;
use frust::testing::{Finder, Tester, TesterOptions, find};
use frust::{GetUntracked, Set, WindowEdgeInsets, WindowInsets, navigator, push_back_press};
use frust_native_widgets::CivilDate;

use super::*;
use crate::app::AppState;
use crate::features::add_transaction::view_model::{Amount, Key};
use crate::routing::{AppNav, Sheet};

thread_local! {
    /// The draft of the last [`AddTransactionView`] of this test.
    pub(super) static DRAFT: Cell<Option<AddTransactionViewModel>> = const { Cell::new(None) };
    /// The control the page takes for this OS's.
    pub(super) static DATE_CONTROL: Cell<DateControl> = const { Cell::new(DateControl::HERE) };
}

fn page(
    size: Size,
    control: DateControl,
) -> (
    Tester<AppState, impl View<AppState>>,
    AddTransactionViewModel,
) {
    let (tester, draft, _) = overheard_page(size, control);
    (tester, draft)
}

fn overheard_page(
    size: Size,
    control: DateControl,
) -> (
    Tester<AppState, impl View<AppState>>,
    AddTransactionViewModel,
    Asked,
) {
    DATE_CONTROL.set(control);
    let options = TesterOptions::default().theme(theme::theme());
    let asked = Asked::default();
    let heard = Rc::clone(&asked);
    let mut tester = Tester::new_with(size, &options, || {
        let state = AppState { nav: AppNav::new() };
        (state, move |state: &mut AppState| Overheard {
            child: navigator(&state.nav.pages, || text("Tabs")),
            asked: Rc::clone(&heard),
        })
    });
    tester.pump_and_settle();
    let nav = tester.state().nav.clone();
    nav.open(Sheet::Add(Some(AssetId::Larkwyn)));
    tester.pump_and_settle();
    (tester, DRAFT.get().expect("the page is up"), asked)
}

fn button(label: &str) -> Finder {
    find::label(Role::Button, label)
}

fn press<V: View<AppState>>(tester: &mut Tester<AppState, V>, label: &str) {
    tester.tap(button(label));
    tester.pump_and_settle();
}

fn shows<V: View<AppState>>(tester: &Tester<AppState, V>, text: &str) -> bool {
    tester.texts().iter().any(|shown| shown == text)
}

fn type_amount(draft: AddTransactionViewModel, keys: &str) {
    draft
        .amount
        .set(keys.chars().fold(Amount::default(), |amount, key| {
            amount.press(match key {
                '.' => Key::Point,
                digit => Key::Digit(digit as u8 - b'0'),
            })
        }));
}

/// The top of each row of keys and the end of the last, with the end of the form's
/// part of the screen.
fn keys_and_viewport<V: View<AppState>>(tester: &Tester<AppState, V>) -> ([f64; 5], f64) {
    let rows = [
        ["1", "2", "3"],
        ["4", "5", "6"],
        ["7", "8", "9"],
        ["Point", "0", "Delete"],
    ]
    .map(|keys| {
        let keys = keys.map(|key| tester.bounds(&button(key)));
        assert!(
            keys.iter()
                .all(|key| (key.y0, key.y1) == (keys[0].y0, keys[0].y1))
        );
        keys[0]
    });
    let ys = [rows[0].y0, rows[1].y0, rows[2].y0, rows[3].y0, rows[3].y1];
    (ys, tester.bounds(&button("Add transaction")).y0)
}

const DESIGN_KEYS: [f64; 5] = [364.0, 430.0, 496.0, 562.0, 628.0];
const SHORT_KEYS: [f64; 5] = [364.0, 414.0, 464.0, 514.0, 564.0];

/// Whether the form fades out over the button.
fn fades<V: View<AppState>>(tester: &mut Tester<AppState, V>, viewport: f64) -> bool {
    let scene = tester.scene();
    scene.commands().iter().any(|command| match command {
        Command::FillRect {
            rect,
            brush: Brush::Gradient(_),
            transform,
        }
        | Command::RoundedRect {
            rect,
            brush: Brush::Gradient(_),
            transform,
            ..
        } => transform.transform_rect_bbox(*rect).y1 == viewport,
        _ => false,
    })
}

#[test]
fn every_key_shows_when_the_page_opens_and_none_is_dimmed() {
    for (width, height, keys) in [
        (390.0, 844.0, DESIGN_KEYS),
        (390.0, 751.0, DESIGN_KEYS),
        (360.0, 740.0, DESIGN_KEYS),
        (390.0, 710.0, DESIGN_KEYS),
        (390.0, 709.0, SHORT_KEYS),
        (360.0, 700.0, SHORT_KEYS),
        (375.0, 647.0, SHORT_KEYS),
        (375.0, 646.0, SHORT_KEYS),
    ] {
        for control in [DateControl::ANDROID, DateControl::IOS] {
            let (mut tester, _) = page(Size::new(width, height), control);
            let (shown, viewport) = keys_and_viewport(&tester);
            assert_eq!(shown, keys, "{height}");
            assert_eq!(viewport, height - 82.0);
            assert!(shown[4] <= viewport, "{height}: {shown:?} in {viewport}");
            assert!(!fades(&mut tester, viewport), "{height}");
            let amount = tester.bounds(&find::text("$0")).y0;
            assert_eq!((amount, tester.bounds(&button("Asset")).y0), (92.0, 224.0));
            tester.assert_no_text_overflow();
        }
    }
}

#[test]
fn a_screen_too_short_for_the_short_keys_scrolls_and_fades() {
    let (mut tester, _) = page(Size::new(375.0, 600.0), DateControl::IOS);
    let (keys, viewport) = keys_and_viewport(&tester);
    assert_eq!(keys, SHORT_KEYS);
    assert!(keys[4] > viewport && fades(&mut tester, viewport));
    tester.drag((187.0, 400.0), Vec2::new(0.0, -200.0));
    tester.pump_and_settle();
    assert!(keys_and_viewport(&tester).0[4] <= viewport);
}

/// The page keeps clear of the bars, so they count, and so does a new size.
#[test]
fn the_keys_follow_the_window_less_its_insets() {
    let (mut tester, _) = page(Size::new(390.0, 760.0), DateControl::IOS);
    assert_eq!(keys_and_viewport(&tester).0, DESIGN_KEYS);
    let insets = WindowInsets {
        view_padding: WindowEdgeInsets::new(0.0, 47.0, 0.0, 34.0),
        ..WindowInsets::default()
    };
    tester.set_metrics(WindowMetrics::new(Size::new(390.0, 760.0), 1.0, insets));
    tester.pump_and_settle();
    let (keys, viewport) = keys_and_viewport(&tester);
    assert_eq!(keys, SHORT_KEYS.map(|y| y + 47.0));
    assert!(keys[4] <= viewport);
    tester.resize(Size::new(390.0, 844.0));
    tester.pump_and_settle();
    assert_eq!(keys_and_viewport(&tester).0, DESIGN_KEYS.map(|y| y + 47.0));
}

#[test]
fn the_wheels_open_in_the_forms_place_and_keep_the_date() {
    let (mut tester, draft) = page(Size::new(390.0, 751.0), DateControl::ANDROID);
    type_amount(draft, "24");
    tester.pump_and_settle();
    let day = |day| CivilDate::new(2026, 11, day).unwrap();
    for (leave, picked) in [("Done", 5), ("Back", 6)] {
        press(&mut tester, "Date");
        assert!(shows(&tester, "Choose a date") && !shows(&tester, "$24"));
        #[cfg(target_os = "macos")]
        {
            let wheels = tester.bounds(&find::text(DATE_NAME));
            let size = (wheels.width(), wheels.height());
            assert_eq!(DateControl::InPlace(size), DateControl::ANDROID);
        }
        // As the OS control does when it is turned.
        draft.date.set(day(picked));
        tester.pump_and_settle();
        assert!(shows(&tester, &format!("Nov {picked}, 2026")));
        press(&mut tester, leave);
        assert!(shows(&tester, "$24"));
        assert!(!tester.find(&button("Date")).is_empty());
        assert!(shows(&tester, &format!("Nov {picked}, 2026")));
        assert_eq!(draft.date.get_untracked(), day(picked));
    }
}

#[test]
fn back_leaves_a_screen_in_the_forms_place_and_then_the_page() {
    let (mut tester, draft) = page(Size::new(390.0, 844.0), DateControl::ANDROID);
    let nav = tester.state().nav.clone();
    type_amount(draft, "2400");
    tester.pump_and_settle();
    for (row, title) in [
        ("Asset", "Choose an asset"),
        ("Date", "Choose a date"),
        ("Asset", "Choose an asset"),
    ] {
        press(&mut tester, row);
        assert!(shows(&tester, title));
        push_back_press();
        tester.pump_and_settle();
        assert!(shows(&tester, "$2,400"), "{:?}", tester.texts());
        assert_eq!(nav.pages.depth(), 2);
    }
    push_back_press();
    tester.pump_and_settle();
    assert_eq!(nav.pages.depth(), 1);
    assert!(shows(&tester, "Tabs"));
}

#[test]
fn what_was_entered_outlives_the_list_of_assets() {
    let (mut tester, draft) = page(Size::new(390.0, 844.0), DateControl::HERE);
    assert_eq!(draft.side.get_untracked(), Side::Bought);
    draft.choose_side(1);
    draft.choose_side(2);
    assert_eq!(draft.side.get_untracked(), Side::Sold, "2 is no segment");
    let day = CivilDate::new(2026, 11, 5).unwrap();
    draft.date.set(day);
    type_amount(draft, "24");
    tester.pump_and_settle();
    press(&mut tester, "Asset");
    press(&mut tester, "Nimbrel");
    assert_eq!(draft.side.get_untracked(), Side::Sold);
    assert_eq!(draft.date.get_untracked(), day);
    assert_eq!(draft.asset.get_untracked(), Some(AssetId::Nimbrel));
    assert!(shows(&tester, "$24"));
}

/// The longest amount the keypad can type stands on one line between the
/// gutters, on the design's screen and on narrower phones. The host tests shape
/// text in the bundled font, so these are the widths of a phone.
#[test]
fn the_longest_amount_keeps_its_line() {
    for width in [390.0, 375.0, 360.0] {
        let (mut tester, draft) = page(Size::new(width, 844.0), DateControl::HERE);
        type_amount(draft, "999999.99");
        tester.pump_and_settle();
        let runs = tester.text_runs();
        let amount = runs.iter().find(|run| run.text == "$999,999.99");
        let amount = amount.expect("the amount shows");
        assert_eq!(amount.lines, 1, "at {width}");
        let (left, right) = (
            amount.bounds.center().x - amount.laid_out.width / 2.0,
            amount.bounds.center().x + amount.laid_out.width / 2.0,
        );
        assert!(
            left >= theme::GUTTER && right <= width - theme::GUTTER,
            "at {width}: from {left} to {right}"
        );
        // No smaller than it must be: within two sizes of filling the room.
        let room = width - 2.0 * theme::GUTTER;
        assert!(
            amount.laid_out.width > room * 0.94,
            "at {width}: {amount:?}"
        );
        tester.assert_no_text_overflow();
    }
}

/// 358.7 px is what "$999,999.99" measures at the design's size, on a phone
/// and in these tests.
#[test]
fn a_long_amount_is_set_smaller_and_a_short_one_is_not() {
    // A `Tester` shapes in the fonts registered before it was made, so the
    // test that runs first has to bring the bundled one itself.
    let _ = theme::font_family();
    let mut tester = Tester::new(
        (),
        |_| text("$999,999.99").style(theme::AMOUNT.style(theme::TEXT)),
        Size::new(800.0, 100.0),
    );
    tester.pump_and_settle();
    let measured = tester.text_runs()[0].laid_out.width;
    assert!((measured - 358.7).abs() < 0.05, "{measured}");

    assert_eq!(amount_size("$2,450", 335.0), theme::AMOUNT.size);
    assert_eq!(amount_size("$99,999.99", 350.0), theme::AMOUNT.size);
    for width in [320.0, 335.0, 350.0] {
        let size = f64::from(amount_size("$999,999.99", width));
        assert!(
            size < 60.0 && 358.7 * size / 60.0 <= width,
            "{width}: {size}"
        );
    }
    assert_eq!(
        amount_size("$999,999.99", f64::INFINITY),
        theme::AMOUNT.size
    );
}

#[test]
fn the_button_adds_only_an_amount_of_an_asset() {
    let add = button("Add transaction");
    for (amount, asset, added) in [
        ("0", None, false),
        ("5", None, false),
        ("0", Some(AssetId::Larkwyn), false),
        ("5", Some(AssetId::Larkwyn), true),
    ] {
        let (mut tester, draft) = page(Size::new(390.0, 844.0), DateControl::HERE);
        draft.asset.set(asset);
        type_amount(draft, amount);
        tester.pump_and_settle();
        let node = tester.get_semantics(&add).node;
        let tree = tester.semantics();
        let (_, node) = tree.nodes.iter().find(|(id, _)| Some(*id) == node).unwrap();
        assert_eq!(node.is_disabled(), !added);
        tester.tap(&add);
        tester.pump_and_settle();
        let depth = tester.state().nav.pages.depth();
        assert_eq!(depth, if added { 1 } else { 2 }, "{amount} of {asset:?}");
    }
}

// --- The OS controls --------------------------------------------------------------

/// What the last paint asked of each OS control, by the parameters it was given.
type Asked = Rc<RefCell<Vec<String>>>;

/// Paints `child` and notes the parameters of the OS controls in it. This is as
/// near as a test without a window comes: nothing public calls their callbacks.
struct Overheard<V> {
    child: V,
    asked: Asked,
}

struct OverheardWidget {
    child: ChildPod,
    asked: Asked,
}

impl<V: View<AppState>> View<AppState> for Overheard<V> {
    type Element = OverheardWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> OverheardWidget {
        OverheardWidget {
            child: build_child(&self.child, ctx),
            asked: Rc::clone(&self.asked),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut OverheardWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut OverheardWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for OverheardWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.child.layout_child(ctx, bc)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
        let frames = ctx.take_platform_views();
        *self.asked.borrow_mut() = frames.iter().map(|f| f.params_json.clone()).collect();
        for frame in frames {
            ctx.publish_platform_view(frame);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    visit_children!(child);
}

/// The parameters of the OS control that has `key` among them.
#[cfg(target_os = "macos")]
fn asked_with(asked: &Asked, key: &str) -> String {
    let asked = asked.borrow();
    let found: Vec<_> = asked.iter().filter(|params| params.contains(key)).collect();
    assert_eq!(found.len(), 1, "{key} in {asked:?}");
    found[0].clone()
}

/// What the controls show follows the draft. That a choice in them reaches it
/// is a check on a device.
#[cfg(target_os = "macos")]
#[test]
fn the_os_controls_show_the_draft() {
    let size = Size::new(390.0, 844.0);
    let (mut tester, draft, asked) = overheard_page(size, DateControl::IOS);
    let assert_shown = |segment: u32, year: u32, month: u32, day: u32| {
        let sides = asked_with(&asked, "Bought or sold");
        assert!(
            sides.contains(&format!("\"selected\":{segment},")),
            "{sides}"
        );
        let date = asked_with(&asked, DATE_NAME);
        let packed = year << 16 | month << 8 | day;
        assert!(date.contains(&format!("\"date\":{packed},")), "{date}");
    };
    assert_shown(0, 2026, 12, 29);
    draft.choose_side(1);
    draft.date.set(CivilDate::new(2026, 11, 5).unwrap());
    tester.pump_and_settle();
    assert_shown(1, 2026, 11, 5);

    let (mut tester, draft, asked) = overheard_page(size, DateControl::ANDROID);
    press(&mut tester, "Date");
    draft.date.set(CivilDate::new(2027, 1, 2).unwrap());
    tester.pump_and_settle();
    let packed = 2027 << 16 | 1 << 8 | 2;
    assert!(asked_with(&asked, DATE_NAME).contains(&format!("\"date\":{packed},")));
}
