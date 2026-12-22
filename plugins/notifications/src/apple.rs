//! The iOS backend. Not written yet: the `UNUserNotificationCenter` arm (show,
//! schedule, cancel, badge, foreground presentation and the delegate) fills
//! this module. Until then every call returns
//! [`NotificationError::Unsupported`].
//!
//! It reports taps through [`crate::event::tap`].

use crate::{ForegroundPresentation, Notification, NotificationError, NotificationId, Schedule};

pub(crate) fn start() {}

pub(crate) fn is_supported() -> bool {
    false
}

pub(crate) fn show(_: NotificationId, _: &Notification) -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

pub(crate) fn schedule(
    _: NotificationId,
    _: &Notification,
    _: Schedule,
) -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

pub(crate) fn cancel(_: NotificationId) -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

pub(crate) fn cancel_all() -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

pub(crate) fn set_badge_count(_: Option<u32>) -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

pub(crate) fn set_foreground_presentation(
    _: ForegroundPresentation,
) -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}
