# Sanctioned `unsafe` Zones: Platform Plugins

The register of sanctioned `unsafe` in the platform plugin crates, with what each zone contains.
The rule, and every zone outside `plugins/`, are in [unsafe-zones.md](unsafe-zones.md).

Owning crates: the platform plugin crates under `plugins/`

Read when: adding or touching `unsafe` in a plugin crate, or changing `background_handler!`.

## Language Idioms

- `frust-shared-preferences`'s `apple` backend — two `setObject:forKey:` calls;
  `frust-secure-storage`'s — a confined `as_cf` objc→`CFType` Keychain bridge.
- `frust-clipboard`'s `apple` backend — `UIPasteboard` calls plus one `extern` static read, `#
  Safety`-noted.
- `frust-share`'s `apple` backend — `SAFETY`-noted `MainThreadMarker::new_unchecked()` (in a
  main-queue block), `UIActivityViewController` init (`NSString`/`NSURL` items), the
  `respondsToSelector`-guarded subject `setValue_forKey`, `setCompletionWithItemsHandler` (a live
  block of the handler's signature, copied by the property) and that block's `activity`/`error`
  derefs (each null or alive for the call; body under `catch_unwind`). Its `macos` arm:
  `new_unchecked()`, the `NSSharingServicePicker` init (`NSURL` items) and the `define_class!`
  picker delegate (`NSObject` superclass: no subclassing requirements, no manual `Drop`; the
  `NSObjectProtocol` and `NSSharingServicePickerDelegate` impls; the one method registered with
  the binding's argument and return types, body under `catch_unwind`; `msg_send![super(this),
  init]`, designated initializer on a fresh allocation with ivars set). Its `android`: the JNI
  `#[unsafe(no_mangle)]` export `Java_dev_frust_share_FrustShareHost_nativeOnShareResult` (name
  and parameters match the Kotlin `external fun`; body inside `with_env`, which catches unwinds).
- `frust-photo-library`'s `apple` backend — `new_unchecked()`, the `define_class!`
  picker/delegate, item-provider `msg_send!`/`NSProgress`; `apple_library`: PhotoKit fetches,
  three hand-sent messages, `CGBitmapContext`, `TargetSize` `Encode`; `apple_originals`:
  resource-manager export, hand-sent change requests; `apple_decode`: the hand-declared ImageIO
  `extern` block, the bitmap-context draw, CF casts; `android`, and `android_changes`
  (`nativeOnLibraryChanged`, the change-observer wake): JNI `#[unsafe(no_mangle)]` exports;
  `apple_metadata`: PhotoKit fetch, resource-data request, `cancelDataRequest:`; `android_decode`:
  one `NewDirectByteBuffer` over a Rust `Vec`; `apple_changes`: the PhotoKit persistent-change
  fetch and enumeration, keyed archiving, the `define_class!` change observer with its
  `Send`/`Sync` impls, the cloud-identifier mapping; `apple_library`'s fetch-result `Snapshot`
  wrapper (`Send`/`Sync`, read-only use); `apple_auxiliary` (iOS and macOS): the hand-declared
  CoreFoundation data `extern` block (`CFGetTypeID`, `CFDataGetTypeID`, `CFDataGetLength`,
  `CFDataGetBytePtr`) and ImageIO one (the auxiliary-data copy, the metadata type id and XMP
  serialiser, the constant keys), the `CFRetained::from_raw` takes of Copy/Create-rule results and
  one `slice::from_raw_parts` copy of a `CFData`'s bytes after its type and length checks.
- `frust-file-dialogs`' `ios`/`ios_bookmark` backends — the `define_class!` picker delegate,
  `msg_send!` calls, `new_unchecked()` and the security-scoped bookmark resolve; its `android`
  holds JNI `#[unsafe(no_mangle)]` exports. `frust-connectivity`'s `apple` backend — the
  `nw_path_monitor_*` `extern` block and path reads (`SAFETY`-noted), and JNI exports on
  Android. `frust-device-info`'s `apple` (`sysctl`, `os_proc_available_memory`; the hand-declared
  Objective-C runtime externs `objc_getClass`, `sel_registerName` and `objc_msgSend`, the empty
  `extern` block that links Foundation, and the `objc_msgSend` transmutes and sends to
  `NSProcessInfo`) and `windows` (`GlobalMemoryStatusEx`) reads.
- `frust-url-launcher`'s `apple` backend (`new_unchecked()`, one `openURL:` call; `desktop`:
  `ShellExecuteW`) and `frust-haptics`'s (`new_unchecked()`).
- `frust-models`' `apple` module — one `SAFETY`-noted `setResourceValue_forKey_error` (backup
  exclusion); `frust-onnx` is `#![forbid(unsafe_code)]`.
- `frust-camera`'s `apple` backend — AVFoundation message sends behind one `QueueBound<T>` `unsafe
  impl Send/Sync` (serial-queue confinement, one `# Safety` note), and
  `frust_camera_session_handle`'s raw-pointer C export (retain contract **+1**); its Android
  backend keeps its single `plane_data` direct-buffer block, texture preview included.
- `frust-native-widgets`'s Android backend — cached `JMethodID` + `call_method_unchecked` for hot
  per-frame setters, confined to one `# Safety` helper (`call_void_cached`); cold setters use the
  checked `NativeCtx::call_void`. Its Apple backend closes objc2's nullability-unannotated
  `unsafe` behind **safe** property wrappers, plus the `define_class!`/`extern_protocol!`
  registrations, `addTarget:action:` attach/detach, `apple_host::on_main`'s
  `MainThreadMarker::new_unchecked()`, and the alert/sheet controllers and `block2` handlers —
  each site `SAFETY`-noted. The sheet arm also resolves the shell's `FrustViewHost` class by
  name at runtime and sends it the untyped `acquireHostedSurface:` / `releaseHostedSurface:`
  class messages (selectors checked first, main thread).
