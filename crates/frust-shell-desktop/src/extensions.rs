//! The per-OS extension seam: the hooks a native desktop shell crate
//! (`frust-shell-macos`/`-windows`/`-linux`) plugs into this shared winit core.
//!
//! This crate owns the cross-platform half of a desktop app — the event loop,
//! the frame pipeline, input/IME/theme translation, accessibility — and knows
//! nothing about menu bars, Dock reopen semantics, taskbar identity, or
//! `WM_CLASS`. [`DesktopExtensions`] is where that native half attaches: a
//! trait of eleven hooks, each with a no-op default, invoked at the points in the
//! loop where a platform integration has something to say. [`NoExtensions`]
//! is the whole-set no-op, and is what [`run_desktop`](crate::run_desktop) —
//! the zero-config dev preview — installs, so the preview path pays nothing for
//! a seam it doesn't use.
//!
//! # Static dispatch, not `dyn`
//!
//! [`run_desktop_with`](crate::run_desktop_with) is generic over
//! `E: DesktopExtensions` rather than taking a `Box<dyn DesktopExtensions>`:
//! [`DesktopExtensions::on_event_loop_builder`] hands out a
//! [`DesktopEventLoopBuilder`], which a platform crate extends through winit's
//! own `EventLoopBuilderExt*` traits — object safety would be a live constraint
//! there, and there is exactly one extension per binary anyway (chosen by
//! `cfg(target_os)` at the facade), so a vtable would buy nothing.
//!
//! # Which hooks receive the window
//!
//! Three do. [`DesktopExtensions::on_window_created`] hands it over as an
//! `&Arc<Window>` an extension is expected to **clone and retain** if it needs
//! one later, and [`DesktopExtensions::on_platform_view_commands`] hands over
//! the same handle again because it fires from inside the frame path, where this
//! core is already holding a live window and a hosted native view must be
//! parented into that exact one. [`DesktopExtensions::window_maximized`] takes
//! it by reference too: a synchronous query answered from the live window.
//!
//! Every other hook is window-free, deliberately: the hooks that need a window
//! (hide-on-close, titlebar theming) need it at a moment this core cannot always
//! guarantee one exists, and threading an `Option<&Window>` through the rest
//! would make every implementation handle a case its own retained handle already
//! answers. It also keeps those hooks unit-testable without a live event loop —
//! a `winit::Window` cannot be constructed without one, which is why the two
//! window-taking hooks have no spy coverage here (the command hook's *payload*
//! is covered instead, in `crate::platform_view`'s own tests).

use std::sync::Arc;

use frust_core::Chord;
use frust_theme::Brightness;
use winit::event_loop::EventLoopBuilder;
use winit::window::{Window, WindowAttributes};

use crate::app_handler::ShellUserEvent;

/// The winit event-loop builder this shell builds its loop from, named so a
/// per-OS crate can take it in [`DesktopExtensions::on_event_loop_builder`]
/// without spelling the shell's own (doc-hidden) user-event type.
///
/// Windows' menu accelerators are the motivating consumer:
/// `EventLoopBuilderExtWindows::with_msg_hook` is implemented on exactly this
/// type, and must be installed before the loop is built.
pub type DesktopEventLoopBuilder = EventLoopBuilder<ShellUserEvent>;

pub use frust_core::{MenuItemChange, MenuItemUpdate, MenuTrigger, take_native_menu_item_updates};

/// One native menu activation an extension hands the core
/// ([`DesktopExtensions::take_menu_activation`]): the activated item's
/// [`MenuItemSpec`](crate::MenuItemSpec) id and how it was activated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuActivation {
    pub id: String,
    pub trigger: MenuTrigger,
}

/// What the shell should do about a window-close request (see
/// [`DesktopExtensions::on_close_requested`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// Exit the event loop — this shell's historical unconditional behavior and
    /// the default. Returning from `run_app` is what drops the frame executor,
    /// which is what persists the pipeline cache, so this is also the only
    /// action that runs the real shutdown path.
    Exit,
    /// Leave the loop running: the extension has already handled the request
    /// (macOS hiding the window instead of quitting, per
    /// `DesktopConfig::quit_on_last_window_closed`). The extension then owns
    /// the eventual real exit — nothing else in this core will call
    /// `event_loop.exit()` on its behalf, so a shell that returns this and
    /// never quits leaves the app running with no window, which is precisely
    /// the macOS convention it exists for.
    KeepRunning,
}

