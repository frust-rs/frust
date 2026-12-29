//! The Add page as `nav.rs` pushes it, with either way to choose the date.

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
use frust::{GetUntracked, navigator, push_back_press};

use super::*;
use crate::AppState;
use crate::nav::{AppNav, Sheet};

thread_local! {
    /// The draft of the last [`AddSheet`] of this test.
    pub(super) static DRAFT: Cell<Option<Draft>> = const { Cell::new(None) };
    /// The control the page takes for this OS's.
    pub(super) static DATE_CONTROL: Cell<DateControl> = const { Cell::new(DateControl::HERE) };
}

/// Android's, whatever the OS under test.
const WHEELS: DateControl = DateControl::InPlace((240.0, 212.0));
/// iOS's.
const COMPACT: DateControl = DateControl::InRow {
    size: (140.0, 36.0),
    under: 0.0,
};

fn page(size: Size, control: DateControl) -> (Tester<AppState, impl View<AppState>>, Draft) {
    let (tester, draft, _) = overheard_page(size, control);
    (tester, draft)
}

fn overheard_page(
    size: Size,
    control: DateControl,
) -> (Tester<AppState, impl View<AppState>>, Draft, Asked) {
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

fn type_amount(draft: Draft, keys: &str) {
    draft
        .amount
        .set(keys.chars().fold(Amount::default(), |amount, key| {
            amount.press(match key {
                '.' => keypad::Key::Point,
                digit => keypad::Key::Digit(digit as u8 - b'0'),
            })
        }));
}

/// Where the keypad ends, and where the form's part of the screen does.
fn keypad_and_viewport(size: Size, control: DateControl) -> (f64, f64) {
    let (tester, _) = page(size, control);
    let last = ["Point", "0", "Delete"].map(|key| tester.bounds(&button(key)));
    assert!(last.iter().all(|key| key.y1 == last[0].y1));
    let viewport = tester.bounds(&button("Add transaction")).y0;
    (last[0].y1, viewport)
}

#[test]
fn the_whole_keypad_shows_on_androids_screens() {
    for (width, height) in [(390.0, 751.0), (360.0, 740.0)] {
        let (keypad, viewport) = keypad_and_viewport(Size::new(width, height), WHEELS);
        assert!(keypad <= viewport, "{height}: {keypad} in {viewport}");
    }
}

/// The keys of the last row that a short screen cuts come up with a drag, and the
/// form fades out over the button to say so.
#[test]
fn a_screen_too_short_for_the_form_scrolls_it() {
    for (width, height, control) in [(360.0, 700.0, WHEELS), (375.0, 647.0, COMPACT)] {
        let size = Size::new(width, height);
        let (keypad, viewport) = keypad_and_viewport(size, control);
        assert!(keypad > viewport, "{height}: {keypad} in {viewport}");
        let (mut tester, _) = page(size, control);
        let fades = tester
            .scene()
            .commands()
            .iter()
            .any(|command| match command {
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
            });
        assert!(fades, "{height}");
        tester.drag((width / 2.0, 400.0), Vec2::new(0.0, -200.0));
        tester.pump_and_settle();
        assert!(tester.bounds(&button("Delete")).y1 <= viewport);
    }
}

#[test]
fn the_wheels_open_in_the_forms_place_and_keep_the_date() {
    let (mut tester, draft) = page(Size::new(390.0, 751.0), WHEELS);
    type_amount(draft, "24");
    tester.pump_and_settle();
    let day = |day| CivilDate::new(2026, 11, day).unwrap();
    for (leave, picked) in [("Done", 5), ("Back", 6)] {
        press(&mut tester, "Date");
        assert!(shows(&tester, "Choose a date") && !shows(&tester, "$24"));
        #[cfg(target_os = "macos")]
        {
            let wheels = tester.bounds(&find::text(DATE_NAME));
            assert_eq!((wheels.width(), wheels.height()), (240.0, 212.0));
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
    let (mut tester, draft) = page(Size::new(390.0, 844.0), WHEELS);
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

#[test]
fn the_longest_amount_fits_between_the_gutters() {
    let (mut tester, draft) = page(Size::new(390.0, 844.0), DateControl::HERE);
    type_amount(draft, "999999.99");
    tester.pump_and_settle();
    let amount = tester.bounds(&find::text("$999,999.99"));
    assert_eq!(amount.height(), f64::from(theme::AMOUNT.line));
    assert!(amount.x0 >= theme::GUTTER && amount.x1 <= 390.0 - theme::GUTTER);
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
    let (mut tester, draft, asked) = overheard_page(size, COMPACT);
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

    let (mut tester, draft, asked) = overheard_page(size, WHEELS);
    press(&mut tester, "Date");
    draft.date.set(CivilDate::new(2027, 1, 2).unwrap());
    tester.pump_and_settle();
    let packed = 2027 << 16 | 1 << 8 | 2;
    assert!(asked_with(&asked, DATE_NAME).contains(&format!("\"date\":{packed},")));
}
