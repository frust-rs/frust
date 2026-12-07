//! The native menu bar: [`MenuSpec`] → a Win32 `HMENU` on the window's own
//! handle, and the queue that hands each activation, tagged with how it was
//! triggered, to the shared desktop core.
//!
//! # A plan first, muda second
//!
//! The translation runs in two stages. [`MenuPlan::from_spec`] is pure,
//! platform-free, and compiles everywhere: it resolves each [`MenuItemSpec`]
//! into what Windows can actually show — dropping the roles this platform has
//! no notion of — and collects the set of ids that may be reported as
//! activations. Only [`install`] touches `muda`, and only on Windows. That
//! split is what makes the mapping (the part with actual decisions in it)
//! unit-testable on the Linux dev host, where the whole native half is
//! compiled out.
//!
//! An edit item (`MenuItemSpec::Edit`) plans to [`PlannedItem::Edit`]: a
//! frust-owned item under its reserved id with its `Ctrl` chord, not muda's
//! predefined cut/copy/paste, so the focused frust widget gets the command. An
//! app item whose id falls in the reserved space is dropped.
//!
//! # Which chords become native accelerators
//!
//! An item's shortcut stays the app's own [`Chord`] in the plan. At install
//! time a chord [`native_chord`] accepts is serialized with
//! [`accelerator_shorthand`](frust_shell_desktop::config::accelerator_shorthand),
//! parsed into a `muda::accelerator::KeyAccelerator` and attached to the item
//! before it is appended; the installed chords are recorded on
//! [`InstalledMenu`], which is what `native_accelerator` answers from. Every
//! other chord is left off the menu and stays on the core's key path, which
//! fires the item itself when the focus path and the shortcuts decline the key.
//!
//! The policy keeps to what `ACCEL` can express on every layout: no Win key
//! (`ACCEL` has no flag for it, so muda drops it), no Ctrl+Alt (AltGr on many
//! layouts), and no symbol keys (muda resolves them through US-layout virtual
//! keys). What remains is Ctrl plus a letter, digit, space or named key, and
//! the function keys other than the system's bare F10 and Alt+F4.
//!
//! # Push, not poll: why activations do not go through `MenuEvent::receiver`
//!
//! `muda` publishes activations two ways: a process-global channel
//! (`MenuEvent::receiver()`) and a handler callback
//! (`MenuEvent::set_event_handler`). Polling the channel once per frame alone
//! would lose the wake: the shared desktop core is dirty-driven
//! (`ControlFlow::Wait`) and asks for activations only from a redraw, so an
//! activation arriving while the app is idle would sit in the channel until
//! some unrelated event happened to produce a frame. Accelerators are the
//! sharp case — the message hook that runs `TranslateAcceleratorW` reports the
//! keystroke as *handled*, so winit never sees an event of its own to wake the
//! loop with.
//!
//! So this module installs the handler instead ([`install_event_handler`]),
//! filters the activation against the plan's ids, tags it with its
//! [`MenuTrigger`], queues it in [`MenuBridge`], and *requests a redraw* — the
//! loop wakes and the core takes one activation off the queue at the top of
//! that frame
//! ([`take_menu_activation`](frust_shell_desktop::extensions::DesktopExtensions::take_menu_activation)).
//!
//! The trigger comes from [`TRANSLATING`]: muda runs its handler synchronously
//! inside the `WM_COMMAND` that `TranslateAcceleratorW` sends, and the message
//! hook raises the flag for exactly the span of that call, so an activation
//! seen while it is up was a keystroke and any other was a click.
//!
//! The queue is also what keeps the core's routing on the UI thread. `muda`'s
//! handler slot is typed `Fn(MenuEvent) + Send + Sync`, so the callback may in
//! principle run on any thread; the handler therefore only queues and wakes
//! (both `Send`-safe — `winit::window::Window` is `Send + Sync` and
//! `request_redraw` is documented as callable from any thread), and the
//! activation itself is handed over on the event-loop thread.
//!
//! # One activation per frame, then another frame
//!
//! [`MenuBridge::take_next`] hands out exactly *one* queued activation per call
//! and requests a further redraw while the queue is still non-empty. The core
//! takes one per frame (its menu signal is a single slot a frame reads once),
//! so the rewake is what carries a burst of two menu choices, or one held
//! accelerator, through successive frames with its order *and* its count
//! intact.
//!
//! This is the same strategy `frust-shell-macos`' `menu` module implements
//! against `muda`'s AppKit half — push bridge, known-ids filter, trigger tag,
//! one activation per take, rewake while more remain. The two crates keep
//! separate copies (each owns its own platform's menu vocabulary) but must not
//! diverge in behavior.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use frust_shell_desktop::config::{
    Chord, MenuEditCommand, MenuItemSpec, MenuRole, MenuSpec, accelerator_shorthand,
    is_reserved_menu_id, warn_reserved_menu_id,
};
use frust_shell_desktop::extensions::{MenuActivation, MenuTrigger};
#[cfg(target_os = "windows")]
use frust_shell_desktop::extensions::{MenuItemChange, MenuItemUpdate};
use winit::window::Window;

use crate::win32_glue::AcceleratorTable;

/// Whether `chord` is installed as a native `ACCEL` accelerator (see the
/// module docs' policy); `false` leaves it to the core's key path.
///
/// The key is classified from its shorthand spelling, the form muda parses:
/// this crate does not name the core's key vocabulary.
pub(crate) fn native_chord(chord: &Chord) -> bool {
    let Some(shorthand) = accelerator_shorthand(chord) else {
        return false;
    };
    let mods = chord.mods;
    if mods.meta || (mods.ctrl && mods.alt) {
        return false;
    }
    let key = shorthand_key(&shorthand);
    if let Some(n) = function_number(key) {
        // Bare F10 opens the menu bar; Alt+F4 closes the window.
        let bare = !mods.ctrl && !mods.alt && !mods.shift;
        let alt_only = mods.alt && !mods.ctrl && !mods.shift;
        let system = (n == 10 && bare) || (n == 4 && alt_only);
        return !system;
    }
    mods.ctrl && layout_stable(key)
}

