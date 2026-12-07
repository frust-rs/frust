//! The native menu bar: a `muda` `NSMenu` tree built from
//! [`DesktopConfig`](frust_shell_desktop::DesktopConfig), and the queue that
//! carries an activation from AppKit's menu dispatch to the desktop core's
//! per-frame take.
//!
//! # Shape of the menu
//!
//! macOS gives every app an *application menu* — the bold, app-named first
//! menu carrying About/Hide/Quit — that no app declares item by item. This
//! module always builds it (from `DesktopConfig::app_name`), then appends the
//! app's own [`MenuSpec`] after it, so an app that declares no menu at all
//! still gets a conventional menu bar with a working ⌘Q, and an app that
//! declares one never has to hand-roll the standard items.
//!
//! Most of the application menu is `muda` *predefined* items, which on macOS
//! map to the platform's own selector (`hide:`, `orderFrontStandardAboutPanel:`).
//! Those are performed by AppKit itself and report no activation — which is
//! exactly why they keep working while this shell's window is hidden and no
//! frame is being produced (see the queue note below).
//!
//! **Quit is the exception.** It is a frust-owned item ([`QUIT_ID`]) so the app
//! can cancel it (`frust_reactive::on_exit_requested`). `muda` runs its handler
//! synchronously on the AppKit main thread — which is the UI thread here — so
//! the activation is answered *right there*, never through the queue: ⌘Q
//! therefore still works while the window is hidden and no frame is produced.
//! On `Exit` it performs `-[NSApplication terminate:]`, exactly what the
//! predefined item did; on `Cancel` nothing happens. Only this menu Quit (and the
//! window close button) is cancelable: Dock Quit, logout/shutdown and force quit
//! arrive through the `NSApplicationDelegate` winit owns and are not asked.
//!
//! **Edit items** (`MenuItemSpec::Edit`: Cut, Copy, Paste, Select All) are
//! frust-owned too, never `muda`'s predefined ones: those send AppKit selectors
//! to the first responder, which is not a text field frust draws. Each is an
//! ordinary item under its reserved id with its `Mod` chord as a key
//! equivalent, queued like an app item; the core turns it into the focused
//! widget's edit command and reports no menu event. An app item whose id falls
//! in the reserved space is dropped.
//!
//! # Key equivalents
//!
//! An app item's chord becomes an `NSMenu` key equivalent only when
//! [`native_chord`] accepts it: a Command or Control chord, or a bare function
//! key, that the accelerator shorthand can spell. AppKit matches a key
//! equivalent before the key reaches the window, so a chord with no command
//! modifier installed that way would take typed characters away from a focused
//! text field; those stay on the desktop core's key path instead. The chords
//! actually installed are returned from `install_menu` and are what
//! `MacosExtensions::native_accelerator` answers from, so the core never runs
//! its own key path for a chord the menu already consumes — and always runs it
//! for one the menu could not take.
//!
//! The item is built without `muda`'s `Code`-based accelerator and given a
//! `KeyAccelerator` instead: that one carries a logical key, which is the only
//! way to spell a chord such as `⌘?` or `⌘,` whose key is a produced character
//! rather than a physical position.
//!
//! # Push, not poll: why activations do not go through `MenuEvent::receiver`
//!
//! `muda` publishes activations two ways: a process-global channel
//! (`MenuEvent::receiver()`) and a handler callback
//! (`MenuEvent::set_event_handler`). Draining the channel once per frame alone
//! would lose the wake: the shared desktop core is dirty-driven
//! (`ControlFlow::Wait`) and only asks for an activation from a redraw, so one
//! arriving while the app is idle would sit in the channel until some unrelated
//! event happened to produce a frame. So this module installs the handler
//! instead, queues the activation, and *requests a redraw* — the loop wakes and
//! the core takes the activation at the top of that frame
//! (`DesktopExtensions::take_menu_activation`), so the item's handlers and the
//! `menu_events()` signal the core produces are visible to that same frame's
//! rebuild.
//!
//! The handler is also the one place that can tell *how* the item was
//! activated: it runs synchronously inside AppKit's dispatch of the event that
//! chose the item, so `NSApp.currentEvent` is still that event — a key press
//! for a key equivalent, a mouse event for a click. The answer is queued with
//! the id as a [`MenuTrigger`].
//!
//! # One activation per frame, then another frame
//!
//! [`MenuBridge::take_next`] hands the core exactly *one* queued activation per
//! call and requests a further redraw while the queue is still non-empty. The
//! core takes one activation per frame (the hook's contract), and the menu
//! signal it feeds is a single slot a frame reads once, so a burst of two menu
//! choices, or one held key equivalent, would otherwise wait for an unrelated
//! frame. Frame-per-activation keeps the queue's order *and* its count intact
//! all the way to app code, at the cost of one frame per activation.
//!
//! This is the same strategy `frust-shell-windows`' `menu` module implements
//! against `muda`'s Win32 half — push bridge, known-ids filter, one activation
//! per frame, rewake while more remain. The two crates keep separate copies
//! (each owns its own platform's menu vocabulary) but must not diverge in
//! behavior.
//!
//! **Residual:** while the window is hidden (see [`crate::lifecycle`]) no
//! frames are produced, so an *app* item activated in that state stays queued
//! until the window is shown again. The standard items are unaffected — AppKit
//! performs those itself.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use frust_shell_desktop::config::{
    Chord, MenuItemSpec, MenuSpec, accelerator_shorthand, is_reserved_menu_id,
};
use frust_shell_desktop::extensions::MenuTrigger;
use winit::window::Window;