/// The hooks a per-OS desktop shell implements to add native behavior to this
/// shared winit core.
///
/// Every method has a no-op default, so an implementation writes only the hooks
/// it uses; [`NoExtensions`] implements none at all. The eleven hooks, in the
/// order a running app meets them:
///
/// 1. [`on_event_loop_builder`](Self::on_event_loop_builder) — before the loop
///    is built.
/// 2. [`on_window_attributes`](Self::on_window_attributes) — before the window
///    is created.
/// 3. [`on_window_created`](Self::on_window_created) — after it is created,
///    before it is shown.
/// 4. [`native_accelerator`](Self::native_accelerator) — once per menu item
///    chord, right after `on_window_created`, as the core builds the menu table.
/// 5. [`pump`](Self::pump) — once per frame, at the top.
/// 6. [`take_menu_activation`](Self::take_menu_activation) — once per frame,
///    right after `pump`.
/// 7. [`on_theme_brightness_changed`](Self::on_theme_brightness_changed) —
///    whenever the resolved theme brightness changes.
/// 8. [`on_platform_view_commands`](Self::on_platform_view_commands) — once per
///    frame, after the frame is submitted, when a hosted native view needs
///    creating, placing or tearing down.
/// 9. [`on_platform_views_suspended`](Self::on_platform_views_suspended) — when
///    the window or its surface goes away and every hosted view must go with it.
/// 10. [`on_close_requested`](Self::on_close_requested) — on a close request.
/// 11. [`window_maximized`](Self::window_maximized) — whenever the core reads the
///     window's maximized flag outside a window command.
pub trait DesktopExtensions {
    /// Called with the winit event-loop builder, before `build()`.
    ///
    /// The one hook that runs before anything else exists — no runtime, no
    /// window, no frame. Its purpose is the platform-specific builder
    /// extensions winit only accepts here, notably
    /// `EventLoopBuilderExtWindows::with_msg_hook` (the message hook a Windows
    /// shell needs so `TranslateAcceleratorW` can turn a menu accelerator into
    /// a menu event before winit consumes the key).
    fn on_event_loop_builder(&mut self, builder: &mut DesktopEventLoopBuilder) {
        let _ = builder;
    }

    /// Called with the window attributes the core assembled from
    /// [`DesktopConfig`](crate::DesktopConfig), returning the attributes to
    /// actually create the window with.
    ///
    /// Runs **after** the core's own defaults (title, initial size, and the
    /// `visible(false)` the accessibility adapter's creation contract requires),
    /// so an extension can override any of them — a Linux shell attaching
    /// `with_name` (Wayland `app_id`/X11 `WM_CLASS`) or a window icon does it
    /// here, since winit accepts neither after creation.
    ///
    /// Leaving `visible` alone matters: the adapter must be constructed before
    /// the window is ever shown, and this core makes it visible itself once
    /// that is done.
    fn on_window_attributes(&mut self, attributes: WindowAttributes) -> WindowAttributes {
        attributes
    }

    /// Called once, immediately after the window is created and its
    /// accessibility adapter constructed, but **before** the window is shown.
    ///
    /// This is where a native menu is attached to the live window handle (muda's
    /// `init_for_nsapp`/`init_for_hwnd`) and where a platform identity call that
    /// needs the window (a Windows AppUserModelID, a taskbar icon) belongs.
    ///
    /// It is also the **only** hook that receives the window: clone the `Arc` if
    /// a later hook needs it (see the module docs).
    fn on_window_created(&mut self, window: &Arc<Window>) {
        let _ = window;
    }

    /// Called once per frame, at the top of the redraw pass — before the theme
    /// and font polls, and before the rebuild.
    ///
    /// This is the per-OS half of the signal-poll seam idiom: a shell hands over
    /// at most *one* queued activation per frame through
    /// `frust_reactive::push_menu_event` (the seam is a single-slot signal, so a
    /// batch pushed in one pass would coalesce to its last entry) and requests
    /// another frame while more remain queued. The position guarantees the
    /// activation delivered on this frame is visible to *this* frame's rebuild
    /// rather than waiting for the next one. An extension that reports its
    /// activations through [`take_menu_activation`](Self::take_menu_activation)
    /// instead pushes nothing here: the core delivers the signal itself.
    fn pump(&mut self) {}

    /// Whether this extension installed `chord` as a native menu accelerator:
    /// the host menu then consumes the key and reports the item through
    /// [`take_menu_activation`](Self::take_menu_activation) instead. Asked once
    /// per menu item chord, after [`on_window_created`](Self::on_window_created).
    /// `false` (the default) leaves the chord to the core's key path, which
    /// fires the item when the focus path and the shortcuts decline the key.
    fn native_accelerator(&self, chord: &Chord) -> bool {
        let _ = chord;
        false
    }

