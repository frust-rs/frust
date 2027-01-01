//! Native sheets whose body is a frust view: the platform-neutral plumbing
//! behind `show_native_sheet_view` and the host view the app places once.
//!
//! A plugin cannot mount a subtree into the main render root by itself, and
//! an overlay a page registers stops painting when that page leaves the
//! tree. So the body lives under [`NativeSheetHost`] ([`native_sheet_host`]),
//! which the app places once above its navigator; while a view sheet is live
//! it mounts the body as a [`HostedSurface`] subtree that paints on the
//! surface the platform arm places inside the native sheet.
//!
//! One process-wide slot ([`VIEW`], a `Mutex` recovering from poisoning)
//! holds the placed host's token and the live body: at most one sheet is
//! live, so one body slot is enough. Every change is generation-checked and
//! owes the shell a frame, whose rebuild lets the host follow; the body
//! builder runs only in the host's build, and nothing here sets a signal.
//! (The drawn alert and plain sheet the same host mounts have their own slot
//! and do wake the host through a signal: `drawn`'s module doc.)
//!
//! Request, end and drop semantics, and platform support, are in
//! `docs/native-widgets/presentations.md` (*Sheets with Frust Content*).

use std::sync::{Arc, Mutex, MutexGuard};

use frust::authoring::{
    build_child, event_child_reporting_claim, rebuild_child, retire_stale_focus_links,
    route_event_single, teardown_child,
};
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, Component, ComponentView, EventCtx,
    EventResult, HostedSurface, HostedSurfaceId, InputEvent, LayoutCtx, PaintCtx, PaintScene,
    SemanticsCtx, View, Widget, component,
};
use kurbo::{Point, Size};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use super::UnsupportedSheet;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use super::drawn;
use super::{
    Claim, Kind, PresentError, Presentation, SheetHost, SheetOutcome, SheetSender, SheetSpec,
    live_kind, next_generation, submit,
};

/// The sheet arm a view sheet presents through: on Android and on iOS the
/// sheet arm, which hosts the body's surface; macOS and every other target
/// answer `Unsupported` until their arm reads the spec's hosted surface.
#[cfg(target_os = "android")]
pub(crate) type ViewSheetPlatformHost = super::android_sheet::Host;
#[cfg(target_os = "ios")]
pub(crate) type ViewSheetPlatformHost = super::apple_sheet::Host;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) type ViewSheetPlatformHost = UnsupportedSheet;

// Pinned at compile time, so `cargo ndk check` and an iOS `cargo check` prove
// the halves no host test can run: these coercions only type-check when the
// alias names exactly that arm.
#[cfg(target_os = "android")]
const _: fn(ViewSheetPlatformHost) -> super::android_sheet::Host = |host| host;
#[cfg(target_os = "ios")]
const _: fn(ViewSheetPlatformHost) -> super::apple_sheet::Host = |host| host;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const _: fn(ViewSheetPlatformHost) -> UnsupportedSheet = |host| host;

/// Builds a view sheet's body. Called only by the host view's build, on the
/// UI thread; `Send + Sync` so the registry can hold it.
pub(crate) type BodyBuild = Arc<dyn Fn() -> AnyView<()> + Send + Sync>;

/// Erase `builder` into a [`BodyBuild`].
pub(crate) fn body_build<V, F>(builder: F) -> BodyBuild
where
    V: View<()>,
    F: Fn() -> V + Send + Sync + 'static,
{
    Arc::new(move || AnyView::new(builder()))
}

/// The live view sheet's body.
struct LiveBody {
    /// The presentation it belongs to.
    generation: u64,
    /// The surface it paints on; the wire's `hostedSurface`.
    id: HostedSurfaceId,
    build: BodyBuild,
    /// The arm's `SheetHost::dismiss`, for the drop hook.
    dismiss: fn(u64),
}

/// The registry: the placed host's token and the live body.
struct ViewSlot {
    host: Option<u64>,
    /// The placed host's [`NativeSheetHost::drawn_presentations`].
    #[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
    drawn: bool,
    body: Option<LiveBody>,
}

