# Limitations: Auth session

The auth-session plugin: Android Custom Tabs, loopback listener and https callbacks.

### `auth-session-android-callback-rides-intent-filter` — on the Android Custom Tabs fallback, nothing proves the OAuth callback scheme is bound to this app

**Observed**: on the Custom Tabs fallback (a browser without Auth Tab; an Auth Tab session is answered by its own activity result and is not affected), `FrustAuthSessionHost` observes the redirect through the same ordinary custom-scheme `<intent-filter>` (`action.VIEW` + `BROWSABLE` + `android:scheme`) every frust app registers for deep links (`examples/playground/android/app/src/main/AndroidManifest.xml`'s `frustplay` filter) — a plain custom scheme carries no Android App Links-style domain verification, so any other installed app that claims the same scheme string can intercept or forge the redirect before this host ever sees it. The slot is also exposed to injected intents from the same app (a compromised Activity can call `startActivity` with the callback scheme), and to tapped links in the browser or another app that claim the same scheme. The session generation does not narrow any of this: the host keeps only the latest launch's generation in its single `pending` slot and stamps whichever callback-scheme `Intent` it observes on the next Activity resume with that value — the generation never travels through the browser or the redirect URL, so a superseded tab's late redirect, or an injected `Intent`, is attributed to the live session by timing rather than evidence. The generation only lets the Rust side discard a result for a session that is no longer live (dropped future, already resolved).

**Applies to**: Android only, and only sessions that run on Custom Tabs; any app using this plugin whose callback scheme collides with another installed app's registered scheme, or that starts a new session while a previous tab is still open.

**Why accepted**: this is RFC 8252's own documented risk for a custom-scheme redirect (its §8.1 recommends reverse-domain-unique scheme naming, which narrows but does not eliminate the window), not a defect this plugin introduces — callers MUST use PKCE and verify the state parameter to defend against forged/injected callbacks (see `README.md` §3.4 *Security*). Where the browser offers Auth Tab the gap does not apply; a custom scheme on the fallback has no domain verification.

**Trigger for removal**: the Custom Tabs fallback is dropped, or redirects observed after a superseded launch are refused (the host would need to remember that a tab it no longer tracks is still open).

**Evidence**: `plugins/auth-session/platform/android/src/main/kotlin/dev/frust/authsession/FrustAuthSessionHost.kt`'s class doc (*Why the outcome is read from `activity.intent`*, *The double-delivery note*) and its `pending` slot; `plugins/auth-session/src/android.rs` (*The generation round trip*); `examples/playground/android/app/src/main/AndroidManifest.xml`'s `frustplay` intent filter.

### `auth-session-android-ephemeral-browser-dependent` — `ephemeral` on Android is advisory to the Custom Tabs provider

**Observed**: `FrustAuthSessionHost` calls `CustomTabsIntent.Builder#setEphemeralBrowsingEnabled(true)` (present in the pinned `androidx.browser:browser 1.10.0`), but the flag is a request the provider may ignore: on the test device (Xiaomi 12, LineageOS 23.2) the provider selected was Fennec F-Droid 129.0.0 and two consecutive ephemeral sessions both saw the `frustauth=1` cookie set by an earlier session. In a later check the allow-listed provider was Chrome 153, which honoured the flag (an ephemeral session did not see the normal jar's cookie; a later non-ephemeral session did) — the behaviour is per provider, not per platform. Dropping the awaited future releases the session Busy slot immediately.

**Applies to**: Android only; apps relying on `ephemeral: true` for cookie isolation must not assume it holds on every browser.

**Why accepted**: the provider is chosen from a curated allow-list of well-known providers (default browser first if it supports Custom Tabs, then the first provider from the list that is installed and answers `CustomTabsService`); there is no portable way to demand ephemeral support short of binding to the service and checking `CustomTabsClient.isEphemeralBrowsingSupported`, which is outside v1.

**Trigger for removal**: the host probes ephemeral support before launching (or prefers a provider that reports it) and the gate records `no cookie (set now)` on a second ephemeral visit.

**Evidence**: `plugins/auth-session/platform/android/src/main/kotlin/dev/frust/authsession/FrustAuthSessionHost.kt` (`launch`); the two-session cookie check on the test device described under Observed.

### `auth-session-android-resume-means-cancelled-v1` — on the Android Custom Tabs fallback, an Activity resume while a session is pending is reported as Cancelled

**Observed**: On the Custom Tabs fallback (an Auth Tab session is answered by its activity result; an unrelated resume does not cancel it), an unrelated Activity resuming while `AuthSession::start`'s future is still live (e.g. a permission dialog, app switch, or system event) triggers an `onActivityResumed` callback whose resumed `Intent` carries no callback-scheme data; the host clears its pending session and reports kind `1`, so the future resolves `Ok(AuthSessionOutcome::Cancelled)` — indistinguishable from the user dismissing the Custom Tab. The tab itself is not closed by this: it stays on screen until the user dismisses it, and a redirect it delivers afterwards finds no pending session and is dropped (the app's own deep-link stream still observes it — `plugins/auth-session/README.md` § 5). Error kind `4` (`Platform`, "no resumed Activity") is a different, launch-time path: `start`'s posted runnable found no resumed Activity to launch from, so no tab was ever opened.

**Applies to**: Android only, sessions on the Custom Tabs fallback; any app using this plugin whose UI context allows or expects graceful recovery from interruption while an auth session is pending.

**Why accepted**: v1 scope — differentiating between user-dismissed tabs and system-level resume events would require tracking session state and callback origin more finely than the current host does. The one-session `Busy` guard ensures a stuck session never wedges a later one, so an app that retries the auth flow after an interruption will not deadlock.

**Trigger for removal**: the Custom Tabs fallback is dropped, or session lifecycle is tracked granularly, distinguishing user dismissal (Cancelled) from Activity-level interruption (a new `Interrupted` outcome or a more specific error variant).

**Evidence**: `plugins/auth-session/platform/android/src/main/kotlin/dev/frust/authsession/FrustAuthSessionHost.kt` (`onActivityResumed`); `plugins/auth-session/README.md` §3 (the *Attribution is by timing, not evidence* bullet).

### `auth-session-loopback-first-match-wins-v1` — the loopback listener accepts the first well-formed callback request, not a verified one

**Observed**: `LoopbackSession`'s accept loop resolves on the first request to the reserved path that passes its structural checks (well-formed request line, an exact `Host: 127.0.0.1:<port>` match, `GET`, the reserved path, a URL that passes the crate's validator) — from *any* local client able to reach the loopback interface, another local process or a local web page, not provably the system browser tab this session opened. The listener has no way to tell that tab's own request apart from one any other local process sends to the same port first.

