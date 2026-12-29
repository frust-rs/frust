# Erasure and the Authoring Seam

Erase once at the API boundary, and author custom views and widgets only through `frust::authoring`.

Owning crates: `frust`, `frust-widgets`, design-system plugins

Read when: writing a helper that returns a view, a child-list parameter, an `any()` call, or an app
crate manifest.

## Language Idioms

- **Erase at the API boundary, not at call sites.** A helper returns `-> impl View<S>` (`+ use<..>`
  only when the opaque type must not be tied to a borrow — a navigator or `RenderRoot` closure, a
  stored result; edition 2024 captures correctly by default otherwise); a child list is a tuple of
  up to 12 views (nest beyond; `Vec<V>` when homogeneous or dynamic; `keyed()` lists stay `Vec`); an
  API that takes a child list is written `fn f<M>(.., c: impl ViewSeq<S, M>)` and erases once
  inside. `any()`/`AnyView` remain only for the documented irreducible cases: stored view tables
  (`Vec`/`Option<AnyView>`, `Box<dyn Fn(..) -> AnyView>`, page registries incl. nine-plus-arm
  dispatch), accumulators into a `Vec<AnyView>`, recursive helpers, trait extension points,
  runtime-varying child types and mixed lists, and the hot-patch seam's `build_erased`, and the
  `OverlaySlot` `&AnyView` seam. Branches: two arms `either(..)`, three to eight `EitherOfN` from a
  `match`. A hand-written view stores its child typed (`child: V`) and drives it via the generic
  `build_child`/`rebuild_child`/`teardown_child`. A kept site carries `// erasure: keep <why>`
  (`scripts/ci/erasure-check.sh`, rules T1-T7); a driver closure erases `Component::build`:
  `move |s| AnyView::new(root.build(s))`. No `#[allow(refining_impl_trait)]`.

## State & Reactivity Conventions

- **An app authors a custom `View`/`Widget` pair through `frust::authoring`, never a direct
  `frust-core`/`frust-scene`/`frust-text`/`accesskit`/`kurbo`/`peniko` dependency.**
  `frust::authoring` (plus its `text`/`scene` submodules) re-exports the trait lifecycle,
  child/event/callback plumbing, semantics, and geometry/paint types a custom widget needs, so an
  app crate's `Cargo.toml` depends on `frust` plus plugin crates only. For the long tail use the
  whole-crate valves `frust::kurbo`, `frust::peniko`, `frust::accesskit` — each is version-pinned in
  one place (`docs/DEVELOPMENT.md` § Version-Pin Policy). Enforced across `benchmarks/frust_bench`
  and six in-repo example apps (`huddle`, `shadertoy`, `glyph-catalog`, `playground`,
  `native-widgets-demo`, `showcase`) by `crates/frust/tests/authoring_seam_conformance.rs`; the
  plugin tier is exempt ([PLUGINS_CODE_STANDARDS.md](../PLUGINS_CODE_STANDARDS.md)).
