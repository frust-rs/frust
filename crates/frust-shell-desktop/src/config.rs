//! Desktop app identity: the platform-independent configuration the shared
//! winit core threads into window creation and carries for the per-OS shell
//! crates.
//!
//! Everything here is plain data — no `winit`, no platform types, no behavior.
//! The core consumes the window title ([`DesktopConfig::app_name`]) and the
//! window geometry fields (initial/min/max size, opt-in window-state
//! persistence) and the frame style ([`DesktopConfig::decorations`]);
//! [`DesktopConfig::title_buttons`] is carried for the macOS shell; the rest
//! exists so a per-OS shell can read one config rather than inventing its own
//! (`app_id` becomes a Wayland `app_id`/X11 `WM_CLASS` or a Windows
//! AppUserModelID; `window_icon` becomes an `NSApplication` icon / `HICON` /
//! X11 icon; `menu_spec` becomes an NSApp menu bar or an HMENU).
//!
//! # Why the menu vocabulary lives here, below the facade
//!
//! [`MenuSpec`]/[`MenuItemSpec`] are app-facing types, so the obvious home
//! looks like the `frust` facade. It cannot be: the facade depends on the shell
//! crates, never the reverse, and both the shared core (which carries the spec)
//! and the per-OS shells (which build a native menu from it) need to name the
//! type. So the vocabulary is *defined* here — the lowest crate that all of
//! them share — and the facade *re-exports* it, exactly as it re-exports the
//! reactive seams it likewise cannot own.
//!
//! # Defaults are today's behavior
//!
//! [`DesktopConfig::default()`] reproduces the zero-config dev-preview window
//! byte-for-byte: the title falls back to [`DEFAULT_APP_NAME`], no icon, no
//! menu, no size constraints, no persisted geometry, and a close request
//! quits. An app that never configures anything gets precisely the window it
//! got before this seam existed.

use kurbo::Size;

pub use frust_core::Chord;
use frust_core::{Key, NamedKey};

/// The window title used when no [`DesktopConfig::app_name`] is configured —
/// the dev-preview shell's historical hardcoded title, preserved so the
/// zero-config path is unchanged.
pub const DEFAULT_APP_NAME: &str = "Frust";

/// The desktop app's identity and native-integration configuration.
///
/// Built by the facade from an app's own declaration and handed to
/// [`run_desktop_with`](crate::run_desktop_with); every field is optional and
/// the [`Default`] value is today's dev-preview behavior (see the module docs).
///
/// `PartialEq` but not `Eq`: the size fields are `f64`-backed [`Size`]s.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopConfig {
    /// The app's display name: the window title, and (for the per-OS shells)
    /// the name a macOS menu bar's application menu shows. `None` falls back to
    /// [`DEFAULT_APP_NAME`] for the title — see [`DesktopConfig::window_title`].
    pub app_name: Option<String>,
    /// The app's reverse-DNS identifier (`com.example.myapp`). Carried, never
    /// consumed by the shared core: the Linux shell turns it into a Wayland
    /// `app_id`/X11 `WM_CLASS` so the window pairs with its `.desktop` entry,
    /// and the Windows shell into an AppUserModelID so taskbar grouping and
    /// notifications attribute correctly.
    pub app_id: Option<String>,
    /// The window/taskbar icon as platform-independent RGBA (see [`IconData`]).
    /// Carried for the per-OS shells; the shared core never attaches it, since
    /// winit's own `WindowAttributes::with_window_icon` reaches X11 and Windows
    /// only and macOS wants an application icon rather than a window one.
    pub window_icon: Option<IconData>,
    /// The native menu bar to install, if any (see [`MenuSpec`]). Carried for
    /// the per-OS shells that can build one; a platform with no native menu
    /// (Linux, where the menu is widget-drawn) simply ignores it.
    pub menu_spec: Option<MenuSpec>,
    /// Whether closing the last window quits the app.
    ///
    /// Carried, not consumed by the shared core: with no extension installed a
    /// close request always exits the event loop (today's behavior, and what
    /// `true` means anyway). It exists for the macOS shell, where the platform
    /// convention is for an app to stay running with no window until ⌘Q —
    /// see `DesktopExtensions::on_close_requested`.
    pub quit_on_last_window_closed: bool,
    /// The window's initial inner size in logical pixels, or `None` for the
    /// shell default (800×600). A persisted window state and the
    /// `FRUST_WINDOW_SIZE` measurement knob both take precedence over it.
    pub initial_size: Option<Size>,
    /// The smallest inner size, in logical pixels, the user can resize the
    /// window to. Also clamps a restored window state.
    pub min_size: Option<Size>,
    /// The largest inner size, in logical pixels, the user can resize the
    /// window to. Also clamps a restored window state.
    pub max_size: Option<Size>,
    /// Whether the window's size, position and maximized state are saved to
    /// the user's data directory and restored on the next launch. Opt-in
    /// (`false` by default); a restored position that no longer lands on any
    /// connected monitor is dropped and the OS places the window instead.
    pub persist_window_state: bool,
    /// How much OS window frame the app wants (see [`Decorations`]). Defaults
    /// to [`Decorations::Full`], so the zero-config window is unchanged.
    pub decorations: Decorations,
    /// Where macOS places the standard window buttons under
    /// [`Decorations::NoTitleBar`] (see [`TitleButtons`]). `None` (the default)
    /// leaves them at the OS position; ignored on other OSes.
    pub title_buttons: Option<TitleButtons>,
}

/// How much OS window frame the app wants. Creation-time only: there is no
/// runtime setter in this release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Decorations {
    /// The OS draws the frame (today's behaviour).
    #[default]
    Full,
    /// The OS draws nothing; the app supplies the title bar, move/resize
    /// gestures and window controls (every OS).
    None,
    /// macOS keeps the frame, shadow, resize edges and the traffic lights but
    /// omits the title bar and lets content extend under it, so the app draws
    /// a bar around the buttons. Every other OS treats it exactly as
    /// [`Decorations::None`].
    NoTitleBar,
}

