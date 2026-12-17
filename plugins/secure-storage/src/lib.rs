//! `frust-secure-storage`: a platform-independent, secure key-value store —
//! iOS/macOS Keychain, Android Keystore (AES-GCM), Linux/Windows via the
//! `keyring` stack — with an **optional** per-store biometric gate.
//!
//! # Charter: a platform plugin
//!
//! Like [`frust-shared-preferences`](../frust_shared_preferences/index.html),
//! this is a **platform plugin** (see `docs/ARCHITECTURE.md`'s Module
//! Structure): it depends on `frust-plugin` plus FFI crates only, and
//! carries **no other `frust-*` framework dependency**. An app adds this
//! crate to its own `Cargo.toml` alongside `frust`, the Flutter-pubspec
//! model; the `frust` facade does not depend on or re-export it.
//!
//! # Backends
//!
//! This crate ships the full public API, a [`file`] fallback backend used
//! only by its own conformance suite, and [`SecureStorage::open`] routes to
//! native backends behind the same API by `#[cfg(target_os = ...)]`:
//! Apple targets route to [`apple`] (Keychain), Android to [`android`]
//! (Keystore), Linux/Windows to
//! [`desktop`] (the `keyring` stack). The biometric gate is real
//! on the Apple ([`apple`], `SecAccessControl` + `LAContext`) and Android
//! ([`android`], framework `BiometricPrompt` + an app-supplied Kotlin helper)
//! backends; a store opened with [`AuthPolicy::Required`] there gates every
//! call on the system biometric prompt. The option types are built with their
//! `with_*` methods ([`StoreOptions`] shows a gated store). On Linux/Windows the gate stays
//! [`SecureStorageError::NotAvailable`]`(`[`Unavailability::UnsupportedPlatform`]`)`
//! permanently — no platform biometric primitive exists there.
//!
//! # Insecure file backend (debug builds, desktop only)
//!
//! For `cargo run` previews on a machine with no Secret Service daemon, a
//! **debug** build on Linux/Windows/macOS can store values as **plaintext**
//! JSON at `data_dir()/frust-secure-storage/insecure-store.json` (`0600` on
//! unix). It is opt-in via [`StoreOptions::with_insecure_file_fallback`] or
//! `FRUST_SECURE_STORAGE_INSECURE_FILE=1`, logs a one-time `warn!` naming the
//! path, and answers the biometric gate as unavailable. A release build
//! ignores the flag/env with an `error!` log and uses the native backend;
//! the module does not exist on mobile.
//!
//! # Named-store-handle model
//!
//! Unlike `SharedPreferences`' single standard store, secure storage is a
//! **named-store-handle** API ([`SecureStorage::open`]`(name)`): each store is
//! an independently-namespaced bag of secrets, so an app can partition
//! credentials (and later apply a different biometric policy per store). On
//! the OS-shared backends every store namespaces its keys `frust.ss.<store>`
//! ([`KEY_NAMESPACE_PREFIX`]) so a store can never collide with — nor
//! [`SecureStorage::clear`] ever remove — another library's entries.
//!
//! # v1 is sync, String-valued, non-reactive
//!
//! Values are `String` in v1 (`Vec<u8>` is a future enhancement). Calls are
//! synchronous; a gated call **blocks on the system biometric prompt**, so it
//! must never run on the UI thread — an app pairs it with
//! `frust-reactive`'s `spawn_blocking` (the plugin itself stays framework-free
//! per charter). See the plugin `README.md` for the full contract.

// `desktop` handles linux/windows (see `open_with`'s
// selection point below), so `file` is no longer dispatched to there — it's
// now purely the `#[cfg(test)]` conformance-suite target on that arm,
// mirroring `frust-shared-preferences`' backend-routing structure. Every
// real target now routes to a platform backend, so
// the file backend is the conformance-harness backend only.
#[cfg(test)]
mod file;

