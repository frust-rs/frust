//! Notifications section: the manual check surface for `frust-notifications`.
//!
//! Every button's result, every event the plugin reports and the tap it held
//! for the page become one row of a newest-first log (capped at
//! [`LOG_CAP`]). **Show now** posts on the channel **Create channel** makes, so
//! on Android it fails with `UnknownChannel` until that was pressed;
//! **Schedule in 10 s** names no channel and uses the plugin's default one.
//!
//! # Actions, remote data and the headless handler
//!
//! **Register category** stores three buttons; **Show with actions** posts a
//! notification that names them, under one tag, so a second press replaces the
//! first. A foreground action and a push that arrives in the foreground become
//! log rows. A background action, and a push with no UI, go to [`on_background`]
//! instead, which the crate root registers with `background_handler!`. It runs
//! with no frust runtime, so it writes a file in the app's data directory
//! (`frust::paths::data_dir`, the `frust-paths` crate, which needs no runtime),
//! and the **Headless handler** panel reads that file. The switch is a second
//! file, so that a process started only for a delivery sees it.
//!
//! # Threading
//!
//! Every plugin call runs in [`spawn_blocking`]. On iOS that is what makes
//! `show`, `schedule` and `set_badge_count` return the system's error, and
//! `frust-permissions` refuses to read or request this permission on the UI
//! thread. The results, and the events from the plugin's delivery thread, go
//! into one channel; a scoped UI-thread future receives them and is the only
//! writer of the page's signals.
//!
//! The listener lives as long as the page. While it is gone the plugin holds the
//! latest tap, and the next mount takes it and logs it as `held tap`. That is
//! the tap that started the app or one made while another section was open, so
//! the row alone is no proof of a cold-start tap.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, Point, SemanticsCtx, Size, Widget, build_child, rebuild_child,
    route_event_single, teardown_child,
};
use frust::paths::data_dir;
use frust::{
    ButtonStyle, Component, EdgeInsets, Get, Padding, RwSignal, Set, SizedBox, Theme, Update, View,
    button, column, component, spawn_blocking, spawn_local_scoped, text, use_context, wrap,
};
use frust_material::switch;
use frust_notifications::{
    BackgroundEvent, Channel, Importance, ListenerHandle, Notification, NotificationAction,
    NotificationCategory, NotificationError, NotificationEvent, NotificationId, Schedule,
};
use frust_permissions::{Permission, PermissionError, PermissionStatus};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::PlaygroundState;

/// Most rows the log keeps; the oldest fall off the end.
const LOG_CAP: usize = 50;

/// The Android channel **Show now** posts on.
const CHANNEL_ID: &str = "playground";

/// Fixed ids, so each Cancel button knows its target and a repeated press
/// replaces the notification instead of stacking another.
const SHOWN_ID: NotificationId = NotificationId::new(1);
const SCHEDULED_ID: NotificationId = NotificationId::new(2);

const SCHEDULE_DELAY: Duration = Duration::from_secs(10);

/// The category **Register category** stores; the README's push payloads name it.
const CATEGORY_ID: &str = "message";
/// The tag of **Show with actions**, so a second press replaces the first.
const ACTIONS_TAG: &str = "playground/chat";
/// Its thread.
const ACTIONS_THREAD: &str = "playground/chats";

/// What the headless handler appends to, in the app's data directory. The
/// names say whose they are: on desktop that directory is shared.
const HEADLESS_LOG: &str = "playground-notifications-headless.log";
/// While this file exists the headless handler sleeps [`HEADLESS_SLEEP`].
const SLEEP_MARKER: &str = "playground-notifications-headless.sleep";
/// Past every platform's budget: Android about 9 s, iOS 20 s and 22 s.
const HEADLESS_SLEEP: Duration = Duration::from_secs(30);
/// Most lines of the handler's file the panel shows.
const HEADLESS_ROWS: usize = 20;

/// Example push payloads, as in the plugin's README.
const PAYLOAD_NOTES: [(&str, &str); 3] = [
    (
        "Alert push with a category (xcrun simctl push booted it.f0x.playground push.apns):",
        r#"{"aps":{"alert":{"title":"Ada","body":"Are we still on?"},"category":"message"},"message_id":"42"}"#,
    ),
    (
        "Data-only FCM message with the reserved display keys (needs the fcm feature):",
        r#"{"message":{"token":"DEVICE_TOKEN","data":{"frust.notifications.title":"Ada","frust.notifications.body":"Are we still on?","frust.notifications.category":"message","frust.notifications.tag":"chat/ada","message_id":"42"}}}"#,
    ),
    (
        "Silent push (needs UIBackgroundModes remote-notification and aps-environment, which \
         this app does not declare):",
        r#"{"aps":{"content-available":1},"sync":"inbox"}"#,
    ),
];