/// The most queued-but-undelivered activations kept before the oldest are
/// dropped.
///
/// A bound is needed because the queue drains from a frame, and a hidden window
/// produces none (see the module docs) — without it, an app left hidden with a
/// key-equivalent held down would grow the queue for as long as it stayed
/// hidden. 64 is far beyond any real burst between two frames.
const MAX_PENDING: usize = 64;

/// The redraw wake a menu activation triggers, behind a trait so the queue is
/// testable without a live event loop (a `winit::Window` cannot be constructed
/// without one).
pub(crate) trait MenuWaker: Send + Sync {
    /// Ask the shell for a frame, so the core takes the next queued activation.
    fn wake(&self);
}

impl MenuWaker for Window {
    fn wake(&self) {
        self.request_redraw();
    }
}

/// The queue between `muda`'s menu-event handler and the desktop core's
/// per-frame take (see the module docs).
#[derive(Debug, Default)]
pub(crate) struct MenuBridge {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The ids of the app items actually present in the installed menu.
    /// An activation whose id is not here is dropped rather than forwarded:
    /// `muda` assigns its own ids to items this shell did not name, and app
    /// code should never see one.
    known_ids: BTreeSet<String>,
    /// Each activation with how it was triggered, oldest first.
    pending: VecDeque<(String, MenuTrigger)>,
    waker: Option<Arc<dyn MenuWaker>>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner")
            .field("known_ids", &self.known_ids)
            .field("pending", &self.pending)
            .field("waker", &self.waker.is_some())
            .finish()
    }
}

impl MenuBridge {
    /// An empty bridge that accepts no id and wakes nothing.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Declare which ids the installed menu can report (see
    /// [`collect_app_item_ids`]).
    pub(crate) fn set_known_ids(&self, ids: BTreeSet<String>) {
        self.lock().known_ids = ids;
    }

    /// Install the redraw target an activation wakes.
    pub(crate) fn set_waker(&self, waker: Arc<dyn MenuWaker>) {
        self.lock().waker = Some(waker);
    }

    /// Queue an activation with the way it was triggered, returning whether
    /// it was accepted (i.e. whether the id belongs to the installed menu).
    ///
    /// Called from `muda`'s handler; the wake happens after the lock is
    /// released, so a waker that re-enters this bridge cannot deadlock.
    pub(crate) fn submit(&self, id: &str, trigger: MenuTrigger) -> bool {
        let waker = {
            let mut inner = self.lock();
            if !inner.known_ids.contains(id) {
                log::debug!("frust-shell-macos: ignoring menu event for unknown id {id:?}");
                return false;
            }
            if inner.pending.len() >= MAX_PENDING {
                let dropped = inner.pending.pop_front();
                log::warn!(
                    "frust-shell-macos: menu-event queue full ({MAX_PENDING}); dropped {dropped:?} \
                     — the window is likely hidden, so no frame is draining it"
                );
            }
            inner.pending.push_back((id.to_string(), trigger));
            inner.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        true
    }

    /// Take the oldest queued activation and its trigger, if any, asking for
    /// another frame when the queue is not empty afterwards.
    ///
    /// One per call on purpose — see the module docs' one-per-frame rationale.
    /// The rewake is what keeps the remaining activations moving: the core
    /// takes one only from a redraw, so a queue left non-empty without one
    /// would stall until the next unrelated frame.
    ///
    /// Like [`submit`](Self::submit), the wake happens after the lock is
    /// released.
    pub(crate) fn take_next(&self) -> Option<(String, MenuTrigger)> {
        let (entry, waker) = {
            let mut inner = self.lock();
            let entry = inner.pending.pop_front()?;
            let waker = if inner.pending.is_empty() {
                None
            } else {
                inner.waker.clone()
            };
            (entry, waker)
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        Some(entry)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // Poison-tolerant: `submit` runs from AppKit's own menu dispatch,
        // where an unwind would be undefined behavior, and the state behind
        // the lock is a queue plus two slots (see `Lifecycle::lock`).
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The process-global bridge.
///
/// Global because `muda`'s handler slot is global and can be set exactly once
/// per process (its own `OnceCell`), so the handler cannot capture an
/// extension instance that might be rebuilt.
pub(crate) fn bridge() -> &'static MenuBridge {
    static BRIDGE: OnceLock<MenuBridge> = OnceLock::new();
    BRIDGE.get_or_init(MenuBridge::new)
}

/// Every id in `spec` the bridge forwards to the core, including nested
/// submenus: each app item's id and each edit item's reserved id
/// (`MenuEditCommand::id`), which the core turns into the focused widget's
/// edit command rather than a menu event.
///
/// Role items and separators contribute nothing — they report no activation
/// (`MenuItemSpec::id`) — and neither does an app item carrying a reserved id,
/// which [`install_menu`] drops.
pub(crate) fn collect_app_item_ids(spec: Option<&MenuSpec>) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if let Some(spec) = spec {
        collect_into(spec, &mut ids);
    }
    ids
}

fn collect_into(spec: &MenuSpec, ids: &mut BTreeSet<String>) {
    for item in &spec.items {
        match item {
            MenuItemSpec::Item { id, .. } if is_reserved_menu_id(id) => {}
            MenuItemSpec::Edit { command, .. } => {
                ids.insert(command.id().to_string());
            }
            MenuItemSpec::Item { id, .. } => {
                if !ids.insert(id.clone()) {
                    log::warn!(
                        "frust-shell-macos: duplicate menu item id {id:?} — an activation of \
                         either item reports the same id"
                    );
                }
            }
            MenuItemSpec::Submenu { menu, .. } => collect_into(menu, ids),
            MenuItemSpec::Role { .. } | MenuItemSpec::Separator => {}
        }
    }
}

/// Whether `chord` may be installed as a native menu key equivalent.
///
/// It must carry Command or Control, or be a bare function key (`F1`..`F24`,
/// with or without other modifiers), and the accelerator shorthand must be able
/// to spell it. AppKit matches a key equivalent before the key reaches the
/// window, so a chord with no command modifier — a letter, `Shift+Tab`,
/// `Alt+ArrowLeft` — stays on the core's key path, where a focused text field
/// sees the key first.
pub(crate) fn native_chord(chord: &Chord) -> bool {
    let Some(shorthand) = accelerator_shorthand(chord) else {
        return false;
    };
    chord.mods.meta || chord.mods.ctrl || is_function_key(shorthand_key(&shorthand))
}

/// The key token of an accelerator shorthand: what follows the last `+`. The
/// plus key itself ends the shorthand with `+` and yields an empty token.
fn shorthand_key(shorthand: &str) -> &str {
    shorthand.rsplit('+').next().unwrap_or(shorthand)
}

/// Whether a shorthand key token names `F1`..`F24`. A character key is a single
/// character in the shorthand, so the two-or-three character `F<n>` form can
/// only be a function key.
fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .filter(|digits| !digits.starts_with('0'))
        .and_then(|digits| digits.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number))
}