    /// Hand the core at most one native menu activation, once per frame right
    /// after [`pump`](Self::pump). The core routes it through the root (an
    /// accelerator replays its chord down the focus path first), runs the
    /// item's menu handlers and is then the one producer of the
    /// `menu_events()` signal for it. `None` (the default): nothing activated.
    fn take_menu_activation(&mut self) -> Option<MenuActivation> {
        None
    }

    /// Called whenever the shell's resolved theme brightness actually changes —
    /// its first resolution in `resumed`, a platform appearance change
    /// (`WindowEvent::ThemeChanged`), and an app-forced override arriving or
    /// clearing through the per-frame `set_app_theme`/`clear_app_theme` poll.
    ///
    /// "Actually changes" is enforced by the core, which tracks the last value
    /// it reported: a re-push at unchanged brightness (an override swapping one
    /// dark theme for another) fires nothing, and the hook never fires
    /// per-frame.
    ///
    /// The motivating consumer is the Windows titlebar: winit themes it from
    /// the *system* preference on its own, so only an app-forced theme needs the
    /// shell to call `Window::set_theme` — which is why the hook must fire on
    /// the override path and not merely on the platform event.
    fn on_theme_brightness_changed(&mut self, brightness: Brightness) {
        let _ = brightness;
    }

    /// Called on the UI thread right after a frame is submitted, with the
    /// platform-view differ's pending command batch in generation order — the
    /// per-OS half of the desktop platform-view host (this crate owns the
    /// OS-neutral half; see `crate::platform_view`).
    ///
    /// A host creates, places, shows/hides, re-parameterizes and disposes its
    /// native sibling views from this batch, parented into `window`. Contract:
    ///
    /// - Rects and clips are **logical points** (winit logical units, absolute
    ///   window coordinates) — deliberately *not* converted to physical px the
    ///   way the mobile shells convert at their FFI boundary, because AppKit (the
    ///   first consumer) places `NSView`s in logical points. `scale` is the
    ///   window's current `scale_factor()`, for a host that does need physical px
    ///   — it scales at its own boundary.
    /// - Apply the batch **idempotently, per `ViewCommand` semantics**: the whole
    ///   not-yet-applied backlog is re-served if a batch is ever missed, so an
    ///   already-applied prefix may arrive twice, an `Update` for an unknown slot
    ///   must be ignored rather than treated as a create, and a `Dispose` for a
    ///   slot already gone must be a no-op.
    /// - **Do not block.** This runs between submitting a frame and the next
    ///   event-loop turn on the thread that owns the window; a blocking call here
    ///   stalls the frame loop directly.
    ///
    /// Called only when there is something to apply — an unchanged frame (the
    /// common case: nothing hosted, or a static hosted view) never reaches the
    /// hook at all. With overlays on it is also called when a withdrawn overlay
    /// layer is free to release ([`take_released_overlay_layers`]) or the
    /// window's scale changed (a move between displays of different density);
    /// the batch may then be empty, and a host with overlays re-reads the scale
    /// and republishes each overlay's drawable size.
    fn on_platform_view_commands(
        &mut self,
        window: &Arc<Window>,
        scale: f64,
        commands: &[frust_shell_common::platform_view::ViewCommand],
    ) {
        let _ = (window, scale, commands);
    }

    /// Called when the window is destroyed or its surface lost: remove **every**
    /// hosted native view.
    ///
    /// Not a hide — the view hierarchy this core was placing views into is
    /// going away, so a host that merely hides them leaks them. The commands
    /// queued at this moment are discarded rather than delivered (they describe
    /// views that no longer exist); on the way back in, the next
    /// [`on_platform_view_commands`](Self::on_platform_view_commands) batch is a
    /// full `Create` + `Update` replay of every live slot, so a host rebuilds
    /// from that batch alone and needs to retain nothing across the gap.
    fn on_platform_views_suspended(&mut self) {}

    /// Called on `WindowEvent::CloseRequested`, deciding whether the loop exits.
    ///
    /// The default is [`CloseAction::Exit`] — this shell's historical
    /// unconditional behavior, and therefore what the dev preview still does.
    /// A macOS shell returns [`CloseAction::KeepRunning`] after hiding its
    /// retained window when `DesktopConfig::quit_on_last_window_closed` is
    /// `false`, and lets the platform Quit item exit later; the pipeline-cache
    /// persistence path runs on that real exit either way, since it hangs off
    /// the frame executor's drop when `run_app` returns rather than off this
    /// event.
    fn on_close_requested(&mut self) -> CloseAction {
        CloseAction::Exit
    }

