# The Hot-Patch Seam in Core

How `Component::build` routes through the jump table under the `hotpatch` feature and what guards
the layout boundary.

Owning crates: `frust-core` (feature `hotpatch`), `frust-hotpatch`

Read when: changing `build_erased`, `SeamWitness`, or `set_patch_listener`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-core::component` | `Component`/`ComponentView`/`ComponentWidget` — a stateful-widget analog with retained state and its own reactive `Owner`. Under the opt-in `hotpatch` feature `ComponentWidget` is `repr(C)` and carries a `SeamWitness` first (see the `hotpatch` row) |
| `frust-core::hotpatch` (feature `hotpatch`) | The hot-patch seam. `build_erased::<C>` routes `Component::build` through the jump table and erases the view **inside** the hot function (L1: the return type crossing the patch boundary is the fixed `Result<AnyView<State>, LayoutMismatch>`; the call carries the `// erasure: keep hot-patch boundary type must be layout-fixed` tripwire marker). `init` never goes through it and never re-runs on a patch. A `SeamWitness` (size/align of `C::State` and `C`) is written by the image that creates the state and checked before any `C`-generic code touches it; on a difference the toucher calls `report_layout_mismatch` and backs off — `rebuild` is skipped, `teardown` does not proceed, and `Drop` disposes the owner but leaks the state box (`mem::forget`) because `ComponentWidget` stores it as `Option<Box<State>>`, keeping `frust-core` `unsafe`-free. This witness (L2) covers only components hosted in their own `Box<dyn Widget>` (including a typed child pod); inline hosts (`Either`/`EitherOfN`, an app `View` whose `Element` embeds a child element) are covered by the host's layout gate (L3) alone, and soundness rests on L1 plus L3, with L2 a backstop. `set_patch_listener(Arc<dyn Fn() + Send + Sync>)` registers a callback (appended, not replaced) that runs on the thread that applied the patch and must only signal; each shell supplies one, see [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md). `set_anchor` registers the app's `__frust_hotpatch_anchor` (defined by `frust::app!` in debug builds, registered through a `#[doc(hidden)]` facade fn that is a no-op without the feature) |