// Platform backends: every real target routes
// to its own `#[cfg]`-gated `Backend` impl via `open_with`'s selection point
// below — Apple Keychain, Android Keystore, Linux/Windows keyring.
#[cfg(target_os = "android")]
mod android;
#[cfg(target_vendor = "apple")]
mod apple;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod desktop;
// Opt-in plaintext preview backend; debug builds on desktop hosts only.
#[cfg(all(
    debug_assertions,
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
mod insecure_file;

// Pure-Rust (FFI-free) helpers for the Android Keystore backend — Base64, IV
// framing, and store-id/alias derivation. Split out of `android` (which is
// `jni`-gated and so host-uncompilable) precisely so these are **host-tested**.
// Compiled only where used or tested — on Android, or
// in any `cargo test` build — so it is never dead code in a host non-test build.
#[cfg(any(target_os = "android", test))]
mod framing;

#[cfg(test)]
mod conformance;

use std::sync::Arc;
use std::time::Duration;

/// The namespace prefix every key gets on an OS-shared store
/// (iOS/macOS Keychain, Android Keystore-backed SharedPreferences) — the
/// concrete per-store namespace is `frust.ss.<store>` (see the module doc's
/// *Named-store-handle model*). The [`file`] backend scopes a store by
/// filename instead and does not apply this prefix inside the file.
pub const KEY_NAMESPACE_PREFIX: &str = "frust.ss.";

/// How accessible a stored secret is relative to the device lock state —
/// maps to `kSecAttrAccessible*` on Apple and to the Keystore unlock
/// requirement on Android (applied by the platform backends in Phases 2–3;
/// inert for the [`file`] backend).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Accessibility {
    /// Readable only while the device is unlocked (Apple
    /// `kSecAttrAccessibleWhenUnlocked`) — the safe default, matching
    /// flutter_secure_storage.
    #[default]
    WhenUnlocked,
    /// Readable after the first unlock following a boot, including while
    /// subsequently locked (Apple `kSecAttrAccessibleAfterFirstUnlock`) —
    /// for background access.
    AfterFirstUnlock,
}

/// Whether opening/using a store requires biometric (or device-credential)
/// authentication.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub enum AuthPolicy {
    /// No authentication — plain secure storage (the default).
    #[default]
    None,
    /// Every gated call blocks on the system biometric prompt.
    ///
    /// Honored on the Apple (`SecAccessControl` + `LAContext`) and Android
    /// (framework `BiometricPrompt`) backends. On Linux/Windows — no
    /// platform biometric primitive — opening a store with this policy fails
    /// with
    /// [`SecureStorageError::NotAvailable`]`(`[`Unavailability::UnsupportedPlatform`]`)`.
    Required(AuthOptions),
}

/// Options controlling a store's biometric gate (only meaningful under
/// [`AuthPolicy::Required`]).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AuthOptions {
    /// Allow the device passcode/PIN/pattern as a fallback to biometrics
    /// (iOS `userPresence`, Android `DEVICE_CREDENTIAL`). When `false`, only a
    /// biometric may satisfy the gate.
    pub allow_device_credential: bool,
    /// Invalidate the store's key when the device's biometric enrollment
    /// changes (a fingerprint/face added or removed) — the safe default
    /// (`true`) surfaces a later read as [`SecureStorageError::KeyInvalidated`]
    /// rather than silently trusting a new enrollment.
    pub invalidate_on_enrollment: bool,
    /// How long a successful authentication is reused before the system
    /// prompts again; `None` re-prompts on every gated call.
    pub validity: Option<Duration>,
    /// The prompt's presentation strings.
    pub prompt: PromptSpec,
}

impl Default for AuthOptions {
    fn default() -> Self {
        Self {
            allow_device_credential: false,
            // Safe posture: a re-enrollment invalidates the key by default.
            invalidate_on_enrollment: true,
            validity: None,
            prompt: PromptSpec::default(),
        }
    }
}

impl AuthOptions {
    /// Set [`Self::allow_device_credential`].
    #[must_use]
    pub fn with_allow_device_credential(mut self, allow: bool) -> Self {
        self.allow_device_credential = allow;
        self
    }

