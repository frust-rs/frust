//! The window-control vocabulary an app-drawn title bar uses: [`WindowCommand`], [`ResizeEdge`],
//! the process-global queue [`push_window_command`] fills, and the [`WindowState`] context.
//! The desktop shell drains the queue after each input dispatch and once per frame; other shells
//! never drain it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The most commands the queue holds; a push beyond it drops the oldest.
const WINDOW_COMMAND_CAP: usize = 32;

/// The window edge or corner a resize drag grabs; mirrors winit's `ResizeDirection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResizeEdge {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

/// A request to the desktop shell about its window; not `#[non_exhaustive]` by design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    /// Start the OS move drag; push it from a primary pointer-down (macOS needs that event).
    BeginMove,
    /// Start the OS resize drag. A no-op on macOS, where AppKit keeps its own edge resizing.
    BeginResize(ResizeEdge),
    /// Maximize (`true`) or restore (`false`).
    SetMaximized(bool),
    /// Maximize a restored window, or restore a maximized one.
    ToggleMaximized,
    /// Minimize; there is no un-minimize, which Wayland cannot provide.
    Minimize,
    /// Enter (`true`) or leave (`false`) fullscreen.
    SetFullscreen(bool),
    /// Request a close, through the same path as the OS close button; no bypass variant exists.
    RequestClose,
}

/// The desktop window's live state, provided beside [`crate::WindowMetrics`] and re-provided on
/// change. Absent (`None`) on mobile and web.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct WindowState {
    pub maximized: bool,
    pub fullscreen: bool,
    pub focused: bool,
    pub minimized: bool,
}

impl WindowState {
    /// Construct a [`WindowState`]; needed outside this crate because of `#[non_exhaustive]`.
    pub fn new(maximized: bool, fullscreen: bool, focused: bool, minimized: bool) -> Self {
        Self {
            maximized,
            fullscreen,
            focused,
            minimized,
        }
    }
}

static QUEUE: Mutex<Vec<WindowCommand>> = Mutex::new(Vec::new());

/// Latched after the first overflow warning, so a flood logs one line.
static OVERFLOW_WARNED: AtomicBool = AtomicBool::new(false);

/// Queue a command for the next drain. Past the cap, the oldest non-`RequestClose` command is
/// dropped. The queue serves the one desktop window (no window id; multi-window is out of scope),
/// so push from UI-thread contexts. A push does not wake the event loop: it runs at the end of
/// the current input dispatch or the next frame, so a cross-thread push waits for either.
pub fn push_window_command(command: WindowCommand) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if queue.len() >= WINDOW_COMMAND_CAP {
        let victim = queue
            .iter()
            .position(|queued| *queued != WindowCommand::RequestClose)
            .unwrap_or(0);
        queue.remove(victim);
        if !OVERFLOW_WARNED.swap(true, Ordering::Relaxed) {
            log::warn!(
                "frust-core: more than {WINDOW_COMMAND_CAP} window commands are queued and \
                 dropping the oldest; no desktop shell is draining them"
            );
        }
    }
    queue.push(command);
}

/// Drain every pending command, oldest first, leaving the queue empty.
pub fn take_window_commands() -> Vec<WindowCommand> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What a runtime menu-item change sets: the item's enabled state or its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItemChange {
    /// Enable (`true`) or disable (`false`) the item.
    Enabled(bool),
    /// Show this text as the item's label.
    Label(String),
}

/// One queued change to the menu item `id`, set while the app runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItemUpdate {
    pub id: String,
    pub change: MenuItemChange,
}

impl MenuItemUpdate {
    /// Whether `other` sets the same property of the same item, so only the later one matters.
    fn supersedes(&self, other: &Self) -> bool {
        self.id == other.id
            && std::mem::discriminant(&self.change) == std::mem::discriminant(&other.change)
    }
}

/// The most distinct pending changes a menu-item queue holds; a push beyond it drops the oldest.
const MENU_ITEM_UPDATE_CAP: usize = 256;

/// Latched after the first menu-item queue overflow warning, so a flood logs one line per process.
static MENU_ITEM_OVERFLOW_WARNED: AtomicBool = AtomicBool::new(false);

/// A queue of [`MenuItemUpdate`]s in which a later change to the same property of the same item
/// replaces the earlier one, so a flood of writes to one item stays one entry.
struct MenuItemQueue(Mutex<Vec<MenuItemUpdate>>);

impl MenuItemQueue {
    const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    fn push(&self, update: MenuItemUpdate) {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        queue.retain(|queued| !update.supersedes(queued));
        if queue.len() >= MENU_ITEM_UPDATE_CAP {
            queue.remove(0);
            if !MENU_ITEM_OVERFLOW_WARNED.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "frust-core: more than {MENU_ITEM_UPDATE_CAP} menu item changes are queued \
                     and dropping the oldest; nothing is draining them"
                );
            }
        }
        queue.push(update);
    }

    fn take(&self) -> Vec<MenuItemUpdate> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// Changes the app queued, awaiting the desktop core.