/// The process-wide registry (module doc's *The registry*).
static VIEW: Mutex<ViewSlot> = Mutex::new(ViewSlot {
    host: None,
    drawn: true,
    body: None,
});

/// Lock [`VIEW`], recovering from poisoning like `super::lock_active`: the
/// guarded data is two plain `Option`s, coherent after any panic.
fn lock_view() -> MutexGuard<'static, ViewSlot> {
    VIEW.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The body changed: owe the shell the frame whose rebuild lets the host
/// follow. Callable from any thread; never with [`VIEW`] locked.
fn mounts_changed() {
    frust::texture::request_frame();
}

/// Present a sheet whose body is built by `build` through the arm `H` — see
/// the module doc's *Lifecycle*. Refusals, in order: `InvalidSpec`,
/// `NoViewHost`, `Busy`, then the arm's own.
pub(crate) fn show_view_sheet_on<H: SheetHost>(
    mut spec: SheetSpec,
    build: BodyBuild,
) -> Presentation<SheetOutcome> {
    let id = HostedSurfaceId::next();
    spec.hosted_surface = Some(id.value());
    if let Err(err) = spec.validate() {
        return Presentation::ready(Err(err));
    }
    if lock_view().host.is_none() {
        log::warn!(
            "frust-native-widgets: a sheet with a view body was requested but no \
             native_sheet_host is placed; place it once above the app's navigator"
        );
        return Presentation::ready(Err(PresentError::NoViewHost));
    }
    let mut presentation = submit(Claim::Sheet, |tx, generation| {
        H::show_sheet(spec, SheetSender::new(tx), generation)?;
        mount(LiveBody {
            generation,
            id,
            build,
            dismiss: H::dismiss,
        });
        Ok(())
    });
    if presentation.handle.is_some() {
        presentation.abandon = Some(abandon);
    }
    presentation
}

/// Mount `body` while its generation still holds the sheet slot. Checked
/// after the write as well: a release racing it either finds the body and
/// takes it, or ran first, and then the second check takes it back out.
fn mount(body: LiveBody) {
    let generation = body.generation;
    if live_kind(generation) != Some(Kind::Sheet) {
        return;
    }
    let displaced = lock_view().body.replace(body);
    drop(displaced);
    if live_kind(generation) != Some(Kind::Sheet) {
        release(generation);
        return;
    }
    mounts_changed();
}

/// Take the body of `generation` out of the registry, if it is the live one.
fn take_body(generation: u64) -> Option<LiveBody> {
    let mut view = lock_view();
    if view
        .body
        .as_ref()
        .is_some_and(|body| body.generation == generation)
    {
        view.body.take()
    } else {
        None
    }
}

/// The presentation `generation` ended: unmount its body. Called by
/// [`super::release_if_live`] on every release, so a no-op for any other
/// presentation.
pub(crate) fn release(generation: u64) {
    if let Some(body) = take_body(generation) {
        drop(body);
        mounts_changed();
    }
}

/// The drop hook of a view sheet's `Presentation`: dismiss the native sheet
/// while it is still live, and unmount the body. A no-op once it resolved.
fn abandon(generation: u64) {
    let Some(body) = take_body(generation) else {
        return;
    };
    // Checked, then released, before reaching the arm, which may resolve
    // synchronously and re-enter `release_if_live`.
    if live_kind(generation) == Some(Kind::Sheet) {
        (body.dismiss)(generation);
    }
    drop(body);
    mounts_changed();
}

/// Whether a `native_sheet_host` is in the tree and draws alerts and sheets.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(super) fn draws_presentations() -> bool {
    let view = lock_view();
    view.host.is_some() && view.drawn
}

/// Make `token` the placed host, if none is, recording whether it `draws`.
/// `true` when it is the placed host afterwards.
fn claim_host(token: u64, draws: bool) -> bool {
    let mut view = lock_view();
    if view.host.is_some_and(|host| host != token) {
        return false;
    }
    view.host = Some(token);
    view.drawn = draws;
    true
}

/// Withdraw `token` as the placed host, if it is.
fn release_host(token: u64) {
    let mut view = lock_view();
    if view.host == Some(token) {
        view.host = None;
    }
}