- `frust-iap`'s `apple` backend — one untyped `msg_send![class, shared]` resolving the Swift
  glue's singleton by runtime-only class name, plus two `RcBlock` completion blocks receiving raw
  `NSString` pointers whose validity only the glue's contract establishes; each site is
  `SAFETY`-noted and `catch_unwind`-wrapped. Its `android` holds only two JNI
  `#[unsafe(no_mangle)]`.
- `frust-background-task`'s `apple` backend reads `UIBackgroundTaskInvalid`; its `android` holds
  only a JNI `#[unsafe(no_mangle)]`. `apple_long` (the iOS long task), `SAFETY`-noted:
  `unsafe impl Send for TaskHandle` (configured on the launch handler's thread before it is stored,
  messaged only on the main thread afterwards; elsewhere only atomic retain and release),
  `Retained::retain` of the launch handler's task (valid for the call), the handler registration
  (permitted identifier, the process's only one, a block capturing nothing), the request's build and
  submit (class looked up, live strings copied, handler registered first), the expiration handler
  (set while one thread uses the task; its capture is `Send + Sync`), the title update (live task,
  main thread), `setTaskCompletedWithSuccess` (once per task, on its only user) and the
  `UIBackgroundTaskInvalid` read. `android_long` holds only two JNI `#[unsafe(no_mangle)]` exports,
  `nativeOnLongTaskStop` and `nativeOnLongTaskRefused`.
- `frust-auth-session`'s `apple` backend — the `objc2-authentication-services` calls (the
  deprecated `ASWebAuthenticationSession` initializer, its setters, `-start`), the completion
  handler's raw `NSURL`/`NSError` derefs and error-domain `extern` static, the `define_class!`
  presentation-anchor class, one `MainThreadMarker::new_unchecked()`; each is `SAFETY`-noted, the
  completion body under `catch_unwind`. Its `android`, like `frust-iap`'s, holds only a JNI
  `#[unsafe(no_mangle)]`.
- `frust-permissions`'s `apple` backend — AVFoundation requests, `msg_send!` on `PHPhotoLibrary`,
  `NSBundle` usage-string reads, `UIApplication` open-settings, and the two derefs in the
  notification completion blocks (the `UNNotificationSettings` pointer and the nullable
  `NSError`), each `SAFETY`-noted; its `android`: a JNI `#[unsafe(no_mangle)]`.
- `frust-notifications`, the headless handler's registry (`background.rs`; compiled on Apple,
  Linux and Android targets): `background_handler!` emits an unmangled
  (`#[unsafe(no_mangle)]`) static `FRUST_NOTIFICATIONS_BACKGROUND_HANDLER` into the app crate,
  placed by `unsafe(link_section)` in `__DATA,__frust_bg` (Apple) or `frust_notif_bg` (Linux,
  Android); `linked_handler` places the empty slot `EMPTY` there, declares the section's `START`
  and `END` symbols in an `unsafe extern "C"` block and makes one `slice::from_raw_parts` read
  over the section. Invariant: only `EMPTY` and `background_handler!` write the section, and every
  entry is a `HandlerSlot` (`repr(transparent)` over one `Option<fn(BackgroundEvent)>`).
- `frust-notifications`'s `apple` backend, `SAFETY`-noted: the `define_class!` delegate and its
  `unsafe impl`s (`NSObject` base, no ivars or `Drop`; protocol signatures as declared, only
  thread-safe state touched, each completion handler called once), `msg_send![super(this), init]`
  (designated initializer, fresh allocation), `unsafe impl Send for ResponseHandler` (a heap copy
  of the response's completion block, called once, on the main queue), the pointer reads of the
  center's category set, pending-request array and delivered-notification array (each alive for
  its block), the two `UIBackgroundTaskInvalid` reads (a UIKit constant), `setUserInfo`
  (property-list types only: every key and value is an `NSString`), `Retained::cast_unchecked` of
  that immutable dictionary (only erases its types), the `NSCalendarIdentifierGregorian` `extern`
  static read (a Foundation constant), the `NSError` deref in the completion block (nil or alive
  for the block; only owned copies leave), the JSON `msg_send!`s (`dataUsingEncoding:`,
  `JSONObjectWithData:options:error:`, `UTF8String`, `isValidJSONObject:`,
  `dataWithJSONObject:options:error:`, `initWithData:encoding:`) and the `NSUserDefaults` ones
  (`standardUserDefaults`, `setObject:forKey:`, `stringArrayForKey:`, `boolForKey:`,
  `setBool:forKey:`).
- `frust-notifications`'s `android` backend holds only JNI `#[unsafe(no_mangle)]` exports, named
  `Java_dev_frust_notifications_..._nativeOn*`: `FrustNotificationsHost`'s `nativeOnTap`,
  `nativeOnActionTap` and `nativeOnBackgroundAction`, and, with `fcm`, `FrustNotificationsFcm`'s
  `nativeOnToken`, `nativeOnFailure` and `nativeOnTap` and `FrustNotificationsMessagingService`'s
  `nativeOnRemoteReceived` and `nativeOnBackgroundRemote`.