/// The id of the frust-owned application-menu Quit item. Handled directly on the
/// main thread (see the module docs); never queued for the core and never reported
/// to app code as a menu event.
pub(crate) const QUIT_ID: &str = "frust.app.quit";

/// Whether the app's answer to an exit request lets the Quit proceed.
pub(crate) fn quit_proceeds(response: frust_reactive::AppExitResponse) -> bool {
    response == frust_reactive::AppExitResponse::Exit
}

/// The label for the standard About item — macOS spells it "About <App>".
pub(crate) fn about_label(app_name: &str) -> String {
    format!("About {app_name}")
}

/// The label for the standard Hide item ("Hide <App>", ⌘H).
pub(crate) fn hide_label(app_name: &str) -> String {
    format!("Hide {app_name}")
}

/// The label for the standard Quit item ("Quit <App>", ⌘Q).
pub(crate) fn quit_label(app_name: &str) -> String {
    format!("Quit {app_name}")
}

#[cfg(target_os = "macos")]
pub(crate) use platform::{apply_item_updates, install_event_handler, install_menu};

#[cfg(target_os = "macos")]
mod platform {
    //! The `muda` half: building the `NSMenu` tree and installing it on
    //! `NSApp`. Off macOS none of this compiles (the crate declares `muda`
    //! only in a `cfg(target_os = "macos")` dependency table) and the shell's
    //! menu hooks are inert.

    use std::collections::HashMap;
    use std::sync::Once;

    use frust_shell_desktop::config::{
        Chord, MenuItemSpec, MenuRole, MenuSpec, accelerator_shorthand, is_reserved_menu_id,
        warn_reserved_menu_id,
    };
    use frust_shell_desktop::extensions::{MenuItemChange, MenuItemUpdate, MenuTrigger};
    use muda::accelerator::{Accelerator, KeyAccelerator};
    use muda::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

    use super::{
        QUIT_ID, about_label, bridge, hide_label, native_chord, quit_label, quit_proceeds,
    };

    /// Apply the runtime changes the core forwarded to the native items, in order. `items` is the
    /// map [`install_menu`] returned: the native item behind each frust-owned item id (app items
    /// and the reserved edit ids). An id with no retained item (a role item, an unknown id) is
    /// ignored with one debug line.
    ///
    /// `muda`'s `MenuItem` is a cheap clonable handle onto the live `NSMenuItem`, but not `Send`,
    /// so the map lives on the extension that owns the menu and is touched only on the UI thread,
    /// where the menu is built and where this runs. Predefined role items and the Quit item are
    /// not in it.
    pub(crate) fn apply_item_updates(
        items: &HashMap<String, MenuItem>,
        updates: Vec<MenuItemUpdate>,
    ) {
        for update in updates {
            let Some(item) = items.get(&update.id) else {
                log::debug!(
                    "frust-shell-macos: menu item {:?} has no native item to update; ignored",
                    update.id
                );
                continue;
            };
            match update.change {
                MenuItemChange::Enabled(enabled) => item.set_enabled(enabled),
                MenuItemChange::Label(label) => item.set_text(label),
            }
        }
    }

