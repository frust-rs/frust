//! Notifications section: the manual check surface for `frust-notifications`.
//!
//! Every button's result, every event the plugin reports and the tap it held
//! for the page become one row of a newest-first log (capped at
//! [`LOG_CAP`]). **Show now** posts on the channel **Create channel** makes, so
//! on Android it fails with `UnknownChannel` until that was pressed;
//! **Schedule in 10 s** names no channel and uses the plugin's default one.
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

use std::fmt::Display;
use std::time::{Duration, Instant};

use frust::{
    ButtonStyle, Component, EdgeInsets, Get, Padding, RwSignal, Set, SizedBox, Theme, Update, View,
    button, column, component, spawn_blocking, spawn_local_scoped, text, use_context, wrap,
};
use frust_notifications::{
    Channel, Importance, ListenerHandle, Notification, NotificationError, NotificationEvent,
    NotificationId, Schedule,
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

/// See the page-fn contract in [`crate::pages`].
pub fn page(_state: &PlaygroundState) -> impl View<PlaygroundState> {
    component(NotificationsPage)
}

/// What other threads send to the page.
enum Message {
    Row(String),
    Permission(String),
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
        // `Debug` prints a token's length, never the token.
        other => format!("event {other:?}"),
    }
}

struct NotificationsPage;

struct NotificationsPageState {
    log: RwSignal<Vec<String>>,
    permission: RwSignal<String>,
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
        Self::receive(rx, log, permission);

        // Asked before the listener is set, which would receive the tap instead.
        match frust_notifications::take_launch_notification() {
            Some(tap) => outbox.row(&describe_tap("held tap", tap.id, tap.payload.as_deref())),
            None => outbox.row("held tap: none"),
        }
        let sink = outbox.clone();
        let listener = frust_notifications::set_listener(Box::new(move |event| {
            sink.row(&describe_event(&event));
        }));
        outbox.permission("permission status", frust_permissions::status);

        NotificationsPageState {
            log,
            permission,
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
    ) {
        spawn_local_scoped(async move {
            while let Some(message) = rx.recv().await {
                match message {
                    Message::Row(row) => log.update(|rows| {
                        rows.insert(0, row);
                        rows.truncate(LOG_CAP);
                    }),
                    Message::Permission(line) => permission.set(line),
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

    fn clear_button(log: RwSignal<Vec<String>>) -> impl View<NotificationsPageState> {
        button("Clear log", move |_state: &mut NotificationsPageState| {
            log.set(Vec::new());
        })
        .style(ButtonStyle::Secondary)
        .small()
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