/// The key token of an accelerator shorthand: what follows its modifiers,
/// which [`accelerator_shorthand`] always writes in this order.
fn shorthand_key(shorthand: &str) -> &str {
    let mut key = shorthand;
    for prefix in ["CTRL+", "ALT+", "SHIFT+", "SUPER+"] {
        key = key.strip_prefix(prefix).unwrap_or(key);
    }
    key
}

/// `n` for an `F<n>` key token, `1..=24`.
fn function_number(key: &str) -> Option<u8> {
    let n: u8 = key.strip_prefix('F')?.parse().ok()?;
    (1..=24).contains(&n).then_some(n)
}

/// A key whose virtual-key code is the same on every layout: an ASCII letter
/// or digit, `Space`, or a named key. Any other single character is a symbol.
fn layout_stable(key: &str) -> bool {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => c.is_ascii_alphanumeric(),
        (Some(_), Some(_)) => true,
        (None, _) => false,
    }
}

/// Raised by the message hook for exactly the span of its
/// `TranslateAcceleratorW` call, so the menu handler — which muda runs
/// synchronously inside the `WM_COMMAND` that call sends — can tell a
/// keystroke from a click (see the module docs).
pub(crate) static TRANSLATING: AtomicBool = AtomicBool::new(false);

/// The trigger of an activation the handler is seeing now.
fn current_trigger() -> MenuTrigger {
    if TRANSLATING.load(Ordering::Acquire) {
        MenuTrigger::Accelerator
    } else {
        MenuTrigger::Pointer
    }
}

/// The [`MenuRole`]s Windows hands to muda as predefined items.
/// `MenuRole::ShowAll` has no member: it is a macOS-only notion (muda
/// documents it unsupported on Windows), so it is dropped from the plan rather
/// than faked with an item that does nothing. Neither has `MenuRole::Quit` —
/// it plans to [`PlannedItem::Quit`], an item this crate owns, because muda's
/// own predefined quit is a Windows dead end (see that variant).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlannedRole {
    About,
    Hide,
    HideOthers,
    Minimize,
    CloseWindow,
}

/// Plan one role spec: a muda-predefined [`PlannedItem::Role`], this crate's
/// own [`PlannedItem::Quit`], or `None` (logged) when Windows has no
/// equivalent.
fn plan_role(role: MenuRole, label: Option<String>) -> Option<PlannedItem> {
    let planned = match role {
        MenuRole::Quit => return Some(PlannedItem::Quit { label }),
        MenuRole::About => PlannedRole::About,
        MenuRole::Hide => PlannedRole::Hide,
        MenuRole::HideOthers => PlannedRole::HideOthers,
        MenuRole::Minimize => PlannedRole::Minimize,
        MenuRole::CloseWindow => PlannedRole::CloseWindow,
        MenuRole::ShowAll => {
            log::debug!(
                "frust-shell-windows: dropping menu role {role:?} — Windows has no equivalent"
            );
            return None;
        }
    };
    Some(PlannedItem::Role {
        role: planned,
        label,
    })
}

/// One entry of a planned menu level: a [`MenuItemSpec`] that survived the
/// mapping above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlannedItem {
    /// An app item, reported to the core through [`MenuBridge`] when
    /// activated.
    Item {
        id: String,
        label: String,
        /// The app's shortcut chord (see the module docs).
        shortcut: Option<Chord>,
        enabled: bool,
    },
    /// A platform-implemented item. Reports no activation.
    Role {
        role: PlannedRole,
        /// An override for the platform's own label.
        label: Option<String>,
    },
    /// `MenuRole::Quit`, planned as an item this crate owns rather than muda's
    /// predefined quit: on Windows that predefined calls `PostQuitMessage`,
    /// whose `WM_QUIT` winit's pump never treats as an exit — activating it
    /// does nothing (found live in the Windows runtime gate). The realized
    /// item carries [`QUIT_ID`], which the activation handler turns into a
    /// `WM_CLOSE` on the menued window; like [`Role`](Self::Role), it reports
    /// no activation to app code.
    Quit {
        /// An override for the platform's own label.
        label: Option<String>,
    },
    /// A frust-owned edit item (`MenuItemSpec::Edit`), never muda's predefined
    /// cut/copy/paste: realized as an ordinary item under the command's
    /// reserved id with its `Ctrl` chord as a native accelerator, and reported
    /// through [`MenuBridge`] like an app item. The core turns the activation
    /// into the focused widget's edit command, never a menu event.
    Edit {
        command: MenuEditCommand,
        /// The label shown: the override, else the command's default.
        label: String,
    },
    Separator,
    Submenu {
        label: String,
        items: Vec<PlannedItem>,
    },
}

/// A whole menu bar, planned: the item tree plus the set of ids that may be
/// reported as activations.
///
/// The id set is derived once here rather than re-walked per activation, and
/// is what keeps muda's own auto-assigned ids (every predefined item has one)
/// from ever reaching app code as a menu event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MenuPlan {
    items: Vec<PlannedItem>,
    activation_ids: HashSet<String>,
}

impl MenuPlan {
    /// Plan the configured menu bar. A missing or empty spec plans to an empty
    /// menu, which [`install`] declines to install at all (a bare menu strip
    /// on a window that asked for no menu is worse than none).
    pub(crate) fn from_spec(spec: Option<&MenuSpec>) -> Self {
        let items = spec.map(|spec| plan_items(&spec.items)).unwrap_or_default();
        let mut activation_ids = HashSet::new();
        collect_activation_ids(&items, &mut activation_ids);
        Self {
            items,
            activation_ids,
        }
    }

    /// Whether there is nothing to install.
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The planned top-level items.
    pub(crate) fn items(&self) -> &[PlannedItem] {
        &self.items
    }

