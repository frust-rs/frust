# Storage Plugins: Preferences, Secure Storage and Database

The key-value store, the secure string store and the embedded SQL database.

Owning crates: `frust-shared-preferences`, `frust-secure-storage`, `frust-database`

Read when: touching a persistence plugin, its backends, its error enums or the database engine seam.

## Overview

`plugins/database` (`frust-database`) reaches no real OS capability at all: it is a synchronous
embedded SQL API over a swappable SQLite/Turso engine seam, and the tier's first such crate.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/shared-preferences` | Synchronous KV store routed to NSUserDefaults, Android SharedPreferences, or a JSON file backend; `SharedPreferences::in_memory()` is a public, infallible, process-local store that is never persisted (clones share the map) for tests |
| `plugins/secure-storage` | Synchronous, named-store secure string storage with an optional biometric gate, routed to Keychain, Android Keystore, or keyring-core; a debug-only, desktop-only `insecure_file` fallback stores plaintext JSON instead |
| `plugins/database` | Synchronous embedded SQL database (`Database`/`Value`/`Engine`/`Migration`) with `user_version` schema migrations and batched writes, over a swappable-engine seam — bundled SQLite via `rusqlite` (default) or an optional Turso engine (`engine-turso`); no OS integration |

## Layer Dependencies

`database` depends on neither `frust-plugin` nor any target-gated FFI crate — its own dependencies
are `frust-paths` (data directory), `log`, `thiserror`, and its two swappable SQLite engines,
`rusqlite` (default, C via `cc`) and the optional pure-Rust `turso` (with `tokio`); both reach
storage through plain file IO, so the crate needs no platform-handle substrate at all.

`secure-storage` reaches the `frust-paths` leaf (desktop-gated) for the fallback file.

`database` is the first plugin to need neither `frust-plugin` nor an FFI crate at all — a pure-Rust
plugin whose "platform" is the filesystem — which the charter accommodates rather than exempts: it
still depends on no `frust-*` crate but `frust-paths`.
On Android its `<data_dir>/databases/<name>.db` resolves under `Context.getFilesDir()` through
frust-paths' shell-installed slot, so `Database::open` needs no `frust-plugin` handle but must run
after `nativeInitPlatform`.

## Data Flow

- `database` dispatches `Database::execute`/`query`/`transaction` through a crate-private
  `EngineConn` seam to whichever engine is compiled in; both engines enforce the same interop
  discipline (WAL journal mode, no `mvcc`/cipher/hexkey pragma) so a file either engine writes stays
  readable by the other. Its `turso` backend is the tier's first to own a process-wide OS thread
  running a dedicated tokio runtime: seam calls send their future to that thread over a channel and
  park, rather than `block_on`-ing on the caller's own thread, so there is no panic-under-abort
  path. `DatabaseError::AsyncContext` is returned for the provable subset of wrong-context callers
  (inside a runtime's `block_on` body, not inside a spawned task); like every plugin's UI-thread
  discipline, `database`'s is docs-only (no typed guard) and `frust_reactive::spawn_blocking` is the
  sanctioned call path, never rejected by the guard. `Database::transaction` rolls back on every
  exit but a successful `COMMIT` — closure `Err`, a failing `COMMIT`, or a panicking closure, the
  last via a `Drop`-guard rollback; same-thread reentrancy is refused as a typed `Reentrant` error
  rather than deadlocking, while cross-thread contention still queues on the connection mutex.

## Key Types

| Type | Purpose |
|------|---------|
| `SharedPreferences` / `PrefsError` | The KV-store handle and its typed error enum |
| `SecureStorage` / `SecureStorageError` / `AuthPolicy` / `Accessibility` | The secure-store handle, its error enum, and the biometric-gate/accessibility policy types |
| `Database` / `Value` / `Engine` / `Migration` / `DatabaseError` | The embedded-SQL entry point (one serialized connection per handle, `Send + Sync`); the five-SQLite-storage-class param/result value; the compiled-engine selector (`Sqlite`/`Turso`, `#[non_exhaustive]`); the typed error enum (`Storage`, `Sql`, `AsyncContext`, `EngineUnavailable`, `Reentrant`, `Migration`, `FailedTransaction`, which a call returns, having run nothing, when an earlier recovery `ROLLBACK` failed and the call's own retried `ROLLBACK` fails too); `Migration` is an ordered schema step (`to_version` + `statements`) applied by `Database::migrate`, one transaction per step; `DatabaseError::Migration` flags an out-of-order list or a database newer than the last step |