    /// Route `muda`'s activations into this crate's queue, exactly once per
    /// process.
    ///
    /// `muda`'s own slot is a `OnceCell`, so a second registration anywhere in
    /// the process is silently ignored; the `Once` here keeps *this* crate
    /// from being that second registration when a shell is rebuilt.
    pub(crate) fn install_event_handler() {
        static INSTALLED: Once = Once::new();
        INSTALLED.call_once(|| {
            MenuEvent::set_event_handler(Some(|event: MenuEvent| {
                if event.id.as_ref() == QUIT_ID {
                    on_quit_activated();
                } else {
                    on_app_item_activated(event.id.as_ref());
                }
            }));
        });
    }

    /// Queue an app item's activation with how it was triggered.
    ///
    /// `muda` calls this synchronously from AppKit's dispatch of the event that
    /// chose the item, so the current event still tells a key equivalent from a
    /// click. A panic must not unwind into AppKit; it is swallowed and logged,
    /// and the activation is dropped.
    fn on_app_item_activated(id: &str) {
        let outcome = std::panic::catch_unwind(|| {
            let trigger = if crate::appkit_glue::current_event_is_key_down() {
                MenuTrigger::Accelerator
            } else {
                MenuTrigger::Pointer
            };
            bridge().submit(id, trigger);
        });
        if outcome.is_err() {
            log::error!("frust-shell-macos: panic while queueing a menu activation; dropped");
        }
    }

    /// Answer a Quit activation on the spot (see the module docs): ask the app, and
    /// terminate only if it does not cancel.
    ///
    /// `muda` calls this synchronously from AppKit's menu dispatch on the main
    /// thread, so `request_app_exit` runs on the UI thread. A panic must not unwind
    /// into AppKit; it is swallowed and logged, and the quit is then not performed.
    fn on_quit_activated() {
        let outcome = std::panic::catch_unwind(|| {
            if quit_proceeds(frust_reactive::request_app_exit()) {
                if !crate::appkit_glue::terminate_app() {
                    log::error!("frust-shell-macos: Quit activated off the main thread; ignored");
                }
            } else {
                log::debug!("Quit cancelled by an on_exit_requested listener");
            }
        });
        if outcome.is_err() {
            log::error!("frust-shell-macos: panic while handling Quit; the app keeps running");
        }
    }

    /// The frust-owned Quit item: `label`, ⌘Q, enabled.
    fn quit_item(label: &str) -> MenuItem {
        MenuItem::with_id(QUIT_ID, label, true, parse_accelerator("CmdOrCtrl+Q"))
    }

    /// The native items [`install_menu`] built, by frust-owned item id (see
    /// [`apply_item_updates`]).
    pub(crate) type ItemHandles = HashMap<String, MenuItem>;

    /// Build the menu bar and make it `NSApp`'s main menu, returning the menu
    /// to retain (dropping it would tear the native menu down), the chords
    /// installed as key equivalents (see the module docs), and the native items
    /// behind the frust-owned ids (see [`apply_item_updates`]).
    ///
    /// This *replaces* the placeholder menu bar `winit` installs while
    /// launching (`EventLoopBuilderExtMacOS::with_default_menu`, on by
    /// default). Suppressing that one at the builder is deliberately not done:
    /// if the build below fails, winit's default — which carries a working ⌘Q
    /// of its own — is what the app is left with, rather than no menu bar at
    /// all.
    pub(crate) fn install_menu(
        app_name: &str,
        spec: Option<&MenuSpec>,
    ) -> Option<(Menu, Vec<Chord>, ItemHandles)> {
        let mut installed = Vec::new();
        let mut items = ItemHandles::new();
        let menu = match build_menu(app_name, spec, &mut installed, &mut items) {
            Ok(menu) => menu,
            Err(err) => {
                log::warn!("frust-shell-macos: failed to build the native menu bar: {err}");
                return None;
            }
        };
        menu.init_for_nsapp();
        Some((menu, installed, items))
    }

    /// The application menu, then the app's own items (see the module docs).
    fn build_menu(
        app_name: &str,
        spec: Option<&MenuSpec>,
        installed: &mut Vec<Chord>,
        items: &mut ItemHandles,
    ) -> muda::Result<Menu> {
        let menu = Menu::new();
        menu.append(&app_submenu(app_name)?)?;
        if let Some(spec) = spec {
            for item in &spec.items {
                if !matches!(item, MenuItemSpec::Submenu { .. }) {
                    log::debug!(
                        "frust-shell-macos: a macOS menu bar shows only submenus at its top \
                         level; the declared item is installed but may not be reachable"
                    );
                }
                append(&menu, item, installed, items)?;
            }
        }
        Ok(menu)
    }

    /// The bold, app-named first menu every macOS app carries.
    fn app_submenu(app_name: &str) -> muda::Result<Submenu> {
        // Bound before the array so each label outlives the `&str` borrowed
        // into it (`Option<&str>`, not `Option<&String>` — no deref coercion
        // reaches inside an `Option`).
        let about = about_label(app_name);
        let hide = hide_label(app_name);
        let quit = quit_label(app_name);

        let app_menu = Submenu::new(app_name, true);
        app_menu.append_items(&[
            &PredefinedMenuItem::about(Some(about.as_str()), None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some(hide.as_str())),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &quit_item(quit.as_str()),
        ])?;
        Ok(app_menu)
    }

