# frust-share

Share text, an http/https URL or files through the platform share sheet.

## Add the dependency

```toml
[dependencies]
frust-share = "0.6"
```

## API

```rust
use frust_share::{Share, ShareAnchor, ShareOutcome};

Share::text("Hello", Some("Subject"))?;
Share::url("https://frust.dev", None)?;
// iOS iPad popover anchor (logical points); ignored elsewhere. `rect` is the
// tapped button's window rectangle, see "iOS" below.
Share::text_anchored("Hello", None, Some(&ShareAnchor { rect }))?;
// One or more files (absolute paths to existing regular files).
Share::files(&[path.as_path()], None)?;
Share::files_anchored(&[path.as_path()], None, Some(&ShareAnchor { rect }))?;
```

These calls are fire-and-forget: `Ok` means the platform call was enqueued, and
what the user then does is not reported (see
[Awaiting the result](#awaiting-the-result)). `ShareError` is
`#[non_exhaustive]` and never echoes the payload. `Share::url` accepts only
absolute http/https URLs.

## Per-platform behaviour

| Platform | Behaviour | Outcome |
|----------|-----------|---------|
| Android | `ACTION_SEND` chooser (`text/plain`, `EXTRA_TEXT`, `EXTRA_SUBJECT`) via JNI | `Presented` |
| iOS | `UIActivityViewController` from the key window's top view controller, on the main queue | `Presented` |
| macOS | text/URL: clipboard copy via `frust-clipboard`; files: `NSSharingServicePicker` | `CopiedToClipboard` / `Presented` |
| Linux / Windows | text/URL: clipboard copy via `frust-clipboard`; files: `ShareError::Unsupported` | `CopiedToClipboard` / - |
| Android (files) | `ACTION_SEND` / `ACTION_SEND_MULTIPLE` chooser over `content://` URIs from the plugin's `FileProvider`; copies staged on a background thread | `Presented` (enqueued) |
| Other | `ShareError::Platform("unsupported platform")` (text/URL), `Unsupported` (files) | - |

## Files

`Share::files(paths, subject)` takes 1 to 64 paths; each must be absolute and
name an existing regular file (checked and canonicalised before any platform
call). Failures are `EmptyPayload` (no paths), `TooManyFiles` (more than 64)
and `InvalidFile` (relative, missing, a directory, or not UTF-8); none echoes
a path. On iOS the activity sheet carries one file URL per path (iPad popover
rules below apply). On macOS an `NSSharingServicePicker` opens relative to the
key window's content view: with a `ShareAnchor` (top-left logical points) at
that rect, otherwise a zero-size rect at the view's centre; the `subject` is
ignored. Linux and Windows have no file share UI and return
`ShareError::Unsupported`.

On Android `Ok(Presented)` means the share is enqueued, and the call never blocks on file size: a
background thread copies each file (a snapshot taken then, never a link) into
`cacheDir/frust-share/<uuid>/` and then starts the chooser. A staging or launch failure is logged under
tag `FrustShare` and shows no chooser; a chooser Android refuses because the app went to the background
is silent. Copies are pruned by a later share after 24 hours. The plugin's Gradle module must be in
the app (re-run the TUI's Add Plugin for `share` on an existing project); see
`share-android-files-async-staging` in [LIMITATIONS.md](https://github.com/frust-rs/frust/blob/main/docs/LIMITATIONS.md).

File sharing is device-tested on a Pixel 5 (Android 14), a Xiaomi 12 (Android 17), an iPhone 13 mini
(iOS 27.2) and macOS.

## Awaiting the result

Two calls report how a share ended. Each returns a future resolving to
`Result<ShareResult, ShareError>`:

```rust
// One or more files; `subject` and `anchor` are optional.
Share::files_with_result(&[path.as_path()], subject, anchor)
// Text; `anchor` is optional. There is no subject.
Share::text_with_result("Hello", anchor)
```

The call itself presents the sheet (or copies the text), not the first poll, and
dropping the future does not dismiss the sheet. The future is `Send + 'static`
and borrows none of the arguments. Validation errors, such as `EmptyPayload` and
`InvalidFile`, arrive through the future too.

`ShareResult` is `#[non_exhaustive]`, so a `match` needs a wildcard arm:

| Variant | Meaning |
|---------|---------|
| `Completed { activity }` | The user chose a destination. `activity` is an opaque platform string, for display or logs, or `None` where the platform names nothing. |
| `Cancelled` | The sheet was closed with no choice. |
| `CopiedToClipboard` | There is no share sheet for text here; the text was copied. |
| `Unknown` | The share ended and the platform did not say how. |

Per platform:

- **iOS:** `Completed` with the activity type, or `Cancelled`. An error the
  activity sheet reports also gives `Cancelled`, and is logged by domain and
  code. With no view controller to present from the result is
  `Err(ShareError::NoPresenter)`; when UIKit releases the sheet's handler without
  calling it, as when it declines to present from a controller in a transition,
  it is `Unknown`.
- **Android:** `Completed` naming the chosen target (its flattened component
  name), or `copy` / `edit` for the sheet's own actions on Android 15 and later.
  A closed sheet is not reported as such: when the app has been back in front
  for half a second with no choice reported, the result is `Unknown`, so this
  backend never returns `Cancelled`. A failure to copy a file or to open the
  chooser is an `Err` here, unlike with `Share::files`. Both calls, the text one
  included, need the plugin's Gradle module in the app. A dismissed chooser is
  noticed only when the app resumes, which may not happen in split screen or
  desktop windowing: see `share-android-silent-end-needs-resume` in
  [LIMITATIONS.md](https://github.com/frust-rs/frust/blob/main/docs/LIMITATIONS.md).
- **macOS, files:** `Completed` with the chosen service's title, or `Cancelled`.
  It resolves at the moment of choice; whether the service then finishes sharing
  is not reported. With no visible window to show the picker the result is
  `Err(ShareError::NoPresenter)`. A picker that closes with its window, or that
  AppKit silently declines to show from a visible one, may never resolve: see
  `share-macos-result-before-transfer` in
  [LIMITATIONS.md](https://github.com/frust-rs/frust/blob/main/docs/LIMITATIONS.md).
- **macOS, Linux and Windows, text:** copied to the clipboard,
  `CopiedToClipboard`.
- **Linux and Windows, files:** `Err(ShareError::Unsupported)`.

### File lifetime

On every platform, keep the source files until the future resolves. A resolved
future does not promise that the receiver has finished reading them: on macOS
it resolves before the chosen service has read them, so keep them until the
service has finished.

### Tested

On a OnePlus 9 (Android 15, API 35) and a Pixel 4 (Android 13, API 33), playground debug build,
2026-12-24:

- A chosen target resolves `Completed` with its flattened component name.
- Back and a tap outside the chooser resolve `Unknown` after the app is back in front: 0.53 to
  0.55 s on the OnePlus 9, between 0.3 s and 1.0 s on the Pixel 4.
- The chooser's Copy action for text reports `copy` on API 35 and resolves `Unknown` on API 33.
- Rotating under an open chooser and then choosing resolves `Completed`, and two shares in a row
  each get their own result.
- A source file deleted after the future resolved left the receiver's copy intact on the Pixel 4;
  on the OnePlus 9 only the plugin's staged copy could be confirmed.

Neither phone offered the chooser's Edit action or Copy for a file, so those are not checked.

On an iPhone 13 mini (iOS 27.3) and on macOS 27.2.1, playground debug build, 2026-12-24:

- iOS: Copy resolves `Completed` with `com.apple.UIKit.activity.CopyToPasteboard`, Save to Files
  with `com.apple.DocumentManagerUICore.SaveToFiles`; a tap outside the sheet and a swipe down
  resolve `Cancelled`.
- iOS: choosing Mail and cancelling its composer returns to the sheet with the result still
  pending; it resolves only when the sheet itself closes.
- macOS: a chosen service resolves `Completed` with its title (`Copy`, `Notes`) at the moment of
  choice; Escape resolves `Cancelled`; text resolves `CopiedToClipboard`.

Not checked: dismissing the macOS picker by a click outside it, Mail and AirDrop on macOS, and a
physical iPad (an iPad simulator presented the anchored sheets as a popover).

### Example

A component that shares a file the app has already written, and shows how the
share ended. It uses `frust` (the `frust-ui` package) and `frust-share`:

```rust
use std::path::{Path, PathBuf};

use frust::{Component, Get, RwSignal, Set, View, button, column, spawn_local, text};
use frust_share::{Share, ShareError, ShareResult};

struct ShareReport {
    /// An absolute path. Keep the file there until the share resolves.
    path: PathBuf,
}

struct ShareReportState {
    status: RwSignal<String>,
}

impl Component for ShareReport {
    type State = ShareReportState;

    fn init(&self) -> ShareReportState {
        ShareReportState {
            status: RwSignal::new(String::new()),
        }
    }

    fn build(&self, state: &mut ShareReportState) -> impl View<ShareReportState> {
        let path = self.path.clone();
        column()
            .child(button(
                "Share report",
                move |state: &mut ShareReportState| {
                    Self::share(&path, state.status);
                },
            ))
            .child(text(state.status.get()))
    }
}

impl ShareReport {
    fn share(path: &Path, status: RwSignal<String>) {
        // Presents the sheet now; the future only reports how it ended.
        let share = Share::files_with_result(&[path], Some("Report"), None);
        status.set("Waiting".to_string());
        spawn_local(async move {
            status.set(Self::describe(share.await));
        });
    }

    fn describe(result: Result<ShareResult, ShareError>) -> String {
        match result {
            Ok(ShareResult::Completed { activity }) => format!("Shared: {activity:?}"),
            Ok(ShareResult::Cancelled) => "Cancelled".to_string(),
            Ok(other) => format!("Ended: {other:?}"),
            Err(error) => error.to_string(),
        }
    }
}
```

`spawn_local` runs on the UI thread only, which is where a button handler runs.

## iOS

The activity sheet is presented from the key window's top view controller
(its root controller, followed up the `presentedViewController` chain) on the
main queue. `Share::url` hands the sheet an `NSURL`, `Share::text` an
`NSString`; a `subject` is offered to targets that use one (Mail). Called on
the main thread before any window exists, a share returns
`ShareError::NoPresenter`.

Popover rule: on an iPad the sheet is a popover. With a `ShareAnchor` it
points at that rect (logical points are UIKit points, in the root view's
space), so pass the tapped button's frame via `Share::text_anchored`; without
one (and always for `Share::url`) it sits at the centre of the root view with
no arrow. iPhone ignores the anchor.

`bounds_probe` from `frust` gives that frame. Keep a `BoundsProbe` in the
component's state, wrap the button in it, and read it in the tap handler:

```rust
bounds_probe(&state.probe, button("Share", |state: &mut ShareState| {
    let anchor = state.probe.rect().map(|rect| ShareAnchor { rect });
    let _ = Share::text_anchored("Hello", None, anchor.as_ref());
}))
```

No `Info.plist` key or entitlement is needed.

## Device gate checklist

- [ ] Android (Pixel): chooser opens, text and subject arrive in the target app.
- [ ] iPhone SE: activity sheet presents.
- [ ] iPad: popover anchors to the button rect.
- [ ] Desktop: payload lands on the clipboard.

## Related

Manual-test surface: the playground's URL page
(`examples/playground/src/pages/url_launcher.rs`, More -> URL), including the
two awaited calls. Desktop copies through
[`frust-clipboard`](https://github.com/frust-rs/frust/blob/main/plugins/clipboard/README.md); for maps links see
[`frust-url-launcher`](https://github.com/frust-rs/frust/blob/main/plugins/url-launcher/README.md)'s *Maps* section.

## License

Licensed under either of Apache License 2.0 or MIT, at your option.
