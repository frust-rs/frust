//! Windows desktop shell: the native Win32 half of `frust-shell-desktop`'s
//! [`DesktopExtensions`] seam.
//!
//! [`WindowsExtensions`] implements the trait's hooks against one
//! [`DesktopConfig`] — nothing here is hardcoded, and an app that configures
//! none of it gets the plain winit window the shared core builds on its own:
//!
//! | Config | Windows integration |
//! |--------|---------------------|
//! | `app_id` | The process AppUserModelID (taskbar grouping, notification attribution), set before the first window exists |
//! | `window_icon` | Both `ICON_SMALL` (titlebar/alt-tab) and `ICON_BIG` (taskbar), attached at window-attribute time |
//! | `menu_spec` | A native `HMENU` menu bar on the window's own handle, with `TranslateAcceleratorW` accelerators for the chords `ACCEL` expresses on every layout, and activations queued by muda's event handler — each tagged click or accelerator and carrying its own redraw — for the core to take one per frame |
//! | (resolved theme) | The titlebar's light/dark appearance, via winit's native `Window::set_theme` |
//!
//! # Module shape
//!
//! - `menu` — the platform-free `MenuSpec` → menu plan mapping, the
//!   native-accelerator policy and the activation queue behind it, plus the
//!   muda menu built from the plan.
//! - `theme` — the titlebar's wanted-brightness latch (round 1: re-applies on
//!   every core-signaled brightness change, not just the first — see that
//!   module's docs for why, and for the residual gap it does not close).
//! - `win32_glue` — this crate's **sanctioned-unsafe zone**: every `unsafe`
//!   block, and every `windows-sys`/winit-Windows-extension call, lives there
//!   and nowhere else (`docs/SHELLS_ARCHITECTURE.md`'s convention, the
//!   `frust-shell-android` `jni_glue` / `frust-shell-ios` `ffi_glue`
//!   precedent).
//!
//! # Inert off Windows
//!
//! This crate is a workspace member on every host: its Win32 bindings (`muda`,
//! `windows-sys`) are declared only in a `cfg(target_os = "windows")`
//! dependency table (see `Cargo.toml`), and each native entry point in
//! `win32_glue`/`menu`/`theme` pairs its real body with a do-nothing stand-in
//! for every other target. So [`WindowsExtensions`] has the same fields and the
//! same hook bodies everywhere and compiles on this repo's Linux dev/CI
//! machine, where it simply does nothing — the same inert-off-target shape
//! `frust-shell-android` has (see its own crate docs). The mapping and latching
//! logic that *can* be host-tested deliberately is: it lives in the
//! platform-free halves of `menu` and `theme`.

use std::sync::{Arc, Once};

use frust_shell_desktop::config::{Chord, Decorations, DesktopConfig, IconData};
use frust_shell_desktop::extensions::{DesktopEventLoopBuilder, DesktopExtensions, MenuActivation};
use frust_theme::Brightness;
use winit::window::{Window, WindowAttributes};

use crate::menu::{InstalledMenu, MenuPlan};
use crate::theme::TitlebarTheme;
use crate::win32_glue::AcceleratorTable;

// The platform-free halves of these modules (the menu plan, the titlebar
// latch, the accelerator slot) are driven only by the Windows arms beside
// them, so on any other host nothing outside their test modules calls them.
// The lint stays armed for the Windows target, where every one of them must
// stay live — the `frust-shell-android` `ffi_support`/`sync_tail` shape.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod menu;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod theme;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod win32_glue;

/// The Windows [`DesktopExtensions`] implementation.
///
/// Built from the app's [`DesktopConfig`] (see [`WindowsExtensions::new`]) and
/// handed to `frust_shell_desktop::run_desktop_with` by the facade. It retains
/// what the later hooks need: the window (for titlebar theming), the installed
/// menu (whose `HMENU`/`HACCEL` live exactly as long as it does), and the
/// accelerator table the builder-stage message hook reads.
///
/// Derives nothing: it owns a `muda::Menu` on Windows, which is neither `Debug`
/// nor `PartialEq`, and there is exactly one of these per process anyway (the
/// facade builds it from the app's config and hands it straight to
/// `run_desktop_with`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub struct WindowsExtensions {
    /// Taskbar identity, set process-wide at the builder-stage hook.
    app_id: Option<String>,
    /// Window/taskbar icon, attached at the window-attributes hook.
    window_icon: Option<IconData>,
    /// The frame style the app asked for; an undecorated level wants the DWM
    /// shadow and triggers the menu-bar warning.
    decorations: Decorations,
    /// The planned menu bar, resolved once at construction (the native menu is
    /// built from it when there is a window to attach it to).
    menu_plan: MenuPlan,
    /// Shared with the message hook; filled once the menu is installed.
    accelerators: AcceleratorTable,
    titlebar_theme: TitlebarTheme,
    /// Retained from `on_window_created` — the one hook that receives it.
    window: Option<Arc<Window>>,
    /// Retained so the native menu outlives its installation; dropping it
    /// un-menus the window and invalidates [`Self::accelerators`].
    menu: Option<InstalledMenu>,
}