    /// Set [`Self::invalidate_on_enrollment`].
    #[must_use]
    pub fn with_invalidate_on_enrollment(mut self, invalidate: bool) -> Self {
        self.invalidate_on_enrollment = invalidate;
        self
    }

    /// Set [`Self::validity`]: `Some(duration)` reuses an authentication for
    /// that long, `None` prompts on every gated call.
    #[must_use]
    pub fn with_validity(mut self, validity: Option<Duration>) -> Self {
        self.validity = validity;
        self
    }

    /// Set [`Self::prompt`].
    #[must_use]
    pub fn with_prompt(mut self, prompt: PromptSpec) -> Self {
        self.prompt = prompt;
        self
    }
}

/// The strings shown in the system authentication prompt. Android renders all
/// three; iOS shows [`PromptSpec::title`] as the operation prompt and ignores
/// the rest (the platform owns the button labels there).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct PromptSpec {
    /// Prompt title (iOS operation prompt / Android `setTitle`).
    pub title: String,
    /// Prompt subtitle (Android `setSubtitle`; unused on iOS).
    pub subtitle: String,
    /// Negative-button label (Android `setNegativeButtonText`; unused on iOS,
    /// which provides its own Cancel affordance).
    pub negative_button: String,
}

impl PromptSpec {
    /// A prompt titled `title`, with an empty subtitle and negative-button
    /// label.
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// Set [`Self::subtitle`].
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    /// Set [`Self::negative_button`].
    #[must_use]
    pub fn with_negative_button(mut self, label: impl Into<String>) -> Self {
        self.negative_button = label.into();
        self
    }
}

/// Per-store options passed to [`SecureStorage::open_with`].
///
/// ```no_run
/// use frust_secure_storage::{AuthOptions, AuthPolicy, PromptSpec, SecureStorage, StoreOptions};
///
/// let prompt = PromptSpec::new("Unlock credentials").with_negative_button("Cancel");
/// let auth = AuthOptions::default().with_prompt(prompt);
/// let options = StoreOptions::default().with_auth(AuthPolicy::Required(auth));
/// let store = SecureStorage::open_with("credentials", options)?;
/// # Ok::<(), frust_secure_storage::SecureStorageError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct StoreOptions {
    /// When the store's secrets are accessible relative to device lock state.
    pub accessibility: Accessibility,
    /// Whether the store is behind a biometric gate.
    pub auth: AuthPolicy,
    /// Request the debug-only plaintext file backend (see the module doc's
    /// *Insecure file backend*). Ignored, with an `error!` log, in release
    /// builds and on mobile. Set via [`Self::with_insecure_file_fallback`].
    pub insecure_file_fallback: bool,
}

impl StoreOptions {
    /// Set [`Self::accessibility`].
    #[must_use]
    pub fn with_accessibility(mut self, accessibility: Accessibility) -> Self {
        self.accessibility = accessibility;
        self
    }

    /// Set [`Self::auth`].
    #[must_use]
    pub fn with_auth(mut self, auth: AuthPolicy) -> Self {
        self.auth = auth;
        self
    }

    /// Request the **insecure, plaintext** file backend for desktop previews
    /// without a keyring. Honored only in debug builds on Linux/Windows/macOS;
    /// elsewhere it is ignored (release builds log an `error!`). The env var
    /// `FRUST_SECURE_STORAGE_INSECURE_FILE=1` has the same effect.
    #[must_use]
    pub fn with_insecure_file_fallback(mut self) -> Self {
        self.insecure_file_fallback = true;
        self
    }
}

/// Env var that selects the insecure file backend (value `1`).
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
const INSECURE_FILE_ENV: &str = "FRUST_SECURE_STORAGE_INSECURE_FILE";

/// Whether the flag or the env var asks for the insecure backend.
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn insecure_file_requested(options: &StoreOptions) -> bool {
    options.insecure_file_fallback
        || env_value_enables(std::env::var(INSECURE_FILE_ENV).ok().as_deref())
}