/// Placement of the macOS window buttons, in logical pixels. macOS only;
/// ignored elsewhere and unless decorations are [`Decorations::NoTitleBar`].
///
/// The close button's left edge sits `leading` from the window's left edge and
/// the three buttons are centred vertically in a `band_height`-tall band at the
/// top of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleButtons {
    /// Distance from the window's left edge to the close button's left edge.
    pub leading: f64,
    /// Height of the band, at the top of the window, the buttons are centred in.
    pub band_height: f64,
}

impl TitleButtons {
    /// Buttons `leading` px from the left edge, centred in a `band_height` band.
    pub fn new(leading: f64, band_height: f64) -> Self {
        Self {
            leading,
            band_height,
        }
    }
}

impl Default for DesktopConfig {
    /// Hand-written rather than derived because
    /// [`quit_on_last_window_closed`](DesktopConfig::quit_on_last_window_closed)
    /// defaults to `true` — the shell's existing unconditional
    /// `event_loop.exit()` on `CloseRequested`.
    fn default() -> Self {
        Self {
            app_name: None,
            app_id: None,
            window_icon: None,
            menu_spec: None,
            quit_on_last_window_closed: true,
            initial_size: None,
            min_size: None,
            max_size: None,
            persist_window_state: false,
            decorations: Decorations::Full,
            title_buttons: None,
        }
    }
}

impl DesktopConfig {
    /// A config that reproduces today's zero-config preview window (see
    /// [`Default`]).
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the app's display name (the window title).
    pub fn with_app_name(mut self, app_name: impl Into<String>) -> Self {
        self.app_name = Some(app_name.into());
        self
    }

    /// Set the app's reverse-DNS identifier.
    pub fn with_app_id(mut self, app_id: impl Into<String>) -> Self {
        self.app_id = Some(app_id.into());
        self
    }

    /// Set the window/taskbar icon.
    pub fn with_window_icon(mut self, icon: IconData) -> Self {
        self.window_icon = Some(icon);
        self
    }

    /// Set the native menu bar to install.
    pub fn with_menu_spec(mut self, menu_spec: MenuSpec) -> Self {
        self.menu_spec = Some(menu_spec);
        self
    }

    /// Set whether closing the last window quits the app.
    pub fn with_quit_on_last_window_closed(mut self, quit: bool) -> Self {
        self.quit_on_last_window_closed = quit;
        self
    }

    /// Set the window's initial inner size, in logical pixels (see
    /// [`initial_size`](DesktopConfig::initial_size)).
    pub fn with_initial_size(mut self, size: impl Into<Size>) -> Self {
        self.initial_size = Some(size.into());
        self
    }

    /// Set the window's minimum inner size, in logical pixels.
    pub fn with_min_size(mut self, size: impl Into<Size>) -> Self {
        self.min_size = Some(size.into());
        self
    }

    /// Set the window's maximum inner size, in logical pixels.
    pub fn with_max_size(mut self, size: impl Into<Size>) -> Self {
        self.max_size = Some(size.into());
        self
    }

    /// Opt in to (or out of) saving and restoring the window's geometry
    /// across launches (see
    /// [`persist_window_state`](DesktopConfig::persist_window_state)).
    pub fn with_persist_window_state(mut self, persist: bool) -> Self {
        self.persist_window_state = persist;
        self
    }

    /// Set the window frame style (see [`Decorations`]).
    pub fn with_decorations(mut self, decorations: Decorations) -> Self {
        self.decorations = decorations;
        self
    }

    /// Set the macOS window-button placement (see [`TitleButtons`]).
    pub fn with_title_buttons(mut self, buttons: TitleButtons) -> Self {
        self.title_buttons = Some(buttons);
        self
    }

    /// The title to give the preview window: the configured
    /// [`app_name`](DesktopConfig::app_name), else [`DEFAULT_APP_NAME`].
    ///
    /// The fallback lives here rather than in the field itself so a per-OS
    /// shell can still tell "the app named itself `Frust`" apart from "the app
    /// named itself nothing" — a macOS menu bar wants the real name or no
    /// application menu at all, not a placeholder.
    pub fn window_title(&self) -> &str {
        self.app_name.as_deref().unwrap_or(DEFAULT_APP_NAME)
    }
}