/// The live body the host `token` mounts: its generation, surface id and
/// builder. `None` when no body is live or `token` is not the placed host.
fn live_body_for(token: u64) -> Option<(u64, HostedSurfaceId, BodyBuild)> {
    let view = lock_view();
    if view.host != Some(token) {
        return None;
    }
    view.body
        .as_ref()
        .map(|body| (body.generation, body.id, Arc::clone(&body.build)))
}

/// The body's state boundary: a component over `()` whose build runs the
/// app's builder, so the body is a `View<()>` whatever the host's state is.
struct SheetBody {
    build: BodyBuild,
}

impl Component for SheetBody {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        (self.build)()
    }
}

/// The host view that mounts a native sheet's frust body while the sheet is
/// live, and draws the alert and the plain sheet where no native one exists;
/// place it once, near the app's root and above its navigator. See
/// [`native_sheet_host`].
pub struct NativeSheetHost<V> {
    child: V,
    drawn_presentations: bool,
}

impl<V> NativeSheetHost<V> {
    /// Whether this host draws `show_native_alert`'s alert and
    /// `show_native_sheet`'s sheet where no native one exists (default
    /// `true`). With `false` those calls resolve
    /// [`PresentError::Unsupported`] and log one warning of each kind, as with
    /// no host placed. Sheets with frust content are not affected, and on
    /// Android and iOS the setting does nothing. A changed value applies to
    /// the next request; a dialog already up stays.
    #[must_use]
    pub fn drawn_presentations(mut self, enabled: bool) -> Self {
        self.drawn_presentations = enabled;
        self
    }
}

/// Wrap the app's `child` in the host a sheet's frust body mounts under —
/// required by `show_native_sheet_view`, which resolves
/// [`PresentError::NoViewHost`] while no host is placed.
///
/// Place it **once**, near the root of the app, **above its navigator**, so
/// it stays in the tree whichever page is showing: a host inside a page
/// leaves with that page. A second host placed while one is mounted mounts
/// nothing (logged); the child is laid out, painted and routed exactly as
/// without the host.
///
/// **Platform support:** Android hosts the body in its native
/// `BottomSheetDialog`, iOS/iPadOS in its native page sheet. macOS and the
/// other platforms do not yet: they resolve a view sheet `Unsupported`, and
/// the host mounts no body.
///
/// On desktop Linux, Windows and web the host also draws `show_native_alert`'s
/// alert over the whole app, and there and on macOS `show_native_sheet`'s
/// sheet; without a host, or with
/// [`drawn_presentations(false)`](NativeSheetHost::drawn_presentations), those
/// calls resolve [`PresentError::Unsupported`].
/// Android and iOS show their own alerts and sheets, and macOS its own alert,
/// and need no host for them.
///
/// ```ignore
/// impl Component for Root {
///     type State = RootState;
///
///     fn init(&self) -> RootState {
///         RootState { nav: NavigatorController::new() }
///     }
///
///     fn build(&self, state: &mut RootState) -> impl View<RootState> {
///         native_sheet_host(navigator(state.nav.clone(), home_page()))
///     }
/// }
/// ```
pub fn native_sheet_host<V>(child: V) -> NativeSheetHost<V> {
    NativeSheetHost {
        child,
        drawn_presentations: true,
    }
}

/// The body the host mounted: which presentation, the view it was built
/// from (its prev for the next rebuild) and the [`HostedSurface`] pod.
struct MountedBody {
    generation: u64,
    view: ComponentView<SheetBody>,
    pod: ChildPod,
}

/// The retained widget of a [`NativeSheetHost`]: the app's child and, while
/// a view sheet is live, its body's [`HostedSurface`] marker.
pub struct NativeSheetHostWidget {
    /// This host's registry token.
    token: u64,
    /// [`NativeSheetHost::drawn_presentations`].
    drawn_presentations: bool,
    /// The app's child; off Android and iOS inside a [`Page`] pod.
    child: ChildPod,
    body: Option<MountedBody>,
    /// The drawn alert and sheet, on the targets with no native one.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    drawn: drawn::Layer,
}