/// See the page-fn contract in [`crate::pages`].
pub fn page(_state: &PlaygroundState) -> impl View<PlaygroundState> {
    component(NotificationsPage)
}

/// The app's background handler, registered in the crate root. It may run in a
/// process with no UI: no runtime, no signals, only the app's own files.
pub(crate) fn on_background(event: BackgroundEvent) {
    match data_dir() {
        Some(dir) => record(&dir, &event, HEADLESS_SLEEP),
        None => log::warn!("playground: no data directory for the headless log"),
    }
}

/// Append `event` to the handler's file, then sleep for `sleep` if the switch is on.
fn record(dir: &Path, event: &BackgroundEvent, sleep: Duration) {
    append(dir, &describe_background(event));
    if dir.join(SLEEP_MARKER).exists() {
        append(dir, &format!("sleeping {} s", sleep.as_secs()));
        std::thread::sleep(sleep);
        // Written only if the system left the process running.
        append(dir, "woke after the sleep");
    }
}

/// The event's kind, and its action id or data keys; no values, which are the sender's.
fn describe_background(event: &BackgroundEvent) -> String {
    let keys = |data: &BTreeMap<String, String>| data.keys().cloned().collect::<Vec<_>>();
    match event {
        BackgroundEvent::ActionTapped {
            action_id, data, ..
        } => format!("action {action_id:?}, data keys {:?}", keys(data)),
        BackgroundEvent::RemoteReceived { data, .. } => {
            format!("remote, data keys {:?}", keys(data))
        }
        _ => "another kind of event".to_string(),
    }
}

/// `HH:MM:SS.mmm` in UTC.
fn clock(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    format!(
        "{:02}:{:02}:{:02}.{:03}Z",
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60,
        since.subsec_millis()
    )
}

fn append(dir: &Path, line: &str) {
    let line = format!("{} {line}\n", clock(SystemTime::now()));
    let written = std::fs::create_dir_all(dir).and_then(|()| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(HEADLESS_LOG))?
            .write_all(line.as_bytes())
    });
    if let Err(error) = written {
        log::warn!("playground: the headless log was not written: {error}");
    }
}

/// The handler's latest lines, newest first.
fn headless_rows(dir: Option<&Path>) -> Vec<String> {
    let Some(dir) = dir else {
        return vec!["no data directory".to_string()];
    };
    match std::fs::read_to_string(dir.join(HEADLESS_LOG)) {
        Ok(text) => text
            .lines()
            .rev()
            .take(HEADLESS_ROWS)
            .map(str::to_string)
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => vec![format!("error: {error}")],
    }
}

/// Turn the handler's sleep on or off, and say whether it is on now.
fn set_sleeps(dir: Option<&Path>, sleeps: bool) -> bool {
    let Some(dir) = dir else {
        return false;
    };
    let marker = dir.join(SLEEP_MARKER);
    let done = if sleeps {
        std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&marker, ""))
    } else {
        std::fs::remove_file(&marker)
    };
    if let Err(error) = done {
        log::warn!("playground: the sleep switch was not stored: {error}");
    }
    marker.exists()
}

/// What other threads send to the page.
enum Message {
    Row(String),
    Permission(String),
    Token(String),
}

/// Sends to the page from any thread; rows carry the time since it mounted.
#[derive(Clone)]
struct Outbox {
    tx: UnboundedSender<Message>,
    start: Instant,
}

impl Outbox {
    fn row(&self, line: &str) {
        let ms = self.start.elapsed().as_millis();
        // Fails only once the page is gone, with nobody left to read the row.
        let _ = self.tx.send(Message::Row(format!("[{ms:>7} ms] {line}")));
    }

    /// Run `call` off the UI thread and log its result.
    fn run(&self, label: &'static str, call: fn() -> Result<(), NotificationError>) {
        let outbox = self.clone();
        drop(spawn_blocking(move || {
            outbox.row(&format!("{label}: {}", outcome(call())));
        }));
    }

