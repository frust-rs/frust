# URL-Launcher and Auth-Session Gates

Manual device gates for the browser launch and the auth user agent, plus the Kotlin unit-test
harness.

Owning crates: `frust-url-launcher`, `frust-auth-session`

Read when: verifying a browser launch, a return link, an OAuth callback or the Custom Tabs provider
policy.

## URL-launcher manual test (desktop + Android + iOS)

A device/emulator gate for `frust-url-launcher` (`plugins/url-launcher`), against
`examples/playground`'s URL-launcher page (`it.f0x.playground`), which fires
`UrlLauncher::open_external` against a fixed test URL and, for the round-trip cases below, a
`frustplay://` return link:

- **Launch, all three targets:** the page's button opens the device/desktop default browser on the
  test URL; the app itself is never blocked while the browser is foregrounding.
- **Return leg (Android):** `adb shell am start -a android.intent.action.VIEW -d
  frustplay://back?ok=1 -p it.f0x.playground` after the browser opens; confirm the playground's
  `latest:` label updates with the returned link.
- **Return leg (iOS):** open `frustplay://back?ok=1` from Safari (or `xcrun simctl openurl booted
  frustplay://back?ok=1` on a simulator) after the browser opens; confirm the same `latest:` label
  update.
- **Observe:** the browser foregrounds over the app on every target; the `latest:` label reflects
  the return-leg link on Android/iOS (desktop has no return leg — see
  `url-launcher-desktop-no-deep-link-return` in [LIMITATIONS.md](../LIMITATIONS.md)); no crash or
  hang on an invalid URL.
- **Maps buttons:** Directions (lat/lng) and Directions (address) open Apple Maps (iOS/macOS) or
  Google Maps (elsewhere) in the browser or app; Directions (native `geo:`) opens a maps app on
  Android/iOS and reports `NoHandler` on desktop (Android 11+ package visibility for `geo:` is
  unverified on devices).
- **Old-scaffold graceful error (Android):** a project scaffolded before the plugin existed must
  report `UrlLauncherError::PlatformNotInitialized` rather than panicking.
- **Add Plugin dialog:** clean scaffold builds with zero hand edits on all three targets.
- **Cross-target clippy:** `cargo clippy -p frust-url-launcher --target aarch64-linux-android -- -D
  warnings` and `cargo clippy -p frust-url-launcher --target aarch64-apple-ios-sim -- -D warnings`;
  the Windows arm (`windows-sys 0.61`, pinned in [SHELLS_DEVELOPMENT.md](../SHELLS_DEVELOPMENT.md))
  gets `cargo check --target x86_64-pc-windows-gnu -p frust-url-launcher` per
  [DEVELOPMENT.md](../DEVELOPMENT.md)'s cross-target Prerequisites; the arm itself has also built
  and run natively on the Windows 11 rig (`plugins/url-launcher/README.md` §6, *Windows*,
  2026-10-01).

## Auth-session manual test (Android + iOS + macOS)

A device gate for `frust-auth-session` (`plugins/auth-session`), driven from `examples/playground`'s
Auth session page (`examples/playground/src/pages/auth_session.rs`) against the two committed gate
pages (`plugins/auth-session/gate`), published at `https://frust.dev/gate/auth-session/` (the
playground's default) — see that directory's own README for hosting and the full script:

- **Callback:** tap `Callback`. Expected: the in-app browser tab (Auth Tab or Custom Tabs on
  Android, `ASWebAuthenticationSession` on iOS/macOS) presents `callback.html`, redirects
  immediately, and the status line reads `Callback ->
  Ok(Callback("frustplay://auth/callback?code=x&state=gate"))`.
- **Cancel:** tap `Cancel test`, then dismiss the presented tab without letting it navigate.
  Expected: `Cancel test -> Ok(Cancelled)`.
- **Busy:** tap `Busy`. Expected: `Busy -> Err(Busy)` — the second of two back-to-back `start` calls
  is rejected while the first is still live; dismiss the tab the first call opened afterwards to
  free the session slot for the next step.
- **Ephemeral:** tap `Cookie check` with `Ephemeral` off, confirm `cookie.html` reads back
  `frustauth=1` on a second run; toggle `Ephemeral` on and repeat, confirming the session sees no
  cookie set by an earlier non-ephemeral run (Apple's `prefersEphemeralWebBrowserSession`; Android's
  `CustomTabsIntent.Builder#setEphemeralBrowsingEnabled` is advisory to the browser).
- **Cancel in 5 s:** tap `Cancel in 5 s`. Expected: `Cancel in 5 s -> Ok(Cancelled), cancel called
  at 5.0 s`; the Apple sheet or window is dismissed, the Android tab stays open
  (`auth-session-android-cancel-leaves-tab-open` in [LIMITATIONS.md](../LIMITATIONS.md)); a
  `Callback` started right after completes.
- **Https callback:** tap `Https callback` (a probe for a domain the app is not associated with, not
  a sign-in). Expected on iOS/macOS: no UI and `Ok(Cancelled)` within about two seconds
  (`auth-session-apple-unassociated-https-reads-as-cancelled-v1`); on Android an Auth Tab opens.
  Completing an `https` redirect needs a test domain and has not been run on any device: an open
  check, not a known degrade. Below iOS 17.4 / macOS 14.4 the request is refused with
  `HttpsCallbackUnsupported`.
- **Android double delivery (Custom Tabs fallback only):** the Callback step's `latest deep link:`
  line also updates — the same callback URL additionally arrives as an ordinary deep link
  (`auth-session-android-callback-rides-intent-filter` in [LIMITATIONS.md](../LIMITATIONS.md));
  expected, not a bug — treat the future as the single authoritative source. Under Auth Tab the line
  does not update.
- **Add Plugin dialog:** clean scaffold builds with zero hand edits on both mobile platforms.
- **Gradle and R8 tripwires:** `(cd examples/playground/android && ./gradlew
  :frust-auth-session:compileDebugKotlin)` compiles the Kotlin host; `(cd
  examples/playground/android && ./gradlew :app:minifyReleaseWithR8)` then `grep
  dev.frust.authsession.FrustAuthSessionHost app/build/outputs/mapping/release/seeds.txt` confirms
  the JNI-referenced host and its init provider survive minification (`consumer-rules.pro`'s keep
  rules).

`plugins/auth-session/platform/android`'s JVM unit tests (`ProviderSelectionTest` and
`AuthTabResultTest`, covering the Custom Tabs provider-selection policy
`FrustAuthSessionHost.chooseCustomTabsProvider` — this policy regressed twice on-device with no
automated coverage before this harness existed) run with `(cd examples/playground/android &&
./gradlew :frust-auth-session:testDebugUnitTest)`; no device, emulator, or Robolectric needed —
plain JVM JUnit 4 against the pure decision function.