impl NativeSheetHostWidget {
    /// Follow both registries: the sheet's body and the drawn dialogs.
    fn sync<Outer: 'static>(&mut self, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        let flags = self.sync_body::<Outer>(ctx);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let flags = flags | {
            let placed = claim_host(self.token, self.drawn_presentations);
            let (drawn, opened) = self.drawn.sync::<Outer>(self.token, placed, ctx);
            if opened {
                end_hover_over(&mut self.child);
            }
            drawn
        };
        flags
    }

    /// Follow the registry: rebuild the mounted body while its sheet is live,
    /// tear it down once it is not, mount a newly live one.
    fn sync_body<Outer: 'static>(&mut self, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        // A host that found another placed retries, so a replaced host is
        // succeeded once the old one is gone.
        let live = if claim_host(self.token, self.drawn_presentations) {
            live_body_for(self.token)
        } else {
            None
        };
        if let Some(mounted) = &mut self.body
            && live
                .as_ref()
                .is_some_and(|(generation, ..)| *generation == mounted.generation)
        {
            return rebuild_body::<Outer>(mounted, ctx);
        }
        let mut flags = ChangeFlags::NONE;
        if self.body.is_some() {
            self.unmount_body::<Outer>(ctx);
            flags = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if let Some((generation, id, build)) = live {
            self.body = Some(mount_body::<Outer>(generation, id, build, ctx));
            flags = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    fn unmount_body<Outer: 'static>(&mut self, ctx: &mut BuildCtx<'_>) {
        if let Some(mut mounted) = self.body.take()
            && let Some(hosted) = mounted
                .pod
                .widget_mut_for_rebuild()
                .downcast_mut::<HostedSurface>()
        {
            teardown_child::<Outer, _>(&mounted.view, hosted.child_mut(), ctx);
        }
    }
}

/// The app's child behind one more pod, which the host replaces to end the
/// hover over the page as a drawn dialog opens.
///
/// A pointer the dialog's overlay entry takes leaves the page's hover where it
/// was, and the one way out of frust-core a widget has to end a hover is to
/// drop a pod that holds it ([`end_hover_over`]). This pod holds it whenever
/// anything inside the page does.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct Page {
    child: ChildPod,
}

/// What a replaced [`Page`] pod is left holding.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct Vacated;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Widget for Vacated {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::ZERO)
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Widget for Page {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.child);
    }

    fn hit_test_self(&self) -> bool {
        false
    }
}

/// Replace the [`Page`] pod `page`, keeping the app's subtree, its press and
/// its focus link. A dropped pod that holds the live hover ends it, in the
/// rebuild that is running.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn end_hover_over(page: &mut ChildPod) {
    let Some(old) = page.widget_mut_for_rebuild().downcast_mut::<Page>() else {
        return;
    };
    let child = std::mem::replace(&mut old.child, ChildPod::new(Box::new(Vacated)));
    let mut fresh = ChildPod::new(Box::new(Page { child }));
    fresh.set_active(page.is_active());
    if page.holds_live_focus() {
        fresh.set_focused(true);
        // Or the drop would report the session lost.
        page.set_focused(false);
    }
    *page = fresh;
}

/// Build the app's `child` into the host's pod.
fn build_page<State: 'static, V: View<State>>(child: &V, ctx: &mut BuildCtx<'_>) -> ChildPod {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let child = build_child(child, ctx);
        ChildPod::new(Box::new(Page { child }))
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        build_child(child, ctx)
    }
}

/// Rebuild the app's child in the pod [`build_page`] built.
fn rebuild_page<State: 'static, V: View<State>>(
    prev: &V,
    next: &V,
    page: &mut ChildPod,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let linked = page.holds_live_focus();
        let Some(widget) = page.widget_mut_for_rebuild().downcast_mut::<Page>() else {
            return ChangeFlags::NONE;
        };
        let flags = ctx.with_focus_link(linked, |ctx| {
            rebuild_child(prev, next, &mut widget.child, ctx)
        });
        if flags.contains(ChangeFlags::LAYOUT) {
            page.mark_layout_dirty();
        } else if flags.contains(ChangeFlags::PAINT) {
            page.mark_paint_dirty();
        }
        flags
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        rebuild_child(prev, next, page, ctx)
    }
}

