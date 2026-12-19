# Web Build and Static Dev Server

The browser tier: `web_build`, its preflight and the loopback static server behind `frust run -d
web`.

Owning crates: `frust-drive`, `frust-cli`

Read when: changing `frust build web`, `frust run -d web`, the host page checks or the static
server.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-drive::web_build` | The browser tier's counterpart to `desktop_build`, requiring no app manifest: resolves and verifies the host page (the project's own `[web] host-dir` or the framework's `crates/frust-shell-web/platform/web`, located through `packages::locate`, whichever way the project depends on the framework) and guards the artifact directory against overlapping it, `src/`, or the resolved page *before* compiling; `cargo build --target wasm32-unknown-unknown` → `wasm-bindgen --target web` into `<out-dir>/pkg/` → an optional `wasm-opt` pass strictly after `wasm-bindgen` (release-default, `[web] wasm-opt` overrides either way) → stages `index.html`/`frust_web.js`. `preflight`'s target and `wasm-opt` checks delegate to the same probes the `doctor` validators of the same name run, so a flat `frust doctor` row and a preflight row can never describe one host differently — only the severity differs, since a preflight row answers "can the build that was just asked for run" rather than "is this host set up for the browser"; `bindgen_check` keeps the project-pin equality rule (a project's own `wasm-bindgen` pin, not the framework's `web_build::WASM_BINDGEN_PINNED`, is what a build is checked against once one is declared). `preflight` reports the same environment/manifest/host-page checks `frust doctor`'s Web heading renders |
| `frust-drive::web_build::serve` | The static dev server `frust run -d web` starts after a build: loopback-only (`127.0.0.1`), Host-header validated (`localhost`/`127.0.0.1`/`[::1]`), segment-by-segment path containment (refuses `..`, drive prefixes, `:`, post-checked), `application/wasm` + no-store + `X-Content-Type-Options: nosniff`, and a control-character-scrubbed request log — `std::net::TcpListener` plus a request parser, no HTTP crate, matching `frust-drive`'s zero-framework-dependency charter. The host page's own `?module=` override is validated separately, in `crates/frust-shell-web/platform/web/index.html` (same-origin, relative, under `./pkg/`, no `..`) |

## Data Flow

- `build web`/`run -d web`: `frust build web [--release]` drives `web_build::build` through the
  injected `ProcessRunner`. `frust run -d web [--no-open]` — `web` is a reserved device id matched
  case-insensitively before ordinary device discovery — runs that same build, serves the resulting
  directory (`web_build::serve`), best-effort opens it in the host's default browser through the
  same `ProcessRunner` seam (spawned, never waited on), then blocks until Ctrl-C; `--features` is
  refused outright, mirroring `build macos|windows|linux`'s `reject_unplumbed_features` above.
  `frust create --platforms web` renders `crates/frust-drive/templates/app/web.tmpl`, opt-in and
  absent from the default platform set. `frust doctor`'s Web heading now prints only
  `WebPreflight::project_rows()` — the project-dependent checks (manifest, host page, host-page
  module name, and the blocking artifact- directory-safety row), plus the `wasm-bindgen CLI` row
  when it survives that filter — since the wasm32-target and wasm-opt host-tool rows always appear
  once, in the validator list above, while the CLI row rejoins them only when the project's own pin
  disagrees with the installed CLI, or the CLI is absent on `PATH` while the project declares a pin
  of its own (the row's fix then names that pin, which the host-tool validator has no project in
  hand to know); the heading's rows stay purely informational and never affect `doctor`'s exit code.
- Declared `[assets]` are staged into `frust_assets/` beside `index.html` (`bundle::stage_assets`,
  after the host page), with one note for skipped dot-names. The page reads them with
  `frust::assets::load_async` only. See [assets.md](assets.md).
