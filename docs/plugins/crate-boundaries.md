# Plugin Crate Boundaries and FFI Rules

Which crates a plugin may depend on, how backends are gated and how errors and FFI calls are
written.

Owning crates: every plugin crate

Read when: adding a plugin crate or a dependency edge, or writing a backend, an error enum or a JNI
call.

## Plugin Conventions

- **Backends are `#[cfg]`-gated modules** (`apple`/`android`/`file`) behind one platform-independent
  public API; FFI deps are target-gated in the crate's `Cargo.toml`, never unconditional.
- **Errors are `thiserror` enums callers match on** (`PrefsError`, `PlatformHandleError`), per
  [CODE_STANDARDS.md](../CODE_STANDARDS.md)'s Error Handling rule.
- **A JNI attach is scoped per call, never permanent** — threads don't auto-detach on exit, so
  `attach_permanently` leaks the attachment; use `frust-plugin::android::with_jni_env`'s scoped
  `AttachGuard`.
- **No panics/unwinds near an FFI boundary**, the same rule as shell exports
  ([CODE_STANDARDS.md](../CODE_STANDARDS.md)'s Language Idioms).
- **Platform plugins never depend on `frust-*` framework crates** (`frust-plugin` + `frust-paths` +
  FFI crates only, or `frust-reactive` when the plugin implements one of its backend seams:
  `background-task`); **facade plugins depend on `frust` alone** (sole exception:
  `frust-network-image` also depends on the `frust-paths` leaf for its cache directory, mirroring
  the platform-plugin allowance). A platform plugin MAY depend on another platform plugin instead,
  provided the edge is target-gated (or, where the capability is reused on every target, behind an
  optional cargo feature, as `frust-onnx`'s `catalog` on `frust-models` with that crate's
  `frust-api` off), the capability is literally reused rather than re-implemented, and it never
  forms a cycle — the forbidden thing is a dependency on a *framework* crate, and a sibling platform
  plugin has none. The first such edge: `frust-auth-session` → `frust-url-launcher`, target-gated to
  linux/windows/macos, for the desktop loopback flow's browser launch (see
  [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)'s Layer Dependencies). The three
  design-system plugins (`frust-glyph`/`frust-material`/`frust-cupertino`) are facade plugins that
  also name `kurbo`/`peniko` directly (mirroring `frust-widgets`' own manifest, since a catalog
  builds custom widgets over `frust::authoring` the same way `frust-widgets` builds its baseline
  set) — `frust-widgets` (`test-support` feature) and `frust-core` (test-only) are sanctioned
  dev-dependencies for the same `RenderRoot`/fixture route `frust-widgets` itself uses, never a
  production one (see [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)'s Design-System
  Plugins). A plugin needing both splits into a platform-core plus facade-glue crate — **or** ships
  as one crate with a default-on `frust-api` feature gating the optional
  `frust`/`frust-core`/`frust-theme` deps (`frust-native-widgets`'s shape), so `cargo check -p
  <crate> --no-default-features` still resolves to the platform-plugin charter line. Splitting would
  have left an almost-empty platform-core crate here; the charter line is what actually matters, and
  it is mechanically checkable either way (`cargo tree -p <crate> --no-default-features -e normal`).
  `frust-native-widgets` needs `frust-core`/`kurbo` directly alongside `frust` (not the facade
  alone) because its builders hand-implement `View<Outer>`/`Widget` in the plugin's own crate — the
  plugin tier's sanctioned, permanent exception to the app-tier facade-first rule
  ([CODE_STANDARDS.md](../CODE_STANDARDS.md)'s State & Reactivity Conventions); plugins sit beside
  the facade, never inside it ([ARCHITECTURE.md](../ARCHITECTURE.md)'s facade/plugin boundary), and
  are not expected to migrate onto `frust::authoring`.
- **A facade plugin that records its own GPU pass reaches `wgpu` only through `frust::gpu`'s
  re-export, behind an optional, non-default cargo feature** (e.g. `gpu-effects = ["frust/gpu"]`) —
  never a direct `wgpu` edge of its own. The default build stays on the facade-plugin charter line
  above (`frust` alone, plus `kurbo`/`peniko` where sanctioned), checkable with `cargo tree -p
  <crate> -e normal`.