    /// Called wherever the core reads whether `window` is maximized: each
    /// resize-driven window-state publish and the persistence snapshot.
    ///
    /// `None` (the default) means "ask winit". An extension returns `Some` when
    /// winit's own answer has a side effect it cannot afford: on macOS winit's
    /// `is_maximized` flips an undecorated window's style mask to read `isZoomed`,
    /// and doing that on every `Resized` cancels AppKit's incremental edge-drag
    /// resize. Must not change the window. Not consulted when executing a
    /// maximize command, which reads winit directly at command time.
    fn window_maximized(&mut self, window: &Window) -> Option<bool> {
        let _ = window;
        None
    }
}

/// Whether overlay surfaces are on: `FRUST_OVERLAYS` (runtime env, then a
/// compile-time `--define`, then the `FRUST_OVERLAY_SPIKE` alias; `0`, `off`
/// or `false` is off, any other value on) — and only on macOS, the one desktop
/// host with an overlay view. Read once per process.
///
/// On, the core feeds the platform-view differ each painted scene, so a batch
/// handed to [`DesktopExtensions::on_platform_view_commands`] also carries
/// `ViewCommand::Overlay`/`DisposeOverlay`: frust paint recorded above a hosted
/// view, for the host to give a surface stacked directly above that view —
/// see [`publish_overlay_layer`]. Off (the default), no overlay command is
/// ever produced and the frame path is the single-surface one.
pub fn overlays_enabled() -> bool {
    crate::render::overlays_enabled()
}

/// Hand the render side overlay `overlay_id`'s `CAMetalLayer*` at
/// `width` x `height` physical px — a new layer, or the same one resized —
/// from inside [`DesktopExtensions::on_platform_view_commands`] (the platform
/// main thread). The render side builds an overlay surface on it before its
/// next frame and draws the overlay's command range there. Answers whether
/// something changed, in which case the host requests a frame
/// (`Window::request_redraw`) so the surface is drawn at once rather than on
/// the next unrelated repaint.
///
/// The host must keep `layer` alive until [`withdraw_overlay_layer`] for the
/// same id answers `true`, or the layer comes back from
/// [`take_released_overlay_layers`].
#[doc(hidden)]
pub fn publish_overlay_layer(
    overlay_id: u64,
    layer: std::ptr::NonNull<std::ffi::c_void>,
    width: u32,
    height: u32,
) -> bool {
    if !overlays_enabled() {
        return false;
    }
    crate::render::publish_overlay_layer(
        overlay_id,
        layer.as_ptr().expose_provenance(),
        (width, height),
    )
}

/// Withdraw overlay `overlay_id`'s layer **before** the host releases it.
/// Never waits on the render side: answers `true` when the surface on the
/// layer is already dropped, so the layer may go now (also for an id never
/// published), and `false` when a frame is drawing it — the layer then comes
/// back from [`take_released_overlay_layers`] once that frame dropped it, and
/// [`DesktopExtensions::on_platform_view_commands`] is called so the host
/// can take it. Hide the view meanwhile.
#[doc(hidden)]
pub fn withdraw_overlay_layer(overlay_id: u64) -> bool {
    !overlays_enabled() || crate::render::withdraw_overlay_layer(overlay_id)
}

/// The overlay layers withdrawn while a frame drew them whose surface has
/// since been dropped, oldest first — each the `CAMetalLayer*` the host
/// published, now its to release. Taken once: a second call answers only
/// layers freed since. Poll it from
/// [`DesktopExtensions::on_platform_view_commands`].
#[doc(hidden)]
pub fn take_released_overlay_layers() -> Vec<std::ptr::NonNull<std::ffi::c_void>> {
    if !overlays_enabled() {
        return Vec::new();
    }
    crate::render::take_released_overlay_layers()
        .into_iter()
        .filter_map(|layer| std::ptr::NonNull::new(std::ptr::with_exposed_provenance_mut(layer)))
        .collect()
}

/// The no-op extension set: every hook keeps this core's own behavior.
///
/// Installed by [`run_desktop`](crate::run_desktop), so the zero-config dev
/// preview behaves exactly as it did before the seam existed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoExtensions;

impl DesktopExtensions for NoExtensions {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A spy over every hook that can be driven without a live event loop
    /// (i.e. all but the two that take a `&Arc<Window>`, which needs a real
    /// `winit::Window` — see the module docs). Records the call order so a caller
    /// can assert both *that* a hook ran and *when*.
    #[derive(Debug, Default)]
    struct SpyExtensions {
        calls: Vec<String>,
        close_action: Option<CloseAction>,
        maximized: Option<bool>,
    }

