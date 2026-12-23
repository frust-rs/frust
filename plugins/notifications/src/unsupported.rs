//! Every target without a backend: nothing is shown and no event arrives.

use crate::{Notification, NotificationCategory, NotificationError, NotificationId, Schedule};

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

pub(crate) fn register_for_push() -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

pub(crate) fn unregister_for_push() -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

impl crate::Backend {
    pub(crate) fn set_categories(_: &[NotificationCategory]) -> Result<(), NotificationError> {
        Err(NotificationError::Unsupported)
    }
}