    /// Translate one spec item and append it to `container` (a `Menu` or a
    /// `Submenu` — both implement `append`), recording in `installed` each
    /// chord that became a key equivalent and in `items` each frust-owned
    /// native item.
    fn append(
        container: &dyn Container,
        item: &MenuItemSpec,
        installed: &mut Vec<Chord>,
        items: &mut ItemHandles,
    ) -> muda::Result<()> {
        match item {
            MenuItemSpec::Item { id, .. } if is_reserved_menu_id(id) => {
                warn_reserved_menu_id(id);
                Ok(())
            }
            MenuItemSpec::Item {
                id,
                label,
                shortcut,
                enabled,
            } => owned_item(
                container,
                id,
                label,
                *enabled,
                shortcut.as_ref(),
                installed,
                items,
            ),
            // A frust-owned item, not muda's predefined copy/paste: those send
            // AppKit selectors to the first responder, which never reaches a
            // text field frust draws itself. Reported through the bridge like
            // an app item; the core turns it into the focused widget's edit
            // command.
            MenuItemSpec::Edit { command, label } => owned_item(
                container,
                command.id(),
                label.as_deref().unwrap_or(command.default_label()),
                true,
                Some(&command.chord()),
                installed,
                items,
            ),
            // An app-declared Quit role is cancelable too: same frust-owned item.
            MenuItemSpec::Role {
                role: MenuRole::Quit,
                label,
            } => container.append_item(&quit_item(label.as_deref().unwrap_or("Quit"))),
            MenuItemSpec::Role { role, label } => {
                container.append_item(&predefined(*role, label.as_deref()))
            }
            MenuItemSpec::Separator => container.append_item(&PredefinedMenuItem::separator()),
            MenuItemSpec::Submenu { label, menu } => {
                let submenu = Submenu::new(label, true);
                for child in &menu.items {
                    append(&submenu, child, installed, items)?;
                }
                container.append_item(&submenu)
            }
        }
    }

    /// Append a frust-owned item reported through the bridge under `id`, its
    /// `shortcut` installed as a key equivalent when eligible (and recorded in
    /// `installed`), and its native handle kept in `items`.
    fn owned_item(
        container: &dyn Container,
        id: &str,
        label: &str,
        enabled: bool,
        shortcut: Option<&Chord>,
        installed: &mut Vec<Chord>,
        items: &mut ItemHandles,
    ) -> muda::Result<()> {
        let menu_item = MenuItem::with_id(id, label, enabled, None);
        // Before the append: the native item is created there, from whatever
        // key accelerator the item holds by then.
        if let Some(chord) = shortcut
            && install_key_equivalent(&menu_item, chord)
            && !installed.contains(chord)
        {
            installed.push(chord.clone());
        }
        items.insert(id.to_string(), menu_item.clone());
        container.append_item(&menu_item)
    }

    /// One standard role as `muda`'s platform-performed item. Every label
    /// override is honored; `None` keeps the platform's own (localized) text.
    fn predefined(role: MenuRole, label: Option<&str>) -> PredefinedMenuItem {
        match role {
            MenuRole::About => PredefinedMenuItem::about(label, None),
            MenuRole::Hide => PredefinedMenuItem::hide(label),
            MenuRole::HideOthers => PredefinedMenuItem::hide_others(label),
            MenuRole::ShowAll => PredefinedMenuItem::show_all(label),
            MenuRole::Minimize => PredefinedMenuItem::minimize(label),
            MenuRole::CloseWindow => PredefinedMenuItem::close_window(label),
            // Routed to the frust-owned item by `append`; kept for exhaustiveness.
            MenuRole::Quit => PredefinedMenuItem::quit(label),
        }
    }

    /// Give `item` the key equivalent for `chord`, returning whether one was
    /// installed. A chord [`native_chord`] refuses is left to the core's key
    /// path without comment; one that `muda` cannot parse or AppKit cannot
    /// spell is reported and the item is installed without a shortcut rather
    /// than failing the whole menu.
    fn install_key_equivalent(item: &MenuItem, chord: &Chord) -> bool {
        let Some(accelerator) = key_accelerator(chord) else {
            return false;
        };
        match item.set_key_accelerator(Some(accelerator)) {
            Ok(()) => true,
            Err(err) => {
                log::warn!(
                    "frust-shell-macos: menu shortcut {chord:?} has no native key equivalent \
                     ({err}); it stays on the key path"
                );
                false
            }
        }
    }

    /// The `muda` key accelerator for an eligible chord: its shorthand parsed
    /// as a logical-key accelerator. `None` for a chord [`native_chord`]
    /// refuses, and (logged) for a shorthand `muda` does not parse.
    pub(super) fn key_accelerator(chord: &Chord) -> Option<KeyAccelerator> {
        if !native_chord(chord) {
            return None;
        }
        let shorthand = accelerator_shorthand(chord)?;
        match shorthand.parse::<KeyAccelerator>() {
            Ok(parsed) => Some(parsed),
            Err(err) => {
                log::warn!(
                    "frust-shell-macos: ignoring unparseable menu accelerator \
                     {shorthand:?}: {err}"
                );
                None
            }
        }
    }

