# URL Launcher, Auth Session and Native OAuth

External-browser launch, the platform auth user agent, and the pure-Rust RFC 8252 client helper.

Owning crates: `frust-url-launcher`, `frust-auth-session`, `frust-oauth-native`

Read when: changing a browser launch, an OAuth round trip, the desktop loopback backend or PKCE
handling.

## Overview

`url-launcher` opens an absolute `http`/`https` URL in the platform's default external browser,
fire-and-forget, over Android `ACTION_VIEW`, iOS `openURL:options:completionHandler:`, or a desktop
opener — the launch half of an RFC 8252 OAuth round trip, whose completion returns through
`frust::deep_links()`. Maps helpers: see the module table.

`plugins/oauth-native` (`frust-oauth-native`) is a pure-Rust RFC 8252 native-client helper (PKCE
S256, `state`, the authorization URL, callback and token-response parsing) with no HTTP client, no
async, and no `frust-*` dependency at all. It pairs with `auth-session`'s browser-tab and loopback
transport.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/url-launcher` | Fire-and-forget launch of an absolute http/https URL in the platform's default external browser over Android `ACTION_VIEW` (application-`Context` + `NEW_TASK`), iOS `openURL:options:completionHandler:` (async main-queue bounce), or desktop `xdg-open` / `open` / `ShellExecuteW`; the launch half of an RFC 8252 OAuth round trip — completion returns through `frust::deep_links()`; `Maps` builds Apple/Google Maps https URLs and `open_maps_native` opens an allowlisted `geo:`/`maps:`/`comgooglemaps:`/`google.navigation:` URL |
| `plugins/auth-session` | OAuth authorization round trip in the platform auth user agent — `ASWebAuthenticationSession` (iOS/macOS; the callback URL returns in-process) or, on Android (a Gradle module whose Kotlin host launches from the resumed Activity), Auth Tab where the picked browser offers it (the redirect is an activity result) and Chrome Custom Tabs otherwise (the callback Intent is read on resume) — the request's `AuthCallback` is a custom scheme or a claimed `https` host and path; resolving an awaitable `Callback(url)`/`Cancelled` (`start_with_cancel` adds a `Send + Sync` cancel handle) with a one-session (Busy) guard and an ephemeral mode; plus a desktop RFC 8252 loopback-redirect backend (`LoopbackSession`, Linux/Windows/macOS) sharing the same Busy slot through `frust-url-launcher`'s system-browser launch — the custom-scheme `AuthSession::start` itself still reports `NoHandler` on Linux/Windows |
| `plugins/oauth-native` | Pure-Rust RFC 8252 native-client helper: PKCE (S256), `state`, the authorization URL, and callback/token-response parsing (incl. RFC 9207 `iss`); no OS integration, no HTTP client, no `frust-*` dependency — pairs with `auth-session`'s or `url-launcher`'s transport |

## Layer Dependencies

`auth-session` is the tier's first plugin-to-plugin edge: its desktop `LoopbackSession` backend
depends on `frust-url-launcher` (target-gated to `linux`/`windows`/`macos`) to open the
authorization URL in the system browser rather than re-implementing that launch itself. The charter
above extends to cover it without bending: a plugin may depend on another `frust-*` crate only when
that crate is itself a platform plugin whose only `frust-*` dependency is `frust-plugin` (never a
framework crate), only target-gated to the targets where the capability is actually reused, and never forming
a cycle — `url-launcher` depends on nothing but `frust-plugin` and FFI crates, so the leaf property
above still holds two levels deep.

## Key Types

| Type | Purpose |
|------|---------|
| `UrlLauncher` / `UrlLauncherError` | External-browser launch entry point and its error enum (`InvalidUrl`, `PlatformNotInitialized`, `NoHandler`, `Platform`) |
| `AuthSession` / `AuthSessionRequest` / `AuthSessionOutcome` / `AuthSessionError` | Auth-user-agent entry point, its request (https URL, an `AuthCallback` of a custom scheme or a claimed `https` host and path, ephemeral), the two outcomes, and the error enum (`InvalidUrl`, `Busy`, `PlatformNotInitialized`, `NoHandler`, `TimedOut`, `Platform`, `HttpsCallbackUnsupported`) |