    /// Run `read` off the UI thread and show its answer as the permission line.
    fn permission(
        &self,
        label: &'static str,
        read: fn(Permission) -> Result<PermissionStatus, PermissionError>,
    ) {
        let outbox = self.clone();
        drop(spawn_blocking(move || {
            let line = match read(Permission::Notifications) {
                Ok(status) => format!("{status:?}"),
                Err(error) => format!("error: {error}"),
            };
            outbox.row(&format!("{label}: {line}"));
            let _ = outbox.tx.send(Message::Permission(line));
        }));
    }
}

fn outcome(result: Result<(), impl Display>) -> String {
    match result {
        Ok(()) => "ok".to_string(),
        Err(error) => format!("error: {error}"),
    }
}

fn describe_tap(what: &str, id: NotificationId, payload: Option<&str>) -> String {
    format!("{what}: id {}, payload {payload:?}", id.value())
}

fn describe_event(event: &NotificationEvent) -> String {
    match event {
        NotificationEvent::Tapped { id, payload, .. } => {
            describe_tap("event tapped", *id, payload.as_deref())
        }
        NotificationEvent::ActionTapped {
            id,
            action_id,
            payload,
            data,
        } => format!(
            "event action {action_id:?}: id {}, data {data:?}, payload {payload:?}",
            id.value()
        ),
        NotificationEvent::RemoteReceived { data, title, body } => {
            format!("event remote: title {title:?}, body {body:?}, data {data:?}")
        }
        // `Debug` prints a token's length, never the token.
        other => format!("event {other:?}"),
    }
}

/// The plugin's category for [`CATEGORY_ID`]: one button of each kind.
fn category() -> NotificationCategory {
    NotificationCategory::new(CATEGORY_ID)
        .action(NotificationAction::new("open", "Reply").foreground())
        .action(NotificationAction::new("read", "Mark read"))
        .action(
            NotificationAction::new("delete", "Delete")
                .destructive()
                .authentication_required(),
        )
}

/// The `number`th press of **Show with actions**. No id of its own, so only the
/// tag makes it replace the one before.
fn actions_note(number: u32) -> Notification {
    Notification::new(
        format!("Actions #{number}"),
        "Long-press or expand for buttons",
    )
    .category(CATEGORY_ID)
    .tag(ACTIONS_TAG)
    .thread(ACTIONS_THREAD)
    .payload("playground/actions")
}

struct NotificationsPage;

struct NotificationsPageState {
    log: RwSignal<Vec<String>>,
    permission: RwSignal<String>,
    token: RwSignal<Option<String>>,
    /// Set by **Copy token**'s press; [`CopyButton`] drains it in the same pass.
    copy: Rc<Cell<bool>>,
    /// Where the headless handler's files are.
    dir: Option<PathBuf>,
    headless: RwSignal<Vec<String>>,
    sleeps: RwSignal<bool>,
    outbox: Outbox,
    _listener: ListenerHandle,
}

impl Component for NotificationsPage {
    type State = NotificationsPageState;

    fn init(&self) -> NotificationsPageState {
        let (tx, rx) = unbounded_channel();
        let outbox = Outbox {
            tx,
            start: Instant::now(),
        };
        let log = RwSignal::new(Vec::new());
        let permission = RwSignal::new("reading...".to_string());
        let token = RwSignal::new(None);
        Self::receive(rx, log, permission, token);
        let dir = data_dir();
        let headless = RwSignal::new(headless_rows(dir.as_deref()));
        let sleeps = RwSignal::new(
            dir.as_deref()
                .is_some_and(|dir| dir.join(SLEEP_MARKER).exists()),
        );

        // Asked before the listener is set, which would receive the tap instead.
        match frust_notifications::take_launch_notification() {
            Some(tap) => {
                let what = match &tap.action_id {
                    Some(action) => format!("held action {action:?} (data {:?})", tap.data),
                    None => "held tap".to_string(),
                };
                outbox.row(&describe_tap(&what, tap.id, tap.payload.as_deref()));
            }
            None => outbox.row("held tap: none"),
        }
        let sink = outbox.clone();
        let listener = frust_notifications::set_listener(Box::new(move |event| {
            sink.row(&describe_event(&event));
            if let NotificationEvent::TokenRefreshed { token, .. } = event {
                // Fails only once the page is gone.
                let _ = sink.tx.send(Message::Token(token));
            }
        }));
        outbox.permission("permission status", frust_permissions::status);

        NotificationsPageState {
            log,
            permission,
            token,
            copy: Rc::default(),
            dir,
            headless,
            sleeps,
            outbox,
            _listener: listener,
        }
    }