/// Tear the app's child down from the pod [`build_page`] built.
fn teardown_page<State: 'static, V: View<State>>(
    child: &V,
    page: &mut ChildPod,
    ctx: &mut BuildCtx<'_>,
) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(widget) = page.widget_mut_for_rebuild().downcast_mut::<Page>() {
        teardown_child(child, &mut widget.child, ctx);
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    teardown_child(child, page, ctx);
}

/// Build the body for `generation` into a fresh [`HostedSurface`] pod.
fn mount_body<Outer: 'static>(
    generation: u64,
    id: HostedSurfaceId,
    build: BodyBuild,
    ctx: &mut BuildCtx<'_>,
) -> MountedBody {
    let view = component(SheetBody { build });
    // A brand-new pod holds no focus link: build it with the chain closed,
    // as `build_child` does.
    let element = ctx.with_focus_link(false, |ctx| View::<Outer>::build(&view, ctx));
    let marker = HostedSurface::new(id, Box::new(element));
    MountedBody {
        generation,
        view,
        pod: ChildPod::new(Box::new(marker)),
    }
}

/// Rebuild the mounted body in place (a component's build always re-runs).
fn rebuild_body<Outer: 'static>(mounted: &mut MountedBody, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
    let Some(hosted) = mounted
        .pod
        .widget_mut_for_rebuild()
        .downcast_mut::<HostedSurface>()
    else {
        return ChangeFlags::NONE;
    };
    let flags = rebuild_child::<Outer, _>(&mounted.view, &mounted.view, hosted.child_mut(), ctx);
    if flags.contains(ChangeFlags::LAYOUT) {
        mounted.pod.mark_layout_dirty();
    } else if flags.contains(ChangeFlags::PAINT) {
        mounted.pod.mark_paint_dirty();
    }
    flags
}

impl<Outer: 'static, V: View<Outer>> View<Outer> for NativeSheetHost<V> {
    type Element = NativeSheetHostWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> NativeSheetHostWidget {
        let token = next_generation();
        if !claim_host(token, self.drawn_presentations) {
            log::warn!(
                "frust-native-widgets: a second native_sheet_host is placed; it mounts no sheet \
                 body while the first is in the tree"
            );
        }
        let mut element = NativeSheetHostWidget {
            token,
            drawn_presentations: self.drawn_presentations,
            child: build_page(&self.child, ctx),
            body: None,
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            drawn: drawn::Layer::default(),
        };
        element.sync::<Outer>(ctx);
        element
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut NativeSheetHostWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let flags = rebuild_page(&prev.child, &self.child, &mut element.child, ctx);
        element.drawn_presentations = self.drawn_presentations;
        flags | element.sync::<Outer>(ctx)
    }

    fn teardown(&self, element: &mut NativeSheetHostWidget, ctx: &mut BuildCtx<'_>) {
        teardown_page(&self.child, &mut element.child, ctx);
        element.unmount_body::<Outer>(ctx);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            element.drawn.unmount::<Outer>(ctx);
            drawn::host_gone(element.token);
        }
        release_host(element.token);
    }
}

/// Withdraws the host when the tree is dropped without `View::teardown`; a
/// no-op after it (the token is generation-checked).
impl Drop for NativeSheetHostWidget {
    fn drop(&mut self) {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        drawn::host_gone(self.token);
        release_host(self.token);
    }
}