/// Only the exact value `1` enables the env var.
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn env_value_enables(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Debug desktop: the insecure backend is used when requested.
#[cfg(all(
    debug_assertions,
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
fn insecure_file_selected(options: &StoreOptions) -> bool {
    insecure_file_requested(options)
}

/// Release desktop: a request is refused loudly and the native backend wins.
#[cfg(all(
    not(debug_assertions),
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
fn insecure_file_selected(options: &StoreOptions) -> bool {
    if insecure_file_requested(options) {
        log::error!(
            "secure-storage: the insecure file backend is debug-only; ignoring the request and using the native backend"
        );
    }
    false
}

/// The result of [`SecureStorage::can_authenticate`] — an availability probe
/// that **never** shows a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanAuthenticate {
    /// Biometric (or allowed device-credential) authentication can be
    /// performed on this device right now.
    Available,
    /// It cannot, for the given reason.
    Unavailable(Unavailability),
}

/// Why secure storage or its biometric gate is unavailable (the
/// [`SecureStorageError::NotAvailable`] payload and the
/// [`CanAuthenticate::Unavailable`] reason).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unavailability {
    /// No biometric hardware exists on this device.
    NoHardware,
    /// Biometric hardware exists but is currently unavailable.
    HardwareUnavailable,
    /// No biometric is enrolled.
    NotEnrolled,
    /// A device passcode/credential is required but not set.
    PasscodeNotSet,
    /// The OS version is too old for the framework biometric API (Android
    /// `< 28`).
    UnsupportedApiLevel,
    /// The Android Kotlin biometric helper class is absent from the app (a
    /// project that added the plugin without the biometric setup step, or an
    /// R8-stripped build missing the keep rule).
    HelperMissing,
    /// The current platform/build has no implementation for this operation —
    /// including every biometric-gated open on a target this crate ships no
    /// platform backend for at all.
    UnsupportedPlatform,
}

/// Errors from a [`SecureStorage`] operation.
///
/// `thiserror`-derived per `docs/CODE_STANDARDS.md`: callers match on the
/// variant (e.g. distinguishing [`Self::UserCanceled`] from
/// [`Self::AuthFailed`] to decide whether to retry) rather than only
/// displaying it. The union taxonomy spans the storage layer and the
/// biometric gate; the gate variants are produced by the platform backends
/// in later phases.
#[derive(thiserror::Error, Debug)]
#[non_exhaustive]
pub enum SecureStorageError {
    /// The Android host shell never installed the `(JavaVM, Context)`
    /// platform handles the Keystore backend needs (`frust-plugin`'s pre-init
    /// state) — an old scaffold predating `nativeInitPlatform`. Never a
    /// panic; the caller falls back to defaults.
    #[error("secure storage platform not initialized")]
    PlatformNotInitialized,

    /// Secure storage, or its biometric gate, is unavailable for the given
    /// reason (see [`Unavailability`]).
    #[error("secure storage unavailable: {0:?}")]
    NotAvailable(Unavailability),

    /// The user dismissed the authentication prompt.
    #[error("authentication canceled by the user")]
    UserCanceled,

    /// The system canceled the authentication prompt (app backgrounded,
    /// another prompt took over).
    #[error("authentication canceled by the system")]
    SystemCanceled,

    /// Too many failed attempts — biometrics are locked out until the next
    /// successful device unlock.
    #[error("authentication temporarily locked out")]
    LockoutTemporary,

    /// Biometrics are locked out until a strong-auth (passcode) unlock.
    #[error("authentication permanently locked out")]
    LockoutPermanent,

    /// The store's key was invalidated by a biometric re-enrollment (see
    /// [`AuthOptions::invalidate_on_enrollment`]); the recovery is to remove
    /// and re-set the affected entries.
    #[error("the store key was invalidated by a biometric enrollment change")]
    KeyInvalidated,

    /// Authentication ran to completion but did not succeed.
    #[error("authentication failed")]
    AuthFailed,

    /// A backend-specific storage failure that isn't an I/O error — a
    /// (de)serialization failure, or a platform Keystore/Keychain error.
    #[error("secure storage error: {0}")]
    Storage(String),