impl WindowsExtensions {
    /// Build the Windows integration for `config`.
    ///
    /// Borrows rather than consumes: the same [`DesktopConfig`] is also handed
    /// to `run_desktop_with`, which reads the fields this shell does not (the
    /// window title). The identity fields this platform integrates — `app_id`,
    /// `window_icon`, `decorations`, `menu_spec` — are retained.
    pub fn new(config: &DesktopConfig) -> Self {
        Self {
            app_id: config.app_id.clone(),
            window_icon: config.window_icon.clone(),
            decorations: config.decorations,
            menu_plan: MenuPlan::from_spec(config.menu_spec.as_ref()),
            accelerators: AcceleratorTable::new(),
            titlebar_theme: TitlebarTheme::new(),
            window: None,
            menu: None,
        }
    }

    /// Apply any pending titlebar brightness, if there is a window to apply it
    /// to.
    ///
    /// Called from both hooks that can leave one pending — the brightness hook
    /// itself, and window creation (the brightness can resolve first, and a
    /// theme applied to a window that does not exist yet would be lost).
    fn sync_titlebar_theme(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if let Some(theme) = self.titlebar_theme.take_pending() {
            theme::apply(&window, theme);
        }
    }
}

/// Whether the window should keep the DWM drop shadow, which an undecorated
/// window hides unless asked. True for every level that drops the OS frame.
///
/// Platform-free so the decision is host-testable; the Windows-only attribute
/// call it gates lives in `win32_glue`.
fn wants_undecorated_shadow(decorations: Decorations) -> bool {
    decorations != Decorations::Full
}

/// Whether the configured menu bar sits on a window that has dropped its OS
/// frame, which is the combination not yet verified on Windows.
///
/// winit keeps `WS_CAPTION` on an undecorated window and zeroes its
/// non-client area, so whether an `HMENU` still draws or reserves space there
/// is unknown until the Windows gate runs. The caller warns on this and
/// installs the menu regardless.
fn menu_on_undecorated(menu_plan_is_empty: bool, decorations: Decorations) -> bool {
    !menu_plan_is_empty && decorations != Decorations::Full
}

/// Warn once per process that a menu bar on an undecorated window is unverified.
static MENU_ON_UNDECORATED_WARNING: Once = Once::new();

impl DesktopExtensions for WindowsExtensions {
    /// Claims the process's shell identity and installs the accelerator
    /// message hook.
    ///
    /// Both belong to this hook specifically: an AppUserModelID must be set
    /// before the first window is created for the taskbar to honor it, and
    /// winit accepts a message hook only on the builder.
    fn on_event_loop_builder(&mut self, builder: &mut DesktopEventLoopBuilder) {
        if let Some(app_id) = &self.app_id {
            win32_glue::set_app_user_model_id(app_id);
        }
        // Installed even with no menu configured: the hook is a no-op until an
        // accelerator table is published, and there is no second chance to
        // install it once the loop is built.
        win32_glue::install_accelerator_hook(builder, self.accelerators.clone());
    }

    /// Attaches the configured window/taskbar icon — winit takes both only at
    /// creation time — then, for an undecorated window, the DWM shadow. The
    /// order is icons first, shadow second, matching the order the attributes
    /// are documented to accumulate in.
    fn on_window_attributes(&mut self, attributes: WindowAttributes) -> WindowAttributes {
        let attributes = match &self.window_icon {
            Some(icon) => win32_glue::with_icons(attributes, icon),
            None => attributes,
        };
        if wants_undecorated_shadow(self.decorations) {
            win32_glue::with_undecorated_shadow(attributes)
        } else {
            attributes
        }
    }

