# App Code Style

How user-facing snippets, templates and example apps are written.

Owning crates: `frust-widgets`, `frust-drive` templates

Read when: writing a template, README, rustdoc, website or playground snippet.

## App Code Style

Binds every user-facing snippet: templates, READMEs, rustdoc, the website and playground code
strings. The canonical example is `crates/frust-drive/templates/app/src/lib.rs.tmpl`.

- One `Component` per screen; `build` returns `impl View<Self::State>` and reads as one declarative
  tree (`scaffold(body).app_bar(..).fab(..)`, fluent `column().child(..)`).
- Tuples, `views(..)` and `either(..)` only where a builder cannot express the shape.
- Helpers that keep `build` shallow are associated fns in a separate inherent `impl X { .. }`,
  called `Self::name(..)` — never free view fns, never extra methods inside `impl Component`.
- Stateful pieces are child components via `component(..)`.
- Every name is imported; no inline `frust::icon(..)` or `frust_material::fab(..)` paths.
- No `+ use<>` unless required.
- The app root derives `Default` (`frust::app!` default-constructs it, so root config is a literal,
  not a field) and `frust::app!(Root, setup = { .. })` comes last.
- Start signal-driven work in an effect, never in `build` or paint: register it in a child
  component's `init` with `use_effect(|| query.get(), |state: &mut S, q| state.search(q))`.
- Event closures type their state (`|count: &mut u32| ..`); rustfmt 2024.
