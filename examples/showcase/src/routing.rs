//! How a screen moves to another one: [`AppNav`] enters the app and opens a
//! [`Sheet`]; a sheet's body closes or replaces itself through its
//! [`SheetScope`].
//!
//! A sheet is an OS sheet whose body is a Frust component. Where the OS has no
//! such sheet (the desktop preview), the same body opens as a page that slides
//! up, so every flow works on every target. One sheet is up at a time, and
//! `Up` is the one record of it, whichever way it opened.

mod sheet_body;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use frust::{
    Curve, Get, GetUntracked, NavigatorController, PageTransition, PushOptions, RwSignal, Set,
    Timing, TransitionSpec, Update, component, spawn_local,
};
use frust_native_widgets::{
    Detent, PresentError, SheetContent, SheetHandle, SheetSpec, show_native_sheet_view,
};

use self::sheet_body::{SheetBody, SheetPage};
use crate::app::AppState;
use crate::data::models::AssetId;
use crate::shell::Shell;
use crate::theme;

/// How the launch screen gives way to the app.
const ENTER: TransitionSpec = TransitionSpec::new(
    PageTransition::ReducedCrossfade,
    Timing::Duration(Duration::from_millis(350), Curve::EaseInOut),
);

/// How a sheet opens where it has to be a page.
const SHEET_PAGE: TransitionSpec = TransitionSpec::new(
    PageTransition::SlideUp,
    Timing::Duration(Duration::from_millis(350), Curve::EaseInOut),
);

/// What can open over the tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// One asset: its price, its figures and, for a stock, its earnings.
    Asset(AssetId),
    /// Add a transaction, with this asset chosen if there is one.
    Add(Option<AssetId>),
}

/// How a [`Sheet`] opens on a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpensAs {
    /// An OS sheet with a Frust body. An OS control inside that body is not
    /// shown, so the body draws every control itself.
    OsSheet,
    /// A page that slides up over the tabs. OS controls work in it, but the OS
    /// grabber, corners and drag to dismiss are missing. The OS tab bar goes
    /// away while it is up (`AppNav::page_is_up`).
    Page,
}

/// How the Add screen opens, and the only place that decides it.
///
/// [`OpensAs::Page`]: Add is a page with the OS segmented control and date
/// picker, which an OS sheet's body cannot show. [`OpensAs::OsSheet`] would keep
/// Add an OS sheet with Bought/Sold and the date drawn.
/// `features/add_transaction/view.rs` is the body either way, and nothing else
/// changes with this value.
pub const ADD_OPENS_AS: OpensAs = OpensAs::Page;

impl Sheet {
    const fn opens_as(self) -> OpensAs {
        match self {
            Sheet::Asset(_) => OpensAs::OsSheet,
            Sheet::Add(_) => ADD_OPENS_AS,
        }
    }
}

/// The app's one way to move; clone it into any screen.
#[derive(Clone)]
pub struct AppNav {
    pub(crate) pages: NavigatorController<AppState>,
    slot: SheetSlot,
}

/// The one sheet that can be up. Signals, so a sheet body, which the OS sheet
/// holds process-wide, can carry them.
#[derive(Clone, Copy)]
struct SheetSlot {
    up: RwSignal<Option<Up>>,
    /// The sheet to open once the one that is up has gone.
    next: RwSignal<Option<Sheet>>,
    /// The last id given to an [`Up`].
    last_id: RwSignal<u64>,
}

/// The sheet that is up, from the call that opens it until it has gone.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Up {
    /// Tells this opening from an earlier one of the same sheet.
    id: u64,
    sheet: Sheet,
    /// Whether it is a page of the navigator, by choice or because the OS
    /// refused the sheet.
    page: bool,
    /// The OS sheet's handle; `None` for a page.
    handle: Option<SheetHandle>,
}

impl AppNav {
    pub(crate) fn new() -> Self {
        Self {
            pages: NavigatorController::new(),
            slot: SheetSlot {
                up: RwSignal::new(None),
                next: RwSignal::new(None),
                last_id: RwSignal::new(0),
            },
        }
    }

    /// Leaves the launch screen for the tabs. There is no way back to it.
    pub fn enter_app(&self) {
        let nav = self.clone();
        self.pages
            .replace_with(move || component(Shell { nav: nav.clone() }), ENTER);
    }

    /// Opens `sheet`. Ignored while another sheet is up, whether an OS sheet or
    /// a page: inside a sheet use [`SheetScope::replace`].
    pub fn open(&self, sheet: Sheet) {
        self.open_as(sheet, sheet.opens_as());
    }

    /// Whether a sheet is up as a page. The shell reads it while it builds, to
    /// take the OS tab bar away: the shell stays mounted under the page, and the
    /// bar is not part of what the page covers.
    pub(crate) fn page_is_up(&self) -> bool {
        self.slot.up.get().is_some_and(|up| up.page)
    }

