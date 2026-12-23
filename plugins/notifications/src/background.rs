//! The headless handler: the app's function for what arrives with no UI.
//!
//! # The contract with the platform backends
//!
//! [`background_handler!`](crate::background_handler) emits one static in the
//! app crate:
//!
//! - **symbol** `FRUST_NOTIFICATIONS_BACKGROUND_HANDLER`, unmangled, so that a
//!   second one in a binary is a compile or link error;
//! - **type** [`HandlerSlot`]: `repr(transparent)` over
//!   `Option<fn(BackgroundEvent)>`, a Rust-ABI function pointer or null;
//! - **section** `__DATA,__frust_bg` on Apple targets, `frust_notif_bg` on Linux
//!   and Android.
//!
//! The section is how it is found: a binary without a handler has no symbol to
//! name, but [`linked_handler`] puts an empty slot there, so the section and its
//! bounds always exist. On other targets there is no handler to find.
//!
//! Backends call [`dispatch_background`] with the time the platform gives them.

use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Sender, SyncSender};
use std::time::Duration;

use crate::NotificationId;

/// The thread every background handler runs on.
const THREAD_NAME: &str = "frust-notifications-background";

/// What the [`background_handler!`](crate::background_handler) function
/// receives. Every field is untrusted input.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BackgroundEvent {
    /// The user tapped a background action.
    ActionTapped {
        /// The notification; [`NotificationId::REMOTE`] for a remote one.
        id: NotificationId,
        /// The [`NotificationAction::id`](crate::NotificationAction::id).
        action_id: String,
        /// As in [`NotificationEvent::Tapped`](crate::NotificationEvent::Tapped).
        payload: Option<String>,
        /// As in [`NotificationEvent::Tapped`](crate::NotificationEvent::Tapped).
        data: BTreeMap<String, String>,
    },
    /// A remote push arrived while the app was not in the foreground.
    RemoteReceived {
        /// As in [`NotificationEvent::Tapped`](crate::NotificationEvent::Tapped).
        data: BTreeMap<String, String>,
        /// The message's title, if it carries one.
        title: Option<String>,
        /// The message's body, if it carries one.
        body: Option<String>,
    },
}

/// Lengths only: any field may reach a log.
impl fmt::Debug for BackgroundEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ActionTapped {
                id,
                action_id,
                payload,
                data,
            } => f
                .debug_struct("ActionTapped")
                .field("id", id)
                .field("action_id_len", &action_id.len())
                .field("payload_len", &payload.as_ref().map(String::len))
                .field("data_len", &data.len())
                .finish(),
            Self::RemoteReceived { data, title, body } => f
                .debug_struct("RemoteReceived")
                .field("data_len", &data.len())
                .field("title_len", &title.as_ref().map(String::len))
                .field("body_len", &body.as_ref().map(String::len))
                .finish(),
        }
    }
}

/// How one [`dispatch_background`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BackgroundOutcome {
    /// The handler returned within the budget.
    Completed,
    /// It had not returned when the budget ran out. It is not stopped, and an
    /// event still waiting for its turn runs later, if the process lives.
    TimedOut,
    /// The app registered no handler.
    NoHandler,
    /// The handler panicked. A release build with `panic = "abort"` ends the
    /// process instead.
    Panicked,
}

/// The type of the static the macro emits; see the module docs.
#[repr(transparent)]
pub struct HandlerSlot(Option<fn(BackgroundEvent)>);

impl HandlerSlot {
    /// A slot holding the app's handler.
    pub const fn new(handler: fn(BackgroundEvent)) -> Self {
        Self(Some(handler))
    }
}

/// Whether `module_path` names a crate's root module.
pub const fn is_crate_root(module_path: &str) -> bool {
    let bytes = module_path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            return false;
        }
        i += 1;
    }
    true
}

/// Register the app's `fn(BackgroundEvent)` for what arrives with no UI:
/// background actions and remote pushes. Invoke it **once, in the app crate's
/// root module**. It registers at link time, so the handler exists before any
/// app code runs, also in a process the system started only to deliver.
///
/// ```
/// use frust_notifications::BackgroundEvent;
///
/// fn on_background(event: BackgroundEvent) {
///     if let BackgroundEvent::ActionTapped { action_id, .. } = event {
///         // Record it in the app's own storage, or send it to a server.
///         let _ = action_id;
///     }
/// }
///
/// frust_notifications::background_handler!(on_background);
/// # fn main() {}
/// ```
///
/// A second invocation in one binary does not build:
///
/// ```compile_fail
/// fn on_background(_: frust_notifications::BackgroundEvent) {}
/// frust_notifications::background_handler!(on_background);
/// frust_notifications::background_handler!(on_background);
/// # fn main() {}
/// ```
///
/// # What the handler may do
///
/// It runs on a plugin-owned thread, never the UI thread, one event at a time.
/// **No frust runtime, no signals, no UI**, and no promise that other frust
/// plugins work. `std`, networking and the app's own storage are fine. It must
/// return within the platform's budget: about 9 seconds on Android; on iOS at
/// most 20 seconds for an action and under 30 for a remote push. Delivery to an
/// app that is not running is best-effort.
#[macro_export]
macro_rules! background_handler {
    ($handler:path $(,)?) => {
        const _: () = ::core::assert!(
            $crate::__background::is_crate_root(::core::module_path!()),
            "background_handler! must be invoked in the root module of the app crate"
        );
        const _: () = {
            #[used]
            #[unsafe(no_mangle)]
            #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__frust_bg"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = "frust_notif_bg")
            )]
            static FRUST_NOTIFICATIONS_BACKGROUND_HANDLER: $crate::__background::HandlerSlot =
                $crate::__background::HandlerSlot::new($handler);
        };
    };
}