    /// The ids that may be reported as activations — i.e. exactly the ids an
    /// activation must carry to reach app code.
    ///
    /// Published to [`MenuBridge::set_known_ids`] when the menu is installed,
    /// so the filter runs in the platform handler rather than per frame.
    pub(crate) fn activation_ids(&self) -> &HashSet<String> {
        &self.activation_ids
    }
}

/// Map one level of a [`MenuSpec`], dropping what Windows cannot show.
fn plan_items(items: &[MenuItemSpec]) -> Vec<PlannedItem> {
    items
        .iter()
        .filter_map(|item| match item {
            MenuItemSpec::Item { id, .. } if is_reserved_menu_id(id) => {
                warn_reserved_menu_id(id);
                None
            }
            MenuItemSpec::Item {
                id,
                label,
                shortcut,
                enabled,
            } => Some(PlannedItem::Item {
                id: id.clone(),
                label: label.clone(),
                shortcut: shortcut.clone(),
                enabled: *enabled,
            }),
            MenuItemSpec::Role { role, label } => plan_role(*role, label.clone()),
            MenuItemSpec::Edit { command, label } => Some(PlannedItem::Edit {
                command: *command,
                label: label
                    .clone()
                    .unwrap_or_else(|| command.default_label().to_string()),
            }),
            MenuItemSpec::Separator => Some(PlannedItem::Separator),
            MenuItemSpec::Submenu { label, menu } => Some(PlannedItem::Submenu {
                label: label.clone(),
                items: plan_items(&menu.items),
            }),
        })
        .collect()
}

/// Walk the planned tree, gathering every app item's id and every edit item's
/// reserved id.
fn collect_activation_ids(items: &[PlannedItem], ids: &mut HashSet<String>) {
    for item in items {
        match item {
            PlannedItem::Item { id, .. } => {
                ids.insert(id.clone());
            }
            PlannedItem::Edit { command, .. } => {
                ids.insert(command.id().to_string());
            }
            PlannedItem::Submenu { items, .. } => collect_activation_ids(items, ids),
            PlannedItem::Role { .. } | PlannedItem::Quit { .. } | PlannedItem::Separator => {}
        }
    }
}

/// A menu bar attached to a live window, retained for as long as the app runs.
///
/// Holding it is load-bearing twice over: muda's `HMENU` and its accelerator
/// table both live exactly as long as the `Menu`, so dropping this un-menus the
/// window — and drops the `HACCEL` the message hook translates against, which
/// is why [`Drop`] clears the shared [`AcceleratorTable`].
#[cfg(target_os = "windows")]
pub(crate) struct InstalledMenu {
    menu: muda::Menu,
    accelerators: AcceleratorTable,
    /// Every chord attached to an item as a native accelerator.
    chords: Vec<Chord>,
}

#[cfg(target_os = "windows")]
impl InstalledMenu {
    /// The menu's accelerator table handle.
    fn haccel(&self) -> isize {
        self.menu.haccel()
    }

    /// Whether `chord` was attached to an item as a native accelerator.
    pub(crate) fn installs(&self, chord: &Chord) -> bool {
        self.chords.contains(chord)
    }
}

#[cfg(target_os = "windows")]
impl Drop for InstalledMenu {
    fn drop(&mut self) {
        // The `HACCEL` dies with `self.menu`; the message hook outlives both.
        // The quit target dies with the menued window's menu the same way.
        self.accelerators.clear();
        ITEM_HANDLES.with_borrow_mut(|handles| handles.clear());
        QUIT_TARGET.store(0, std::sync::atomic::Ordering::Release);
    }
}

/// The off-Windows stand-in. Never constructed — [`install`] refuses there —
/// but named, so the extension's field type needs no `cfg` of its own.
#[cfg(not(target_os = "windows"))]
pub(crate) struct InstalledMenu {}

#[cfg(not(target_os = "windows"))]
impl InstalledMenu {
    /// Nothing is installed off Windows.
    pub(crate) fn installs(&self, chord: &Chord) -> bool {
        let _ = chord;
        false
    }
}

/// Build the planned menu, attach it to `window`'s `HWND`, and publish its
/// accelerator table to the message hook.
///
/// `None` — logged at each refusal point — whenever there is no menu to
/// install or Windows would not take it; the app then runs menu-less rather
/// than not at all.
#[cfg(target_os = "windows")]
pub(crate) fn install(
    plan: &MenuPlan,
    window: &Window,
    accelerators: &AcceleratorTable,
) -> Option<InstalledMenu> {
    if plan.is_empty() {
        return None;
    }
    let hwnd = crate::win32_glue::window_hwnd(window)?;
    let (menu, chords) = match build_menu(plan) {
        Ok(built) => built,
        Err(err) => {
            log::warn!("frust-shell-windows: could not build the native menu bar: {err}");
            return None;
        }
    };
    if !crate::win32_glue::attach_menu_to_hwnd(&menu, hwnd) {
        return None;
    }
    let installed = InstalledMenu {
        menu,
        accelerators: accelerators.clone(),
        chords,
    };
    // Only now, with the menu attached and retained, does the hook get a table
    // to translate against — and the quit intercept a window to close.
    accelerators.set(installed.haccel());
    QUIT_TARGET.store(hwnd, std::sync::atomic::Ordering::Release);
    Some(installed)
}

// Inert off Windows: there is no native menu bar to install.
#[cfg(not(target_os = "windows"))]
pub(crate) fn install(
    plan: &MenuPlan,
    window: &Window,
    accelerators: &AcceleratorTable,
) -> Option<InstalledMenu> {
    let _ = (plan, window, accelerators);
    None
}

/// The id the realized [`PlannedItem::Quit`] carries, intercepted by the
/// activation handler and never forwarded to app code (it is not an
/// activation id, so the bridge would drop it anyway). Namespaced so no
/// real app id lands on it; an app item that used it regardless would quit
/// when activated — accepted rather than defended against.
#[cfg(target_os = "windows")]
const QUIT_ID: &str = "frust-shell-windows::quit";

