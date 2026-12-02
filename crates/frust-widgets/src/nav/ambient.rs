//! The navigator's two thread-local ambient scopes: the per-page
//! **back-reach** cell a nested navigator learns its hosting page's input
//! reachability through (rule **R23**), and the per-navigator **swipe-claim**
//! cell an inner navigator reports an edge-swipe arm into (**R-B3-inner**).
//!
//! Both seams and their composition rules are documented in
//! [`navigator`](super::navigator)'s module docs; this file holds the
//! thread-locals, their drop guards, the scope/read helpers, and [`PageReach`],
//! the public read-only handle onto a page's reach.

use std::cell::Cell;
use std::rc::Rc;

use crate::thread_state;

// --- Back reach: the ambient "is the hosting page input-routed?" seam --------

/// Read-only answer to "is the page I was built on reachable by input right
/// now?", readable any time, paint and event included.
///
/// Capture it with [`capture`](Self::capture) during `View::build`/`rebuild`
/// only, when a navigator or [`IndexedStack`](crate::IndexedStack) has the
/// page's scope installed. Every rebuild is one top-down pass, so a
/// signal-driven rebuild of a component on a page captures `Some` too. `None`
/// means top level, outside any page: always reachable. Reach tracks input
/// routing, so a page under a transparent route reads unreachable although it
/// is still painted. Under `cull_covered_builds` a covered page that was
/// reconciled once is skipped, so nothing on it rebuilds while it stays covered.
///
/// A float gated on a reach (an `overlay_portal`, or an `OverlaySlot` given
/// one) also waits for a transition revealing its page to finish before it
/// shows again.
#[derive(Clone, Debug)]
pub struct PageReach(Rc<ReachLink>);

/// One link of a [`PageReach`] chain: the page's own cell, published by the
/// navigator or `IndexedStack` that owns the page, the page's revealing flag
/// when its owner animates pages into view, and the reach of the page hosting
/// that owner (`None` when the owner sits at the top level).
#[derive(Debug)]
struct ReachLink {
    page: Rc<Cell<bool>>,
    /// Set by a navigator while a transition that has not finished is
    /// revealing this page. `None` for a page whose owner runs no transition
    /// (an `IndexedStack` child), which still walks its host chain.
    revealing: Option<Rc<Cell<bool>>>,
    host: Option<PageReach>,
}

impl PageReach {
    /// Pair a page's reach cell with the reach of the page hosting the owner
    /// that publishes it. The page carries no revealing flag of its own.
    pub(crate) fn new(page: Rc<Cell<bool>>, host: Option<PageReach>) -> Self {
        Self(Rc::new(ReachLink {
            page,
            revealing: None,
            host,
        }))
    }

    /// [`new`](Self::new), with the page's revealing flag, set by its
    /// navigator while a transition revealing the page runs.
    pub(crate) fn revealed_by(
        page: Rc<Cell<bool>>,
        revealing: Rc<Cell<bool>>,
        host: Option<PageReach>,
    ) -> Self {
        Self(Rc::new(ReachLink {
            page,
            revealing: Some(revealing),
            host,
        }))
    }

    /// The reach of the page currently being built or reconciled, or `None` at
    /// the top level. Meaningful during `build`/`rebuild` only (see the type
    /// docs): paint and event passes install no page scope.
    #[must_use]
    pub fn capture() -> Option<PageReach> {
        thread_state::with(|locals| locals.page_reach.borrow().last().cloned())
    }

    /// Whether the page is reachable by input right now: its own cell and the
    /// cell of every hosting page above it, read live, so an outer navigator
    /// covering a host page is seen at once, before any nested navigator
    /// republishes.
    #[must_use]
    pub fn is_reachable(&self) -> bool {
        let mut link = Some(self);
        while let Some(reach) = link {
            if !reach.0.page.get() {
                return false;
            }
            link = reach.0.host.as_ref();
        }
        true
    }

    /// Whether no transition is revealing the page: `false` while this page,
    /// or any page hosting it up the chain, is being revealed by a transition
    /// that has not finished. Read live, like
    /// [`is_reachable`](Self::is_reachable).
    pub(crate) fn is_settled(&self) -> bool {
        let mut link = Some(self);
        while let Some(reach) = link {
            if reach.0.revealing.as_ref().is_some_and(|flag| flag.get()) {
                return false;
            }
            link = reach.0.host.as_ref();
        }
        true
    }

    /// This page's own cell, without the host chain.
    pub(crate) fn page_cell(&self) -> &Rc<Cell<bool>> {
        &self.0.page
    }
}

/// Pops `page_reach` on drop so an unwinding page builder cannot leave a stale
/// scope behind for the rest of the thread's life.
struct PageReachGuard;

impl Drop for PageReachGuard {
    fn drop(&mut self) {
        let _ = thread_state::try_with(|locals| {
            locals.page_reach.borrow_mut().pop();
        });
    }
}

/// Run `f` with `reach` installed as the ambient page reach — i.e. declare
/// "everything built in here lives on the page this reach describes".
///
/// The `page_reach` borrow is released *before* `f` runs, so `f` may nest
/// another `with_page_reach` (a navigator inside a page inside a navigator) or
/// call [`PageReach::capture`] freely.
pub(crate) fn with_page_reach<R>(reach: PageReach, f: impl FnOnce() -> R) -> R {
    thread_state::with(|locals| locals.page_reach.borrow_mut().push(reach));
    let _guard = PageReachGuard;
    f()
}

// --- R-B3-inner: the ambient "did anything below me arm an edge-swipe on this
// Down?" seam ------------------------------------------------------------

/// Pops `swipe_claim` on drop, mirroring [`PageReachGuard`].
struct SwipeClaimGuard;

impl Drop for SwipeClaimGuard {
    fn drop(&mut self) {
        let _ = thread_state::try_with(|locals| {
            locals.swipe_claim.borrow_mut().pop();
        });
    }
}

/// Run `f` (a `Down` forward through [`route_top`](NavigatorWidget::route_top))
/// with `claim` installed as the ambient swipe-claim cell, so any navigator
/// reached underneath can report "I armed" into it via [`ambient_swipe_claim`].
///
/// The borrow is released before `f` runs, so `f` may itself nest another
/// `with_swipe_claim` call (a third level of navigator nesting).
pub(super) fn with_swipe_claim<R>(claim: &Rc<Cell<bool>>, f: impl FnOnce() -> R) -> R {
    thread_state::with(|locals| locals.swipe_claim.borrow_mut().push(Rc::clone(claim)));
    let _guard = SwipeClaimGuard;
    f()
}

/// The swipe-claim cell of the navigator currently forwarding a `Down` through
/// [`route_top`](NavigatorWidget::route_top), or `None` if no navigator is (a
/// top-level navigator's `Down` handling, or any non-`Down` event).
pub(super) fn ambient_swipe_claim() -> Option<Rc<Cell<bool>>> {
    thread_state::with(|locals| locals.swipe_claim.borrow().last().cloned())
}

/// Whether a navigator hosted under `host_reach` is itself reachable: `true` at
/// the top level (no hosting page), otherwise whatever the hosting page's cell
/// currently says.
pub(super) fn host_reachable(host_reach: Option<&Rc<Cell<bool>>>) -> bool {
    host_reach.is_none_or(|cell| cell.get())
}
