# Native-Widgets and Catalog Conventions

Theme folding, platform asymmetry and listener conventions for native-widgets, and the attribution
header for ported Material modules.

Owning crates: `frust-native-widgets`, `frust-material`

Read when: changing native-widgets theme folding or event wiring, or porting a Material module.

## Plugin Conventions

- **A plugin's theme-token folding pins a representative subset, never chases full design-token
  fidelity.** `frust-native-widgets`' theme ladder resolves a fixed, documented mapping of `Theme`
  roles into each control's props — no elevation, motion, glass, or per-state
  (hover/pressed/disabled) variants, which the platform's own drawables already provide for free;
  widening the mapping is additive, never a breaking republish.
- **A platform capability gap is recorded per-platform, never "corrected" onto the platform that
  doesn't have it.** `frust-native-widgets`' theme-ladder L1 (brightness) is deliberately
  asymmetric: Android bakes it at control-construction time (`createConfigurationContext` yields a
  `Context` consumed once, so a live brightness toggle needs a rebuilt view), while iOS re-pins
  `overrideUserInterfaceStyle` on every `update` and re-themes live. Mirroring one platform's
  constraint onto the other is a real defect class — match each platform's own capability, not its
  sibling's.
- **A native listener callback is wrapped into a plain signal-writing closure, not routed through
  frust's event machinery.** `frust-native-widgets`' events-as-signals convention
  (`crate::api::signals`) decodes each control's raw platform callback (Android JNI, iOS
  target-action) into the closure shape a builder's `.on_press`/`.on_toggle`/`.on_change` takes;
  since that callback runs on the platform main thread — the same thread the rest of frust runs on —
  an app closure just writes an `RwSignal` (`move |v| sig.set(v)`) and wakes the next frame
  normally, with no `TrackedScope`/`EventCtx` involved.

- **`frust-material`'s ported/vendored modules carry a 2–4 line attribution header**: upstream file
  or package, version/revision, license, and any porting decisions, e.g. `// Ported from
  material_3_expressive v1.0.8 (MIT, © 2026 Paa Developments)`. Binding for every module under
  `plugins/material/src/` ported from Dart/upstream source (tokens, shapes, icons); a from-scratch
  module carries none. `plugins/material/NOTICE`'s own convention section and attribution entries
  are the canonical reference.