    /// An underlying filesystem operation failed (file backend / desktop
    /// fallback).
    #[error("secure storage I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// One backend implementation — [`desktop::DesktopStore`] on Linux/Windows,
/// [`apple::AppleStore`] on Apple targets, [`android::AndroidStore`] on
/// Android, and the [`file`] `#[cfg(test)]` conformance-harness backend.
///
/// Crate-private and deliberately minimal: [`SecureStorage`]'s public API is
/// a thin, String-valued wrapper over one of these, scoped to a single named
/// store. The conformance suite ([`conformance::run_conformance_suite`],
/// `#[cfg(test)]`) exercises any backend factory uniformly, so the same
/// assertions validate every platform backend and the [`file::FileStore`]
/// harness alike.
///
/// Every method returns a [`Result`] (unlike `SharedPreferences`' infallible
/// `get`): a secure-store read can genuinely fail — a locked Keychain, a
/// pending biometric prompt, an invalidated key.
pub(crate) trait Backend: Send + Sync {
    /// The stored value for `key`, or `None` if absent.
    fn get(&self, key: &str) -> Result<Option<String>, SecureStorageError>;
    /// Store `value` at `key`, overwriting any existing value.
    fn set(&self, key: &str, value: &str) -> Result<(), SecureStorageError>;
    /// Remove `key`, if present. Removing an absent key is a no-op success.
    fn remove(&self, key: &str) -> Result<(), SecureStorageError>;
    /// Whether `key` currently has a stored value.
    fn contains(&self, key: &str) -> Result<bool, SecureStorageError> {
        Ok(self.get(key)?.is_some())
    }
    /// Every currently-stored key in this store (namespace prefix, if any,
    /// already stripped).
    fn keys(&self) -> Result<Vec<String>, SecureStorageError>;
    /// Remove every key this store owns.
    fn clear(&self) -> Result<(), SecureStorageError>;
}

/// A handle onto one named secure store.
///
/// Cheap to [`Clone`] (an [`Arc`]-wrapped backend) and safe to share across
/// threads (`Send + Sync`). Open one with [`SecureStorage::open`] (no
/// authentication) or [`SecureStorage::open_with`] (custom
/// [`StoreOptions`]).
#[derive(Clone)]
pub struct SecureStorage {
    backend: Arc<dyn Backend>,
}

impl SecureStorage {
    /// Open the named secure store with default options (no biometric gate,
    /// [`Accessibility::WhenUnlocked`]).
    ///
    /// See the module doc's *Named-store-handle model* for how a store name
    /// is namespaced on each backend.
    ///
    /// # Errors
    /// [`SecureStorageError::Storage`] if the store's location can't be
    /// resolved (file backend, no usable data directory).
    /// [`SecureStorageError::PlatformNotInitialized`] on Android for a
    /// scaffold that predates `nativeInitPlatform`.
    pub fn open(name: &str) -> Result<Self, SecureStorageError> {
        Self::open_with(name, StoreOptions::default())
    }

