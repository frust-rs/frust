# Frust - CORE Development

Version pins owned by the CORE unit (`frust-core`, `frust-scene`, `frust-reactive`, `frust-paths`,
and the `frust` facade). Shared prerequisites, build/run commands, the standard verify gate, and the
version-pin *policy* live in [DEVELOPMENT.md](DEVELOPMENT.md); the unit's design lives in
[CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md).

Detail lives in topic files under `docs/core/`; each opens with its purpose, owning crates and a
"Read when" line.

## Version Pins

- [version-pins.md](core/version-pins.md) — the CORE pin table and tripwires. Read when bumping a CORE dependency.

## Layout-Skip and Retained-Layer Knobs

- [layout-skip-knobs.md](core/layout-skip-knobs.md) — `FRUST_NO_LAYOUT_SKIP`, `FRUST_LAYOUT_AUDIT`, `FRUST_NO_RETAINED_LAYERS`. Read when chasing stale geometry.

## Async work in an app

- [async-work.md](core/async-work.md) — `use_task`, `spawn*`, lifecycle listeners. Read when loading data or running your own runtime.

## Start-up work before the first screen

- [startup-gate.md](core/startup-gate.md) — `StartGate`. Read when start-up work would block the first frame.

## See Also

- [DEVELOPMENT.md](DEVELOPMENT.md) — prerequisites, build/run/test gates, version-pin policy
- [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md) — the unit's design
