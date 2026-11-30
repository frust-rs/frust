# File-Dialogs and Share Gates

Manual gates for the native file dialogs, folder grants and the share sheet.

Owning crates: `frust-file-dialogs`, `frust-share`

Read when: verifying a dialog, a folder grant, an export or a share sheet on a platform.

## File-dialogs manual test (desktop + Android + iOS)

A gate for `frust-file-dialogs` (`plugins/file-dialogs`), against `examples/playground`: the Desktop
section (`src/pages/desktop_services.rs`: Open file, Open files, Save as…, Export file, Pick folder,
Cancel) and the Photos page's Folders panel (`src/pages/photos.rs`: Pick, Scan, Recursive, Release,
Cancel). Every call runs in `spawn_blocking`; panels report file names only.

- **Compile tripwires:** `cargo check -p frust-file-dialogs` and, per
  [DEVELOPMENT.md](../DEVELOPMENT.md)'s cross-target Prerequisites, the `aarch64-linux-android` and
  `aarch64-apple-ios-sim` targets; the web target compiles no backend and answers `Unsupported`.

## Share manual test (desktop + Android + iOS)

A device gate for `frust-share` (`plugins/share`), against `examples/playground`'s URL page (More ->
URL; see `plugins/share/README.md`): fire share text, share URL, and share anchored. File legs run
from the Photos page's Picker panel (*Share picked*, see the Photo-library manual test below).

- **Android:** the system chooser opens with the payload.
- **iPhone:** the activity sheet opens with the payload.
- **iPad:** the sheet is a popover anchored to the anchored button's rect; the unanchored buttons
  centre it without an arrow.
- **Desktop:** the payload lands on the clipboard (`CopiedToClipboard`); no sheet appears.
- **Files, Android:** the chooser opens with the picked files and a receiver reads them; `Ok` means
  enqueued, so a failed staging or launch shows no chooser and logs under tag `FrustShare`.
- **Files, iPhone:** the activity sheet carries one file URL per path. **Files, macOS:** the sharing
  picker opens at the key window's content view. Linux and Windows answer `Unsupported`.