    fn open_as(&self, sheet: Sheet, how: OpensAs) {
        let slot = self.slot;
        if slot.up.get_untracked().is_some() {
            return;
        }
        slot.last_id.update(|id| *id += 1);
        let up = Up {
            id: slot.last_id.get_untracked(),
            sheet,
            page: false,
            handle: None,
        };
        slot.up.set(Some(up));
        match how {
            OpensAs::OsSheet => self.present(up),
            OpensAs::Page => self.push(up),
        }
    }

    /// Shows the OS sheet, or the page when the OS refuses.
    fn present(&self, up: Up) {
        let slot = self.slot;
        let spec = SheetSpec::new(SheetContent::new())
            .with_theme(&theme::theme())
            .with_background(argb(theme::GROUND))
            .with_detents([Detent::Large]);
        let presentation = show_native_sheet_view(spec, move || {
            component(SheetBody {
                sheet: up.sheet,
                scope: SheetScope {
                    slot,
                    id: up.id,
                    page: None,
                },
            })
        });
        slot.up.set(Some(Up {
            handle: presentation.sheet_handle(),
            ..up
        }));
        let nav = self.clone();
        spawn_local(async move {
            match presentation.await {
                Ok(_) => nav.gone(up.id),
                Err(PresentError::Busy) => nav.gone(up.id),
                Err(error) => {
                    if !matches!(error, PresentError::Unsupported) {
                        log::warn!("showcase: no OS sheet, opening a page: {error}");
                    }
                    nav.push(up);
                }
            }
        });
    }

    /// Opens `up` as a page, and records that it is one.
    fn push(&self, up: Up) {
        self.slot.up.set(Some(Up { page: true, ..up }));
        let back = BackHold::default();
        let scope = SheetScope {
            slot: self.slot,
            id: up.id,
            page: Some(SheetNav {
                pages: self.pages.clone(),
                back: back.clone(),
            }),
        };
        // Runs for every way the page can go: a button, Back or an edge swipe.
        let options = PushOptions::opaque()
            .transition(SHEET_PAGE)
            .can_pop(Rc::clone(&back.can_pop))
            .dismiss_signal(Rc::clone(&back.presses))
            .on_result(move |state: &mut AppState, _| state.nav.gone(up.id));
        self.pages.push_with_options(
            move || {
                // The navigator counts a held press, then builds its pages.
                back.answer();
                component(SheetPage {
                    sheet: up.sheet,
                    scope: scope.clone(),
                })
            },
            options,
        );
    }

    /// The sheet opened as `id` has gone: opens the one waiting for it, if any.
    fn gone(&self, id: u64) {
        let slot = self.slot;
        if slot.up.get_untracked().is_none_or(|up| up.id != id) {
            return;
        }
        slot.up.set(None);
        if let Some(next) = slot.next.get_untracked() {
            slot.next.set(None);
            self.open(next);
        }
    }
}

/// The navigator a page is in, and what Back does to the page.
#[derive(Clone)]
struct SheetNav {
    pages: NavigatorController<AppState>,
    back: BackHold,
}

/// What Back does instead of closing the page.
type BackAction = Rc<dyn Fn()>;

/// Keeps Back, by button or edge swipe, from popping a page whose body shows a
/// screen of its own in its place.
#[derive(Clone)]
struct BackHold {
    /// The navigator reads it at each press and swipe.
    can_pop: Rc<Cell<bool>>,
    /// How many presses the navigator did not pop for.
    presses: Rc<Cell<u64>>,
    answered: Rc<Cell<u64>>,
    /// What such a press does.
    action: Rc<RefCell<Option<BackAction>>>,
}

impl Default for BackHold {
    fn default() -> Self {
        Self {
            can_pop: Rc::new(Cell::new(true)),
            presses: Rc::default(),
            answered: Rc::default(),
            action: Rc::default(),
        }
    }
}

impl BackHold {
    fn answer(&self) {
        if self.answered.replace(self.presses.get()) != self.presses.get() {
            let action = self.action.borrow().clone();
            if let Some(action) = action {
                action();
            }
        }
    }
}

/// What a sheet's body holds to close or replace the sheet it is in. Once that
/// sheet has gone, both calls do nothing.
#[derive(Clone)]
pub struct SheetScope {
    slot: SheetSlot,
    /// The opening this scope belongs to.
    id: u64,
    /// The navigator, when the sheet is a page.
    page: Option<SheetNav>,
}

impl SheetScope {
    /// Closes the sheet.
    pub fn close(&self) {
        let Some(up) = self.slot.up.get_untracked().filter(|up| up.id == self.id) else {
            return;
        };
        match (&self.page, up.handle) {
            (Some(page), _) => page.pages.pop(),
            (None, Some(handle)) => handle.dismiss(),
            (None, None) => {}
        }
    }

    /// While the body shows a screen in its own place: Back runs `action` and the
    /// page stays, and an edge swipe does nothing. Ends with
    /// [`SheetScope::release_back`].
    ///
    /// For a page only. In an OS sheet the OS takes Back, and closes the sheet.
    pub fn hold_back(&self, action: impl Fn() + 'static) {
        if let Some(page) = &self.page {
            *page.back.action.borrow_mut() = Some(Rc::new(action));
            page.back.can_pop.set(false);
        }
    }