    fn build(&self, state: &mut NotificationsPageState) -> impl View<NotificationsPageState> {
        let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
        let accent = theme.scheme().primary;
        let muted = theme.scheme().on_surface_variant;

        let mut rows = column();
        for row in state.log.get() {
            rows = rows.child(text(row).size(11.0));
        }

        Padding(
            EdgeInsets::all(16.0),
            column()
                .child(text("Notifications").size(13.0).color(accent))
                .child(
                    text(
                        "Request permission, then show or schedule and tap the notification. \
                         For a held tap: schedule, close the app, tap the notification, \
                         then come back to this page.",
                    )
                    .size(11.0)
                    .color(muted),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(
                    text(format!(
                        "Supported: {}",
                        frust_notifications::is_supported()
                    ))
                    .size(13.0),
                )
                .child(text(format!("Permission: {}", state.permission.get())).size(13.0))
                .child(SizedBox(None, Some(8.0)))
                .child(Self::permission_buttons())
                .child(SizedBox(None, Some(8.0)))
                .child(Self::notification_buttons())
                .child(SizedBox(None, Some(8.0)))
                .child(Self::badge_buttons())
                .child(SizedBox(None, Some(12.0)))
                .child(text("Actions").size(13.0).color(accent))
                .child(Self::action_buttons())
                .child(SizedBox(None, Some(12.0)))
                .child(text("Remote push").size(13.0).color(accent))
                .child(Self::push_panel(state))
                .child(SizedBox(None, Some(12.0)))
                .child(
                    text("Headless handler (newest first)")
                        .size(13.0)
                        .color(accent),
                )
                .child(Self::headless_panel(state))
                .child(SizedBox(None, Some(12.0)))
                .child(text("Example payloads").size(13.0).color(accent))
                .child(Self::payload_notes())
                .child(SizedBox(None, Some(12.0)))
                .child(text("Log (newest first)").size(13.0).color(accent))
                .child(Self::clear_button(state.log))
                .child(rows),
        )
    }
}

impl NotificationsPage {
    /// The UI-thread loop that moves messages into the signals. It ends with
    /// the page: cleaning up the component aborts a scoped future.
    fn receive(
        mut rx: UnboundedReceiver<Message>,
        log: RwSignal<Vec<String>>,
        permission: RwSignal<String>,
        token: RwSignal<Option<String>>,
    ) {
        spawn_local_scoped(async move {
            while let Some(message) = rx.recv().await {
                match message {
                    Message::Row(row) => log.update(|rows| {
                        rows.insert(0, row);
                        rows.truncate(LOG_CAP);
                    }),
                    Message::Permission(line) => permission.set(line),
                    Message::Token(value) => token.set(Some(value)),
                }
            }
        });
    }

    fn action(
        label: &'static str,
        call: fn() -> Result<(), NotificationError>,
    ) -> impl View<NotificationsPageState> {
        button(label, move |state: &mut NotificationsPageState| {
            state.outbox.run(label, call);
        })
        .small()
    }

    fn permission_buttons() -> impl View<NotificationsPageState> {
        wrap()
            .spacing(8.0)
            .run_spacing(8.0)
            .child(
                button(
                    "Request permission",
                    |state: &mut NotificationsPageState| {
                        state
                            .outbox
                            .permission("permission request", frust_permissions::request);
                    },
                )
                .small(),
            )
            .child(
                button("Refresh status", |state: &mut NotificationsPageState| {
                    state
                        .outbox
                        .permission("permission status", frust_permissions::status);
                })
                .style(ButtonStyle::Secondary)
                .small(),
            )
    }