    /// Parse the fixed accelerator of a frust-owned item (Quit), reporting an
    /// unparseable one and installing the item without a shortcut.
    fn parse_accelerator(accelerator: &str) -> Option<Accelerator> {
        match accelerator.parse::<Accelerator>() {
            Ok(parsed) => Some(parsed),
            Err(err) => {
                log::warn!(
                    "frust-shell-macos: ignoring unparseable menu accelerator \
                     {accelerator:?}: {err}"
                );
                None
            }
        }
    }

    /// The append seam shared by the menu bar and a submenu, so
    /// [`append`] can recurse without knowing which it is holding.
    trait Container {
        fn append_item(&self, item: &dyn IsMenuItem) -> muda::Result<()>;
    }

    impl Container for Menu {
        fn append_item(&self, item: &dyn IsMenuItem) -> muda::Result<()> {
            self.append(item)
        }
    }

    impl Container for Submenu {
        fn append_item(&self, item: &dyn IsMenuItem) -> muda::Result<()> {
            self.append(item)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use frust_shell_desktop::config::{MenuEditCommand, MenuItemSpec, MenuRole};

    use super::*;

    #[derive(Debug, Default)]
    struct FakeWaker {
        wakes: Mutex<usize>,
    }

    impl FakeWaker {
        fn wakes(&self) -> usize {
            *self.wakes.lock().expect("test mutex")
        }
    }

    impl MenuWaker for FakeWaker {
        fn wake(&self) {
            *self.wakes.lock().expect("test mutex") += 1;
        }
    }

    fn ids(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|id| (*id).to_string()).collect()
    }

    /// Every queued activation's id, taken one per call the way successive
    /// frames would take them.
    fn drained(bridge: &MenuBridge) -> Vec<String> {
        std::iter::from_fn(|| bridge.take_next())
            .map(|(id, _)| id)
            .collect()
    }

    fn chord(spec: &str) -> Chord {
        Chord::parse(spec).expect("test chord")
    }

    /// The taken activation's id, for the tests that only follow the order.
    fn next_id(bridge: &MenuBridge) -> Option<String> {
        bridge.take_next().map(|(id, _)| id)
    }

    // --- spec → id set ---

    #[test]
    fn only_app_items_contribute_an_id_and_submenus_are_walked() {
        let file = MenuSpec::new()
            .with_item(MenuItemSpec::item("file.open", "Open…").with_shortcut("Mod+O"))
            .with_item(MenuItemSpec::separator())
            .with_item(MenuItemSpec::role(MenuRole::CloseWindow))
            .with_item(MenuItemSpec::submenu(
                "Recent",
                MenuSpec::new().with_item(MenuItemSpec::item("file.recent.clear", "Clear")),
            ));
        let bar = MenuSpec::new()
            .with_item(MenuItemSpec::submenu("File", file))
            .with_item(MenuItemSpec::submenu(
                "Edit",
                MenuSpec::new().with_item(MenuItemSpec::item("edit.find", "Find").disabled()),
            ));

        assert_eq!(
            collect_app_item_ids(Some(&bar)),
            ids(&["file.open", "file.recent.clear", "edit.find"])
        );
    }

    #[test]
    fn edit_items_contribute_their_reserved_ids_and_an_imposter_none() {
        let edit = MenuSpec::new()
            .with_item(MenuItemSpec::edit(MenuEditCommand::Cut))
            .with_item(MenuItemSpec::edit(MenuEditCommand::Copy).with_label("Copier"))
            .with_item(MenuItemSpec::edit(MenuEditCommand::Paste))
            .with_item(MenuItemSpec::edit(MenuEditCommand::SelectAll))
            .with_item(MenuItemSpec::item("frust.edit.imposter", "Imposter"))
            .with_item(MenuItemSpec::item("edit.find", "Find"));
        let bar = MenuSpec::new().with_item(MenuItemSpec::submenu("Edit", edit));

        assert_eq!(
            collect_app_item_ids(Some(&bar)),
            ids(&[
                "frust.edit.cut",
                "frust.edit.copy",
                "frust.edit.paste",
                "frust.edit.select_all",
                "edit.find",
            ])
        );
    }

    #[test]
    fn every_edit_chord_is_a_native_key_equivalent() {
        for command in MenuEditCommand::ALL {
            let chord = command.chord();
            assert!(native_chord(&chord), "{command:?}");
            #[cfg(target_os = "macos")]
            assert!(
                platform::key_accelerator(&chord).is_some(),
                "{command:?} parses as a key accelerator"
            );
        }
    }

    #[test]
    fn a_missing_or_empty_spec_declares_no_ids() {
        assert!(collect_app_item_ids(None).is_empty());
        assert!(collect_app_item_ids(Some(&MenuSpec::new())).is_empty());
        // A menu of nothing but platform-performed items reports nothing
        // either — those never reach the core.
        let roles = MenuSpec::new()
            .with_item(MenuItemSpec::role(MenuRole::Quit))
            .with_item(MenuItemSpec::separator());
        assert!(collect_app_item_ids(Some(&roles)).is_empty());
    }

    #[test]
    fn a_duplicate_id_collapses_into_one_entry() {
        let spec = MenuSpec::new()
            .with_item(MenuItemSpec::item("dup", "First"))
            .with_item(MenuItemSpec::item("dup", "Second"));
        assert_eq!(collect_app_item_ids(Some(&spec)), ids(&["dup"]));
    }

    // --- which chords become key equivalents ---

