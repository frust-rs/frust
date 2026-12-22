# Runtime Discipline and Manifest-Data Trust

Idempotent project mutation, blocking-call guards, privacy-gated features and the trust rules for
manifest-described plugins.

Owning crates: every plugin crate, `frust-drive` (`plugin::manifest`)

Read when: adding a blocking call, a privacy-sensitive API, a plugin contribution kind or reading
manifest data.

## Plugin Conventions

- **A generated-project mutation is idempotent, never a blind overwrite.** Adding an OS-side
  contribution (a Cargo dependency, a manifest permission, an Info.plist key, or a Gradle module
  include) checks first and no-ops if already present — the contract
  `frust-drive::plugin::add_plugin` implements (see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)'s
  plugin-add data flow).
- **A call that blocks pairs with `spawn_blocking`, and every blockable path is UI-thread-guarded.**
  A gated/platform-answer call (secure-storage's biometric prompt; camera's
  `request_permission`/`take_picture`) fails fast with a typed error (`CameraError::UiThread`) on
  the platform's UI thread instead of parking there. A call that answers without waiting (e.g. an
  already-decided permission status) is exempt and stays callable from anywhere. iOS notifications
  are not exempt: reading their state waits for the system, so `frust-permissions`' `status` and
  `request` both return `PermissionError::UiThread` for them on the main thread.
- **Privacy-sensitive APIs sit behind opt-in cargo features**
  (`frust-permissions`: `photos`/`camera`/`microphone`/`media-location`/`notifications`, none
  default), and the registry feature that enables one also adds what the app must declare for it
  (usage string, manifest permission, framework link), so an app never declares a capability it does
  not use (Apple's static analysis of the binary is reported to flag
  unexplained privacy-API references, ITMS-90683:
  <https://developer.apple.com/forums/thread/744965>, a forum report, not Apple documentation).

- **Manifest-described plugin data is untrusted input** (`[package.metadata.frust.plugin]`, read by
  `frust-drive`'s `plugin::manifest`; the checked-key list is in its `ManifestError` rustdoc):
  - a `path` is relative, free of `..`, and resolves (symlinks followed) to a directory inside its
    package; nothing outside the package is ever wired;
  - every value reaches a project file escaped for that file (XML for plist and entitlement text,
    Kotlin/Gradle string escaping for repository urls and groups), and names are matched against a
    narrow character set before they are used as an identifier or path component;
  - a Maven repository always names its groups (an empty list is refused), so a plugin cannot add an
    unfiltered repository;
  - an unknown key is an error, never ignored, so a typo cannot silently drop a requirement (this
    covers the `native-library` entries, whose prebuilt paths follow the same no-`..` rule; see
    [native-libraries.md](../cli/native-libraries.md));
  - a broken manifest skips that whole plugin with a warning and is never applied in part; one bad
    plugin does not fail discovery or the build of the others.