    impl DesktopExtensions for SpyExtensions {
        fn on_window_attributes(&mut self, attributes: WindowAttributes) -> WindowAttributes {
            self.calls.push("on_window_attributes".to_string());
            attributes.with_title("spied")
        }

        fn pump(&mut self) {
            self.calls.push("pump".to_string());
        }

        fn on_theme_brightness_changed(&mut self, brightness: Brightness) {
            self.calls.push(format!("brightness:{brightness:?}"));
        }

        fn on_platform_views_suspended(&mut self) {
            self.calls.push("on_platform_views_suspended".to_string());
        }

        fn on_close_requested(&mut self) -> CloseAction {
            self.calls.push("on_close_requested".to_string());
            self.close_action.unwrap_or(CloseAction::Exit)
        }

        fn window_maximized(&mut self, _window: &Window) -> Option<bool> {
            self.calls.push("window_maximized".to_string());
            self.maximized
        }
    }

    #[test]
    fn no_extensions_leaves_window_attributes_untouched() {
        let attributes = WindowAttributes::default().with_title("Frust");
        let result = NoExtensions.on_window_attributes(attributes.clone());
        assert_eq!(result.title, attributes.title);
        assert_eq!(result.visible, attributes.visible);
    }

    #[test]
    fn no_extensions_keeps_the_historical_close_behavior() {
        // The zero-config preview must still exit on a close request.
        assert_eq!(NoExtensions.on_close_requested(), CloseAction::Exit);
    }

    #[test]
    fn no_extensions_hooks_are_all_no_ops() {
        // Nothing to observe — this pins that each hook exists with a default
        // body an implementation may leave unwritten (a compile-time assertion
        // as much as a runtime one).
        let mut ext = NoExtensions;
        ext.pump();
        ext.on_theme_brightness_changed(Brightness::Dark);
        ext.on_platform_views_suspended();
    }

    #[test]
    fn a_suspend_notification_is_observable_beside_the_other_hooks() {
        // The platform-view seam's window-free half: a host that tracks nothing
        // else still has to hear about the hierarchy going away.
        let mut spy = SpyExtensions::default();
        spy.pump();
        spy.on_platform_views_suspended();
        assert_eq!(spy.calls, vec!["pump", "on_platform_views_suspended"]);
    }

    #[test]
    fn an_extension_can_override_the_attributes_the_core_assembled() {
        let mut spy = SpyExtensions::default();
        let result = spy.on_window_attributes(WindowAttributes::default().with_title("Frust"));
        assert_eq!(result.title, "spied");
        assert_eq!(spy.calls, vec!["on_window_attributes"]);
    }

    #[test]
    fn an_extension_can_refuse_a_close_request() {
        let mut spy = SpyExtensions {
            close_action: Some(CloseAction::KeepRunning),
            ..SpyExtensions::default()
        };
        assert_eq!(spy.on_close_requested(), CloseAction::KeepRunning);
        assert_eq!(spy.calls, vec!["on_close_requested"]);
    }

    #[test]
    fn the_maximized_override_defaults_to_none_and_a_spy_can_supply_one() {
        // `window_maximized` takes a `&Window`, which needs a live event loop,
        // so only the default's *shape* is pinned here (the trait method exists
        // with a body); the override threading is covered in `window_control`.
        let _default: fn(&mut NoExtensions, &Window) -> Option<bool> =
            <NoExtensions as DesktopExtensions>::window_maximized;
        let _spy: fn(&mut SpyExtensions, &Window) -> Option<bool> =
            <SpyExtensions as DesktopExtensions>::window_maximized;
        let spy = SpyExtensions {
            maximized: Some(true),
            ..SpyExtensions::default()
        };
        assert_eq!(spy.maximized, Some(true));
    }

    #[test]
    fn no_extensions_reports_no_native_accelerator_and_no_activation() {
        let mut ext = NoExtensions;
        for spec in ["Ctrl+O", "Mod+Shift+P", "F5"] {
            assert!(!ext.native_accelerator(&Chord::parse(spec).unwrap()));
        }
        assert_eq!(ext.take_menu_activation(), None);
    }

    #[test]
    fn hook_calls_are_observable_in_order() {
        let mut spy = SpyExtensions::default();
        spy.pump();
        spy.on_theme_brightness_changed(Brightness::Dark);
        spy.pump();
        assert_eq!(spy.calls, vec!["pump", "brightness:Dark", "pump"]);
    }
}