    /// Back closes the page again.
    pub fn release_back(&self) {
        if let Some(page) = &self.page {
            page.back.can_pop.set(true);
            *page.back.action.borrow_mut() = None;
        }
    }

    /// Closes the sheet, then opens `sheet`.
    pub fn replace(&self, sheet: Sheet) {
        if self
            .slot
            .up
            .get_untracked()
            .is_some_and(|up| up.id == self.id)
        {
            self.slot.next.set(Some(sheet));
            self.close();
        }
    }
}

/// The page path; the OS path needs a phone.
/// `color` as the packed ARGB the OS sheet takes for its ground.
fn argb(color: frust::Color) -> u32 {
    let [r, g, b, a] = color.to_rgba8().to_u8_array();
    u32::from_be_bytes([a, r, g, b])
}

#[cfg(all(test, not(any(target_os = "android", target_os = "ios"))))]
mod tests {
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};
    use frust::{View, button, navigator, text};
    use frust_native_widgets::native_sheet_host;

    use super::*;

    const LARKWYN: Sheet = Sheet::Asset(AssetId::Larkwyn);
    const ADD: Sheet = Sheet::Add(Some(AssetId::Larkwyn));

    fn app() -> Tester<AppState, impl View<AppState>> {
        let options = TesterOptions::default().theme(theme::theme());
        Tester::new_with(Size::new(390.0, 844.0), &options, || {
            let state = AppState { nav: AppNav::new() };
            (state, |state: &mut AppState| {
                native_sheet_host(navigator(&state.nav.pages, || text("Tabs")))
            })
        })
    }

    /// The scope the body of the page that is up holds.
    fn scope(nav: &AppNav) -> SheetScope {
        SheetScope {
            slot: nav.slot,
            id: nav.slot.up.get_untracked().expect("a sheet is up").id,
            page: Some(SheetNav {
                pages: nav.pages.clone(),
                back: BackHold::default(),
            }),
        }
    }

    fn up(nav: &AppNav) -> Option<Sheet> {
        nav.slot.up.get_untracked().map(|up| up.sheet)
    }

    /// One test, because the OS sheets' host is one process-wide slot.
    #[test]
    fn one_sheet_is_up_at_a_time_and_can_give_way_to_another() {
        let mut app = app();
        let nav = app.state().nav.clone();
        app.pump_and_settle();

        // Neither a second call at once nor one while the page is up counts.
        nav.open(LARKWYN);
        nav.open(ADD);
        app.pump_and_settle();
        nav.open(ADD);
        app.pump_and_settle();
        assert_eq!((nav.pages.depth(), up(&nav)), (2, Some(LARKWYN)));
        // The OS refused the sheet here, so it is a page.
        assert!(nav.page_is_up());

        // Back, which the scope does not see, frees the place too.
        nav.pages.pop();
        app.pump_and_settle();
        assert_eq!((nav.pages.depth(), up(&nav)), (1, None));

        nav.open(LARKWYN);
        app.pump_and_settle();
        let first = scope(&nav);
        first.replace(ADD);
        app.pump_and_settle();
        assert_eq!((nav.pages.depth(), up(&nav)), (2, Some(ADD)));

        // The scope of a sheet that has gone cannot close its successor.
        first.close();
        first.replace(LARKWYN);
        app.pump_and_settle();
        assert_eq!((nav.pages.depth(), up(&nav)), (2, Some(ADD)));

        let second = scope(&nav);
        second.close();
        second.close();
        app.pump_and_settle();
        assert_eq!((nav.pages.depth(), up(&nav)), (1, None));

        // A sheet that is a page by choice follows the same rules.
        nav.open_as(ADD, OpensAs::Page);
        nav.open(LARKWYN);
        app.pump_and_settle();
        assert_eq!((nav.pages.depth(), up(&nav)), (2, Some(ADD)));
        scope(&nav).close();
        app.pump_and_settle();
        assert_eq!((nav.pages.depth(), up(&nav)), (1, None));
        assert!(!nav.page_is_up());
    }

    /// The launch screen animates for ever, so a test that settles after
    /// [`AppNav::enter_app`] works only because that screen is torn down.
    #[test]
    fn entering_the_app_tears_the_launch_screen_down() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut app = Tester::new_with(Size::new(390.0, 844.0), &options, || {
            let state = AppState { nav: AppNav::new() };
            (state, |state: &mut AppState| {
                navigator(&state.nav.pages, || {
                    button("Endless", |_: &mut AppState| {}).loading(true)
                })
            })
        });
        let nav = app.state().nav.clone();
        for _ in 0..200 {
            app.pump(Duration::from_millis(16));
        }
        assert!(app.pump(Duration::from_millis(16)).needs_frame);

        nav.enter_app();
        app.pump_and_settle();
        assert_eq!(nav.pages.depth(), 1);
        assert!(app.find(&find::label_text("Endless")).is_empty());
    }
}