    fn notification_buttons() -> impl View<NotificationsPageState> {
        wrap()
            .spacing(8.0)
            .run_spacing(8.0)
            .child(Self::action("Create channel", || {
                frust_notifications::create_channel(
                    Channel::new(CHANNEL_ID, "Playground").importance(Importance::High),
                )
            }))
            .child(Self::action("Show now", || {
                let note = Notification::new("Shown now", "Posted by the playground")
                    .channel(CHANNEL_ID)
                    .payload("playground/shown")
                    .id(SHOWN_ID);
                frust_notifications::show(note).map(drop)
            }))
            .child(Self::action("Schedule in 10 s", || {
                let note = Notification::new("Scheduled", "Scheduled by the playground")
                    .payload("playground/scheduled")
                    .id(SCHEDULED_ID);
                frust_notifications::schedule(note, Schedule::After(SCHEDULE_DELAY)).map(drop)
            }))
            .child(Self::action("Cancel shown", || {
                frust_notifications::cancel(SHOWN_ID)
            }))
            .child(Self::action("Cancel scheduled", || {
                frust_notifications::cancel(SCHEDULED_ID)
            }))
            .child(Self::action("Cancel all", frust_notifications::cancel_all))
    }

    fn badge_buttons() -> impl View<NotificationsPageState> {
        wrap()
            .spacing(8.0)
            .run_spacing(8.0)
            .child(Self::action("Set badge to 3", || {
                frust_notifications::set_badge_count(Some(3))
            }))
            .child(Self::action("Clear badge", || {
                frust_notifications::set_badge_count(None)
            }))
    }

    fn action_buttons() -> impl View<NotificationsPageState> {
        wrap()
            .spacing(8.0)
            .run_spacing(8.0)
            .child(Self::action("Register category", || {
                frust_notifications::set_categories(vec![category()])
            }))
            .child(Self::action("Show with actions", || {
                static PRESSES: AtomicU32 = AtomicU32::new(0);
                let number = PRESSES.fetch_add(1, Ordering::Relaxed) + 1;
                frust_notifications::show(actions_note(number)).map(drop)
            }))
    }

    fn push_panel(state: &NotificationsPageState) -> impl View<NotificationsPageState> + use<> {
        let token = state.token.get();
        let line = format!("Device token: {}", token.as_deref().unwrap_or("none yet"));
        let copy = token.map(|token| CopyButton {
            text: token,
            pressed: Rc::clone(&state.copy),
        });
        column()
            .child(Self::action(
                "Register for push",
                frust_notifications::register_for_push,
            ))
            .child(text(line).size(11.0))
            .children(copy)
    }

    fn headless_panel(state: &NotificationsPageState) -> impl View<NotificationsPageState> + use<> {
        let mut rows = column();
        let lines = state.headless.get();
        if lines.is_empty() {
            rows = rows.child(text("nothing recorded").size(11.0));
        }
        for line in lines {
            rows = rows.child(text(line).size(11.0));
        }
        column()
            .child(
                wrap()
                    .spacing(8.0)
                    .run_spacing(8.0)
                    .child(
                        button("Refresh", |state: &mut NotificationsPageState| {
                            state.headless.set(headless_rows(state.dir.as_deref()));
                        })
                        .small(),
                    )
                    .child(
                        button("Clear file", |state: &mut NotificationsPageState| {
                            if let Some(dir) = &state.dir {
                                // Absent already is as cleared as removed.
                                let _ = std::fs::remove_file(dir.join(HEADLESS_LOG));
                            }
                            state.headless.set(headless_rows(state.dir.as_deref()));
                        })
                        .style(ButtonStyle::Secondary)
                        .small(),
                    ),
            )
            .child(text("Sleep past the budget (30 s)").size(11.0))
            .child(switch(
                state.sleeps.get(),
                |state: &mut NotificationsPageState, sleeps: bool| {
                    state.sleeps.set(set_sleeps(state.dir.as_deref(), sleeps));
                },
            ))
            .child(rows)
    }

    fn payload_notes() -> impl View<NotificationsPageState> {
        let mut notes = column();
        for (title, payload) in PAYLOAD_NOTES {
            notes = notes
                .child(text(title).size(11.0))
                .child(text(payload).size(10.0));
        }
        notes
    }

    fn clear_button(log: RwSignal<Vec<String>>) -> impl View<NotificationsPageState> {
        button("Clear log", move |_state: &mut NotificationsPageState| {
            log.set(Vec::new());
        })
        .style(ButtonStyle::Secondary)
        .small()
    }
}

/// A button that puts `text` on the host clipboard. Only a widget can write the
/// clipboard, so this one wraps a button and writes on the pass that pressed it.
struct CopyButton {
    text: String,
    pressed: Rc<Cell<bool>>,
}

impl CopyButton {
    fn inner<State: 'static>(&self) -> impl View<State> + use<State> {
        let pressed = Rc::clone(&self.pressed);
        button("Copy token", move |_: &mut State| pressed.set(true)).small()
    }
}

