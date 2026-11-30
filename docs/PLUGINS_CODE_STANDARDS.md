# Frust - PLUGINS Code Standards

Conventions specific to the two plugin tiers under `plugins/` (the PLUGINS, NATIVE_WIDGETS and AI
units — see [ARCHITECTURE.md](ARCHITECTURE.md)'s Doc Map). Everything shared with the rest of the
workspace — language idioms, error handling, naming, anti-patterns, testing, comment conventions —
lives in [CODE_STANDARDS.md](CODE_STANDARDS.md) and binds here too; this doc records only what is
additional or different for a plugin.

Conventions are split by subject into topic files under `docs/plugins/`, each keeping the section heading.

## Plugin Conventions

- [crate-boundaries.md](plugins/crate-boundaries.md) — backends, errors, JNI scope, dependency charter, GPU pass rule. Read when adding a crate, an edge or a backend.
- [native-hosts.md](plugins/native-hosts.md) — key namespaces, `dev.frust` packaging, manifest permissions, entitlements, native runtime libraries, staged content. Read when shipping Kotlin or Swift host code.
- [runtime-and-manifest-rules.md](plugins/runtime-and-manifest-rules.md) — idempotent mutation, `spawn_blocking` pairing, privacy-gated features, manifest trust. Read when adding a contribution kind or a blocking call.
- [native-widgets-and-catalog-conventions.md](plugins/native-widgets-and-catalog-conventions.md) — theme folding, platform asymmetry, listener closures, Material attribution header. Read when changing native-widgets or porting Material code.

## See Also

- [CODE_STANDARDS.md](CODE_STANDARDS.md) — the shared conventions every plugin also follows
- [PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md) / [NATIVE_WIDGETS_ARCHITECTURE.md](NATIVE_WIDGETS_ARCHITECTURE.md) — the units' design
- [PLUGINS_DEVELOPMENT.md](PLUGINS_DEVELOPMENT.md) — device gates and version pins
