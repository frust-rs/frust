# FFI Boundary Idioms and Platform Constants

Panic containment across FFI, the mobile IME state-sync rule, UTF-16 indices, hand-rolled JSON, type
erasure through `&mut dyn Any` and naming platform-private values.

Owning crates: `frust-shell-common`, `frust-shell-android`, `frust-shell-ios`, `frust-shell-macos`,
`frust-shell-windows`, `frust-text`

Read when: writing an FFI export, a render-thread closure, an IME bridge, or a constant mirroring a
platform value.

## Language Idioms

- **No unwind across FFI.** Every platform export routes through `frust-shell-common`'s `guard`
  helper (`catch_unwind` + log, returning a benign default) rather than unwinding into
  JVM-/Swift-owned stack frames — a panic crossing the FFI boundary is undefined behavior, not a
  bug. `run_guarded_thread` is `guard`'s whole-thread-body counterpart: every render-thread `spawn`
  closure routes through it, so a caught panic exits cleanly and drains any orphaned `Ack` instead
  of poisoning shared state. `frust-shell-windows` depends on neither `frust-shell-common` nor
  `frust-shell-macos`, and `frust-shell-macos` uses `frust-shell-common` only for the platform-view
  `ViewCommand` type, so their native-callback boundaries do not route through `guard`; each
  applies the same contract locally — `appkit_glue`'s AppKit notification callback
  hand-rolls its own `catch_unwind` around the observer body, as do macOS's muda menu handlers. The
  one exception is `frust-shell-windows`' muda handler, panic-free by construction: an infallible
  mutex-guarded queue push plus a redraw request. Texture release callbacks
  (`TextureFrame`/`SourceFrame`, run from `Drop`) must not panic: the `catch_unwind` in
  `run_release` is a last line of defence in unwinding builds only.
- **State-sync, not op-forwarding, across a mobile IME bridge.** Android/iOS platform text input
  doesn't send individual keystrokes across the FFI boundary — the platform owns composition
  (Gboard, CJK marked text) against a local mirror, then hands the framework a whole reconciled
  `EditingState` and reads one back — never add a per-keystroke op-forwarding path. A hardware
  keyboard's non-text keys cross as key events, routed only by `frust_shell_common::hardware_key`,
  which keeps every press the platform text system owns off that path while an editable is focused.
- **UTF-16 at the FFI seam, bytes inside.** `EditingState`'s `selection_*`/`composing_*` indices are
  UTF-16 code-unit indexed wherever they cross a shell boundary; convert to/from byte offsets only
  inside `frust-text`'s `TextEditor`.
- **Hand-roll JSON at the mobile FFI boundary — no `serde` in shell crates.** `frust-shell-android`/
  `frust-shell-ios` serialize `ImeState` with a small hand-written escaper/builder for a handful of
  fixed fields.
- **Type-erase to avoid a downstream crate dependency**, not to avoid writing a type. When a lower
  layer threads a resource owned by a higher layer, pass it as `&mut dyn Any` and recover it at the
  one call site that knows the concrete type via a documented, panic-on-mismatch
  `downcast_mut::<T>()`.

- **A platform value with no published spec is a named constant with a source comment, not a bare
  literal.** Where a platform's exact behavior is private (an iOS gesture's edge zone, commit
  threshold, or fling velocity; an animation's duration/curve), name the constant; its doc comment
  states whether it's a published value or **community-approximate** (a reverse-engineered estimate)
  plus what it's approximating:

  ```rust
  /// Left-edge activation zone width for the interactive pop-swipe (logical px).
  ///
  /// **Community-approximate**: UIKit's edge zone isn't published; ~20dp is
  /// where community reimplementations converge.
  const EDGE_SWIPE_ZONE_DP: f64 = 20.0;
  ```
This keeps the tunable visible in one place and tells a future reader whether "fixing" it means
matching a spec or adjusting a guess.