static MENU_ITEM_UPDATES: MenuItemQueue = MenuItemQueue::new();

/// Changes the desktop core already applied to the root's table, awaiting the per-OS shell that
/// owns the native items.
static NATIVE_MENU_ITEM_UPDATES: MenuItemQueue = MenuItemQueue::new();

/// Queue a runtime change to menu item `update.id` for the desktop shell, which applies it before
/// the next input event is dispatched and right after the current frame's rebuild. Later changes to the same
/// property of the same item replace earlier ones. Push from UI-thread contexts; on mobile and
/// web nothing drains the queue, which stays bounded.
pub fn push_menu_item_update(update: MenuItemUpdate) {
    MENU_ITEM_UPDATES.push(update);
}

/// Drain every pending menu-item change, oldest first, leaving the queue empty. The desktop core
/// calls this; it applies each change to the root's table
/// ([`RenderRoot::apply_menu_item_update`](crate::RenderRoot::apply_menu_item_update)) and hands
/// the same changes on with [`forward_native_menu_item_updates`].
pub fn take_menu_item_updates() -> Vec<MenuItemUpdate> {
    MENU_ITEM_UPDATES.take()
}

/// Hand changes the root's table already took to the per-OS shell that owns the native items.
pub fn forward_native_menu_item_updates(updates: impl IntoIterator<Item = MenuItemUpdate>) {
    for update in updates {
        NATIVE_MENU_ITEM_UPDATES.push(update);
    }
}

