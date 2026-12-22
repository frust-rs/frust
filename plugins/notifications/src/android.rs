//! The Android backend. Not written yet: the `NotificationManager` arm (show,
//! schedule, cancel, channels and the tap intent) fills this module. Until then
//! every call returns [`NotificationError::Unsupported`].
//!
//! It reports taps through [`crate::event::tap`].

// Declared now so that filling this module needs no manifest change.
use frust_plugin as _;

use crate::{Channel, Notification, NotificationError, NotificationId, Schedule};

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

pub(crate) fn create_channel(_: &Channel) -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}