/// The `HWND` a quit activation closes; `0` while no menu is installed.
///
/// Global for the same reason [`bridge`] is: muda's handler slot is
/// process-global and set exactly once, so the handler cannot capture
/// per-install state.
#[cfg(target_os = "windows")]
static QUIT_TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(target_os = "windows")]
thread_local! {
    /// The native item behind each frust-owned item id (app items and the reserved edit ids),
    /// so a runtime change can reach it. muda's `MenuItem` is a clonable handle onto the live
    /// item but not `Send`: it lives on the UI thread, where the menu is built and where
    /// [`apply_native_item_updates`] runs. Predefined role items and the Quit item are not here.
    static ITEM_HANDLES: std::cell::RefCell<std::collections::HashMap<String, muda::MenuItem>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Apply the runtime changes the core forwarded to the native items, in order. An id with no
/// retained item (a role item, an unknown id) is ignored with one debug line.
#[cfg(target_os = "windows")]
fn apply_native_item_updates() {
    let updates: Vec<MenuItemUpdate> =
        frust_shell_desktop::extensions::take_native_menu_item_updates();
    if updates.is_empty() {
        return;
    }
    ITEM_HANDLES.with_borrow(|handles| {
        for update in updates {
            let Some(item) = handles.get(&update.id) else {
                log::debug!(
                    "frust-shell-windows: menu item {:?} has no native item to update; ignored",
                    update.id
                );
                continue;
            };
            match update.change {
                MenuItemChange::Enabled(enabled) => item.set_enabled(enabled),
                MenuItemChange::Label(label) => item.set_text(label),
            }
        }
    });
}

// Inert off Windows: there are no native items to update.
#[cfg(not(target_os = "windows"))]
fn apply_native_item_updates() {}

/// Turn the plan into a real muda menu tree, with the chords it attached as
/// native accelerators.
#[cfg(target_os = "windows")]
fn build_menu(plan: &MenuPlan) -> muda::Result<(muda::Menu, Vec<Chord>)> {
    let menu = muda::Menu::new();
    ITEM_HANDLES.with_borrow_mut(|handles| handles.clear());
    let mut chords = Vec::new();
    append_items(&menu, plan.items(), &mut chords)?;
    Ok((menu, chords))
}

/// The two things a planned item can be appended to. muda gives `Menu` and
/// `Submenu` the same `append` shape without a shared trait, so this is it.
#[cfg(target_os = "windows")]
trait MenuContainer {
    fn append_item(&self, item: &dyn muda::IsMenuItem) -> muda::Result<()>;
}

#[cfg(target_os = "windows")]
impl MenuContainer for muda::Menu {
    fn append_item(&self, item: &dyn muda::IsMenuItem) -> muda::Result<()> {
        self.append(item)
    }
}

#[cfg(target_os = "windows")]
impl MenuContainer for muda::Submenu {
    fn append_item(&self, item: &dyn muda::IsMenuItem) -> muda::Result<()> {
        self.append(item)
    }
}

/// Append `items` to `target`, recording in `chords` each chord attached as a
/// native accelerator.
#[cfg(target_os = "windows")]
fn append_items(
    target: &dyn MenuContainer,
    items: &[PlannedItem],
    chords: &mut Vec<Chord>,
) -> muda::Result<()> {
    for item in items {
        match item {
            PlannedItem::Item {
                id,
                label,
                shortcut,
                enabled,
            } => append_owned_item(target, id, label, *enabled, shortcut.as_ref(), chords)?,
            PlannedItem::Edit { command, label } => append_owned_item(
                target,
                command.id(),
                label,
                true,
                Some(&command.chord()),
                chords,
            )?,
            PlannedItem::Role { role, label } => {
                target.append_item(&predefined(*role, label.as_deref()))?;
            }
            PlannedItem::Quit { label } => {
                // "&Exit" matches muda's own Windows default for the quit
                // predefined this item replaces; no accelerator, also matching
                // (Windows reserves Alt+F4 for close and has no quit chord).
                target.append_item(&muda::MenuItem::with_id(
                    QUIT_ID,
                    label.as_deref().unwrap_or("&Exit"),
                    true,
                    None,
                ))?;
            }
            PlannedItem::Separator => {
                target.append_item(&muda::PredefinedMenuItem::separator())?;
            }
            PlannedItem::Submenu { label, items } => {
                // Attach before filling — the order is load-bearing: muda
                // registers an item's accelerator into the root `HACCEL` by
                // walking the submenu's `root_menu_haccel_stores` at append
                // time, and a *detached* submenu's store map is empty. Items
                // appended before the submenu joins its parent keep their
                // shortcut text (muda appends the `\t`-chord unconditionally)
                // but never enter the accelerator table, so the chord is
                // silently dead (found live in the Windows runtime gate).
                let submenu = muda::Submenu::new(label, true);
                target.append_item(&submenu)?;
                append_items(&submenu, items, chords)?;
            }
        }
    }
    Ok(())
}

/// Append an item reported through the bridge under `id`, its `shortcut`
/// attached as a native accelerator when [`native_chord`] accepts it (and
/// recorded in `chords`).
#[cfg(target_os = "windows")]
fn append_owned_item(
    target: &dyn MenuContainer,
    id: &str,
    label: &str,
    enabled: bool,
    shortcut: Option<&Chord>,
    chords: &mut Vec<Chord>,
) -> muda::Result<()> {
    let menu_item = muda::MenuItem::with_id(id, label, enabled, None);
    let native = shortcut
        .filter(|chord| native_chord(chord))
        .and_then(|chord| Some((chord, key_accelerator(chord)?)));
    if let Some((chord, accelerator)) = native {
        // Before the append: muda enters an item's accelerator into the root
        // `HACCEL` when the item is appended.
        menu_item.set_key_accelerator(Some(accelerator))?;
        chords.push(chord.clone());
    }
    ITEM_HANDLES.with_borrow_mut(|handles| {
        handles.insert(id.to_string(), menu_item.clone());
    });
    target.append_item(&menu_item)
}

/// `chord` as muda's `KeyAccelerator`, parsed from its shorthand; `None`
/// (logged) if muda will not take it — the item then appears without a
/// shortcut and the chord stays on the core's key path.
#[cfg(target_os = "windows")]
fn key_accelerator(chord: &Chord) -> Option<muda::accelerator::KeyAccelerator> {
    let shorthand = accelerator_shorthand(chord)?;
    match shorthand.parse::<muda::accelerator::KeyAccelerator>() {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            log::warn!(
                "frust-shell-windows: ignoring unparseable menu accelerator {shorthand:?}: {err}"
            );
            None
        }
    }
}