/// A decoded window/app icon: tightly-packed, non-premultiplied RGBA8 rows,
/// top-to-bottom — the one representation every desktop platform can be fed
/// from (winit's `Icon::from_rgba`, an `NSImage` bitmap rep, an `HICON` DIB).
///
/// Decoding a PNG/ICNS/ICO into this is the caller's job: this crate carries no
/// image decoder, and the tooling tier already owns the icon pipeline.
///
/// The `rgba`/`width`/`height` triple is an invariant, not three independent
/// fields (`rgba.len() == width * height * 4`), so the fields are private and
/// [`IconData::from_rgba`] is the only way in — an inconsistent icon reaches a
/// platform API as a buffer overrun, not a wrong picture.
///
/// `Debug` is hand-written rather than derived (see the manual `impl` below):
/// a derived one would dump the whole pixel buffer, drowning a log line in
/// thousands of byte values for even a small icon.
#[derive(Clone, PartialEq, Eq)]
pub struct IconData {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

/// No real window/taskbar icon approaches this — winit's own `Icon::from_rgba`
/// already limits a *Windows* icon to `u16::MAX` per side (65535), and macOS/
/// Linux icons are conventionally well under 1024px. The cap forecloses an
/// absurd `width`/`height` (however it arrived — a corrupt decode, a
/// deliberately hostile input) from reaching a platform icon API at all, on
/// top of [`from_rgba`](IconData::from_rgba)'s own overflow-safe size check.
const MAX_ICON_SIDE: u32 = 4096;

impl IconData {
    /// Wrap decoded RGBA8 pixels, or `None` when they do not describe a
    /// `width × height` image: either dimension is zero or exceeds
    /// `MAX_ICON_SIDE`, or `rgba.len() != width * height * 4`.
    ///
    /// `Option` rather than a `<Type>Error` enum because there is exactly one
    /// failure mode and nothing to match on — and this crate carries no
    /// `thiserror` dependency to add one with (version pins are law). The
    /// caller that decoded the image is the one holding the context worth
    /// reporting.
    ///
    /// **Check order matters.** The dimension cap runs *before* the size
    /// arithmetic below it, so a hostile `width`/`height` is rejected on a
    /// cheap comparison rather than reaching the multiply (or, on a caller
    /// that already allocated `rgba` to match, whatever cost that
    /// allocation carried) at all.
    pub fn from_rgba(rgba: Vec<u8>, width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 || width > MAX_ICON_SIDE || height > MAX_ICON_SIDE {
            return None;
        }
        // Checked, not `u64::from(..) * u64::from(..) * 4`: a u64 product of
        // two u32s can't overflow, but a *third* factor can — width = height =
        // 2^31 multiplies out to exactly 2^64, which wraps to 0 and would
        // validate an empty buffer against a two-billion-pixel image. The
        // `MAX_ICON_SIDE` cap above already forecloses this in practice, but
        // the arithmetic stays checked regardless — a size invariant this
        // load-bearing must not depend on a second, separate check staying in
        // sync with it.
        let expected = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(4))?;
        if rgba.len() as u64 != expected {
            return None;
        }
        Some(Self {
            rgba,
            width,
            height,
        })
    }

    /// The tightly-packed RGBA8 pixels (`width * height * 4` bytes).
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The image width in pixels (never zero, never above `MAX_ICON_SIDE`).
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The image height in pixels (never zero, never above `MAX_ICON_SIDE`).
    pub fn height(&self) -> u32 {
        self.height
    }
}

impl std::fmt::Debug for IconData {
    /// Prints `rgba.len()` rather than the buffer itself (see the type's doc
    /// comment) — the pixel count is all a log line needs to say.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IconData")
            .field("rgba_len", &self.rgba.len())
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// A native menu, as a platform-independent tree: the top-level value is the
/// menu *bar* (whose items are conventionally [`MenuItemSpec::Submenu`]s), and
/// the same type describes each submenu below it.
///
/// Nothing here is rendered by Frust — a per-OS shell translates it into the
/// host's own menu API, and reports an activation back through
/// `frust_reactive::push_menu_event` keyed by the activated item's
/// [`id`](MenuItemSpec::Item::id).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuSpec {
    /// The menu's items, in display order.
    pub items: Vec<MenuItemSpec>,
}

impl MenuSpec {
    /// An empty menu.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one item, builder-style.
    pub fn with_item(mut self, item: MenuItemSpec) -> Self {
        self.items.push(item);
        self
    }

    /// Whether the menu has no items — a shell installs nothing at all rather
    /// than an empty menu bar.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl MenuSpec {
    /// Every app item ([`MenuItemSpec::Item`]) in the menu, depth-first in
    /// display order, submenus flattened. Role items, edit items, separators
    /// and submenu headers are not listed, and neither is an app item whose id
    /// is reserved ([`is_reserved_menu_id`]): it is dropped with a warning.
    pub fn app_items(&self) -> Vec<MenuAppItem<'_>> {
        let mut out = Vec::new();
        self.collect_app_items(&mut out);
        out
    }

    fn collect_app_items<'a>(&'a self, out: &mut Vec<MenuAppItem<'a>>) {
        for item in &self.items {
            match item {
                MenuItemSpec::Item { id, .. } if is_reserved_menu_id(id) => {
                    warn_reserved_menu_id(id);
                }
                MenuItemSpec::Item {
                    id,
                    label,
                    shortcut,
                    enabled,
                } => out.push(MenuAppItem {
                    id,
                    label,
                    shortcut: shortcut.as_ref(),
                    enabled: *enabled,
                }),
                MenuItemSpec::Submenu { menu, .. } => menu.collect_app_items(out),
                MenuItemSpec::Role { .. } | MenuItemSpec::Edit { .. } | MenuItemSpec::Separator => {
                }
            }
        }
    }

    /// Every edit item ([`MenuItemSpec::Edit`]) in the menu, depth-first in
    /// display order, submenus flattened, each with its resolved label.
    pub fn edit_items(&self) -> Vec<MenuEditItem<'_>> {
        let mut out = Vec::new();
        self.collect_edit_items(&mut out);
        out
    }

    fn collect_edit_items<'a>(&'a self, out: &mut Vec<MenuEditItem<'a>>) {
        for item in &self.items {
            match item {
                MenuItemSpec::Edit { command, label } => out.push(MenuEditItem {
                    command: *command,
                    label: label.as_deref().unwrap_or(command.default_label()),
                }),
                MenuItemSpec::Submenu { menu, .. } => menu.collect_edit_items(out),
                MenuItemSpec::Item { .. } | MenuItemSpec::Role { .. } | MenuItemSpec::Separator => {
                }
            }
        }
    }
}

/// Whether `id` lies in the id space frust reserves for its own menu items
/// (the [`MenuEditCommand`] ids, prefix [`MenuEditCommand::ID_PREFIX`]). An app
/// item carrying one is dropped, with a warning, by every menu builder, so an
/// app id can never be mistaken for a frust-owned item.
pub fn is_reserved_menu_id(id: &str) -> bool {
    id.starts_with(MenuEditCommand::ID_PREFIX)
}

/// Log that an app item with a reserved id was dropped.
pub fn warn_reserved_menu_id(id: &str) {
    log::warn!(
        "frust-shell-desktop: menu item id {id:?} is in the reserved {:?} space; the item is \
         dropped",
        MenuEditCommand::ID_PREFIX
    );
}