    #[test]
    fn native_chord_requires_command_or_control_or_a_function_key() {
        for spec in [
            "Meta+,",
            "Meta+Shift+P",
            "Meta+?",
            "Ctrl+K",
            "Ctrl+Alt+ArrowLeft",
            "Meta+Enter",
            "Meta++",
            "F5",
            "Shift+F5",
            "Alt+F24",
        ] {
            assert!(native_chord(&chord(spec)), "{spec} should be native");
        }
        // No command modifier and not a function key: a key equivalent would
        // take the key from a focused text field.
        for spec in [
            "K",
            "F",
            "5",
            "+",
            "Shift+Tab",
            "Alt+ArrowLeft",
            "Enter",
            "Escape",
            "Alt+Shift+P",
        ] {
            assert!(
                !native_chord(&chord(spec)),
                "{spec} should stay on the key path"
            );
        }
    }

    #[test]
    fn native_chord_refuses_clipboard_named_keys() {
        // The shorthand cannot spell these, with or without a command modifier.
        for spec in ["Copy", "Meta+Cut", "Ctrl+Paste", "Meta+Shift+Copy"] {
            assert!(
                !native_chord(&chord(spec)),
                "{spec} has no accelerator shorthand"
            );
        }
    }

    #[test]
    fn only_the_function_key_tokens_read_as_function_keys() {
        for key in ["F1", "F5", "F12", "F24"] {
            assert!(is_function_key(key), "{key}");
        }
        for key in ["F", "F0", "F05", "F25", "F100", "f5", "5", "", "Enter"] {
            assert!(!is_function_key(key), "{key}");
        }
        assert_eq!(shorthand_key("SHIFT+SUPER+p"), "p");
        assert_eq!(shorthand_key("F5"), "F5");
        assert_eq!(shorthand_key("CTRL++"), "");
        assert_eq!(shorthand_key("+"), "");
    }

    /// The chords the native path must be able to spell; `Mod` is Command here.
    #[cfg(target_os = "macos")]
    const NATIVE_SAMPLE_CHORDS: &[&str] = &[
        "Mod+,",
        "Mod+Shift+P",
        "Mod+?",
        "F5",
        "Mod+O",
        "Mod+Alt+ArrowLeft",
        "Ctrl+Tab",
        "Mod+Enter",
        "Mod++",
        "Mod+Space",
        "Mod+1",
        "Shift+F12",
    ];