#[cfg(target_os = "windows")]
fn predefined(role: PlannedRole, label: Option<&str>) -> muda::PredefinedMenuItem {
    match role {
        PlannedRole::About => muda::PredefinedMenuItem::about(label, None),
        PlannedRole::Hide => muda::PredefinedMenuItem::hide(label),
        PlannedRole::HideOthers => muda::PredefinedMenuItem::hide_others(label),
        PlannedRole::Minimize => muda::PredefinedMenuItem::minimize(label),
        PlannedRole::CloseWindow => muda::PredefinedMenuItem::close_window(label),
    }
}

/// The most queued-but-undelivered activations kept before the oldest are
/// dropped.
///
/// A bound is needed because the queue drains a frame at a time (one activation
/// per frame, see the module docs) while nothing stops the platform from
/// enqueueing faster — a held accelerator repeating into a window whose frames
/// are stalled (minimized, a modal loop, a long-running frame) would otherwise
/// grow it without limit. 64 is far beyond any real burst.
const MAX_PENDING: usize = 64;

/// The redraw wake a menu activation triggers, behind a trait so the queue is
/// testable without a live event loop (a `winit::Window` cannot be constructed
/// without one).
pub(crate) trait MenuWaker: Send + Sync {
    /// Ask the shell for a frame, so the core takes from the queue.
    fn wake(&self);
}

impl MenuWaker for Window {
    fn wake(&self) {
        self.request_redraw();
    }
}

