# Crate Isolation, Trust Model and Bind Failures

Which crates may depend on which, the handshake-token trust model, the hot-patch capability gate and
what happens when the service cannot bind.

Owning crates: `frust-devtools-protocol`, `frust-devtools`, `frust-drive`

Read when: changing a dependency of a devtools crate, the handshake or token, `hot_patch_gate`,
`ServiceConfig::require_token`, or the `devtools` feature gating.

## Layer Dependencies

**The protocol leaf charter.** `frust-devtools-protocol` depends on `serde` (derive) and
`serde_json` only — no `tokio`, no framework crate, no other `frust-*` crate. It is the *one*
sanctioned crossing of the tooling-isolation charter (`docs/ARCHITECTURE.md`'s Cross-Unit Layer
Dependencies): pulling it into either side never drags the other side's dependency graph along.

**Framework-side isolation.** `frust-devtools` depends on the protocol leaf, `tokio` (workspace,
minimal features), and `log` — nothing else. It does not depend on `frust-core` or any shell; a
`DevtoolsBackend` implementation is how a shell hands it app state, so the service itself stays
fully decoupled from what it is inspecting. No tooling crate may depend on `frust-devtools`, and
`frust-devtools` may not depend on any tooling crate — the two sides meet only at the protocol leaf,
never directly.

**Tooling side.** `frust-drive` gains exactly one new dependency for this unit — the protocol leaf —
preserving its no-framework-crate, no-tokio charter (`docs/CLI_ARCHITECTURE.md`). The client is
`std::net::TcpStream` plus a background reader thread, mirroring `frust-drive`'s existing
process-output threading idioms rather than pulling in an async runtime.

**Trust model.** The service binds `127.0.0.1` only, never configurably wider. Loopback alone
is **not** the trust boundary on a device: any co-resident app can `connect("127.0.0.1", port)`,
though (e.g. on Android) it cannot read another app's logcat, the channel the token travels over.
The service mints a random per-process token (`frust-devtools::token` — the OS CSPRNG,
`/dev/urandom` on unix and `BCryptGenRandom` on Windows, with a documented non-cryptographic
fallback only when that fails), prints it on the discovery line, and requires it at `handshake`
before dispatching any other method — `ServiceConfig::require_token` defaults **on**; the off switch
exists only for in-process tests. On a shared Android device or simulator host any co-resident app
can reach the loopback port, so for loaded code the handshake token is the only barrier — on a
simulator or desktop host it keeps out other OS users and sandboxed apps, not same-user processes,
which can read the app's console anyway — which is why the lane is debug-only. Loading code is gated
harder than reading state: `Capability::HotPatch` survives only while `service::hot_patch_gate`
holds — the `hotpatch` feature, a backend that offers it, a debug build, and an OS-sourced token
with `require_token` on — and every host, Windows included, answers that same gate; a fallback token
keeps inspection working but strips `HotPatch`. On Windows the app writes each patch DLL (uploaded
as base64 `patch_chunk`s; the `patch_file` hand-off is unix-only) under
`%LOCALAPPDATA%\frust-hotpatch` with that per-user directory's inherited ACL, not unix's
`0700`/`0600` modes, and loads it by path — see [LIMITATIONS.md](../LIMITATIONS.md)
`hotpatch-windows-patch-file-acl`. Because the protocol's `input_*` methods also drive real UI, a
shell additionally gates starting the service on a debug/profile build via the `devtools` cargo
feature (never a `debug_assertions` runtime check alone) — a release build compiles the listener out
entirely, and the `FRUST_DEVTOOLS=0` env var is a runtime kill switch for the compiled-in case.
`PROTOCOL_VERSION` deliberately stays `1` — token auth is a transport-level addition to the v1 wire
contract, not a new protocol version. The authenticated `set_animation_time_scale` method
(`AnimationTimeScaleParams { scale }`, answered by `AckResult`; malformed params `INVALID_PARAMS`,
an out-of-range scale `InvalidRequest` naming the range, a backend without support `NOT_SUPPORTED`)
and its `animation_time_scale` capability, which the shell backend advertises with or without
`hotpatch`, are likewise additive: an older client decodes the capability as `Unknown`.
`DevtoolsClient::set_animation_time_scale` is the typed call; `frust-mcp` only maps the capability
name. A connection that set the scale resets it to 1.0 when it ends (disconnect, I/O error, service
shutdown or task abort) through a drop guard on the per-connection state, run on the backend thread;
with two setters the last disconnect wins. The whole service compiles out unless the opt-in
`devtools` feature is on. See [DEVELOPMENT.md](../DEVELOPMENT.md) for the feature/build-mode funnel
and [CODE_STANDARDS.md](../CODE_STANDARDS.md) for the frame-stats publish-ordering convention.

**When the service can't bind.** A bind failure is never load-bearing — the app runs unchanged — but
the shell logs `frust-devtools: service did not start: <reason>` (via the protocol crate's
`format_failure_line`), and the TUI parses that with `parse_failure_line` to replace its "waiting
for a discovery line…" screen with the concrete reason. The common device cause is a per-app network
toggle being off (MIUI/HyperOS): the app's uid is kernel-firewalled so even a loopback bind returns
`ECONNREFUSED`, with `INTERNET` still granted and no SELinux denial — see
[LIMITATIONS.md](../LIMITATIONS.md) `devtools-android-per-app-network-toggle`.