    /// Open the named secure store with explicit [`StoreOptions`].
    ///
    /// # Errors
    /// As [`Self::open`], plus — for a store opened with
    /// [`AuthPolicy::Required`] — a platform without a biometric primitive
    /// (Linux/Windows) fails with
    /// [`SecureStorageError::NotAvailable`]`(`[`Unavailability::UnsupportedPlatform`]`)`.
    /// On the Apple and Android backends the gate is honored per store:
    /// the `Required` options travel into the backend, and every
    /// subsequent gated call blocks on the system biometric prompt.
    pub fn open_with(name: &str, options: StoreOptions) -> Result<Self, SecureStorageError> {
        // The per-store biometric policy: `None` for a plain store,
        // `Some(opts)` for a gated one. Cloned out of `options` here so each
        // platform arm below can move it into (or, on Linux/Windows, refuse
        // it before constructing) its backend.
        let auth: Option<AuthOptions> = match options.auth {
            AuthPolicy::None => None,
            AuthPolicy::Required(ref opts) => Some(opts.clone()),
        };

        // Opt-in plaintext preview backend (debug desktop builds only).
        #[cfg(all(
            debug_assertions,
            any(target_os = "linux", target_os = "windows", target_os = "macos")
        ))]
        if insecure_file_selected(&options) {
            if auth.is_some() {
                return Err(SecureStorageError::NotAvailable(
                    Unavailability::UnsupportedPlatform,
                ));
            }
            return Ok(Self {
                backend: Arc::new(insecure_file::InsecureFileStore::open(name)?),
            });
        }
        // Release builds log and ignore the request.
        #[cfg(all(
            not(debug_assertions),
            any(target_os = "linux", target_os = "windows", target_os = "macos")
        ))]
        let _ = insecure_file_selected(&options);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if options.insecure_file_fallback {
            log::error!(
                "secure-storage: the insecure file backend is desktop-only; ignoring the request"
            );
        }

        // Backend routing: apple targets -> `apple`, android ->
        // `android`, linux/windows -> `desktop`. Each backend takes the
        // optional biometric policy directly; the Apple/Android arms
        // implement the gate, the Linux/Windows arm has no platform primitive
        // to back it and so refuses a gated open with a typed, non-panicking
        // `NotAvailable(UnsupportedPlatform)` (never a silent downgrade to
        // unauthenticated storage).
        #[cfg(target_vendor = "apple")]
        let backend: Arc<dyn Backend> =
            Arc::new(apple::AppleStore::new(name, options.accessibility, auth));
        #[cfg(target_os = "android")]
        let backend: Arc<dyn Backend> = Arc::new(android::AndroidStore::open(name, auth)?);
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        let backend: Arc<dyn Backend> = {
            if auth.is_some() {
                return Err(SecureStorageError::NotAvailable(
                    Unavailability::UnsupportedPlatform,
                ));
            }
            Arc::new(desktop::DesktopStore::standard(name)?)
        };

        Ok(Self { backend })
    }

    /// Probe whether biometric (or allowed device-credential) authentication
    /// is available on this device, **without** showing a prompt.
    ///
    /// On the Apple backend this is `LAContext.canEvaluatePolicy`
    /// (`DeviceOwnerAuthenticationWithBiometrics`), on Android a
    /// `BiometricManager.canAuthenticate` probe; both map their
    /// unavailability reason to an [`Unavailability`]. On Linux/Windows (no
    /// platform biometric primitive) it always reports
    /// [`CanAuthenticate::Unavailable`]`(`[`Unavailability::UnsupportedPlatform`]`)`.
    pub fn can_authenticate() -> CanAuthenticate {
        #[cfg(target_vendor = "apple")]
        {
            apple::can_authenticate()
        }
        #[cfg(target_os = "android")]
        {
            android::can_authenticate()
        }
        #[cfg(not(any(target_vendor = "apple", target_os = "android")))]
        {
            CanAuthenticate::Unavailable(Unavailability::UnsupportedPlatform)
        }
    }

    /// The stored value at `key`, or `None` if absent.
    ///
    /// # Errors
    /// A backend read failure ([`SecureStorageError::Storage`]/
    /// [`SecureStorageError::Io`]) or, for a gated store on a platform
    /// backend, an authentication error.
    pub fn get(&self, key: &str) -> Result<Option<String>, SecureStorageError> {
        self.backend.get(key)
    }

    /// Store `value` at `key`, overwriting any existing value.
    pub fn set(&self, key: &str, value: &str) -> Result<(), SecureStorageError> {
        self.backend.set(key, value)
    }

    /// Remove `key`, if present. Removing an absent key is a no-op success.
    pub fn remove(&self, key: &str) -> Result<(), SecureStorageError> {
        self.backend.remove(key)
    }

    /// Whether `key` currently has a stored value.
    pub fn contains(&self, key: &str) -> Result<bool, SecureStorageError> {
        self.backend.contains(key)
    }

    /// Every currently-stored key in this store.
    pub fn keys(&self) -> Result<Vec<String>, SecureStorageError> {
        self.backend.keys()
    }

    /// Remove every key this store owns. On an OS-shared backend this clears
    /// only this store's `frust.ss.<store>`-namespaced entries, never another
    /// library's keys.
    pub fn clear(&self) -> Result<(), SecureStorageError> {
        self.backend.clear()
    }
}

