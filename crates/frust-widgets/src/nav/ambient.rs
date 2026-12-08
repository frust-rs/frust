//! The navigator's two thread-local ambient scopes: the per-page
//! **back-reach** cell a nested navigator learns its hosting page's input
//! reachability through (rule **R23**), and the per-navigator **swipe-claim**
//! cell an inner navigator reports an edge-swipe arm into (**R-B3-inner**).
//! `crate::edge_pan` shares the swipe-claim stack: it installs a navigator
//! cell of its own plus an [`EdgePanClaims`] group for nested edge pans.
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
///
/// `crate::edge_pan` installs a cell here too, around its child's in-zone
/// `Down`, so a navigator beneath it reports its arm to the pan; the pan then
/// ORs that cell into the one ambient around itself, so an outer navigator
/// still hears an inner navigator's arm through it.
pub(crate) fn with_swipe_claim<R>(claim: &Rc<Cell<bool>>, f: impl FnOnce() -> R) -> R {
    thread_state::with(|locals| locals.swipe_claim.borrow_mut().push(Rc::clone(claim)));
    let _guard = SwipeClaimGuard;
    f()
}

/// The swipe-claim cell of the navigator (or `crate::edge_pan`) currently
/// forwarding a `Down` to its child, or `None` if none is (a top-level
/// navigator's `Down` handling, or any non-`Down` event).
pub(crate) fn ambient_swipe_claim() -> Option<Rc<Cell<bool>>> {
    thread_state::with(|locals| locals.swipe_claim.borrow().last().cloned())
}

// --- Edge-pan claims: "did an edge pan below me take this Down's edge?" ------

/// The four per-edge claim cells one `crate::edge_pan` installs around its
/// child's in-zone `Down`, indexed by the pan's edge (`EdgePanEdge`'s
/// discriminant order). A nested edge pan that tracks the `Down` sets the cell
/// of its own edge, and an enclosing pan on that edge then stands down, so
/// the innermost pan on an edge wins.
///
/// These claims are kept apart from the navigator's swipe claim on purpose: a
/// navigator defers to anything that set its cell, while a navigator's pop
/// swipe must win over an edge pan on its page. So an edge pan never writes
/// its own arm into a navigator's cell, and a navigator never reads these.
#[derive(Clone)]
pub(crate) struct EdgePanClaims([Rc<Cell<bool>>; 4]);

impl EdgePanClaims {
    /// Four fresh cells, none claimed.
    pub(crate) fn new() -> Self {
        Self(std::array::from_fn(|_| Rc::new(Cell::new(false))))
    }

    /// The claim cell of edge `index` (`0..4`).
    pub(crate) fn edge(&self, index: usize) -> &Rc<Cell<bool>> {
        &self.0[index]
    }

    /// OR every edge of `other` into the same edge here, so a claim made
    /// below a pan reaches the pan's own enclosing one.
    pub(crate) fn absorb(&self, other: &EdgePanClaims) {
        for (mine, theirs) in self.0.iter().zip(&other.0) {
            mine.set(mine.get() || theirs.get());
        }
    }
}

/// Pops an [`EdgePanClaims`] group (four cells plus the marker) on drop.
struct EdgePanClaimsGuard;

impl Drop for EdgePanClaimsGuard {
    fn drop(&mut self) {
        let _ = thread_state::try_with(|locals| {
            let mut stack = locals.swipe_claim.borrow_mut();
            let len = stack.len().saturating_sub(5);
            stack.truncate(len);
        });
    }
}

/// Run `f` with `claims` installed for every edge pan reached underneath (see
/// [`enclosing_edge_pan_claims`]).
///
/// The group rides the swipe-claim stack, which keeps frust-widgets at one
/// thread-local: its four cells are pushed in edge order and the last one is
/// pushed a second time as a marker. Navigators push a fresh cell per `Down`,
/// so two adjacent entries that are the same cell occur only here. `f` must
/// install the pan's own navigator cell with [`with_swipe_claim`] before it
/// forwards the `Down`, so a navigator beneath reports into that cell and not
/// into the marker.
pub(crate) fn with_edge_pan_claims<R>(claims: &EdgePanClaims, f: impl FnOnce() -> R) -> R {
    thread_state::with(|locals| {
        let mut stack = locals.swipe_claim.borrow_mut();
        stack.extend(claims.0.iter().cloned());
        stack.push(Rc::clone(&claims.0[3]));
    });
    let _guard = EdgePanClaimsGuard;
    f()
}

/// The claim group of the nearest edge pan currently forwarding a `Down` to its
/// child, past any navigator in between, or `None` when no edge pan is. Read it
/// before installing your own group, or it finds that one.
pub(crate) fn enclosing_edge_pan_claims() -> Option<EdgePanClaims> {
    thread_state::with(|locals| {
        let stack = locals.swipe_claim.borrow();
        (4..stack.len()).rev().find_map(|i| {
            Rc::ptr_eq(&stack[i], &stack[i - 1])
                .then(|| EdgePanClaims(std::array::from_fn(|edge| Rc::clone(&stack[i - 4 + edge]))))
        })
    })
}

/// Whether a navigator hosted under `host_reach` is itself reachable: `true` at
/// the top level (no hosting page), otherwise whatever the hosting page's cell
/// currently says.
pub(super) fn host_reachable(host_reach: Option<&Rc<Cell<bool>>>) -> bool {
    host_reach.is_none_or(|cell| cell.get())
}