/// The handler the binary was linked with, if it has one.
#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
fn linked_handler() -> Option<fn(BackgroundEvent)> {
    /// An empty slot, so that the section exists in a binary without a handler.
    #[used]
    #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__frust_bg"))]
    #[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = "frust_notif_bg"))]
    static EMPTY: HandlerSlot = HandlerSlot(None);

    unsafe extern "C" {
        #[cfg_attr(
            target_vendor = "apple",
            link_name = "\x01section$start$__DATA$__frust_bg"
        )]
        #[cfg_attr(not(target_vendor = "apple"), link_name = "__start_frust_notif_bg")]
        static START: [u8; 0];
        #[cfg_attr(
            target_vendor = "apple",
            link_name = "\x01section$end$__DATA$__frust_bg"
        )]
        #[cfg_attr(not(target_vendor = "apple"), link_name = "__stop_frust_notif_bg")]
        static END: [u8; 0];
    }
    // A use, so that the linker takes the object holding the empty slot.
    std::hint::black_box(&EMPTY);
    // `black_box`: neither address may be reasoned about as a separate object's.
    let start = std::hint::black_box((&raw const START).expose_provenance());
    let end = std::hint::black_box((&raw const END).expose_provenance());
    let count = (end - start) / size_of::<HandlerSlot>();
    // SAFETY: `start..end` is the whole handler section, mapped and relocated for
    // the life of the process and never written after load. Only `EMPTY` and
    // `background_handler!` place anything there, always a `HandlerSlot`: one
    // pointer in size and alignment, so the entries are contiguous and `start` is
    // aligned.
    let slots = unsafe {
        std::slice::from_raw_parts(
            std::ptr::with_exposed_provenance::<HandlerSlot>(start),
            count,
        )
    };
    slots.iter().find_map(|slot| slot.0)
}

/// No section to read, so no handler.
#[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
fn linked_handler() -> Option<fn(BackgroundEvent)> {
    None
}

/// One event waiting for the handler thread.
struct Job {
    handler: fn(BackgroundEvent),
    event: BackgroundEvent,
    done: SyncSender<BackgroundOutcome>,
}

/// The queue of the handler thread, which runs one job at a time in order.
fn queue() -> Option<&'static Sender<Job>> {
    static QUEUE: OnceLock<Option<Sender<Job>>> = OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<Job>();
            let spawned = std::thread::Builder::new()
                .name(THREAD_NAME.to_owned())
                .spawn(move || {
                    for job in receiver {
                        let Job {
                            handler,
                            event,
                            done,
                        } = job;
                        let outcome = match catch_unwind(AssertUnwindSafe(|| handler(event))) {
                            Ok(()) => BackgroundOutcome::Completed,
                            Err(_) => {
                                log::warn!("frust-notifications: the background handler panicked");
                                BackgroundOutcome::Panicked
                            }
                        };
                        // Fails only when the caller has stopped waiting.
                        let _ = done.try_send(outcome);
                    }
                });
            match spawned {
                Ok(_) => Some(sender),
                Err(error) => {
                    log::error!(
                        "frust-notifications: could not spawn the background thread ({error})"
                    );
                    None
                }
            }
        })
        .as_ref()
}

/// Run the app's handler on `event` and wait at most `budget` for it, counting
/// the time it waits behind earlier events. Blocks the caller for that long, so
/// never call it on the UI thread.
///
/// An event whose handler thread could not be started is `TimedOut` too: either
/// way it was not handled in time.
pub fn dispatch_background(event: BackgroundEvent, budget: Duration) -> BackgroundOutcome {
    let Some(handler) = linked_handler() else {
        return BackgroundOutcome::NoHandler;
    };
    let (done, finished) = mpsc::sync_channel(1);
    let job = Job {
        handler,
        event,
        done,
    };
    if queue().is_none_or(|queue| queue.send(job).is_err()) {
        return BackgroundOutcome::TimedOut;
    }
    finished
        .recv_timeout(budget)
        .unwrap_or(BackgroundOutcome::TimedOut)
}

/// This test binary invokes no `background_handler!`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_macro_there_is_no_handler() {
        let event = BackgroundEvent::RemoteReceived {
            data: BTreeMap::new(),
            title: None,
            body: None,
        };
        assert_eq!(
            dispatch_background(event, Duration::from_secs(1)),
            BackgroundOutcome::NoHandler
        );
    }

    #[test]
    fn debug_never_prints_a_field() {
        let secret = || "s3cret-value".to_owned();
        let data = || [(secret(), secret())].into();
        for event in [
            BackgroundEvent::ActionTapped {
                id: NotificationId::new(1),
                action_id: secret(),
                payload: Some(secret()),
                data: data(),
            },
            BackgroundEvent::RemoteReceived {
                data: data(),
                title: Some(secret()),
                body: Some(secret()),
            },
        ] {
            assert!(!format!("{event:?}").contains("s3cret"));
        }
    }

    #[test]
    fn only_a_crate_root_path_is_accepted() {
        assert!(is_crate_root("my_app"));
        assert!(!is_crate_root(module_path!()));
    }
}
