# Error Handling and Naming

When to use `anyhow` or `thiserror`, and the crate, type, test-fake, JNI and `viewType` naming
rules.

Owning crates: workspace-wide; JNI and platform-view names bind `frust-shell-android` and the
platform plugins

Read when: adding a fallible API, naming a crate or type, or exporting a JNI symbol or platform-view
factory.

## Error Handling


- **`anyhow::Result` in binaries and integration-facing library code** (`frust-cli` commands,
  `frust-render`'s public API, `frust-shell-desktop`/`frust`'s `run`), with `.context()` /
  `.with_context()` at each fallible step so the chain names what was attempted.
- **`thiserror`-derived enums for errors callers match on**, i.e. where the error is part of a
  library's API contract rather than a leaf failure report:

  ```rust
  #[derive(thiserror::Error, Debug, PartialEq, Eq)]
  pub enum BuildInfoError {
      #[error("--debug, --profile, and --release are mutually exclusive")]
      ConflictingModes,
      #[error("invalid --define '{0}': expected KEY=VALUE with a non-empty key")]
      InvalidDefine(String),
  }
  ```

## Naming Conventions


| Element | Convention | Example |
|---|---|---|
| Crate names | `frust-<layer>` | `frust-scene`, `frust-shell-desktop` |
| Fallible constructor errors | `<Type>Error` enum, `thiserror`-derived | `BuildInfoError`, `NameError` |
| Test-only fakes | `Fake<Trait>` | `FakeProcessRunner`, `FakeEnv` |
| Widget pairs | `<Name>View` (declarative) / `<Name>Widget` (retained) | `TextView` / `TextWidget` |
| JNI exports | `Java_<fixed_package>_<FixedClass>_native<Name>` | `Java_dev_frust_FrustSurfaceView_nativeOnFrame` |
| Platform-view factory `viewType` | Android: any fully-qualified class under `dev.frust.*` (the embedding owns the root package); iOS: bare `@objc(<Name>)` runtime name | `dev.frust.camera.CameraPreviewFactory` / `@objc(MapFactory)` |

JNI export names are LAW: the package/class (`dev.frust.FrustSurfaceView`) is fixed across every
generated app, so the mangled symbol stays stable regardless of the app's own package. A
`platform_view` factory's `viewType` naming is LAW too (any class under `dev.frust.*` via the app
classloader on Android, the bare `@objc(<Name>)` name via `NSClassFromString` on iOS). Both hosts
check **prefix (Android) then interface/protocol assignability, before instantiation** —
constructing an untrusted class first runs its side effects unchecked.