impl Widget for NativeSheetHostWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        if let Some(body) = &mut self.body {
            // The marker takes no space; it lays its subtree out to the
            // surface size the shell reports.
            body.pod.layout_child(ctx, &bc.loosen());
            body.pod.set_origin(Point::ZERO);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        self.drawn.layout(ctx);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
        if let Some(body) = &mut self.body {
            // Publishes the body's frame; never paints into `scene`.
            body.pod.paint_child(ctx, scene);
        }
        // Registered last, so the dialogs come after the child's own surfaces.
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        self.drawn.paint(ctx);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(result) = self.drawn.event(ctx, event, &mut self.child) {
            return result;
        }
        let Some(body) = &mut self.body else {
            return route_event_single(&mut self.child, ctx, event);
        };
        retire_stale_focus_links([&mut self.child, &mut body.pod]);
        if event.is_broadcast() {
            // The body's input arrives as an overlay event, a broadcast; a
            // focus claim inside the sheet ends the app's link.
            self.child.event_child(ctx, event);
            let (_, claimed) = event_child_reporting_claim(&mut body.pod, ctx, event);
            if claimed && self.child.is_focused() {
                self.child.set_focused(false);
            }
            return EventResult::Ignored;
        }
        if event.is_focus_routed() && body.pod.holds_live_focus() {
            return body.pod.event_child(ctx, event);
        }
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // A drawn dialog is modal: nothing beneath it is published.
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if self.drawn.semantics(ctx) {
            return;
        }
        self.child.semantics_child(ctx);
        if let Some(body) = &self.body {
            body.pod.semantics_child(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.child);
        if let Some(body) = &self.body {
            visitor(&body.pod);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        self.drawn.visit(visitor);
    }
}

/// Test seams for the `api` layer's tests: reset the registry, and place a
/// host without building one.
#[cfg(test)]
pub(crate) mod test_support {
    use super::{lock_view, next_generation};

    /// Clear the registry: no host placed, no body live.
    pub(crate) fn reset() {
        let mut view = lock_view();
        view.host = None;
        view.drawn = true;
        view.body = None;
    }

    /// Place a host by token alone, as a built [`super::NativeSheetHost`]
    /// does.
    pub(crate) fn place_host() {
        lock_view().host = Some(next_generation());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Poll;

    use frust_core::{DiscardScene, FrameTime, RenderRoot};

    use super::*;
    use crate::present::tests::{
        FAKE_SHEET, FakeSheetHost, isolated_sheet, poll_once, sheet_resolves, sheet_spec,
    };
    use crate::present::{DismissReason, SheetContent, live_since, show_sheet_on};

    /// [`isolated_sheet`] plus a clean registry before and after.
    fn isolated_view<R>(f: impl FnOnce() -> R) -> R {
        isolated_sheet(|| {
            test_support::reset();
            let result = f();
            test_support::reset();
            result
        })
    }

    /// A leaf filling its box.
    struct Leaf;

    struct LeafWidget;

    impl Widget for LeafWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    impl<State: 'static> View<State> for Leaf {
        type Element = LeafWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget {
            LeafWidget
        }
        fn rebuild(&self, _prev: &Self, _: &mut LeafWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    fn leaf_body() -> BodyBuild {
        body_build(|| Leaf)
    }

    /// A body-only spec: a title, detents and the grabber.
    fn view_spec() -> SheetSpec {
        SheetSpec::new(SheetContent::new().with_title("Pick a colour"))
    }

    /// The live body's generation and surface id, if any.
    fn live() -> Option<(u64, u64)> {
        lock_view()
            .body
            .as_ref()
            .map(|body| (body.generation, body.id.value()))
    }

    fn dismissed() -> Vec<u64> {
        FAKE_SHEET.with(|fake| fake.borrow().dismissed.clone())
    }

    #[test]
    fn a_view_sheet_mounts_one_body_while_live_and_none_after() {
        isolated_view(|| {
            test_support::place_host();
            let mut presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            let generation = presentation.handle().expect("accepted").generation;
            let (live_generation, _) = live().expect("one body mounted while live");
            assert_eq!(live_generation, generation);
            assert_eq!(FAKE_SHEET.with(|fake| fake.borrow().shown), 1);

            assert!(sheet_resolves(Ok(SheetOutcome::Dismissed(
                DismissReason::User
            ))));
            assert_eq!(live(), None, "the body leaves with the presentation");
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(SheetOutcome::Dismissed(DismissReason::User)))
            );
            drop(presentation);
            assert!(dismissed().is_empty(), "a resolved sheet is not dismissed");
        });
    }

    #[test]
    fn the_wire_carries_the_mounted_body_id() {
        isolated_view(|| {
            test_support::place_host();
            let _presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            let (_, id) = live().expect("mounted");
            let mut spec = view_spec();
            spec.hosted_surface = Some(id);
            assert!(
                crate::present::wire::sheet_json(&spec)
                    .ends_with(&format!(",\"hostedSurface\":{id}}}"))
            );
        });
    }