/// One edit item as listed by [`MenuSpec::edit_items`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuEditItem<'a> {
    /// The edit command the item performs.
    pub command: MenuEditCommand,
    /// The text shown in the menu: the override, else the default label.
    pub label: &'a str,
}

/// One app item as listed by [`MenuSpec::app_items`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuAppItem<'a> {
    /// The app's own id for the item.
    pub id: &'a str,
    /// The text shown in the menu.
    pub label: &'a str,
    /// The item's shortcut, if any.
    pub shortcut: Option<&'a Chord>,
    /// Whether the item is selectable.
    pub enabled: bool,
}

/// Serialize `chord` in the menu backend's accelerator shorthand
/// (`"CTRL+SHIFT+P"`), or `None` when the backend cannot express it.
///
/// Modifiers come in the order `CTRL+ALT+SHIFT+SUPER+`, then the key: a
/// single-character key verbatim (a space as `Space`; `+` yields a string
/// ending `++`, or exactly `+`), a named key by its name (`Enter`, `ArrowLeft`,
/// `F5`, ...). The clipboard keys (`Copy`/`Cut`/`Paste`), multi-character keys
/// and any named key not listed return `None`.
pub fn accelerator_shorthand(chord: &Chord) -> Option<String> {
    let key = match &chord.key {
        Key::Character(text) => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(' '), None) => "Space".to_string(),
                (Some(_), None) => text.clone(),
                _ => return None,
            }
        }
        Key::Named(named) => match named {
            NamedKey::Enter => "Enter".to_string(),
            NamedKey::Backspace => "Backspace".to_string(),
            NamedKey::Delete => "Delete".to_string(),
            NamedKey::ArrowLeft => "ArrowLeft".to_string(),
            NamedKey::ArrowRight => "ArrowRight".to_string(),
            NamedKey::ArrowUp => "ArrowUp".to_string(),
            NamedKey::ArrowDown => "ArrowDown".to_string(),
            NamedKey::Home => "Home".to_string(),
            NamedKey::End => "End".to_string(),
            NamedKey::PageUp => "PageUp".to_string(),
            NamedKey::PageDown => "PageDown".to_string(),
            NamedKey::Escape => "Escape".to_string(),
            NamedKey::Tab => "Tab".to_string(),
            NamedKey::Insert => "Insert".to_string(),
            NamedKey::Copy | NamedKey::Cut | NamedKey::Paste => return None,
            other => format!("F{}", other.function_number()?),
        },
    };
    let mods = &chord.mods;
    let mut out = String::new();
    for (held, name) in [
        (mods.ctrl, "CTRL+"),
        (mods.alt, "ALT+"),
        (mods.shift, "SHIFT+"),
        (mods.meta, "SUPER+"),
    ] {
        if held {
            out.push_str(name);
        }
    }
    out.push_str(&key);
    Some(out)
}

/// One entry in a [`MenuSpec`].
///
/// Deliberately **not** `#[non_exhaustive]`: a per-OS shell must match it
/// exhaustively, so a new variant is a compile error in every shell that would
/// otherwise silently drop the item from the menu it builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItemSpec {
    /// An app-defined item. Activating it pushes [`id`](MenuItemSpec::Item::id)
    /// through `frust_reactive::push_menu_event`, which app code observes via
    /// the facade's `menu_events()`.
    Item {
        /// The app's own id for this item, echoed back verbatim on activation.
        id: String,
        /// The text shown in the menu.
        label: String,
        /// The keyboard shortcut, in the shortcut chord vocabulary (`Mod+O`,
        /// `Ctrl+Shift+P`), or `None` for no shortcut.
        ///
        /// A parsed [`Chord`], so a malformed spec fails where it is written
        /// ([`with_shortcut`](MenuItemSpec::with_shortcut)) rather than in a
        /// per-OS shell. A shell turns it into its menu backend's accelerator
        /// with [`accelerator_shorthand`]; a chord the backend cannot express
        /// installs the item without a shortcut.
        shortcut: Option<Chord>,
        /// Whether the item is selectable. `false` renders it greyed out.
        enabled: bool,
    },
    /// A platform-standard item ([`MenuRole`]) the host implements itself —
    /// About/Hide/Quit and friends. No activation is reported for these: the
    /// platform performs the action, so app code has nothing to handle.
    Role {
        /// Which standard action this item performs.
        role: MenuRole,
        /// An override for the platform's own label, or `None` to use it (the
        /// normal case — a localized system label beats a hand-written one).
        label: Option<String>,
    },
    /// A frust-owned Edit item — Cut, Copy, Paste or Select All — that acts on
    /// the focused widget (a focused `text_input`).
    ///
    /// Not a [`MenuRole`]: a platform-performed edit item (AppKit's `copy:`
    /// selector) goes to the OS first responder, which never reaches a text
    /// field frust draws itself. This one is an ordinary native item under a
    /// reserved id ([`MenuEditCommand::id`]) carrying the command's fixed chord
    /// ([`MenuEditCommand::chord`], `Mod+X`/`C`/`V`/`A`). When it fires — a
    /// click, or its chord once nothing took the key — the focused widget
    /// receives the matching `InputEvent::EditCommand` (Paste reads the system
    /// clipboard first, and only while a text field holds an input session: a focused button or
    /// list does not make the shell read it). It reports no activation: `menu_events()` never sees
    /// it, and an `on_menu` handler is never run for it.
    ///
    /// # The same chord bound elsewhere
    ///
    /// The chord keeps the shared key precedence: the focused widget first (a
    /// focused text field takes `Mod+C` itself), then the app's shortcuts, then
    /// a menu item. So an app that binds `Mod+C` to its own command keeps it
    /// whenever no text field takes the key, and this item fires only on a
    /// click or when nothing else took the key. Two *menu* items on one chord
    /// follow the existing duplicate-chord rule: the root warns once and the
    /// key fires the first in its table, where the desktop core lists app
    /// items before edit items, so an app item wins; on a native menu holding
    /// both chords the host's own choice of key equivalent decides.
    Edit {
        /// Which edit command this item performs.
        command: MenuEditCommand,
        /// An override for the default English label (for localisation), or
        /// `None` for [`MenuEditCommand::default_label`].
        label: Option<String>,
    },
    /// A separator line.
    Separator,
    /// A nested menu.
    Submenu {
        /// The text shown for the submenu itself.
        label: String,
        /// The submenu's own contents.
        menu: MenuSpec,
    },
}