/// The queue between `muda`'s menu-event handler and the core's per-frame
/// `take_menu_activation` (see the module docs).
#[derive(Debug, Default)]
pub(crate) struct MenuBridge {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The ids of the app items actually present in the installed menu (the
    /// plan's [`MenuPlan::activation_ids`]). An activation whose id is not here
    /// is dropped rather than forwarded: muda assigns its own ids to the
    /// predefined items, and app code should never see one.
    known_ids: HashSet<String>,
    pending: VecDeque<MenuActivation>,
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

    /// Declare which ids the installed menu can report.
    pub(crate) fn set_known_ids(&self, ids: HashSet<String>) {
        self.lock().known_ids = ids;
    }

    /// Install the redraw target an activation wakes.
    pub(crate) fn set_waker(&self, waker: Arc<dyn MenuWaker>) {
        self.lock().waker = Some(waker);
    }

    /// Queue an activation and its trigger, returning whether it was accepted
    /// (i.e. whether the id belongs to the installed menu).
    ///
    /// Called from muda's handler — which may run on any thread (see the module
    /// docs) — so it does nothing but queue and wake. The wake happens after
    /// the lock is released, so a waker that re-enters this bridge cannot
    /// deadlock.
    pub(crate) fn submit(&self, id: &str, trigger: MenuTrigger) -> bool {
        let waker = {
            let mut inner = self.lock();
            if !inner.known_ids.contains(id) {
                log::trace!("frust-shell-windows: ignoring non-app menu event {id:?}");
                return false;
            }
            if inner.pending.len() >= MAX_PENDING {
                let dropped = inner.pending.pop_front();
                log::warn!(
                    "frust-shell-windows: menu-event queue full ({MAX_PENDING}); dropped \
                     {dropped:?} — no frame is draining it"
                );
            }
            inner.pending.push_back(MenuActivation {
                id: id.to_string(),
                trigger,
            });
            inner.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        true
    }

    /// Take the oldest queued activation, if any, asking for another frame when
    /// the queue is not empty afterwards.
    ///
    /// Side effect: every call first applies the runtime enabled/label changes the core
    /// forwarded to the native items (`apply_native_item_updates`), whether or not an activation
    /// is queued. The core calls this once per frame on the UI thread, which is where the native
    /// items may be touched.
    ///
    /// One per call on purpose — see the module docs' single-slot rationale.
    /// The rewake is what keeps the remaining activations moving: the core
    /// takes only from a redraw, so a queue left non-empty without one would
    /// stall until the next unrelated frame.
    ///
    /// Like [`submit`](Self::submit), the wake happens after the lock is
    /// released.
    pub(crate) fn take_next(&self) -> Option<MenuActivation> {
        // The core calls this once per frame on the UI thread, which is also where the native
        // items may be touched: apply the runtime enabled/label changes the core forwarded.
        apply_native_item_updates();
        let (activation, waker) = {
            let mut inner = self.lock();
            let activation = inner.pending.pop_front()?;
            let waker = if inner.pending.is_empty() {
                None
            } else {
                inner.waker.clone()
            };
            (activation, waker)
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        Some(activation)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // Poison-tolerant: `submit` runs from the platform's own menu dispatch,
        // and the state behind the lock is a queue plus two slots — nothing an
        // unwind elsewhere could leave half-updated in a way a later frame
        // could misread.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The process-global bridge.
///
/// Global because muda's handler slot is global and can be set exactly once per
/// process (its own `OnceCell`), so the handler cannot capture an extension
/// instance that might be rebuilt.
pub(crate) fn bridge() -> &'static MenuBridge {
    static BRIDGE: OnceLock<MenuBridge> = OnceLock::new();
    BRIDGE.get_or_init(MenuBridge::new)
}

/// Route muda's activations into this crate's queue, exactly once per process.
///
/// muda's own slot is a `OnceCell`, so a second registration anywhere in the
/// process is silently ignored; the `Once` here keeps *this* crate from being
/// that second registration when a shell is rebuilt.
///
/// Both routes into the menu land in this handler: a click on the menu bar, and
/// a keystroke the message hook turned into a `WM_COMMAND` via
/// `TranslateAcceleratorW` — told apart by [`TRANSLATING`].
#[cfg(target_os = "windows")]
pub(crate) fn install_event_handler() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        muda::MenuEvent::set_event_handler(Some(|event: muda::MenuEvent| {
            let id = event.id().as_ref();
            if id == QUIT_ID {
                // Quit closes rather than exits directly: the `WM_CLOSE`
                // surfaces as winit's `CloseRequested`, so quit-by-menu and
                // the titlebar's own close button share one decision
                // (`on_close_requested`) instead of racing two exit paths.
                crate::win32_glue::post_close(
                    QUIT_TARGET.load(std::sync::atomic::Ordering::Acquire),
                );
                return;
            }
            bridge().submit(id, current_trigger());
        }));
    });
}

// Inert off Windows: muda is not compiled in, so there is nothing to route.
#[cfg(not(target_os = "windows"))]
pub(crate) fn install_event_handler() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, label: &str) -> MenuItemSpec {
        MenuItemSpec::item(id, label)
    }

    /// Whether an activation carrying `id` would reach app code — the filter
    /// the bridge applies, asked of the plan that publishes the ids.
    fn activates(plan: &MenuPlan, id: &str) -> bool {
        plan.activation_ids().contains(id)
    }

    fn ids(items: &[&str]) -> HashSet<String> {
        items.iter().map(|id| (*id).to_string()).collect()
    }

    /// A recording waker: the redraw request a live shell would make.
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

    /// Every queued activation, taken one per call the way successive frames
    /// would take them.
    fn drained(bridge: &MenuBridge) -> Vec<String> {
        std::iter::from_fn(|| next_id(bridge)).collect()
    }

    /// The id of the next queued activation.
    fn next_id(bridge: &MenuBridge) -> Option<String> {
        bridge.take_next().map(|activation| activation.id)
    }

    #[test]
    fn no_spec_plans_to_an_empty_menu() {
        let plan = MenuPlan::from_spec(None);
        assert!(plan.is_empty());
        assert!(plan.items().is_empty());
    }

    #[test]
    fn an_empty_spec_plans_to_an_empty_menu() {
        // The "install nothing rather than a bare strip" case.
        assert!(MenuPlan::from_spec(Some(&MenuSpec::new())).is_empty());
    }

    #[test]
    fn an_app_item_keeps_its_id_label_accelerator_and_enabled_state() {
        let spec = MenuSpec::new()
            .with_item(item("file.open", "Open…").with_shortcut("Mod+O"))
            .with_item(item("file.export", "Export").disabled());
        let plan = MenuPlan::from_spec(Some(&spec));

        assert_eq!(
            plan.items(),
            [
                PlannedItem::Item {
                    id: "file.open".to_string(),
                    label: "Open…".to_string(),
                    shortcut: Some(Chord::parse("Mod+O").unwrap()),
                    enabled: true,
                },
                PlannedItem::Item {
                    id: "file.export".to_string(),
                    label: "Export".to_string(),
                    shortcut: None,
                    enabled: false,
                },
            ]
        );
    }

    #[test]
    fn a_submenu_is_planned_recursively() {
        let file = MenuSpec::new()
            .with_item(item("file.open", "Open…"))
            .with_item(MenuItemSpec::separator())
            .with_item(MenuItemSpec::role(MenuRole::Quit));
        let spec = MenuSpec::new().with_item(MenuItemSpec::submenu("File", file));
        let plan = MenuPlan::from_spec(Some(&spec));

        assert_eq!(
            plan.items(),
            [PlannedItem::Submenu {
                label: "File".to_string(),
                items: vec![
                    PlannedItem::Item {
                        id: "file.open".to_string(),
                        label: "Open…".to_string(),
                        shortcut: None,
                        enabled: true,
                    },
                    PlannedItem::Separator,
                    PlannedItem::Quit { label: None },
                ],
            }]
        );
    }

    #[test]
    fn every_role_windows_implements_survives_planning() {
        let spec = MenuSpec::new()
            .with_item(MenuItemSpec::role(MenuRole::About))
            .with_item(MenuItemSpec::role(MenuRole::Hide))
            .with_item(MenuItemSpec::role(MenuRole::HideOthers))
            .with_item(MenuItemSpec::role(MenuRole::Minimize))
            .with_item(MenuItemSpec::role(MenuRole::CloseWindow));
        let plan = MenuPlan::from_spec(Some(&spec));

        let roles: Vec<PlannedRole> = plan
            .items()
            .iter()
            .map(|item| match item {
                PlannedItem::Role { role, .. } => *role,
                other => panic!("expected a role item, got {other:?}"),
            })
            .collect();
        assert_eq!(
            roles,
            vec![
                PlannedRole::About,
                PlannedRole::Hide,
                PlannedRole::HideOthers,
                PlannedRole::Minimize,
                PlannedRole::CloseWindow,
            ]
        );
    }

    #[test]
    fn quit_plans_to_an_owned_item_that_reports_no_activation() {
        // Not a `PlannedItem::Role`: muda's predefined quit dead-ends on
        // Windows (`PostQuitMessage` under a winit pump), so the plan keeps
        // quit as an item this crate realizes and intercepts itself — and its
        // reserved id must stay out of the activation set so it can never
        // reach app code as a menu event.
        let spec = MenuSpec::new().with_item(MenuItemSpec::role(MenuRole::Quit));
        let plan = MenuPlan::from_spec(Some(&spec));

        assert_eq!(plan.items(), [PlannedItem::Quit { label: None }]);
        assert!(plan.activation_ids().is_empty());
    }

    #[test]
    fn quit_keeps_its_label_override() {
        let spec =
            MenuSpec::new().with_item(MenuItemSpec::role(MenuRole::Quit).with_label("Leave"));
        let plan = MenuPlan::from_spec(Some(&spec));
        assert_eq!(
            plan.items(),
            [PlannedItem::Quit {
                label: Some("Leave".to_string()),
            }]
        );
    }

    #[test]
    fn a_role_windows_does_not_implement_is_dropped_not_faked() {
        let spec = MenuSpec::new()
            .with_item(MenuItemSpec::role(MenuRole::ShowAll))
            .with_item(item("view.reload", "Reload"));
        let plan = MenuPlan::from_spec(Some(&spec));

        assert_eq!(plan.items().len(), 1);
        assert!(matches!(plan.items()[0], PlannedItem::Item { .. }));
    }

    #[test]
    fn a_role_keeps_its_label_override() {
        let spec =
            MenuSpec::new().with_item(MenuItemSpec::role(MenuRole::About).with_label("About Fake"));
        let plan = MenuPlan::from_spec(Some(&spec));
        assert_eq!(
            plan.items(),
            [PlannedItem::Role {
                role: PlannedRole::About,
                label: Some("About Fake".to_string()),
            }]
        );
    }

    #[test]
    fn only_app_item_ids_are_activatable_at_any_depth() {
        let edit = MenuSpec::new().with_item(item("edit.undo", "Undo"));
        let file = MenuSpec::new()
            .with_item(item("file.open", "Open…"))
            .with_item(MenuItemSpec::role(MenuRole::Quit))
            .with_item(MenuItemSpec::submenu("Edit", edit));
        let plan = MenuPlan::from_spec(Some(
            &MenuSpec::new().with_item(MenuItemSpec::submenu("File", file)),
        ));

        assert!(activates(&plan, "file.open"));
        // Nested two levels down — the bridge must still accept it.
        assert!(activates(&plan, "edit.undo"));
        // muda assigns predefined items ids of their own; none of them is the
        // app's, so none is ever forwarded.
        assert!(!activates(&plan, "File"));
        assert!(!activates(&plan, "1000"));
        assert!(!activates(&plan, ""));
    }

    #[test]
    fn edit_items_plan_to_owned_items_whose_ids_activate() {
        let edit = MenuSpec::new()
            .with_item(MenuItemSpec::edit(MenuEditCommand::Cut))
            .with_item(MenuItemSpec::edit(MenuEditCommand::Copy).with_label("&Copy"))
            .with_item(MenuItemSpec::edit(MenuEditCommand::Paste))
            .with_item(MenuItemSpec::edit(MenuEditCommand::SelectAll))
            .with_item(item("frust.edit.copy", "Imposter"));
        let plan = MenuPlan::from_spec(Some(
            &MenuSpec::new().with_item(MenuItemSpec::submenu("Edit", edit)),
        ));

        let [PlannedItem::Submenu { items, .. }] = plan.items() else {
            panic!("expected one submenu, got {:?}", plan.items());
        };
        let planned = |command, label: &str| PlannedItem::Edit {
            command,
            label: label.to_string(),
        };
        assert_eq!(
            items,
            &[
                planned(MenuEditCommand::Cut, "Cut"),
                planned(MenuEditCommand::Copy, "&Copy"),
                planned(MenuEditCommand::Paste, "Paste"),
                planned(MenuEditCommand::SelectAll, "Select All"),
            ],
            "the app item on a reserved id was dropped"
        );
        for command in MenuEditCommand::ALL {
            assert!(activates(&plan, command.id()), "{command:?}");
        }
        assert_eq!(plan.activation_ids().len(), 4);
    }

    #[test]
    fn every_edit_chord_is_a_native_accelerator() {
        // `Mod` is Ctrl off macOS/iOS (this crate's target), so these are Ctrl plus a letter;
        // a macOS host running this crate's tests reads `Mod` as Command, which ACCEL refuses.
        for command in MenuEditCommand::ALL {
            let chord = command.chord();
            let expected = !cfg!(any(target_os = "macos", target_os = "ios"));
            assert_eq!(native_chord(&chord), expected, "{command:?}");
        }
    }

    // --- the activation queue ---

    #[test]
    fn a_known_activation_queues_and_wakes_the_shell() {
        // The whole point of the push bridge: an activation arriving while the
        // dirty-driven loop is idle asks for the frame that will deliver it.
        let bridge = MenuBridge::new();
        let waker = Arc::new(FakeWaker::default());
        bridge.set_known_ids(ids(&["file.open"]));
        bridge.set_waker(waker.clone());

        assert!(bridge.submit("file.open", MenuTrigger::Pointer));
        assert_eq!(waker.wakes(), 1);
        assert_eq!(drained(&bridge), vec!["file.open".to_string()]);
        // Taking empties the queue: a later frame must not re-report an
        // activation it already pushed.
        assert!(drained(&bridge).is_empty());
    }

    #[test]
    fn an_unknown_activation_is_dropped_without_a_wake() {
        // muda assigns its own ids to the predefined items this shell builds;
        // none of them may reach app code, nor cost a frame.
        let bridge = MenuBridge::new();
        let waker = Arc::new(FakeWaker::default());
        bridge.set_known_ids(ids(&["file.open"]));
        bridge.set_waker(waker.clone());

        assert!(!bridge.submit("1000", MenuTrigger::Pointer));
        assert_eq!(waker.wakes(), 0);
        assert!(drained(&bridge).is_empty());
    }

    #[test]
    fn activations_are_taken_in_order() {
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
        // The single-slot contract: each frame's take hands the core
        // exactly one activation, and the queue's remainder is carried by a
        // further redraw rather than by a batch the frame's one tracked read
        // would coalesce.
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
        // Every idle frame takes from the queue; none of them may request
        // another.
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
    fn the_process_global_bridge_is_one_instance() {
        assert!(std::ptr::eq(bridge(), bridge()));
    }

    #[test]
    fn the_plan_publishes_exactly_the_ids_the_bridge_filters_on() {
        // The two halves of the filter: the plan derives the id set once, and
        // the bridge is what actually applies it per activation.
        let plan = MenuPlan::from_spec(Some(
            &MenuSpec::new().with_item(MenuItemSpec::submenu(
                "File",
                MenuSpec::new()
                    .with_item(item("file.open", "Open…"))
                    .with_item(MenuItemSpec::role(MenuRole::Quit)),
            )),
        ));
        let bridge = MenuBridge::new();
        bridge.set_known_ids(plan.activation_ids().clone());

        assert!(bridge.submit("file.open", MenuTrigger::Pointer));
        assert!(!bridge.submit("1000", MenuTrigger::Pointer));
        assert_eq!(drained(&bridge), vec!["file.open".to_string()]);
    }

    // --- native accelerators and triggers ---

    fn native(spec: &str) -> bool {
        native_chord(&Chord::parse(spec).unwrap())
    }

    #[test]
    fn native_chord_requires_control_and_a_layout_stable_key() {
        for spec in [
            "Ctrl+O",
            "Ctrl+Shift+P",
            "Ctrl+1",
            "Ctrl+Shift+0",
            "Ctrl+Space",
            "Ctrl+Enter",
            "Ctrl+Left",
            "Ctrl+Delete",
            "Ctrl+Tab",
            "Ctrl+F4",
            "Ctrl+F10",
            "F1",
            "F5",
            "Shift+F5",
            "Alt+F5",
            "Shift+F10",
            "Alt+Shift+F4",
            "F24",
        ] {
            assert!(native(spec), "{spec} should be a native accelerator");
        }
        // No Ctrl: a bare key, Shift or Alt with a letter, digit or named key
        // stays on the key path (Alt+letter is a menu mnemonic).
        for spec in [
            "O",
            "Shift+O",
            "Alt+O",
            "1",
            "Enter",
            "Shift+Tab",
            "Alt+Left",
            "Space",
        ] {
            assert!(!native(spec), "{spec} should stay on the key path");
        }
    }

    #[test]
    fn native_chord_refuses_meta_altgr_symbols_and_system_function_keys() {
        for spec in [
            // ACCEL has no Win-key flag.
            "Super+O",
            "Ctrl+Super+O",
            "Super+F5",
            // Ctrl+Alt is AltGr on many layouts.
            "Ctrl+Alt+O",
            "Ctrl+Alt+F5",
            // Symbols resolve through US-layout virtual keys.
            "Ctrl+=",
            "Ctrl+-",
            "Ctrl+/",
            "Ctrl++",
            "Ctrl+,",
            "Ctrl+é",
            // The system's own function keys.
            "F10",
            "Alt+F4",
            // No shorthand at all.
            "Ctrl+Copy",
        ] {
            assert!(!native(spec), "{spec} should stay on the key path");
        }
    }

    #[test]
    fn the_plan_keeps_each_items_chord() {
        // Native or not, every chord stays on its item: the install decides
        // which become accelerators, the plan keeps them all.
        let file = MenuSpec::new()
            .with_item(item("file.save", "Save").with_shortcut("Ctrl+S"))
            .with_item(item("file.zoom", "Zoom In").with_shortcut("Ctrl+="))
            .with_item(item("file.help", "Help").with_shortcut("F1"))
            .with_item(item("file.plain", "Plain"));
        let plan = MenuPlan::from_spec(Some(
            &MenuSpec::new().with_item(MenuItemSpec::submenu("File", file)),
        ));

        let [PlannedItem::Submenu { items, .. }] = plan.items() else {
            panic!("expected one submenu, got {:?}", plan.items());
        };
        let chords: Vec<(&str, Option<&Chord>)> = items
            .iter()
            .map(|item| match item {
                PlannedItem::Item { id, shortcut, .. } => (id.as_str(), shortcut.as_ref()),
                other => panic!("expected an app item, got {other:?}"),
            })
            .collect();
        assert_eq!(
            chords,
            [
                ("file.save", Some(&Chord::parse("Ctrl+S").unwrap())),
                ("file.zoom", Some(&Chord::parse("Ctrl+=").unwrap())),
                ("file.help", Some(&Chord::parse("F1").unwrap())),
                ("file.plain", None),
            ]
        );
    }

    #[test]
    fn the_bridge_carries_each_activations_trigger_in_order() {
        let bridge = MenuBridge::new();
        bridge.set_known_ids(ids(&["a", "b"]));
        bridge.submit("a", MenuTrigger::Accelerator);
        bridge.submit("b", MenuTrigger::Pointer);
        bridge.submit("a", MenuTrigger::Pointer);
        // Dropped ids carry no trigger through.
        bridge.submit("1000", MenuTrigger::Accelerator);

        let taken: Vec<MenuActivation> = std::iter::from_fn(|| bridge.take_next()).collect();
        let activation = |id: &str, trigger| MenuActivation {
            id: id.to_string(),
            trigger,
        };
        assert_eq!(
            taken,
            [
                activation("a", MenuTrigger::Accelerator),
                activation("b", MenuTrigger::Pointer),
                activation("a", MenuTrigger::Pointer),
            ]
        );
    }

    #[test]
    fn the_trigger_follows_the_translating_flag() {
        // The only test that touches the process-global flag.
        assert_eq!(current_trigger(), MenuTrigger::Pointer);
        TRANSLATING.store(true, Ordering::Release);
        let during = current_trigger();
        TRANSLATING.store(false, Ordering::Release);
        assert_eq!(during, MenuTrigger::Accelerator);
        assert_eq!(current_trigger(), MenuTrigger::Pointer);
    }
}