    #[test]
    fn dropping_a_live_view_sheet_dismisses_it_and_unmounts_the_body() {
        isolated_view(|| {
            test_support::place_host();
            let presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            let generation = presentation.handle().expect("accepted").generation;
            assert!(live().is_some());

            drop(presentation);
            assert_eq!(dismissed(), vec![generation], "dismissed through the arm");
            assert_eq!(live(), None);
            assert!(live_since().is_none(), "the slot is free");
        });
    }

    #[test]
    fn dropping_a_plain_sheet_does_not_dismiss_it() {
        isolated_view(|| {
            test_support::place_host();
            let presentation = show_sheet_on::<FakeSheetHost>(sheet_spec());
            drop(presentation);
            assert!(dismissed().is_empty());
            assert!(live_since().is_none());
            assert_eq!(live(), None);
        });
    }

    #[test]
    fn a_second_sheet_while_one_is_live_is_busy_and_mounts_nothing() {
        isolated_view(|| {
            test_support::place_host();
            let first = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            let mounted = live();
            assert!(mounted.is_some());

            let mut second = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            assert_eq!(second.handle(), None);
            assert_eq!(poll_once(&mut second), Poll::Ready(Err(PresentError::Busy)));
            let mut plain = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert_eq!(poll_once(&mut plain), Poll::Ready(Err(PresentError::Busy)));
            assert_eq!(live(), mounted, "still the first sheet's body alone");
            assert_eq!(FAKE_SHEET.with(|fake| fake.borrow().shown), 1);

            // Dropping a refused request touches nothing.
            drop(second);
            assert!(dismissed().is_empty());
            assert_eq!(live(), mounted);
            drop(first);
        });
    }

    /// Off Android and iOS (macOS included) the alias is still
    /// [`UnsupportedSheet`] (also pinned at compile time above, where the
    /// Android and iOS halves are their sheet arms — checked by
    /// `cargo ndk check` and an iOS `cargo check`, not runnable here).
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn off_android_and_ios_a_view_sheet_presents_through_the_unsupported_arm() {
        use std::any::TypeId;
        assert_eq!(
            TypeId::of::<ViewSheetPlatformHost>(),
            TypeId::of::<UnsupportedSheet>()
        );
    }

    /// On iOS the alias is the UIKit sheet arm; compiled by an iOS
    /// `clippy --all-targets`, run only by an on-device test binary.
    #[cfg(target_os = "ios")]
    #[test]
    fn on_ios_a_view_sheet_presents_through_the_uikit_arm() {
        use std::any::TypeId;
        assert_eq!(
            TypeId::of::<ViewSheetPlatformHost>(),
            TypeId::of::<crate::present::apple_sheet::Host>()
        );
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn the_unsupported_arm_resolves_unsupported_and_mounts_nothing() {
        isolated_view(|| {
            test_support::place_host();
            let mut presentation =
                show_view_sheet_on::<ViewSheetPlatformHost>(view_spec(), leaf_body());
            assert_eq!(presentation.handle(), None);
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Err(PresentError::Unsupported))
            );
            assert_eq!(live(), None);
            assert!(live_since().is_none());
        });
    }