impl MenuItemSpec {
    /// An enabled, accelerator-free app item.
    pub fn item(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::Item {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            enabled: true,
        }
    }

    /// A platform-standard item at the platform's own label.
    pub fn role(role: MenuRole) -> Self {
        Self::Role { role, label: None }
    }

    /// A frust-owned edit item at its default label and chord (see
    /// [`MenuItemSpec::Edit`]); [`with_label`](Self::with_label) localises it.
    pub fn edit(command: MenuEditCommand) -> Self {
        Self::Edit {
            command,
            label: None,
        }
    }

    /// A separator line.
    pub fn separator() -> Self {
        Self::Separator
    }

    /// A nested menu under `label`.
    pub fn submenu(label: impl Into<String>, menu: MenuSpec) -> Self {
        Self::Submenu {
            label: label.into(),
            menu,
        }
    }

    /// Attach a keyboard shortcut parsed from the chord grammar (`"Mod+O"`).
    ///
    /// Returns the item unchanged for every other variant: a role item's
    /// shortcut is the platform's own (Cmd+Q for Quit), an edit item's is its
    /// command's fixed chord, and a separator/submenu has nothing to activate.
    ///
    /// # Panics
    ///
    /// Panics when `chord` is not a valid [`Chord::parse`] spec; a menu is
    /// declared in code, so a typo is a programming error.
    pub fn with_shortcut(self, chord: &str) -> Self {
        match Chord::parse(chord) {
            Ok(parsed) => self.with_chord(parsed),
            Err(err) => panic!("invalid menu shortcut {chord:?}: {err}"),
        }
    }

    /// Attach an already-built [`Chord`] as the item's shortcut. A no-op on
    /// every variant but [`MenuItemSpec::Item`] (see
    /// [`with_shortcut`](Self::with_shortcut)).
    pub fn with_chord(mut self, chord: Chord) -> Self {
        if let Self::Item { shortcut, .. } = &mut self {
            *shortcut = Some(chord);
        }
        self
    }

    /// Mark the item greyed out. Returns the item unchanged for every variant
    /// but [`MenuItemSpec::Item`] (see [`with_shortcut`](Self::with_shortcut)).
    pub fn disabled(mut self) -> Self {
        if let Self::Item { enabled, .. } = &mut self {
            *enabled = false;
        }
        self
    }

    /// Override the label of a [`MenuItemSpec::Role`] or [`MenuItemSpec::Edit`]
    /// item. Returns the item unchanged for every other variant (their labels
    /// are set at construction).
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        if let Self::Role { label: slot, .. } | Self::Edit { label: slot, .. } = &mut self {
            *slot = Some(label.into());
        }
        self
    }

    /// The activation id this item reports, or `None` for an item that reports
    /// none (a role item, an edit item, a separator, a submenu).
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Item { id, .. } => Some(id),
            Self::Role { .. } | Self::Edit { .. } | Self::Separator | Self::Submenu { .. } => None,
        }
    }
}

/// The edit command a frust-owned [`MenuItemSpec::Edit`] item performs on the
/// focused widget. There is no Undo/Redo: no such edit command exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuEditCommand {
    /// Cut the selection to the clipboard (`Mod+X`).
    Cut,
    /// Copy the selection to the clipboard (`Mod+C`).
    Copy,
    /// Paste the clipboard's text (`Mod+V`).
    Paste,
    /// Select all of the focused field's text (`Mod+A`).
    SelectAll,
}

impl MenuEditCommand {
    /// Every command, in conventional Edit-menu order.
    pub const ALL: [Self; 4] = [Self::Cut, Self::Copy, Self::Paste, Self::SelectAll];

    /// The prefix of the id space frust reserves for its own menu items
    /// ([`is_reserved_menu_id`]).
    pub const ID_PREFIX: &'static str = "frust.edit.";

    /// The reserved menu id the native item and the root's menu table carry.
    /// `frust-core` recognises exactly these ids when the item fires.
    ///
    /// The four literals are repeated in `menu_edit()` in
    /// `crates/frust-core/src/app/dispatch.rs`, which cannot name this crate; the test in
    /// `crates/frust/tests/menu_edit_items.rs` that walks every variant ties the two.
    pub fn id(self) -> &'static str {
        match self {
            Self::Cut => "frust.edit.cut",
            Self::Copy => "frust.edit.copy",
            Self::Paste => "frust.edit.paste",
            Self::SelectAll => "frust.edit.select_all",
        }
    }

    /// The command whose [`id`](Self::id) is `id`, if any.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.id() == id)
    }

    /// The label shown when the item sets none.
    pub fn default_label(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::SelectAll => "Select All",
        }
    }

    /// The command's fixed chord: `Mod` (Command on macOS, Ctrl elsewhere)
    /// plus X, C, V or A.
    pub fn chord(self) -> Chord {
        let spec = match self {
            Self::Cut => "Mod+X",
            Self::Copy => "Mod+C",
            Self::Paste => "Mod+V",
            Self::SelectAll => "Mod+A",
        };
        Chord::parse(spec).expect("a fixed edit chord parses")
    }
}

