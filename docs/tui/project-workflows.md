# Project Workflows: Recents, Bootstrap, Scaffold and Add-Plugin

The recent-projects store and its ordering, the bootstrap wizard, the new-project flow and the
add-plugin dialog.

Owning crates: `frust-tui`, `frust-drive`

Read when: changing recent projects, `tui.toml` persistence, the bootstrap wizard, project
scaffolding or the add-plugin dialog.

## Data Flow

- Recent projects: `engine::persist::split_local_and_previous` classifies the persisted recent list
  plus freshly `detect()`-found roots into one ordered `AppState::projects` vec — every detected
  root, then any still-existing recent entry under the cwd the walk missed, then every other
  still-existing recent entry (most-recent first) — with `AppState::local_project_count` marking the
  boundary between the two. The sidebar and titlebar switcher render the split as two groups,
  PROJECTS then (only when non-empty) PREVIOUS PROJECTS; `AppState::insert_project` is the one seam
  every fresh open/scaffold goes through to keep the boundary invariant. Persisted at
  `$XDG_CONFIG_HOME` (else `<home>/.config`)`/frust/tui.toml`, where `<home>` is `$HOME`, else
  `$USERPROFILE`, else `$HOMEDRIVE`+`$HOMEPATH` — a plain Windows console session with no `$HOME`
  lands on `%USERPROFILE%\.config\frust\tui.toml`, the same file an OpenSSH session into the same
  machine already writes. Every persisted root is simplified through
  `frust_drive::host_path::simplify` at the load/save boundary, and project identity here (recents
  dedupe, this split, and `AppState::insert_project`'s placement) compares roots via
  `host_path::same_path`/`is_under` — case- and verbatim-insensitive on Windows, exact component
  comparison elsewhere — the same comparison the launch guard below uses.

- Bootstrap/doctor: `frust-drive`'s doctor report drives a wizard in engine state; auto-runnable
  fixes launch as supervised sessions and re-preflight on exit.

- Scaffold: the new-project flow renders a Registry-default project (`FrustDependency::Registry` at
  the crates.io release matching the binary) through `frust-drive::scaffold`, then runs
  `platform_wiring::sync` off the UI thread; a wiring failure leaves the project created and
  surfaces as a warning toast, since stderr is invisible under raw mode (`frust run`/`frust build`
  for Android/iOS retry it; see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)).

- Add-plugin: a guided dialog lists the built-in plugins plus those the project's dependencies
  declare in their own package manifest (found once discovery returns), and drives `frust-drive`'s
  plugin registry synchronously or via an ad-hoc session (see
  [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md) and
  [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)).