/// Drain the changes forwarded for the native menu, oldest first. A per-OS shell calls this
/// once per frame and applies each to the native item with that id.
pub fn take_native_menu_item_updates() -> Vec<MenuItemUpdate> {
    NATIVE_MENU_ITEM_UPDATES.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The queue is process-global, so tests that touch it run one at a time.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn lock_and_drain() -> std::sync::MutexGuard<'static, ()> {
        let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        take_window_commands();
        guard
    }

    fn label(command: WindowCommand) -> &'static str {
        match command {
            WindowCommand::BeginMove => "move",
            WindowCommand::BeginResize(edge) => match edge {
                ResizeEdge::North => "n",
                ResizeEdge::NorthEast => "ne",
                ResizeEdge::East => "e",
                ResizeEdge::SouthEast => "se",
                ResizeEdge::South => "s",
                ResizeEdge::SouthWest => "sw",
                ResizeEdge::West => "w",
                ResizeEdge::NorthWest => "nw",
            },
            WindowCommand::SetMaximized(_) => "set-max",
            WindowCommand::ToggleMaximized => "toggle-max",
            WindowCommand::Minimize => "minimize",
            WindowCommand::SetFullscreen(_) => "fullscreen",
            WindowCommand::RequestClose => "close",
        }
    }

    #[test]
    fn pushed_commands_come_back_in_fifo_order_once() {
        let _guard = lock_and_drain();
        let pushed = [
            WindowCommand::BeginMove,
            WindowCommand::SetMaximized(true),
            WindowCommand::RequestClose,
        ];
        for command in pushed {
            push_window_command(command);
        }
        assert_eq!(take_window_commands(), pushed.to_vec());
        assert!(take_window_commands().is_empty());
    }

    #[test]
    fn overflow_keeps_the_newest_commands_and_warns_once() {
        let _guard = lock_and_drain();
        OVERFLOW_WARNED.store(false, Ordering::Relaxed);

        push_window_command(WindowCommand::SetMaximized(false));
        for _ in 0..WINDOW_COMMAND_CAP {
            push_window_command(WindowCommand::ToggleMaximized);
        }

        let drained = take_window_commands();
        assert_eq!(drained.len(), WINDOW_COMMAND_CAP);
        assert!(
            drained.iter().all(|c| *c == WindowCommand::ToggleMaximized),
            "the first-pushed command is the one dropped"
        );
        assert!(
            OVERFLOW_WARNED.load(Ordering::Relaxed),
            "the overflow warning latches once the cap is exceeded"
        );
    }

    #[test]
    fn a_request_close_pushed_first_survives_later_overflow() {
        let _guard = lock_and_drain();
        push_window_command(WindowCommand::RequestClose);
        for _ in 0..40 {
            push_window_command(WindowCommand::ToggleMaximized);
        }

        let drained = take_window_commands();
        assert_eq!(drained.len(), WINDOW_COMMAND_CAP);
        assert_eq!(
            drained.first(),
            Some(&WindowCommand::RequestClose),
            "the close is kept while the oldest non-close commands are evicted"
        );
        assert_eq!(
            drained
                .iter()
                .filter(|c| **c == WindowCommand::RequestClose)
                .count(),
            1
        );
    }

    #[test]
    fn window_state_round_trips_its_fields_and_defaults_to_all_false() {
        let state = WindowState::new(true, false, true, false);
        assert!(state.maximized);
        assert!(!state.fullscreen);
        assert!(state.focused);
        assert!(!state.minimized);
        assert_eq!(
            WindowState::default(),
            WindowState::new(false, false, false, false)
        );
    }

    #[test]
    fn every_command_and_edge_is_copy_and_matched_exhaustively() {
        let edges = [
            ResizeEdge::North,
            ResizeEdge::NorthEast,
            ResizeEdge::East,
            ResizeEdge::SouthEast,
            ResizeEdge::South,
            ResizeEdge::SouthWest,
            ResizeEdge::West,
            ResizeEdge::NorthWest,
        ];
        let mut labels = Vec::new();
        for edge in edges {
            let copied = edge;
            assert_eq!(copied, edge);
            labels.push(label(WindowCommand::BeginResize(edge)));
        }
        let commands = [
            WindowCommand::BeginMove,
            WindowCommand::SetMaximized(true),
            WindowCommand::ToggleMaximized,
            WindowCommand::Minimize,
            WindowCommand::SetFullscreen(false),
            WindowCommand::RequestClose,
        ];
        for command in commands {
            let copied = command;
            assert_eq!(copied, command);
            labels.push(label(command));
        }
        assert_eq!(labels.len(), edges.len() + commands.len());
    }

    fn enabled(id: &str, on: bool) -> MenuItemUpdate {
        MenuItemUpdate {
            id: id.to_string(),
            change: MenuItemChange::Enabled(on),
        }
    }

    fn labelled(id: &str, text: &str) -> MenuItemUpdate {
        MenuItemUpdate {
            id: id.to_string(),
            change: MenuItemChange::Label(text.to_string()),
        }
    }

    /// The menu-item queues are process-global too; they share the one lock.
    fn lock_and_drain_menu() -> std::sync::MutexGuard<'static, ()> {
        let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        take_menu_item_updates();
        take_native_menu_item_updates();
        guard
    }

    #[test]
    fn menu_item_updates_drain_in_order_once() {
        let _guard = lock_and_drain_menu();
        push_menu_item_update(enabled("a", false));
        push_menu_item_update(labelled("a", "A"));
        push_menu_item_update(enabled("b", true));
        assert_eq!(
            take_menu_item_updates(),
            vec![enabled("a", false), labelled("a", "A"), enabled("b", true)]
        );
        assert!(take_menu_item_updates().is_empty());
    }

    #[test]
    fn a_later_change_to_the_same_property_replaces_the_earlier_one() {
        let _guard = lock_and_drain_menu();
        push_menu_item_update(enabled("a", false));
        push_menu_item_update(labelled("a", "One"));
        push_menu_item_update(enabled("a", true));
        push_menu_item_update(labelled("a", "Two"));
        assert_eq!(
            take_menu_item_updates(),
            vec![enabled("a", true), labelled("a", "Two")]
        );
    }

    #[test]
    fn the_menu_item_queue_drops_the_oldest_past_its_cap() {
        let _guard = lock_and_drain_menu();
        for i in 0..MENU_ITEM_UPDATE_CAP + 5 {
            push_menu_item_update(enabled(&i.to_string(), false));
        }
        let drained = take_menu_item_updates();
        assert_eq!(drained.len(), MENU_ITEM_UPDATE_CAP);
        assert_eq!(drained[0], enabled("5", false));
    }

    #[test]
    fn forwarded_updates_reach_the_native_queue_and_not_the_app_queue() {
        let _guard = lock_and_drain_menu();
        forward_native_menu_item_updates(vec![enabled("a", false), labelled("a", "A")]);
        assert!(take_menu_item_updates().is_empty());
        assert_eq!(
            take_native_menu_item_updates(),
            vec![enabled("a", false), labelled("a", "A")]
        );
        assert!(take_native_menu_item_updates().is_empty());
    }

    #[test]
    fn applying_the_queue_reports_only_changes_a_row_took_and_forwards_those() {
        use crate::{AnyView, MenuCommand, RenderRoot};
        let _guard = lock_and_drain_menu();
        let mut root: RenderRoot<(), AnyView<()>> = RenderRoot::new();
        root.set_menu_commands(vec![MenuCommand {
            id: "a".into(),
            label: "A".to_string(),
            chord: None,
            enabled: true,
            native: false,
        }]);
        assert!(!root.apply_queued_menu_item_updates(), "empty queue");

        push_menu_item_update(enabled("nope", false));
        assert!(!root.apply_queued_menu_item_updates(), "only unknown ids");
        assert!(take_native_menu_item_updates().is_empty());

        push_menu_item_update(enabled("nope", false));
        push_menu_item_update(enabled("a", false));
        assert!(root.apply_queued_menu_item_updates());
        assert!(!root.menu_commands()[0].enabled);
        assert_eq!(take_native_menu_item_updates(), vec![enabled("a", false)]);
    }
}
