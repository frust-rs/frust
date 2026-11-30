# Version Pins: Auth Session and Native OAuth

The authentication-services, browser, activity and JUnit pins and the pure-Rust OAuth crates.

Owning crates: `frust-auth-session`, `frust-oauth-native`

Read when: touching an auth-session or oauth-native pin or its tripwire.

## Version Pins

| Pin | Why | Tripwire |
|---|---|---|
| `objc2-authentication-services 0.3` minor | `frust-auth-session`'s Apple `ASWebAuthenticationSession` presentation (the RFC 8252 in-app browser tab); its `ASFoundation` feature split transitively pulls `objc2-app-kit`'s `NSResponder`/`NSWindow` on macOS the same way `objc2-ui-kit`'s pulls `UIWindow` on iOS — one session type, two `target_os`-gated anchor dependencies | `cargo check --target aarch64-apple-ios-sim -p frust-auth-session && cargo check --target aarch64-apple-darwin -p frust-auth-session` |
| `androidx.browser:browser 1.10.0` (Gradle, not a Cargo pin) minor | `frust-auth-session`'s Android browser host (`plugins/auth-session/platform/android/build.gradle.kts`); `CustomTabsIntent` and `CustomTabsIntent.Builder#setEphemeralBrowsingEnabled`, confirmed present on this exact version via `javap`, is what makes `AuthSessionRequest::ephemeral` a real advisory flag on Android rather than a silent no-op; `AuthTabIntent` and `CustomTabsClient.isAuthTabSupported` (Auth Tab, stable since 1.9.0) carry the Auth Tab launch | `(cd examples/playground/android && ./gradlew :frust-auth-session:compileDebugKotlin)` |
| `androidx.activity:activity 1.9.0` (Gradle, not a Cargo pin) minor | `frust-auth-session`'s Android host: `ComponentActivity.activityResultRegistry`, on which the Auth Tab result launcher is registered. Chosen as the version `androidx.browser` 1.10.0 already resolves at runtime; browser does not expose it at compile time, so it is declared and moves nothing | `(cd examples/playground/android && ./gradlew :frust-auth-session:dependencies --configuration debugRuntimeClasspath)` shows `androidx.activity:activity:1.9.0` |
| `junit:junit 4.13.2` exact (Gradle, `testImplementation`, `plugins/auth-session/platform/android/build.gradle.kts`) | `frust-auth-session`'s `ProviderSelectionTest` — JVM-only coverage of the pure `chooseCustomTabsProvider` decision function; dev-only, never reaches a shipped AAR | `(cd examples/playground/android && ./gradlew :frust-auth-session:testDebugUnitTest)` |
| `getrandom 0.3` minor | `frust-oauth-native`'s PKCE verifier and `state` randomness (OS CSPRNG via `getrandom::fill`) | already locked at 0.3.4 through other crates; pure-Rust; no platform arm; `frust-oauth-native`'s tests are the tripwire |
| `sha2 0.10` minor | `frust-oauth-native`'s PKCE S256 challenge (SHA-256 of the verifier) | already locked at 0.10.9 through other crates; pure-Rust; no platform arm; `frust-oauth-native`'s tests are the tripwire |
| `subtle 2` stable | `frust-oauth-native`'s constant-time `state` comparison on the callback path | already locked at 2.6.1 through other crates; pure-Rust; no platform arm; `frust-oauth-native`'s tests are the tripwire |
| `percent-encoding 2` stable | `frust-oauth-native`'s RFC 3986 component and form-urlencoded encoders | already locked at 2.3.2 through other crates; pure-Rust; no platform arm; `frust-oauth-native`'s tests are the tripwire |