    /// Retains the window, routes menu activations into the shell's own queue,
    /// installs the native menu bar on the window's `HWND`, and applies any
    /// brightness that resolved before the window existed.
    fn on_window_created(&mut self, window: &Arc<Window>) {
        self.window = Some(Arc::clone(window));
        // Ordering matters: the queue must know which ids it accepts, and which
        // window a menu activation wakes, before the menu that produces them
        // exists. The retained `Arc<Window>` is that wake target, and it is
        // load-bearing — neither route into the menu produces a winit event
        // (a click arrives as a `WM_COMMAND`, which winit has no event for; an
        // accelerator is consumed by this crate's message hook before winit
        // sees the keystroke at all), so without an explicit `request_redraw`
        // the dirty-driven loop would never produce the frame that delivers the
        // activation (see the `menu` module).
        let bridge = menu::bridge();
        bridge.set_known_ids(self.menu_plan.activation_ids().clone());
        // `window.clone()`, not `Arc::clone(window)`: the unsizing coercion to
        // `Arc<dyn MenuWaker>` needs the method call's inferred target type.
        bridge.set_waker(window.clone());
        menu::install_event_handler();
        if menu_on_undecorated(self.menu_plan.is_empty(), self.decorations) {
            MENU_ON_UNDECORATED_WARNING.call_once(|| {
                log::warn!(
                    "frust-shell-windows: a native menu bar on an undecorated window is \
                     unverified (docs/LIMITATIONS.md: desktop-windows-menu-bar-undecorated-unverified); \
                     installing it anyway"
                );
            });
        }
        self.menu = menu::install(&self.menu_plan, window, &self.accelerators);
        self.sync_titlebar_theme();
    }

    /// Whether `chord` is a native accelerator of the installed menu — the
    /// `TranslateAcceleratorW` hook then consumes its key before winit sees
    /// it. False with no menu installed or no table published to the hook,
    /// and for every chord the `menu` policy left on the core's key path.
    fn native_accelerator(&self, chord: &Chord) -> bool {
        self.accelerators.is_published()
            && self.menu.as_ref().is_some_and(|menu| menu.installs(chord))
    }

    /// Hands the core the oldest queued menu activation, tagged click or
    /// accelerator.
    ///
    /// One per frame, not the whole queue: the core's menu signal is a single
    /// slot this frame reads once, so a batch would coalesce to its last
    /// event. The queue's remainder rides further frames the bridge requests
    /// for itself (see the `menu` module).
    fn take_menu_activation(&mut self) -> Option<MenuActivation> {
        // The core calls this once per frame on the UI thread, which is where the native items
        // may be touched: apply the runtime enabled/label changes the core forwarded first.
        menu::apply_native_item_updates(self.menu.as_ref());
        menu::bridge().take_next()
    }