**Applies to**: every `LoopbackSession`, on Linux, Windows, and macOS alike.

**Why accepted**: this is RFC 8252 §8.3's own documented loopback-interface risk, not a defect this crate introduces; the defence is the same PKCE + `state` check every custom-scheme callback already requires (`frust_oauth_native::parse_callback`), binding the accepted request to the authorization request this app made — a forged or racing hit still fails that check, and the one success the session was ever going to report is consumed by whichever request got there first.

**Trigger for removal**: none anticipated — this is RFC 8252's own loopback-redirection trust model, not a deferral.

**Evidence**: `plugins/auth-session/src/loopback.rs`'s module doc (*What the listener answers*, *Security*); `plugins/oauth-native/src/callback.rs`'s `parse_callback` (re-exported from `plugins/oauth-native/src/lib.rs`).

### `auth-session-loopback-local-stall-v1` — a same-user local process can stall acceptance of the real browser redirect

**Observed**: `LoopbackSession`'s accept loop serves one connection at a time; a same-user local process that opens silent or slow connections to the port delays acceptance of the real browser redirect by up to one request-head budget (`CONNECTION_IO_TIMEOUT`, 2 s) per connection it opens, for as long as it keeps doing so. Since commit `5e686576` each connection's read runs in 25 ms polling passes rather than blocking for the full budget, so cancel, a dropped future, and `LoopbackOptions::timeout` still take effect within about one poll interval even mid-connection — the stalling process delays the real callback, it cannot wedge the `Busy` slot past the app's own timeout.

