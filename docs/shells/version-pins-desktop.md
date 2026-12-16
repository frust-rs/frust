# Version Pins: Desktop Native Bindings

The pins behind the macOS and Windows native bindings (`muda`, `windows-sys`, `dispatch2`/`block2`,
`objc2-app-kit`) and the shared `arboard` row.

Owning crates: `frust-shell-macos`, `frust-shell-windows`, `frust-shell-desktop`

Read when: bumping `muda`, `windows-sys`, `dispatch2`, `block2`, `objc2-app-kit` or `arboard`.

## Version Pins

The pins this unit owns, under [DEVELOPMENT.md](../DEVELOPMENT.md)'s Version-Pin Policy (pins are
LAW; re-run the row's tripwire after touching it, and never run a blind `cargo update`):

| Pin | Why | Tripwire |
|---|---|---|
| `muda 0.19` minor | `frust-shell-macos`'/`frust-shell-windows`'s native menu-bar bindings (`NSMenu`/`HMENU` built from `DesktopConfig::menu_spec`). Pins `objc2 0.6.1` + `objc2-app-kit 0.3.x`, unifying with this workspace's existing `objc2` family; muda's own `gtk`/`libxdo` deps live behind a Linux/BSD-only target table internally, so this pin resolves no GTK dependency on macOS/Windows — `frust-shell-linux` deliberately never depends on it | `cargo check --target aarch64-apple-darwin -p frust-shell-macos && cargo check --target x86_64-pc-windows-gnu -p frust-shell-windows`, plus `cargo tree -d` (watch for muda bumping its `objc2` lineage); on a bump, re-verify two Windows contracts this pin's internals carry (`frust-shell-windows/src/menu.rs`): submenu accelerators register into the root `HACCEL` only while the submenu is attached (attach-then-fill order), and the predefined quit stays unused (it calls `PostQuitMessage`, inert under winit) |
| `windows-sys 0.61` minor | `frust-shell-windows`'s Win32 bindings (`SetCurrentProcessExplicitAppUserModelID`, `TranslateAcceleratorW`/`HACCEL`/`MSG`). Resolved empirically, not guessed: muda 0.19.3's own `>=0.60, <=0.61` constraint picks `0.61.2`, the minor already dominant in this lockfile. No features declared at the workspace level — each consuming crate selects its own list (`frust-shell-windows/Cargo.toml`: `Win32_UI_Shell`, `Win32_UI_WindowsAndMessaging`) | `cargo check --target x86_64-pc-windows-gnu -p frust-shell-windows`; `cargo tree -d --target x86_64-pc-windows-msvc` — watch for a new `windows-sys` minor appearing on the Windows graph (this shell and `muda` use `0.61.2`; other crates bring older minors) |
| `dispatch2 0.3` + `block2 0.6` | `frust-shell-macos`'s memory-pressure source (`appkit_glue`), in its macOS target table with `default-features = false`; `dispatch2` features `std`, `block2`, `objc2`, `block2` feature `std`. Both join the existing objc2 lineage, moving no lockfile version | `cargo check --target aarch64-apple-darwin -p frust-shell-macos`, plus `cargo tree -d` |

`arboard =3.6.1` is the other pin this unit consumes without owning: `frust-shell-desktop`'s
clipboard route and `frust-clipboard`'s desktop backend resolve one shared row, kept with the plugin
that owns it ([pins-platform-and-os.md](../plugins/pins-platform-and-os.md)) rather than split in
two here. That row carries a tripwire for each of its three consumers (`frust-clipboard`,
`frust-shell-desktop`, `frust-tui`) and a bump must clear all of them — including this unit's,
since the shell and the plugin hold arboard differently (one long-lived instance on the shell's
clipboard worker thread against the plugin's per-call ones).

`objc2-app-kit 0.3` (the `NSApplication`/`NSResponder` slice `frust-shell-macos` names directly, for
the Dock-reopen observer, plus `NSWindow`/`NSButton`/`NSControl` for `title_buttons` and `NSEvent`,
`NSScreen`, `NSView` and `NSGraphics`) joins the objc2 pin family owned by the plugins unit
([pins-platform-and-os.md](../plugins/pins-platform-and-os.md)) rather than getting a row here.
`frust-shell-macos`'s own manifest declares it with a literal
version and a trimmed `default-features = false` feature list, not `{ workspace = true }`, because
Cargo forbids a member from overriding `default-features` on a workspace row that doesn't set it;
the two must be kept in step (same workaround as `plugins/clipboard`'s `objc2-ui-kit` row). Known
accepted residual: `objc2-app-kit` resolves to two versions (`0.2.2` via `accesskit_macos`/winit,
`0.3.2` via this pin/`arboard`) — pre-existing, not widened by this pin, do not force-align.