    #[cfg(target_os = "macos")]
    #[test]
    fn every_native_sample_chord_parses_as_a_key_accelerator() {
        use muda::accelerator::Modifiers;

        for spec in NATIVE_SAMPLE_CHORDS {
            let chord = chord(spec);
            assert!(native_chord(&chord), "{spec} should be native");
            let accelerator = platform::key_accelerator(&chord)
                .unwrap_or_else(|| panic!("{spec} should parse as a key accelerator"));
            // `muda`'s macOS half reads Command from `SUPER`, not `META`.
            let mods = accelerator.modifiers();
            assert_eq!(mods.contains(Modifiers::SUPER), chord.mods.meta, "{spec}");
            assert!(!mods.contains(Modifiers::META), "{spec}");
            assert_eq!(mods.contains(Modifiers::CONTROL), chord.mods.ctrl, "{spec}");
            assert_eq!(mods.contains(Modifiers::ALT), chord.mods.alt, "{spec}");
            assert_eq!(mods.contains(Modifiers::SHIFT), chord.mods.shift, "{spec}");
            // And AppKit can spell the key: an item that is not in a menu yet
            // only computes the key equivalent, which is what would fail.
            let item = muda::MenuItem::with_id("sample", "Sample", true, None);
            item.set_key_accelerator(Some(accelerator))
                .unwrap_or_else(|err| panic!("{spec} has no key equivalent: {err}"));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_chord_the_policy_refuses_gets_no_key_accelerator() {
        for spec in ["K", "Shift+Tab", "Alt+ArrowLeft"] {
            assert!(platform::key_accelerator(&chord(spec)).is_none(), "{spec}");
        }
    }

    // --- standard labels ---

    #[test]
    fn the_standard_labels_follow_the_macos_wording() {
        assert_eq!(about_label("Huddle"), "About Huddle");
        assert_eq!(hide_label("Huddle"), "Hide Huddle");
        assert_eq!(quit_label("Huddle"), "Quit Huddle");
    }

    // --- the activation queue ---

    #[test]
    fn a_known_activation_queues_and_wakes_the_shell() {
        let bridge = MenuBridge::new();
        let waker = Arc::new(FakeWaker::default());
        bridge.set_known_ids(ids(&["file.open"]));
        bridge.set_waker(waker.clone());

        assert!(bridge.submit("file.open", MenuTrigger::Pointer));
        assert_eq!(waker.wakes(), 1);
        assert_eq!(drained(&bridge), vec!["file.open".to_string()]);
        // Draining empties the queue: a frame must not re-report an
        // activation it already took.
        assert!(drained(&bridge).is_empty());
    }

    #[test]
    fn the_bridge_carries_each_activations_trigger_in_order() {
        let bridge = MenuBridge::new();
        bridge.set_known_ids(ids(&["file.open", "file.save"]));
        bridge.submit("file.open", MenuTrigger::Accelerator);
        bridge.submit("file.save", MenuTrigger::Pointer);
        bridge.submit("file.open", MenuTrigger::Pointer);

        assert_eq!(
            bridge.take_next(),
            Some(("file.open".to_string(), MenuTrigger::Accelerator))
        );
        assert_eq!(
            bridge.take_next(),
            Some(("file.save".to_string(), MenuTrigger::Pointer))
        );
        assert_eq!(
            bridge.take_next(),
            Some(("file.open".to_string(), MenuTrigger::Pointer))
        );
        assert_eq!(bridge.take_next(), None);
    }

    #[test]
    fn an_unknown_id_is_still_dropped() {
        // Whatever triggered it: an id outside the installed menu never
        // reaches the core.
        let bridge = MenuBridge::new();
        bridge.set_known_ids(ids(&["file.open"]));
        for trigger in [MenuTrigger::Pointer, MenuTrigger::Accelerator] {
            assert!(!bridge.submit("file.nope", trigger));
        }
        assert_eq!(bridge.take_next(), None);
    }

    #[test]
    fn an_unknown_activation_is_dropped_without_a_wake() {
        // `muda` assigns its own ids to the predefined items this shell
        // builds; none of them may reach app code.
        let bridge = MenuBridge::new();
        let waker = Arc::new(FakeWaker::default());
        bridge.set_known_ids(ids(&["file.open"]));
        bridge.set_waker(waker.clone());

        assert!(!bridge.submit("1", MenuTrigger::Pointer));
        assert_eq!(waker.wakes(), 0);
        assert!(drained(&bridge).is_empty());
    }

    #[test]
    fn activations_drain_in_order() {
        let bridge = MenuBridge::new();
        bridge.set_known_ids(ids(&["a", "b"]));
        bridge.submit("a", MenuTrigger::Pointer);
        bridge.submit("b", MenuTrigger::Pointer);
        bridge.submit("a", MenuTrigger::Pointer);
        assert_eq!(
            drained(&bridge),
            vec!["a".to_string(), "b".to_string(), "a".to_string()]
        );
    }

    #[test]
    fn a_frame_takes_one_activation_and_asks_for_another_frame() {
        // The one-per-frame contract: each frame takes exactly one activation,
        // and the queue's remainder is carried by a further redraw.
        let bridge = MenuBridge::new();
        let waker = Arc::new(FakeWaker::default());
        bridge.set_known_ids(ids(&["a", "b", "c"]));
        bridge.set_waker(waker.clone());

        bridge.submit("a", MenuTrigger::Pointer);
        bridge.submit("b", MenuTrigger::Pointer);
        bridge.submit("c", MenuTrigger::Pointer);
        let after_submits = waker.wakes();

        assert_eq!(next_id(&bridge).as_deref(), Some("a"));
        assert_eq!(
            waker.wakes(),
            after_submits + 1,
            "two activations still queued must wake the shell again"
        );
        assert_eq!(next_id(&bridge).as_deref(), Some("b"));
        assert_eq!(waker.wakes(), after_submits + 2);

        // The last one empties the queue: nothing left to carry, no frame to
        // ask for.
        assert_eq!(next_id(&bridge).as_deref(), Some("c"));
        assert_eq!(waker.wakes(), after_submits + 2);
    }

    #[test]
    fn taking_from_an_empty_queue_neither_yields_nor_wakes() {
        // Every idle frame asks for an activation; none may request another.
        let bridge = MenuBridge::new();
        let waker = Arc::new(FakeWaker::default());
        bridge.set_waker(waker.clone());

        assert_eq!(bridge.take_next(), None);
        assert_eq!(waker.wakes(), 0);
    }

    #[test]
    fn a_bridge_with_no_waker_still_queues() {
        // The handler is installed before the window exists in principle;
        // losing the activation would be worse than losing the wake.
        let bridge = MenuBridge::new();
        bridge.set_known_ids(ids(&["a"]));
        assert!(bridge.submit("a", MenuTrigger::Pointer));
        assert_eq!(drained(&bridge), vec!["a".to_string()]);
    }

    #[test]
    fn the_queue_is_bounded_and_drops_the_oldest() {
        let bridge = MenuBridge::new();
        bridge.set_known_ids(ids(&["a", "newest"]));
        for _ in 0..MAX_PENDING {
            bridge.submit("a", MenuTrigger::Pointer);
        }
        bridge.submit("newest", MenuTrigger::Pointer);

        let out = drained(&bridge);
        assert_eq!(out.len(), MAX_PENDING);
        assert_eq!(out.last().map(String::as_str), Some("newest"));
    }

    #[test]
    fn only_an_exit_answer_lets_quit_proceed() {
        use frust_reactive::AppExitResponse;
        assert!(quit_proceeds(AppExitResponse::Exit));
        assert!(!quit_proceeds(AppExitResponse::Cancel));
    }

    #[test]
    fn the_quit_id_is_not_a_declarable_app_item() {
        // A spec cannot collide with it by accident: ids are app-chosen, and the
        // reserved one is namespaced under `frust.`.
        assert!(QUIT_ID.starts_with("frust."));
        assert!(!collect_app_item_ids(None).contains(QUIT_ID));
    }

    #[test]
    fn the_process_global_bridge_is_one_instance() {
        assert!(std::ptr::eq(bridge(), bridge()));
    }
}