**Applies to**: every `LoopbackSession`, on Linux, Windows, and macOS alike.

**Why accepted**: RFC 8252 §8.3 already concedes any local process can reach the loopback port; serving one connection at a time keeps the hand-written HTTP handling minimal (no per-connection threads, no HTTP crate dependency), and a hostile same-user process that can open sockets can already do worse than this. `state` + PKCE still protect the result the session reports, and the interruptible per-connection read bounds the UX damage to the app's own cancel/timeout path rather than the full request-head budget.

**Trigger for removal**: a redesign that accepts a bounded number of connections concurrently, or rate-limits repeat connections from the same peer.

**Evidence**: `plugins/auth-session/src/loopback.rs`'s `accept_loop`/`serve`/`read_head` and its module doc's *Security* section; its tests `cancel_resolves_promptly_despite_a_silent_connection`, `timeout_resolves_promptly_despite_a_silent_connection`, `dropping_the_future_closes_the_port_promptly_despite_a_silent_connection`, `five_silent_clients_do_not_starve_a_later_request`.

### `auth-session-loopback-url-in-launcher-argv-v1` — the authorization URL is briefly visible in another local user's process listing

**Observed**: on Linux and macOS, `LoopbackSession::start` hands the full authorization URL (including `state` and `code_challenge`) to `frust-url-launcher`'s `open_external`, which passes it as a `Command` argument to `xdg-open`/`open` — readable by other local users through `/proc/<pid>/cmdline` on Linux or `ps` on macOS for the launcher process's short lifetime. The S256 `code_challenge` does not reveal the PKCE verifier, so a reader cannot complete the token exchange, but `state` is not secret from other users on a shared host.

**Applies to**: Linux and macOS. Windows' `ShellExecuteW` arm does not spawn an argv-visible helper process.

**Why accepted**: inherent to launching a browser by URL through an external opener; RFC 8252 already treats the authorization request URL as visible to the user agent. No part of this crate's threat model assumes privacy from other local users on a shared host.

**Trigger for removal**: none anticipated; an app on a shared host should treat the signed-in identity as the trust boundary and surface it to the user after the exchange completes.

**Evidence**: `plugins/url-launcher/src/desktop.rs`'s `open_external` (the `Command::new(program).arg(url)` call on the `xdg-open`/`open` arms); `plugins/auth-session/src/loopback.rs`'s `open_in_browser`/`start` (the `frust_url_launcher::UrlLauncher::open_external` call).

### `auth-session-android-cancel-leaves-tab-open` — a cancelled Android session's browser tab stays open

**Observed**: `AuthSessionCancel::cancel` (from `AuthSession::start_with_cancel`) resolves the live session as `AuthSessionOutcome::Cancelled` exactly once and frees the one-session slot, but on Android the browser tab stays open until the user leaves it, on the Auth Tab path and the Custom Tabs path alike (OnePlus 9, Chrome 159: Cancel in 5 s resolves `Ok(Cancelled)` and the tab stays up): there is no platform API to close either, so the Kotlin host only forgets the pending session. A redirect the tab delivers afterwards finds no pending session and is dropped on the Rust side. On the Custom Tabs path a stale tab's late redirect can instead reach a NEWER pending session, because that path attributes a redirect by timing (`auth-session-android-callback-rides-intent-filter`); the caller's `state` check is mandatory there. On iOS/macOS the same call dismisses the `ASWebAuthenticationSession` sheet. A session started with plain `AuthSession::start`, or whose future is merely dropped, has no cancel at all and likewise leaves the Android tab (and the Apple sheet) up.