#[cfg(all(
    test,
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
mod selection_tests {
    use super::*;

    #[test]
    fn env_value_only_one_enables() {
        assert!(env_value_enables(Some("1")));
        assert!(!env_value_enables(Some("0")));
        assert!(!env_value_enables(Some("true")));
        assert!(!env_value_enables(None));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn flag_selects_and_default_leaves_native_untouched() {
        assert!(insecure_file_selected(
            &StoreOptions::default().with_insecure_file_fallback()
        ));
        // Env var is not set by the test suite; the default must stay native.
        if std::env::var_os(INSECURE_FILE_ENV).is_none() {
            assert!(!insecure_file_selected(&StoreOptions::default()));
        }
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn release_ignores_the_flag() {
        assert!(!insecure_file_selected(
            &StoreOptions::default().with_insecure_file_fallback()
        ));
    }
}

#[cfg(test)]
mod builder_tests {
    use super::*;

    /// The fields of an [`AuthOptions`], for whole-value comparison (the type
    /// derives no `PartialEq`).
    fn auth_fields(o: &AuthOptions) -> (bool, bool, Option<Duration>, [String; 3]) {
        (
            o.allow_device_credential,
            o.invalidate_on_enrollment,
            o.validity,
            prompt_fields(&o.prompt),
        )
    }

    fn prompt_fields(p: &PromptSpec) -> [String; 3] {
        [
            p.title.clone(),
            p.subtitle.clone(),
            p.negative_button.clone(),
        ]
    }

    #[test]
    fn each_auth_options_builder_sets_only_its_field() {
        let base = auth_fields(&AuthOptions::default());

        let mut expected = base.clone();
        expected.0 = true;
        let built = AuthOptions::default().with_allow_device_credential(true);
        assert_eq!(auth_fields(&built), expected);

        let mut expected = base.clone();
        expected.1 = false;
        let built = AuthOptions::default().with_invalidate_on_enrollment(false);
        assert_eq!(auth_fields(&built), expected);

        let mut expected = base.clone();
        expected.2 = Some(Duration::from_secs(30));
        let built = AuthOptions::default().with_validity(Some(Duration::from_secs(30)));
        assert_eq!(auth_fields(&built), expected);

        let mut expected = base;
        expected.3[0] = "Unlock".to_string();
        let built = AuthOptions::default().with_prompt(PromptSpec::new("Unlock"));
        assert_eq!(auth_fields(&built), expected);
    }

    #[test]
    fn each_prompt_spec_builder_sets_only_its_field() {
        let empty = String::new();
        assert_eq!(
            prompt_fields(&PromptSpec::new("Title")),
            ["Title".to_string(), empty.clone(), empty.clone()]
        );
        assert_eq!(
            prompt_fields(&PromptSpec::default().with_subtitle("Sub")),
            [empty.clone(), "Sub".to_string(), empty.clone()]
        );
        assert_eq!(
            prompt_fields(&PromptSpec::default().with_negative_button("Cancel")),
            [empty.clone(), empty, "Cancel".to_string()]
        );
    }

    #[test]
    fn each_store_options_builder_sets_only_its_field() {
        let built = StoreOptions::default().with_accessibility(Accessibility::AfterFirstUnlock);
        assert_eq!(built.accessibility, Accessibility::AfterFirstUnlock);
        assert!(matches!(built.auth, AuthPolicy::None));
        assert!(!built.insecure_file_fallback);

        let auth = AuthOptions::default().with_allow_device_credential(true);
        let built = StoreOptions::default().with_auth(AuthPolicy::Required(auth.clone()));
        assert_eq!(built.accessibility, Accessibility::default());
        let AuthPolicy::Required(set) = &built.auth else {
            panic!("with_auth stored the policy it was given");
        };
        assert_eq!(auth_fields(set), auth_fields(&auth));
        assert!(!built.insecure_file_fallback);
    }
}