    /// Themes the titlebar to match the app's resolved brightness.
    fn on_theme_brightness_changed(&mut self, brightness: Brightness) {
        self.titlebar_theme.wants(brightness);
        self.sync_titlebar_theme();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use frust_shell_desktop::config::{MenuItemSpec, MenuRole, MenuSpec};

    #[test]
    fn implements_desktop_extensions() {
        // A compile-time assertion as much as a runtime one: this only builds
        // if `WindowsExtensions` actually implements the trait.
        fn assert_impl<E: DesktopExtensions>() {}
        assert_impl::<WindowsExtensions>();
    }

    #[test]
    fn a_default_config_configures_no_integration_at_all() {
        let mut extensions = WindowsExtensions::new(&DesktopConfig::new());
        assert_eq!(extensions.app_id, None);
        assert_eq!(extensions.window_icon, None);
        assert_eq!(extensions.decorations, Decorations::Full);
        // Nothing to install: the zero-config preview window keeps no menu bar.
        assert!(extensions.menu_plan.is_empty());
        // The default frame keeps winit's own (shadowed) attributes.
        let result = extensions.on_window_attributes(WindowAttributes::default());
        assert!(result.decorations);
    }

    #[test]
    fn every_integration_is_taken_from_the_config() {
        let icon = IconData::from_rgba(vec![0; 4], 1, 1).expect("1x1 RGBA is valid");
        let config = DesktopConfig::new()
            .with_app_name("Fake")
            .with_app_id("dev.frust.fake")
            .with_window_icon(icon.clone())
            .with_decorations(Decorations::None)
            .with_menu_spec(
                MenuSpec::new().with_item(MenuItemSpec::submenu(
                    "File",
                    MenuSpec::new()
                        .with_item(MenuItemSpec::item("file.open", "Open…"))
                        .with_item(MenuItemSpec::role(MenuRole::Quit)),
                )),
            );
        let extensions = WindowsExtensions::new(&config);

        assert_eq!(extensions.app_id.as_deref(), Some("dev.frust.fake"));
        assert_eq!(extensions.window_icon, Some(icon));
        assert_eq!(extensions.decorations, Decorations::None);
        assert!(!extensions.menu_plan.is_empty());
        assert!(extensions.menu_plan.activation_ids().contains("file.open"));
    }

    #[test]
    fn the_attributes_hook_leaves_an_unconfigured_window_untouched() {
        let mut extensions = WindowsExtensions::new(&DesktopConfig::new());
        let attributes = WindowAttributes::default().with_title("Frust");
        let result = extensions.on_window_attributes(attributes.clone());
        assert_eq!(result.title, attributes.title);
        assert!(result.window_icon.is_none());
        assert_eq!(result.decorations, attributes.decorations);
    }

    #[test]
    fn an_undecorated_window_keeps_its_title_and_frame_flag() {
        // `WindowAttributes` exposes no getter for the DWM shadow (winit's
        // `platform_specific` is crate-private), so on Windows the applied
        // shadow cannot be read back here. Off Windows the hook is the
        // pass-through stub, which is what this asserts; the frame drop itself
        // is applied by the shared core, not this hook.
        let config = DesktopConfig::new().with_decorations(Decorations::None);
        let mut extensions = WindowsExtensions::new(&config);
        let attributes = WindowAttributes::default().with_title("Frust");
        let result = extensions.on_window_attributes(attributes.clone());
        assert_eq!(result.title, attributes.title);
        assert_eq!(result.decorations, attributes.decorations);
    }

    #[test]
    fn only_an_undecorated_level_wants_the_dwm_shadow() {
        assert!(!wants_undecorated_shadow(Decorations::Full));
        assert!(wants_undecorated_shadow(Decorations::None));
        assert!(wants_undecorated_shadow(Decorations::NoTitleBar));
    }

    #[test]
    fn a_menu_on_an_undecorated_window_is_the_one_unverified_case() {
        // (menu plan is empty, decorations) -> warn.
        assert!(!menu_on_undecorated(true, Decorations::Full));
        assert!(!menu_on_undecorated(true, Decorations::None));
        assert!(!menu_on_undecorated(false, Decorations::Full));
        assert!(menu_on_undecorated(false, Decorations::None));
        assert!(menu_on_undecorated(false, Decorations::NoTitleBar));
    }

    #[test]
    fn a_brightness_change_before_the_window_exists_is_not_lost() {
        // `on_window_created` is the only hook that receives the window, so a
        // brightness resolved before it must stay pending rather than being
        // marked applied against a window that is not there.
        let mut extensions = WindowsExtensions::new(&DesktopConfig::new());
        extensions.on_theme_brightness_changed(Brightness::Dark);
        assert_eq!(
            extensions.titlebar_theme.take_pending(),
            Some(winit::window::Theme::Dark)
        );
    }

    #[test]
    fn taking_without_a_menu_is_harmless() {
        // The frame loop asks unconditionally, including on the path where no
        // menu was configured or installation was refused.
        let mut extensions = WindowsExtensions::new(&DesktopConfig::new());
        extensions.pump();
        assert_eq!(extensions.take_menu_activation(), None);
        assert_eq!(extensions.take_menu_activation(), None);
    }

    #[test]
    fn native_accelerator_is_false_with_no_installed_menu() {
        // A configured menu with native-policy chords, but never installed
        // (no window, or off Windows): nothing consumes the key, so the core
        // must keep every chord on its own key path.
        let config = DesktopConfig::new().with_menu_spec(
            MenuSpec::new().with_item(MenuItemSpec::submenu(
                "File",
                MenuSpec::new()
                    .with_item(MenuItemSpec::item("file.save", "Save").with_shortcut("Ctrl+S"))
                    .with_item(MenuItemSpec::item("file.help", "Help").with_shortcut("F1")),
            )),
        );
        let extensions = WindowsExtensions::new(&config);
        for spec in ["Ctrl+S", "F1", "Ctrl+=", "Super+S"] {
            let chord = Chord::parse(spec).unwrap();
            assert!(!extensions.native_accelerator(&chord), "{spec}");
        }
        // Even with a table published, no installed menu means no chord.
        extensions.accelerators.set(0x1234);
        assert!(!extensions.native_accelerator(&Chord::parse("Ctrl+S").unwrap()));
    }
}