**Applies to**: Android only, for `AuthSession::start_with_cancel`'s handle. `LoopbackSession` is unaffected (it has `LoopbackCancel::cancel` and a mandatory `LoopbackOptions::timeout`).

**Workaround**: none that closes the tab; verify `state` on every callback. The app can treat `Cancelled` as final, show its own signed-out state, and let the user dismiss the tab. Call the handle from a non-UI thread when cancelling on a deadline: UI-thread timers do not run while the browser is in front.

**Why accepted**: Auth Tab and Chrome Custom Tabs expose no close API; the only alternatives (relaunching the app's own Activity over the tab, or replacing the tab) are not reliable across browsers and are out of scope. The slot is freed and the outcome is delivered, so a stuck session cannot wedge a later one.

**Trigger for removal**: Custom Tabs gain a supported close or dismiss call, or the Android backend moves to a surface the host can dismiss.

**Evidence**: `plugins/auth-session/platform/android/src/main/kotlin/dev/frust/authsession/FrustAuthSessionHost.kt`'s `cancel` entry point; `plugins/auth-session/src/lib.rs`'s `AuthSessionCancel` rustdoc (*Android* bullet).

### `auth-session-https-callback-unverified-v1` — the `https` callback form is not device-verified, and is refused below iOS 17.4 / macOS 14.4

**Observed**: `AuthCallback::Https` starts only where a backend can catch it: Apple systems with `ASWebAuthenticationSessionCallback` (iOS 17.4, macOS 14.4; a runtime check in `apple.rs`) and Android through Auth Tab (Chrome 137+) with Digital Asset Links. Below those, a custom scheme still works through the older initializer but an `https` callback is refused with `AuthSessionError::HttpsCallbackUnsupported`. No device run has completed an `https` redirect, because no test domain exists: only the two probes in `auth-session-apple-unassociated-https-reads-as-cancelled-v1` and the Android Auth Tab probe (the request is accepted and a tab opens; no redirect was sent) were run.

**Applies to**: any app that uses `AuthSessionRequest::https`; custom-scheme requests are unaffected.

**Workaround**: custom-scheme requests everywhere, or `LoopbackSession` on desktop; test an `https` callback against your own associated domain before shipping it.

**Why accepted**: the correct domain association (`apple-app-site-association`, `assetlinks.json`) is the app owner's to host, so no in-repo gate can run the end-to-end case.

**Trigger for removal**: a device gate completes an `https` callback with a correctly associated domain on iOS and Android.

**Evidence**: `plugins/auth-session/src/apple.rs` and `src/lib.rs` (`AuthCallback::Https`, *The `https` form*); `examples/playground/README.md` Gate checklist (the `Auth: https-callback` and `Sign-in: https-callback request` rows).

### `auth-session-apple-unassociated-https-reads-as-cancelled-v1` — an `https` callback for an unassociated domain resolves `Ok(Cancelled)` with no UI on Apple

**Observed**: on an iPhone 13 mini (iOS 27.2) and macOS 27.2.1, an `AuthCallback::Https` request for a domain the app is not associated with shows no consent alert and no sheet, and the future resolves `Ok(Cancelled)` within about two seconds, with no platform error. The system reports its refusal with the same error code as a user cancel, so the plugin cannot tell them apart. A correctly associated domain has not been run on any device.

**Applies to**: iOS 17.4+ and macOS 14.4+, `AuthCallback::Https` only.

**Workaround**: treat a `Cancelled` that arrives at once with no UI on an `https` request as a missing or wrong domain association (the app's `applinks:` / `webcredentials:` entitlement entries, or the host's `apple-app-site-association`), not as a user choice.

**Why accepted**: the framework offers no distinct error for the refusal.

**Trigger for removal**: the system reports the refusal with its own error code, or the plugin gains a reliable way to tell the two apart.

**Evidence**: `examples/playground/README.md` Gate checklist (the `Auth: https-callback request for a domain the app is not associated with` row, and the macOS row).
