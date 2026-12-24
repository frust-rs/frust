//! Desktop (macOS/Linux/Windows) backend: no share sheet, so copy to the
//! clipboard through `frust-clipboard`.

use frust_clipboard::{Clipboard, ClipboardError};

#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;

use crate::oneshot::Sender;
use crate::{ShareAnchor, ShareError, ShareOutcome, ShareResult};

/// Copy `text` to the clipboard. The clipboard error is reduced to its kind
/// (never its message) so nothing payload-derived reaches `ShareError`.
pub(crate) fn share(text: &str) -> Result<ShareOutcome, ShareError> {
    Clipboard::set_text(text).map_err(|e| {
        let kind = match e {
            ClipboardError::PlatformNotInitialized => "clipboard not initialized",
            ClipboardError::NotAvailable(_) => "clipboard unavailable",
            _ => "clipboard error",
        };
        ShareError::Platform(kind.to_string())
    })?;
    Ok(ShareOutcome::CopiedToClipboard)
}

/// Copy `text` and resolve `sender` with how that went.
pub(crate) fn share_text_with_result(text: &str, _anchor: Option<&ShareAnchor>, sender: Sender) {
    sender.send(share(text).map(|_| ShareResult::CopiedToClipboard));
}

/// Resolve `sender` with what [`share_files`] reports.
#[cfg(not(target_os = "macos"))]
pub(crate) fn share_files_with_result(
    _paths: Vec<PathBuf>,
    _subject: Option<&str>,
    _anchor: Option<&ShareAnchor>,
    sender: Sender,
) {
    sender.send(share_files().map(|_| ShareResult::Unknown));
}

/// Linux and Windows have no file share sheet and no clipboard fallback for
/// files.
#[cfg(not(target_os = "macos"))]
pub(crate) fn share_files() -> Result<ShareOutcome, ShareError> {
    Err(ShareError::Unsupported)
}