/// A platform-standard menu action the host implements itself.
///
/// The set is the one a macOS application menu is expected to carry (the
/// platform whose menu conventions are strictest); a host that has no notion of
/// a given role simply omits the item rather than faking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuRole {
    /// Show the standard about panel.
    About,
    /// Hide the application.
    Hide,
    /// Hide every other application.
    HideOthers,
    /// Show every hidden application.
    ShowAll,
    /// Minimize the focused window.
    Minimize,
    /// Close the focused window (which is a close *request* — see
    /// `DesktopExtensions::on_close_requested`).
    CloseWindow,
    /// Quit the application.
    Quit,
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- DesktopConfig defaults ---

    #[test]
    fn the_default_config_reproduces_todays_preview_window() {
        let config = DesktopConfig::default();
        // The historical hardcoded title, now the documented fallback.
        assert_eq!(config.window_title(), "Frust");
        assert_eq!(config.app_name, None);
        assert_eq!(config.app_id, None);
        assert_eq!(config.window_icon, None);
        assert_eq!(config.menu_spec, None);
        // A close request quits, exactly as the unconditional
        // `event_loop.exit()` did before this seam existed.
        assert!(config.quit_on_last_window_closed);
        assert_eq!(config.initial_size, None);
        assert_eq!(config.min_size, None);
        assert_eq!(config.max_size, None);
        assert!(!config.persist_window_state, "persistence is opt-in");
        assert_eq!(config.decorations, Decorations::Full);
        assert_eq!(config.title_buttons, None);
        assert_eq!(DesktopConfig::new(), config);
    }

    #[test]
    fn the_geometry_builders_set_logical_sizes_and_the_persistence_flag() {
        let config = DesktopConfig::new()
            .with_initial_size((1024.0, 768.0))
            .with_min_size(Size::new(400.0, 300.0))
            .with_max_size((1920.0, 1080.0))
            .with_persist_window_state(true);
        assert_eq!(config.initial_size, Some(Size::new(1024.0, 768.0)));
        assert_eq!(config.min_size, Some(Size::new(400.0, 300.0)));
        assert_eq!(config.max_size, Some(Size::new(1920.0, 1080.0)));
        assert!(config.persist_window_state);
    }

    #[test]
    fn a_configured_app_name_becomes_the_window_title() {
        let config = DesktopConfig::new().with_app_name("Huddle");
        assert_eq!(config.window_title(), "Huddle");
        assert_eq!(config.app_name.as_deref(), Some("Huddle"));
    }

    #[test]
    fn the_builders_set_each_field_independently() {
        let icon = IconData::from_rgba(vec![0; 4], 1, 1).expect("1x1 RGBA is valid");
        let config = DesktopConfig::new()
            .with_app_name("Huddle")
            .with_app_id("dev.frust.huddle")
            .with_window_icon(icon.clone())
            .with_menu_spec(MenuSpec::new().with_item(MenuItemSpec::role(MenuRole::Quit)))
            .with_quit_on_last_window_closed(false)
            .with_decorations(Decorations::NoTitleBar)
            .with_title_buttons(TitleButtons::new(12.0, 40.0));

        assert_eq!(config.decorations, Decorations::NoTitleBar);
        assert_eq!(config.title_buttons, Some(TitleButtons::new(12.0, 40.0)));
        assert_eq!(config.app_id.as_deref(), Some("dev.frust.huddle"));
        assert_eq!(config.window_icon, Some(icon));
        assert_eq!(config.menu_spec.map(|m| m.items.len()), Some(1));
        assert!(!config.quit_on_last_window_closed);
    }

    // --- IconData's invariant ---

    #[test]
    fn icon_data_accepts_exactly_width_times_height_times_four_bytes() {
        let icon = IconData::from_rgba(vec![7; 2 * 3 * 4], 2, 3).expect("2x3 RGBA is valid");
        assert_eq!(icon.width(), 2);
        assert_eq!(icon.height(), 3);
        assert_eq!(icon.rgba().len(), 24);
    }

    #[test]
    fn icon_data_rejects_a_buffer_that_does_not_match_its_dimensions() {
        // One byte short of a 2x2 image — the case that reaches a platform API
        // as a buffer overrun rather than a wrong picture.
        assert_eq!(IconData::from_rgba(vec![0; 15], 2, 2), None);
        assert_eq!(IconData::from_rgba(vec![0; 17], 2, 2), None);
    }

    #[test]
    fn icon_data_rejects_a_zero_dimension() {
        assert_eq!(IconData::from_rgba(Vec::new(), 0, 4), None);
        assert_eq!(IconData::from_rgba(Vec::new(), 4, 0), None);
    }

    #[test]
    fn icon_data_rejects_a_size_product_that_overflows_u64() {
        // width = height = 2^31: the naive `u64::from(w) * u64::from(h) * 4`
        // multiplies out to exactly 2^64, which wraps to 0 and would validate
        // an empty buffer against a two-billion-pixel image. The dimension cap
        // rejects this long before the multiply would even run, but the
        // checked arithmetic is what actually closes the overflow — assert
        // `None`, not just "doesn't panic": a debug build already panics on
        // unchecked overflow, so the real regression this guards is a release
        // build silently wrapping to a validated `Some`.
        assert_eq!(IconData::from_rgba(Vec::new(), 1 << 31, 1 << 31), None);
    }

    #[test]
    fn icon_data_rejects_a_dimension_just_over_the_cap() {
        assert_eq!(IconData::from_rgba(Vec::new(), MAX_ICON_SIDE + 1, 1), None);
        assert_eq!(IconData::from_rgba(Vec::new(), 1, MAX_ICON_SIDE + 1), None);
    }

    #[test]
    fn icon_data_accepts_the_max_allowed_dimension() {
        // A real `MAX_ICON_SIDE`-square buffer (67MB) is wasteful to allocate
        // just to prove the cap's boundary is inclusive — a `MAX_ICON_SIDE ×
        // 1` strip already exercises the same `width == MAX_ICON_SIDE` cap
        // comparison, at a 16KB buffer instead.
        let icon = IconData::from_rgba(vec![0; MAX_ICON_SIDE as usize * 4], MAX_ICON_SIDE, 1)
            .expect("MAX_ICON_SIDE is inclusive, not an exclusive bound");
        assert_eq!(icon.width(), MAX_ICON_SIDE);
        assert_eq!(icon.height(), 1);
    }

    // --- MenuSpec construction ---

    #[test]
    fn a_fresh_menu_spec_is_empty() {
        let menu = MenuSpec::new();
        assert!(menu.is_empty());
        assert_eq!(menu, MenuSpec::default());
    }

    #[test]
    fn menu_items_build_the_full_item_vocabulary() {
        let file = MenuSpec::new()
            .with_item(MenuItemSpec::item("file.open", "Open…").with_shortcut("Mod+O"))
            .with_item(MenuItemSpec::item("file.export", "Export").disabled())
            .with_item(MenuItemSpec::separator())
            .with_item(MenuItemSpec::role(MenuRole::Quit));
        let bar = MenuSpec::new().with_item(MenuItemSpec::submenu("File", file.clone()));

        assert!(!bar.is_empty());
        assert_eq!(
            bar.items,
            vec![MenuItemSpec::Submenu {
                label: "File".to_string(),
                menu: file,
            }]
        );
    }

    #[test]
    fn an_app_item_carries_its_id_accelerator_and_enabled_state() {
        let item = MenuItemSpec::item("file.open", "Open…").with_shortcut("Mod+O");
        assert_eq!(
            item,
            MenuItemSpec::Item {
                id: "file.open".to_string(),
                label: "Open…".to_string(),
                shortcut: Some(Chord::parse("Mod+O").unwrap()),
                enabled: true,
            }
        );
        assert_eq!(item.id(), Some("file.open"));
        assert!(matches!(
            item.disabled(),
            MenuItemSpec::Item { enabled: false, .. }
        ));
    }

    #[test]
    fn only_app_items_report_an_activation_id() {
        // The shell pushes `push_menu_event(id)` for exactly these: a role item
        // is performed by the platform and a separator/submenu activates
        // nothing.
        assert_eq!(MenuItemSpec::role(MenuRole::About).id(), None);
        assert_eq!(MenuItemSpec::separator().id(), None);
        assert_eq!(MenuItemSpec::submenu("File", MenuSpec::new()).id(), None);
    }

    #[test]
    fn the_item_builders_leave_the_wrong_variant_untouched() {
        // Documented no-ops (see each builder's doc comment), pinned so a
        // future edit can't silently start mutating a role/separator instead.
        let role = MenuItemSpec::role(MenuRole::Quit);
        assert_eq!(role.clone().with_shortcut("Mod+Q"), role);
        assert_eq!(role.clone().disabled(), role);
        assert_eq!(MenuItemSpec::separator().with_label("nope"), {
            MenuItemSpec::Separator
        });
    }

    #[test]
    fn with_shortcut_parses_a_chord_onto_an_item() {
        let item = MenuItemSpec::item("a", "A").with_shortcut("Ctrl+Shift+P");
        let MenuItemSpec::Item { shortcut, .. } = item else {
            panic!("not an item");
        };
        assert_eq!(shortcut, Some(Chord::parse("Ctrl+Shift+P").unwrap()));
        let chord = Chord::parse("Alt+F4").unwrap();
        let item = MenuItemSpec::item("a", "A").with_chord(chord.clone());
        assert!(matches!(item, MenuItemSpec::Item { shortcut: Some(c), .. } if c == chord));
    }

    #[test]
    fn with_shortcut_leaves_other_variants_unchanged() {
        for spec in [
            MenuItemSpec::role(MenuRole::Quit),
            MenuItemSpec::separator(),
            MenuItemSpec::submenu("File", MenuSpec::new()),
        ] {
            assert_eq!(spec.clone().with_shortcut("Ctrl+O"), spec);
            assert_eq!(
                spec.clone().with_chord(Chord::parse("Ctrl+O").unwrap()),
                spec
            );
        }
    }

    #[test]
    #[should_panic(expected = "invalid menu shortcut")]
    fn with_shortcut_panics_on_an_invalid_spec() {
        let _ = MenuItemSpec::item("a", "A").with_shortcut("CmdOrCtrl+Nope");
    }

    fn shorthand(spec: &str) -> Option<String> {
        accelerator_shorthand(&Chord::parse(spec).unwrap())
    }

    #[test]
    fn accelerator_shorthand_serializes_modifiers_in_muda_order() {
        assert_eq!(
            shorthand("Shift+Alt+Ctrl+P").as_deref(),
            Some("CTRL+ALT+SHIFT+p")
        );
        let all = Chord::new(
            Key::Character("k".to_string()),
            frust_core::Modifiers {
                shift: true,
                ctrl: true,
                alt: true,
                meta: true,
            },
        );
        assert_eq!(
            accelerator_shorthand(&all).as_deref(),
            Some("CTRL+ALT+SHIFT+SUPER+k")
        );
        assert_eq!(shorthand("o").as_deref(), Some("o"));
    }

    #[test]
    fn accelerator_shorthand_spells_space_plus_and_named_keys() {
        assert_eq!(shorthand("Ctrl+Space").as_deref(), Some("CTRL+Space"));
        assert_eq!(shorthand("Ctrl++").as_deref(), Some("CTRL++"));
        assert_eq!(shorthand("+").as_deref(), Some("+"));
        assert_eq!(shorthand("Enter").as_deref(), Some("Enter"));
        assert_eq!(shorthand("Left").as_deref(), Some("ArrowLeft"));
        assert_eq!(shorthand("Alt+Esc").as_deref(), Some("ALT+Escape"));
        assert_eq!(shorthand("Del").as_deref(), Some("Delete"));
        assert_eq!(shorthand("Ctrl+F1").as_deref(), Some("CTRL+F1"));
        assert_eq!(shorthand("F24").as_deref(), Some("F24"));
        for name in [
            "Backspace",
            "Up",
            "Right",
            "Down",
            "Home",
            "End",
            "Tab",
            "Insert",
            "PageUp",
            "PageDown",
        ] {
            assert!(shorthand(name).is_some(), "{name}");
        }
    }

    #[test]
    fn accelerator_shorthand_refuses_clipboard_keys() {
        for name in ["Copy", "Cut", "Paste", "Ctrl+Paste"] {
            assert_eq!(shorthand(name), None, "{name}");
        }
        let long = Chord {
            key: Key::Character("ab".to_string()),
            mods: frust_core::Modifiers::default(),
        };
        assert_eq!(accelerator_shorthand(&long), None);
    }

    #[test]
    fn app_items_lists_nested_items_in_display_order() {
        let menu = MenuSpec::new()
            .with_item(MenuItemSpec::submenu(
                "File",
                MenuSpec::new()
                    .with_item(MenuItemSpec::item("a", "A").with_shortcut("Ctrl+A"))
                    .with_item(MenuItemSpec::separator())
                    .with_item(MenuItemSpec::submenu(
                        "Recent",
                        MenuSpec::new().with_item(MenuItemSpec::item("b", "B").disabled()),
                    ))
                    .with_item(MenuItemSpec::role(MenuRole::Quit)),
            ))
            .with_item(MenuItemSpec::item("c", "C"));
        let items = menu.app_items();
        let ids: Vec<_> = items.iter().map(|i| i.id).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(items[0].label, "A");
        assert_eq!(items[0].shortcut, Some(&Chord::parse("Ctrl+A").unwrap()));
        assert!(items[0].enabled && !items[1].enabled);
        assert_eq!(items[2].shortcut, None);
    }

    // --- Edit items ---

    #[test]
    fn an_edit_item_takes_its_default_label_or_an_override() {
        assert_eq!(
            MenuItemSpec::edit(MenuEditCommand::Copy),
            MenuItemSpec::Edit {
                command: MenuEditCommand::Copy,
                label: None,
            }
        );
        assert_eq!(
            MenuItemSpec::edit(MenuEditCommand::Copy).with_label("Kopieren"),
            MenuItemSpec::Edit {
                command: MenuEditCommand::Copy,
                label: Some("Kopieren".to_string()),
            }
        );
        let labels: Vec<&str> = MenuEditCommand::ALL
            .iter()
            .map(|c| c.default_label())
            .collect();
        assert_eq!(labels, ["Cut", "Copy", "Paste", "Select All"]);
    }

    #[test]
    fn an_edit_item_reports_no_activation_and_ignores_the_item_builders() {
        let edit = MenuItemSpec::edit(MenuEditCommand::Paste);
        assert_eq!(edit.id(), None);
        assert_eq!(edit.clone().with_shortcut("Ctrl+P"), edit);
        assert_eq!(edit.clone().disabled(), edit);
    }

    #[test]
    fn edit_commands_carry_distinct_reserved_ids_and_mod_chords() {
        let mut ids = Vec::new();
        for command in MenuEditCommand::ALL {
            let id = command.id();
            assert!(is_reserved_menu_id(id), "{id}");
            assert_eq!(MenuEditCommand::from_id(id), Some(command));
            assert!(!ids.contains(&id), "{id} repeats");
            ids.push(id);
        }
        assert_eq!(MenuEditCommand::from_id("edit.copy"), None);
        assert!(!is_reserved_menu_id("edit.copy"));
        assert!(!is_reserved_menu_id("frust.app.quit"));

        let chords: Vec<Chord> = MenuEditCommand::ALL.iter().map(|c| c.chord()).collect();
        let expected: Vec<Chord> = ["Mod+X", "Mod+C", "Mod+V", "Mod+A"]
            .iter()
            .map(|spec| Chord::parse(spec).unwrap())
            .collect();
        assert_eq!(chords, expected);
        // Every edit chord can be spelled for a native accelerator.
        assert!(chords.iter().all(|c| accelerator_shorthand(c).is_some()));
    }

    #[test]
    fn edit_items_lists_nested_edit_items_with_resolved_labels() {
        let menu = MenuSpec::new()
            .with_item(MenuItemSpec::submenu(
                "Edit",
                MenuSpec::new()
                    .with_item(MenuItemSpec::edit(MenuEditCommand::Cut))
                    .with_item(MenuItemSpec::edit(MenuEditCommand::Copy).with_label("Copier"))
                    .with_item(MenuItemSpec::separator())
                    .with_item(MenuItemSpec::item("edit.find", "Find")),
            ))
            .with_item(MenuItemSpec::edit(MenuEditCommand::SelectAll));
        let items = menu.edit_items();
        assert_eq!(
            items,
            [
                MenuEditItem {
                    command: MenuEditCommand::Cut,
                    label: "Cut",
                },
                MenuEditItem {
                    command: MenuEditCommand::Copy,
                    label: "Copier",
                },
                MenuEditItem {
                    command: MenuEditCommand::SelectAll,
                    label: "Select All",
                },
            ]
        );
        let app: Vec<&str> = menu.app_items().iter().map(|i| i.id).collect();
        assert_eq!(app, ["edit.find"], "edit items are not app items");
    }

    #[test]
    fn app_items_drops_an_app_item_with_a_reserved_id() {
        let menu = MenuSpec::new()
            .with_item(MenuItemSpec::item("frust.edit.copy", "Fake Copy"))
            .with_item(MenuItemSpec::item("frust.edit.anything", "Other"))
            .with_item(MenuItemSpec::item("edit.copy", "Copy"));
        let ids: Vec<&str> = menu.app_items().iter().map(|i| i.id).collect();
        assert_eq!(ids, ["edit.copy"]);
    }

    #[test]
    fn a_role_item_can_override_the_platform_label() {
        assert_eq!(
            MenuItemSpec::role(MenuRole::About).with_label("About Huddle"),
            MenuItemSpec::Role {
                role: MenuRole::About,
                label: Some("About Huddle".to_string()),
            }
        );
    }
}