    #[test]
    fn with_no_host_placed_nothing_is_presented() {
        isolated_view(|| {
            let mut presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            assert_eq!(presentation.handle(), None);
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Err(PresentError::NoViewHost))
            );
            assert_eq!(FAKE_SHEET.with(|fake| fake.borrow().shown), 0);
            assert!(live_since().is_none(), "no slot was claimed");
            assert_eq!(live(), None);
        });
    }

    #[test]
    fn a_body_beside_native_rows_is_refused_before_the_host_check() {
        isolated_view(|| {
            let mut presentation = show_view_sheet_on::<FakeSheetHost>(sheet_spec(), leaf_body());
            assert!(matches!(
                poll_once(&mut presentation),
                Poll::Ready(Err(PresentError::InvalidSpec(_)))
            ));
            assert_eq!(live(), None);
        });
    }

    /// A render root holding `native_sheet_host(Leaf)`.
    struct Harness {
        root: RenderRoot<(), NativeSheetHost<Leaf>>,
    }

    impl Harness {
        fn new() -> Self {
            let mut harness = Self {
                root: RenderRoot::new(),
            };
            harness.frame();
            harness
        }

        /// Rebuild, lay out and paint one frame.
        fn frame(&mut self) {
            self.root
                .rebuild(&mut |_: &mut ()| native_sheet_host(Leaf), &mut ());
            self.root.layout(Size::new(400.0, 800.0));
            self.root.paint(&mut DiscardScene, FrameTime::ZERO);
        }

        /// The surface ids the last paint published.
        fn hosted(&self) -> Vec<u64> {
            self.root
                .hosted_surface_frames()
                .iter()
                .map(|frame| frame.id.value())
                .collect()
        }
    }

    #[test]
    fn the_host_mounts_the_live_body_as_a_hosted_surface_and_drops_it_after() {
        isolated_view(|| {
            let mut harness = Harness::new();
            assert!(harness.hosted().is_empty(), "no sheet, no surface");

            // Serialized by the test lock, so no other test builds through it.
            static BUILT: AtomicUsize = AtomicUsize::new(0);
            BUILT.store(0, Ordering::SeqCst);
            let presentation = show_view_sheet_on::<FakeSheetHost>(
                view_spec(),
                body_build(|| {
                    BUILT.fetch_add(1, Ordering::SeqCst);
                    Leaf
                }),
            );
            assert_eq!(BUILT.load(Ordering::SeqCst), 0, "never built off the host");
            let (_, id) = live().expect("mounted in the registry");

            harness.frame();
            assert_eq!(harness.hosted(), vec![id], "one marker, the registry's id");
            assert!(BUILT.load(Ordering::SeqCst) >= 1, "the host built the body");
            let surface = harness.root.hosted_surface_frames()[0].id;
            assert!(
                harness
                    .root
                    .report_hosted_surface(surface, Some(Size::new(400.0, 300.0)), true),
                "the shell's report reaches the live marker"
            );

            assert!(sheet_resolves(Ok(SheetOutcome::Dismissed(
                DismissReason::User
            ))));
            harness.frame();
            assert!(harness.hosted().is_empty(), "unmounted after it resolved");
            drop(presentation);
        });
    }

    #[test]
    fn a_built_host_is_the_placed_host_until_dropped() {
        isolated_view(|| {
            let harness = Harness::new();
            let mut presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            assert!(presentation.handle().is_some(), "the built host is placed");
            assert!(sheet_resolves(Ok(SheetOutcome::HostLost)));
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(SheetOutcome::HostLost))
            );

            drop(harness);
            let mut refused = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            assert_eq!(
                poll_once(&mut refused),
                Poll::Ready(Err(PresentError::NoViewHost))
            );
        });
    }

    #[test]
    fn a_view_sheet_is_unaffected_by_drawn_presentations_off() {
        isolated_view(|| {
            let mut root = RenderRoot::new();
            root.rebuild(
                &mut |_: &mut ()| native_sheet_host(Leaf).drawn_presentations(false),
                &mut (),
            );
            let presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            assert!(presentation.handle().is_some());
            assert!(live().is_some());
        });
    }

    #[test]
    fn a_second_host_mounts_nothing() {
        isolated_view(|| {
            let mut first = Harness::new();
            let mut second = Harness::new();
            let _presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            let (_, id) = live().expect("mounted");
            first.frame();
            second.frame();
            assert_eq!(first.hosted(), vec![id]);
            assert!(second.hosted().is_empty(), "only the placed host mounts");
        });
    }

    #[test]
    fn another_generations_release_leaves_the_body_mounted() {
        isolated_view(|| {
            test_support::place_host();
            let presentation = show_view_sheet_on::<FakeSheetHost>(view_spec(), leaf_body());
            let generation = presentation.handle().expect("accepted").generation;
            release(generation.wrapping_add(1));
            abandon(generation.wrapping_add(1));
            assert!(live().is_some(), "generation-checked: a no-op");
            assert!(dismissed().is_empty());
            drop(presentation);
            assert_eq!(live(), None);
        });
    }
}