/// The retained widget of a [`CopyButton`].
struct CopyWidget {
    text: String,
    pressed: Rc<Cell<bool>>,
    child: ChildPod,
}

impl<State: 'static> View<State> for CopyButton {
    type Element = CopyWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> CopyWidget {
        CopyWidget {
            text: self.text.clone(),
            pressed: Rc::clone(&self.pressed),
            child: build_child(&self.inner::<State>(), ctx),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut CopyWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.text.clone_from(&self.text);
        element.pressed = Rc::clone(&self.pressed);
        rebuild_child(
            &prev.inner::<State>(),
            &self.inner::<State>(),
            &mut element.child,
            ctx,
        )
    }

    fn teardown(&self, element: &mut CopyWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.inner::<State>(), &mut element.child, ctx);
    }
}

impl Widget for CopyWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        bc.constrain(size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let result = route_event_single(&mut self.child, ctx, event);
        if self.pressed.take() {
            ctx.write_clipboard(self.text.clone());
        }
        result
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_row_names_the_id_and_the_payload() {
        assert_eq!(
            describe_tap("held tap", SHOWN_ID, Some("a/b")),
            "held tap: id 1, payload Some(\"a/b\")"
        );
        assert_eq!(
            describe_tap("event tapped", SCHEDULED_ID, None),
            "event tapped: id 2, payload None"
        );
    }

    #[test]
    fn a_failed_call_shows_the_plugin_error() {
        assert_eq!(outcome(Ok::<(), NotificationError>(())), "ok");
        assert_eq!(
            outcome(Err(NotificationError::PermissionDenied)),
            "error: notifications: permission not granted"
        );
    }

    /// A directory of this test's own, removed when it is dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "playground-notifications-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn action_event() -> BackgroundEvent {
        BackgroundEvent::ActionTapped {
            id: SHOWN_ID,
            action_id: "read".to_string(),
            payload: None,
            data: [("message_id".to_string(), "secret".to_string())].into(),
        }
    }

    #[test]
    fn the_headless_log_names_the_action_and_the_keys_newest_first() {
        let scratch = Scratch::new("log");
        assert!(headless_rows(Some(&scratch.0)).is_empty());
        record(&scratch.0, &action_event(), Duration::ZERO);
        let push = BackgroundEvent::RemoteReceived {
            data: [("sync".to_string(), "secret".to_string())].into(),
            title: None,
            body: None,
        };
        record(&scratch.0, &push, Duration::ZERO);
        let rows = headless_rows(Some(&scratch.0));
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(
            rows[0].ends_with("remote, data keys [\"sync\"]"),
            "{rows:?}"
        );
        assert!(
            rows[1].ends_with("action \"read\", data keys [\"message_id\"]"),
            "{rows:?}"
        );
        assert!(!rows.concat().contains("secret"), "{rows:?}");
    }

    #[test]
    fn the_switch_makes_the_handler_sleep() {
        let scratch = Scratch::new("sleep");
        assert!(set_sleeps(Some(&scratch.0), true));
        record(&scratch.0, &action_event(), Duration::from_millis(1));
        let rows = headless_rows(Some(&scratch.0));
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows[0].ends_with("woke after the sleep"), "{rows:?}");
        assert!(!set_sleeps(Some(&scratch.0), false));
    }

    #[test]
    fn a_clock_is_the_utc_time_of_day() {
        let time = UNIX_EPOCH + Duration::from_millis(86_400_000 + 3_723_004);
        assert_eq!(clock(time), "01:02:03.004Z");
    }

    #[test]
    fn a_shown_notification_names_the_registered_category() {
        let category = category();
        let note = actions_note(2);
        assert_eq!(note.category.as_deref(), Some(category.id.as_str()));
        assert_eq!(note.id, None, "only the tag replaces it");
        assert_eq!(category.actions.len(), 3);
    }

    #[test]
    fn rows_are_timestamped_and_sent() {
        let (tx, mut rx) = unbounded_channel();
        let outbox = Outbox {
            tx,
            start: Instant::now(),
        };
        outbox.row("held tap: none");
        let Ok(Message::Row(row)) = rx.try_recv() else {
            panic!("no row was sent");
        };
        assert!(
            row.starts_with('[') && row.ends_with("ms] held tap: none"),
            "{row}"
        );
    }
}
