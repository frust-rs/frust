//! Source-scan contract between `frust-notifications`' Rust side and its Android Kotlin,
//! because no cargo gate compiles Kotlin (only a real Gradle build does). A plain
//! `std::fs` scan with comment lines dropped, correct for the hand-written shapes these
//! files take.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const HOST: &str =
    "platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt";
const PROVIDER: &str =
    "platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsInitProvider.kt";
const RECEIVER: &str =
    "platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsReceiver.kt";
const ACTION_RECEIVER: &str =
    "platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsActionReceiver.kt";
const MANIFEST: &str = "platform/android/src/main/AndroidManifest.xml";
const GRADLE: &str = "platform/android/build.gradle.kts";
const CONSUMER_RULES: &str = "platform/android/consumer-rules.pro";
const RUST_ANDROID: &str = "src/android.rs";
const RUST_TYPES: &str = "src/types.rs";
const RUST_EVENT: &str = "src/event.rs";

const FCM_HOST: &str =
    "platform/android-fcm/src/main/kotlin/dev/frust/notifications/fcm/FrustNotificationsFcm.kt";
const FCM_SERVICE: &str = "platform/android-fcm/src/main/kotlin/dev/frust/notifications/fcm/FrustNotificationsMessagingService.kt";
const FCM_MANIFEST: &str = "platform/android-fcm/src/main/AndroidManifest.xml";
const FCM_GRADLE: &str = "platform/android-fcm/build.gradle.kts";
const FCM_CONSUMER_RULES: &str = "platform/android-fcm/consumer-rules.pro";

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// The file `rel` without its comment lines.
fn code(rel: &str) -> String {
    read(rel)
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The brace-matched body following the first occurrence of `signature` in `src`.
fn body<'a>(src: &'a str, signature: &str) -> &'a str {
    let start = index_of(src, signature);
    let open = start + index_of(&src[start..], "{");
    let mut depth = 0;
    for (offset, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open + 1..open + offset];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced body after `{signature}`");
}

fn index_of(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

fn jni_type(kotlin: &str) -> &'static str {
    match kotlin.trim().trim_end_matches('?') {
        "Context" => "Landroid/content/Context;",
        "String" => "Ljava/lang/String;",
        "Boolean" => "Z",
        "Int" => "I",
        "Long" => "J",
        other => panic!("no JNI type known for `{other}`"),
    }
}

/// The JNI signature of every `@JvmStatic` function of the host, by name.
fn kotlin_signatures(host: &str) -> BTreeMap<String, String> {
    host.split("@JvmStatic")
        .skip(1)
        .map(|rest| {
            let declaration = &rest[index_of(rest, "fun ") + "fun ".len()..];
            let open = index_of(declaration, "(");
            let close = index_of(declaration, ")");
            let params: String = declaration[open + 1..close]
                .split(',')
                .filter(|param| !param.trim().is_empty())
                .map(|param| jni_type(param.split_once(':').expect("a typed parameter").1))
                .collect();
            let after = declaration[close + 1..].lines().next().unwrap_or_default();
            let result = after.trim_start().strip_prefix(':').map_or("V", |ty| {
                jni_type(ty.split_whitespace().next().expect("a return type"))
            });
            (
                declaration[..open].to_owned(),
                format!("({params}){result}"),
            )
        })
        .collect()
}

/// The `jni_sig!` literal of the call `jni_str!("method")` names.
fn rust_signature<'a>(rust: &'a str, method: &str) -> &'a str {
    let call = &rust[index_of(rust, &format!("jni_str!(\"{method}\")"))..];
    let sig = &call[index_of(call, "jni_sig!(")..];
    sig.split('"').nth(1).expect("a signature literal")
}

/// `const NAME = <int>` (Kotlin) and `const NAME: jint = <int>;` (Rust), by name.
fn int_consts(src: &str) -> BTreeMap<&str, i32> {
    src.lines()
        .filter_map(|line| {
            let (_, declaration) = line.split_once("const ")?;
            let (name, value) = declaration.split_once('=')?;
            let name = name.trim().trim_start_matches("val ");
            let name = name.trim_end_matches(": jint");
            Some((name, value.trim().trim_end_matches(';').parse().ok()?))
        })
        .collect()
}

#[test]
fn every_jni_method_has_the_agreed_name_and_signature() {
    let kotlin = kotlin_signatures(&code(HOST));
    let text = "Ljava/lang/String;";
    let context = "Landroid/content/Context;";
    let note = text.repeat(8);
    let expected = [
        ("cancel", format!("({context}I)I")),
        ("cancelAll", format!("({context})I")),
        ("createChannel", format!("({context}{text}{text}I)I")),
        ("nativeOnActionTap", format!("(I{text}{text})V")),
        ("nativeOnBackgroundAction", format!("(I{text}{text}J)Z")),
        ("nativeOnTap", format!("(I{text})V")),
        ("schedule", format!("({context}I{note}ZJ)I")),
        ("setCategories", format!("({context}{text})I")),
        ("show", format!("({context}I{note})I")),
    ];
    let expected: BTreeMap<String, String> = expected
        .into_iter()
        .map(|(name, sig)| (name.to_owned(), sig))
        .collect();
    assert_eq!(kotlin, expected);

    let rust = code(RUST_ANDROID);
    for (method, signature) in &expected {
        if !method.starts_with("nativeOn") {
            assert_eq!(rust_signature(&rust, method), signature, "{method}");
        }
    }
}

/// The signatures cannot tell two strings apart, so the order is pinned by name.
#[test]
fn the_text_arguments_are_in_the_same_order_on_both_sides() {
    let host = code(HOST);
    let rust = code(RUST_ANDROID);
    let ordered = |src: &str, names: &[&str]| {
        let at: Vec<_> = names.iter().map(|name| index_of(src, name)).collect();
        assert!(at.is_sorted(), "{names:?} are at {at:?}");
    };
    for method in ["show", "schedule"] {
        ordered(
            &host[index_of(&host, &format!("fun {method}("))..],
            &[
                "title:",
                "body:",
                "payload:",
                "channel:",
                "smallIcon:",
                "category:",
                "tag:",
                "thread:",
            ],
        );
        ordered(
            &rust[index_of(&rust, &format!("jni_str!(\"{method}\")"))..],
            &[
                "text.title",
                "text.body",
                "text.payload",
                "text.channel",
                "text.small_icon",
                "text.category",
                "text.tag",
                "text.thread",
            ],
        );
    }
}

#[test]
fn the_class_and_the_export_match_the_kotlin_package_and_object() {
    let host = code(HOST);
    let rust = code(RUST_ANDROID);
    assert!(host.contains("package dev.frust.notifications\n"));
    assert!(host.contains("\nobject FrustNotificationsHost {"));
    assert!(host.contains("external fun nativeOnTap(id: Int, payload: String?)"));
    assert!(rust.contains(
        "const HOST_CLASS_BINARY: &str = \"dev.frust.notifications.FrustNotificationsHost\";"
    ));
    let export = &rust[index_of(
        &rust,
        "pub extern \"system\" fn Java_dev_frust_notifications_FrustNotificationsHost_nativeOnTap<",
    )..];
    assert!(export.contains("id: jint,\n    payload: JString<'local>,\n)"));
    assert!(code(GRADLE).contains("namespace = \"dev.frust.notifications\""));
}

#[test]
fn status_codes_are_the_same_on_both_sides() {
    let host = code(HOST);
    let rust = code(RUST_ANDROID);
    let (host, rust) = (int_consts(&host), int_consts(&rust));
    for name in [
        "OK",
        "PERMISSION_DENIED",
        "UNKNOWN_CHANNEL",
        "INVALID_CHANNEL",
    ] {
        assert!(rust.contains_key(name), "{name}");
        assert_eq!(host.get(name), rust.get(name), "{name}");
    }
    // Every code the Rust side does not name is a platform failure.
    assert!(!rust.values().any(|code| *code == host["FAILED"]));
}

/// `outcome` is compiled for Android only, so its arms are pinned by source.
#[test]
fn every_status_code_has_its_own_error() {
    let rust = code(RUST_ANDROID);
    let arms: Vec<_> = body(&rust, "fn outcome(")
        .lines()
        .filter_map(|line| line.trim().split_once(" => "))
        .collect();
    let expected = [
        ("OK", "Ok(())"),
        (
            "PERMISSION_DENIED",
            "Err(NotificationError::PermissionDenied)",
        ),
        ("UNKNOWN_CHANNEL", "Err(NotificationError::UnknownChannel("),
        ("INVALID_CHANNEL", "Err(NotificationError::Invalid("),
        ("_", "Err(NotificationError::Platform("),
    ];
    assert_eq!(arms.len(), expected.len(), "{arms:?}");
    for ((status, result), (name, error)) in arms.into_iter().zip(expected) {
        assert_eq!(status, name);
        assert!(result.starts_with(error), "{status} => {result}");
    }
}

/// A tap may start the process, before a surface installs `frust_plugin`'s handles.
#[test]
fn the_tap_export_does_not_use_the_platform_handles() {
    let rust = code(RUST_ANDROID);
    let export = body(&rust, "_nativeOnTap<");
    assert!(export.contains("crate::event::tap("));
    assert!(!export.contains("frust_plugin") && !export.contains("call_host"));
}

#[test]
fn a_tap_is_looked_for_after_create_and_on_resume_and_then_removed() {
    let host = code(HOST);
    let observer = body(
        &host,
        "val tapObserver = object : Application.ActivityLifecycleCallbacks",
    );
    // `onActivityCreated` runs before the native library is loaded.
    assert!(
        observer
            .contains("onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit")
    );
    for call in [
        "deliverTap(activity, recreated = savedInstanceState != null)",
        "onActivityResumed(activity: Activity) = deliverTap(activity, recreated = false)",
    ] {
        assert!(observer.contains(call), "{call}");
    }
    let deliver = body(&host, "fun deliverTap(");
    assert!(deliver.contains("FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY"));
    let report = index_of(deliver, "nativeOnTap(");
    for extra in ["EXTRA_TAP_ID", "EXTRA_TAP_PAYLOAD"] {
        // Removed after the report, so a missing library leaves the tap for the resume.
        assert!(report < index_of(deliver, &format!("removeExtra({extra})")));
    }
}

#[test]
fn a_firing_alarm_never_reaches_rust() {
    assert!(code(RECEIVER).contains("FrustNotificationsHost.fire("));
    let host = code(HOST);
    for function in ["fun fire(", "fun check(", "fun post(", "fun rearm("] {
        assert!(!body(&host, function).contains("native"), "{function}");
    }
}

#[test]
fn alarms_are_inexact_and_every_pending_intent_is_immutable() {
    let host = code(HOST);
    assert!(host.contains("setAndAllowWhileIdle("));
    assert!(!host.contains("setExact"));
    let intents = host.matches("PendingIntent.get").count();
    // The content tap, the alarm, and a foreground and a background action.
    assert_eq!(intents, 4);
    assert_eq!(
        host.matches("PendingIntent.FLAG_IMMUTABLE").count(),
        intents
    );
}

#[test]
fn the_manifest_declares_the_three_components_and_no_permission() {
    let manifest = read(MANIFEST);
    for forbidden in ["uses-permission", "POST_NOTIFICATIONS", "EXACT_ALARM"] {
        assert!(!manifest.contains(forbidden), "{forbidden}");
    }
    for (tag, class) in [
        ("<provider", "FrustNotificationsInitProvider"),
        ("<receiver", "FrustNotificationsReceiver"),
        ("<receiver", "FrustNotificationsActionReceiver"),
    ] {
        let name = format!("android:name=\"dev.frust.notifications.{class}\"");
        let element = &manifest[manifest[..index_of(&manifest, &name)]
            .rfind(tag)
            .unwrap_or_else(|| panic!("no {tag} for {class}"))..];
        let element = &element[..index_of(element, "/>")];
        assert!(element.contains(&name), "{class}");
        assert!(element.contains("android:exported=\"false\""), "{class}");
    }
    assert!(manifest.contains("android:authorities=\"${applicationId}.frustnotificationsinit\""));
    assert!(code(PROVIDER).contains("class FrustNotificationsInitProvider : ContentProvider()"));
    assert!(code(RECEIVER).contains("class FrustNotificationsReceiver : BroadcastReceiver()"));
}

#[test]
fn keep_rules_cover_every_class_reached_by_name() {
    let rules = read(CONSUMER_RULES);
    for class in [
        "FrustNotificationsHost",
        "FrustNotificationsInitProvider",
        "FrustNotificationsReceiver",
    ] {
        let rule = format!("-keep class dev.frust.notifications.{class} {{ *; }}");
        assert!(rules.contains(&rule), "{rule}");
    }
}

/// The `fcm` module of the Rust side, and what precedes it.
fn rust_fcm_split(rust: &str) -> (&str, &str) {
    rust.split_at(index_of(rust, "#[cfg(feature = \"fcm\")]\nmod fcm {"))
}

#[test]
fn every_fcm_jni_method_has_the_agreed_name_and_signature() {
    let kotlin = kotlin_signatures(&code(FCM_HOST));
    let expected = [
        (
            "configure",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
        ),
        ("deleteToken", "(Landroid/content/Context;)I"),
        ("nativeOnFailure", "(Ljava/lang/String;)V"),
        ("nativeOnTap", "(Ljava/lang/String;)V"),
        ("nativeOnToken", "(Ljava/lang/String;)V"),
        ("requestToken", "(Landroid/content/Context;)I"),
    ];
    let found: Vec<_> = kotlin
        .iter()
        .map(|(name, sig)| (name.as_str(), sig.as_str()))
        .collect();
    assert_eq!(found, expected);

    let rust = code(RUST_ANDROID);
    let (_, fcm) = rust_fcm_split(&rust);
    for (method, signature) in expected {
        if let Some(event) = method.strip_prefix("nativeOn") {
            let export = &fcm[index_of(
                fcm,
                &format!("Java_dev_frust_notifications_fcm_FrustNotificationsFcm_nativeOn{event}<"),
            )..];
            let params = &export[index_of(export, "(")..index_of(export, "{")];
            let strings = params.matches("JString<'local>").count();
            assert_eq!(strings, 1, "{method}");
            assert_eq!(params.matches(": ").count(), 3, "{method}: {params}");
        } else {
            assert_eq!(rust_signature(fcm, method), signature, "{method}");
        }
    }
}

/// The signature cannot tell the four strings apart, so the order is pinned by name.
#[test]
fn the_firebase_options_are_in_the_same_order_on_both_sides() {
    let host = code(FCM_HOST);
    let rust = code(RUST_ANDROID);
    let ordered = |src: &str, names: [&str; 4]| {
        let at = names.map(|name| index_of(src, name));
        assert!(at.is_sorted(), "{names:?} are at {at:?}");
    };
    ordered(
        &host[index_of(&host, "fun configure(")..],
        ["applicationId:", "projectId:", "apiKey:", "senderId:"],
    );
    ordered(
        &rust[index_of(&rust, "jni_str!(\"configure\")")..],
        ["&application_id", "&project_id", "&api_key", "&sender_id"],
    );
}

#[test]
fn the_fcm_class_name_and_status_codes_match() {
    let host = code(FCM_HOST);
    let rust = code(RUST_ANDROID);
    assert!(host.contains("package dev.frust.notifications.fcm\n"));
    assert!(host.contains("\nobject FrustNotificationsFcm {"));
    assert!(code(FCM_GRADLE).contains("namespace = \"dev.frust.notifications.fcm\""));
    assert!(rust.contains(
        "const FCM_HOST_CLASS_BINARY: &str = \"dev.frust.notifications.fcm.FrustNotificationsFcm\";"
    ));
    let (kotlin, base, rust) = (int_consts(&host), code(HOST), int_consts(&rust));
    let base = int_consts(&base);
    assert_eq!(kotlin["OK"], rust["OK"]);
    assert_eq!(kotlin["FAILED"], base["FAILED"]);
    assert!(!rust.values().any(|code| *code == kotlin["FAILED"]));
}

/// Without the feature the library exports no Firebase symbol and looks no class up.
#[test]
fn everything_firebase_is_behind_the_feature() {
    let rust = code(RUST_ANDROID);
    let (base, fcm) = rust_fcm_split(&rust);
    assert!(!base.contains("_fcm_") && !base.contains(".fcm."));
    assert_eq!(fcm.matches("pub extern \"system\" fn ").count(), 5);
    for rel in [HOST, PROVIDER, RECEIVER, ACTION_RECEIVER, GRADLE] {
        assert!(!read(rel).to_lowercase().contains("firebase"), "{rel}");
    }
}

/// Firebase may call before a surface installs `frust_plugin`'s handles.
#[test]
fn the_fcm_exports_do_not_use_the_platform_handles() {
    let rust = code(RUST_ANDROID);
    let (_, fcm) = rust_fcm_split(&rust);
    let exports = &fcm[index_of(fcm, "fn receive<")..];
    for call in ["event::fcm_token", "event::fcm_failed", "event::tap("] {
        assert!(exports.contains(call), "{call}");
    }
    assert!(!exports.contains("frust_plugin") && !exports.contains("FCM_HOST"));
}

/// Creating the default Firebase app twice throws.
#[test]
fn an_existing_firebase_app_is_reused_and_auto_init_is_left_alone() {
    let host = code(FCM_HOST);
    let configure = body(&host, "guarded(\"configure\")");
    assert!(
        index_of(configure, "FirebaseApp.getApps(context)")
            < index_of(configure, "FirebaseApp.initializeApp(")
    );
    for source in [&host, &code(FCM_SERVICE), &read(FCM_MANIFEST)] {
        assert!(!source.contains("setAutoInitEnabled"));
        assert!(!source.contains("isAutoInitEnabled"));
        assert!(!source.contains("auto_init_enabled"));
    }
}

#[test]
fn a_firebase_tap_is_reported_once_and_carries_the_remote_id() {
    let host = code(FCM_HOST);
    let deliver = body(&host, "fun deliverTap(");
    assert!(deliver.contains("FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY"));
    // Marked after the report, so a missing library leaves the tap for the resume.
    assert!(index_of(deliver, "nativeOnTap(") < index_of(deliver, "putExtra(EXTRA_TAP_SEEN"));

    let rust = code(RUST_ANDROID);
    assert!(rust.contains("crate::event::tap(NotificationId::REMOTE, Some(payload))"));
    assert!(code(RUST_TYPES).contains("const REMOTE: Self = Self(i32::MIN);"));
    assert!(code(FCM_SERVICE).contains("const val REMOTE_ID = Int.MIN_VALUE"));
}

#[test]
fn a_foreground_message_is_not_posted_after_unregistering() {
    let service = code(FCM_SERVICE);
    let received = body(&service, "fun onMessageReceived(");
    assert!(
        index_of(received, "if (FrustNotificationsFcm.isUnregistered) return")
            < index_of(received, "post(")
    );
    assert!(
        index_of(received, "if (FrustNotificationsFcm.isUnregistered) return")
            < index_of(received, "nativeOn")
    );
    assert!(body(&service, "private fun post(").contains("FrustNotificationsHost.show("));
}

/// The base module looks the name up as it is, and logs one it does not find.
#[test]
fn the_icon_a_sender_names_is_checked_before_the_base_module_gets_it() {
    let service = code(FCM_SERVICE);
    assert_eq!(service.matches("block.icon").count(), 1);
    assert!(service.contains("block.icon?.takeIf(::isDrawable)"));
    let check = &service[index_of(&service, "fun isDrawable(")..];
    assert!(index_of(check, "RESOURCE_NAME.matches(name) &&") < index_of(check, "getIdentifier("));
    assert!(service.contains("Regex(\"[0-9]*[a-z_][a-z0-9_]*\")"));
}

#[test]
fn a_failed_token_deletion_is_reported_although_the_app_unregistered() {
    let host = code(FCM_HOST);
    let delete = body(&host, "guarded(\"deleteToken\")");
    assert!(delete.contains("report(context, \"the FCM token could not be deleted\", error)"));
    let report = body(&host, "fun report(");
    assert!(report.contains("nativeOnFailure(") && !report.contains("unregistered"));
}

/// Rust tells a failed deletion from a failed registration by this prefix.
#[test]
fn the_deletion_failure_prefix_is_the_same_on_both_sides() {
    let rust = code(RUST_EVENT);
    let declaration = "const FCM_DELETE_FAILED_PREFIX: &str = \"";
    let value = &rust[index_of(&rust, declaration) + declaration.len()..];
    let prefix = &value[..index_of(value, "\";")];
    let host = code(FCM_HOST);
    let delete = body(&host, "guarded(\"deleteToken\")");
    assert!(delete.contains(&format!("report(context, \"{prefix}\", error)")));
    // `report` starts the message with that text, and nothing else uses it.
    assert!(host.contains("nativeOnFailure(\"$what: "));
    assert_eq!(host.matches(prefix).count(), 1);
}

/// The arguments of every `Log` call in `source`, split at the top-level commas.
fn log_calls(source: &str) -> Vec<Vec<String>> {
    let mut calls = Vec::new();
    for (start, _) in source.match_indices("Log.") {
        let call = &source[start..];
        let mut args = vec![String::new()];
        let (mut depth, mut quoted, mut escaped) = (0_u32, false, false);
        for c in call[index_of(call, "(") + 1..].chars() {
            if quoted {
                quoted = escaped || c != '"';
                escaped = !escaped && c == '\\';
            } else if c == '"' {
                quoted = true;
            } else if matches!(c, '(' | '[' | '{') {
                depth += 1;
            } else if matches!(c, ')' | ']' | '}') {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if c == ',' && depth == 0 {
                args.push(String::new());
                continue;
            }
            if let Some(arg) = args.last_mut() {
                arg.push(c);
            }
        }
        let args = args.iter().map(|arg| arg.trim().to_owned());
        // A trailing comma leaves an empty last piece.
        calls.push(args.filter(|arg| !arg.is_empty()).collect());
    }
    calls
}

/// The text of an exception may quote an option or a token.
#[test]
fn the_fcm_module_logs_no_exception_text() {
    let host = code(FCM_HOST);
    assert_eq!(host.matches("reason(context, error)").count(), 1);
    assert!(host.contains("nativeOnFailure(\"$what: ${reason(context, error)}\")"));
    // All a message may interpolate: a fixed text, a status code, a class name.
    const ALLOWED: [&str; 4] = [
        "$what",
        "$status",
        "${e.javaClass.name}",
        "${error?.javaClass?.name}",
    ];
    for source in [&host, &code(FCM_SERVICE)] {
        for forbidden in ["printStackTrace", "println(", "android.util.Log."] {
            assert!(!source.contains(forbidden), "{forbidden}");
        }
        let calls = log_calls(source);
        assert!(!calls.is_empty());
        for args in calls {
            // A tag and one string literal, so no `Throwable` can be passed.
            let [tag, message] = args.as_slice() else {
                panic!("a log call takes a tag and a message: {args:?}");
            };
            assert!(tag == "LOG_TAG" || tag == "\"frust\"", "{args:?}");
            let text = message
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .filter(|text| !text.contains('"'));
            let Some(text) = text else {
                panic!("a log message is one string literal: {message}");
            };
            let rest = ALLOWED
                .iter()
                .fold(text.to_owned(), |text, allowed| text.replace(allowed, ""));
            assert!(!rest.contains('$'), "{message}");
        }
    }
}

#[test]
fn the_fcm_manifest_declares_an_unexported_service_and_no_permission() {
    let manifest = read(FCM_MANIFEST);
    for forbidden in [
        "uses-permission",
        "<meta-data",
        "tools:node",
        "android:priority",
    ] {
        assert!(!manifest.contains(forbidden), "{forbidden}");
    }
    let service = &manifest[index_of(&manifest, "<service")..index_of(&manifest, "</service>")];
    assert!(service.contains(
        "android:name=\"dev.frust.notifications.fcm.FrustNotificationsMessagingService\""
    ));
    assert!(service.contains("<action android:name=\"com.google.firebase.MESSAGING_EVENT\" />"));
    assert_eq!(manifest.matches("android:exported=").count(), 2);
    assert_eq!(manifest.matches("android:exported=\"false\"").count(), 2);
    assert!(service.contains("android:exported=\"false\""));
    assert!(
        code(FCM_SERVICE)
            .contains("class FrustNotificationsMessagingService : FirebaseMessagingService()")
    );
    assert!(code(FCM_HOST).contains("class FrustNotificationsFcmInitProvider : ContentProvider()"));
    assert!(manifest.contains(
        "android:name=\"dev.frust.notifications.fcm.FrustNotificationsFcmInitProvider\""
    ));
}

#[test]
fn the_firebase_library_is_pinned_exactly() {
    let gradle = code(FCM_GRADLE);
    assert!(gradle.contains("implementation(\"com.google.firebase:firebase-messaging:26.0.3\")"));
    assert!(!gradle.contains("google-services") && !gradle.contains("platform("));
}

#[test]
fn fcm_keep_rules_cover_every_class_reached_by_name() {
    let rules = read(FCM_CONSUMER_RULES);
    for class in [
        "FrustNotificationsFcm",
        "FrustNotificationsFcmInitProvider",
        "FrustNotificationsMessagingService",
    ] {
        let rule = format!("-keep class dev.frust.notifications.fcm.{class} {{ *; }}");
        assert!(rules.contains(&rule), "{rule}");
    }
}

/// Android 12 forbids a receiver or service to start an Activity for a notification tap.
#[test]
fn no_receiver_or_service_starts_an_activity() {
    for rel in [ACTION_RECEIVER, RECEIVER, FCM_SERVICE] {
        let source = code(rel);
        for forbidden in [
            "startActivity",
            "startActivities",
            "getActivity",
            "getLaunchIntentForPackage",
            "launchIntent",
            ".send(",
        ] {
            assert!(!source.contains(forbidden), "{rel}: {forbidden}");
        }
    }
    let host = code(HOST);
    assert!(!host.contains("startActivity") && !host.contains(".send("));
    // What the action receiver calls in the host.
    for function in [
        "fun cancelActedOn(",
        "fun runBackgroundAction(",
        "fun fire(",
    ] {
        let body = body(&host, function);
        assert!(!body.contains("Activity") && !body.contains("launchIntent"));
    }
}

#[test]
fn a_foreground_action_opens_the_launcher_and_a_background_one_is_broadcast() {
    let host = code(HOST);
    let action = &host[index_of(&host, "fun actionIntent(")..];
    let action = &action[..index_of(action, "fun cancelActedOn(")];
    assert!(action.contains("Intent(context, FrustNotificationsActionReceiver::class.java)"));
    assert!(action.contains("launchIntent(context, id, payload)"));
    let choice = &action[index_of(action, "return if (button.foreground) {")..];
    assert!(index_of(choice, "PendingIntent.getActivity(") < index_of(choice, "} else {"));
    assert!(index_of(choice, "} else {") < index_of(choice, "PendingIntent.getBroadcast("));
    let post = body(&host, "fun post(");
    assert!(post.contains("setAuthenticationRequired(button.authenticationRequired)"));
    assert!(host.contains("const val MAX_ACTIONS = 3"));
    let deliver = body(&host, "fun deliverTap(");
    assert!(index_of(deliver, "cancelActedOn(") < index_of(deliver, "nativeOnActionTap("));
}

/// The keys the host writes into an intent or a file are the ones it reads back.
#[test]
fn the_categories_are_written_and_read_with_the_same_names() {
    let host = code(HOST);
    let rust = code(RUST_ANDROID);
    for name in ["id", "title", "foreground", "authentication", "keeps"] {
        assert!(rust.contains(&format!("\"{name}\":{{}}")), "{name}");
        assert!(host.contains(&format!("(\"{name}\")")), "{name}");
    }
    assert!(rust.contains("\"actions\":{}") && host.contains("getJSONArray(\"actions\")"));
    // `cancel_all` clears the schedules' file; the categories are in another.
    assert!(!body(&host, "fun cancelAll(").contains("CATEGORY_PREFS_FILE"));
}

#[test]
fn a_background_action_loads_the_library_off_the_main_thread_and_finishes() {
    let receiver = code(ACTION_RECEIVER);
    let receive = body(&receiver, "fun onReceive(");
    let order = [
        "goAsync()",
        "Thread(",
        "postsBeforeAction(",
        "FrustNativeLibrary.ensureLoaded(",
        "runBackgroundAction(",
        "if (completed) FrustNotificationsHost.cancelActedOn(app, intent, posts)",
        "pending.finish()",
    ]
    .map(|step| index_of(receive, step));
    assert!(order.is_sorted(), "{order:?}");
    // Nothing else in the receiver cancels.
    assert_eq!(receiver.matches("cancelActedOn(").count(), 1);
    for source in [&receiver, &code(FCM_SERVICE)] {
        assert!(source.contains("const val BUDGET_MILLIS = 9_000L"));
        assert!(source.contains("catch (e: UnsatisfiedLinkError)"));
    }
    // The messaging module has no dependency on the embedding.
    assert!(code(HOST).contains("= FrustNativeLibrary.ensureLoaded(context)"));
    let service = code(FCM_SERVICE);
    assert!(service.contains("FrustNotificationsHost.ensureLibraryLoaded(applicationContext)"));
    assert!(!service.contains("FrustNativeLibrary"));
    let rust = code(RUST_ANDROID);
    for export in ["_nativeOnActionTap<", "_nativeOnBackgroundAction<"] {
        let export = body(&rust, export);
        assert!(!export.contains("frust_plugin") && !export.contains("call_host"));
    }
}

#[test]
fn the_messaging_natives_match_their_exports() {
    let service = code(FCM_SERVICE);
    let rust = code(RUST_ANDROID);
    let (base, fcm) = rust_fcm_split(&rust);
    assert!(!base.contains("MessagingService"));
    for (method, declaration, params) in [
        (
            "nativeOnRemoteReceived",
            "(data: String, title: String?, body: String?)",
            "data: JString<'local>,\n        title: JString<'local>,\n        body: JString<'local>,",
        ),
        (
            "nativeOnBackgroundRemote",
            "(data: String, budgetMillis: Long)",
            "data: JString<'local>,\n        budget_millis: jlong,",
        ),
    ] {
        assert!(service.contains(&format!("private external fun {method}{declaration}")));
        let export = &fcm[index_of(
            fcm,
            &format!(
                "Java_dev_frust_notifications_fcm_FrustNotificationsMessagingService_{method}<"
            ),
        )..];
        assert!(export[..index_of(export, "{")].contains(params), "{method}");
    }
}

#[test]
fn the_reserved_data_keys_are_the_same_on_both_sides() {
    let service = code(FCM_SERVICE);
    let types = code(RUST_TYPES);
    for name in ["TITLE", "BODY", "CATEGORY", "TAG", "CHANNEL"] {
        let key = format!("frust.notifications.{}", name.to_lowercase());
        assert!(service.contains(&format!("const val DATA_KEY_{name} = \"{key}\"")));
        assert!(types.contains(&format!("pub const DATA_KEY_{name}: &str = \"{key}\";")));
    }
}

/// Pending intents built on the launch intent differ by request code alone, and two
/// texts may share a hash (`chat/Aa` and `chat/BB` do).
#[test]
fn request_codes_come_from_a_persisted_counter_not_from_a_hash() {
    let host = code(HOST);
    assert!(!host.contains("hashCode"));
    let allocate = body(&host, "fun requestCode(");
    assert!(allocate.contains("if (identity.contains(key)) return identity.getInt(key, 0)"));
    assert!(allocate.contains("identity.getInt(NEXT_CODE_KEY, FIRST_CODE)"));
    assert!(allocate.contains("putInt(NEXT_CODE_KEY, blockAfter(block)).commit()"));
    assert!(body(&host, "fun contentIntent(").contains("requestCode(context, slot, 0)"));
    assert!(host.contains("val code = requestCode(context, slot, number)"));
    assert!(host.contains("const val CODES_PER_SLOT = MAX_ACTIONS + 1"));
}

#[test]
fn every_pending_intent_carries_the_token_and_an_action_is_checked_for_it() {
    let host = code(HOST);
    let put = "putExtra(EXTRA_TOKEN, token(context))";
    // The launch intent (content tap and foreground action), a background action and
    // the alarm.
    assert_eq!(host.matches(put).count(), 3);
    assert!(body(&host, "fun launchIntent(").contains(put));
    let action = &host[index_of(&host, "fun actionIntent(")..];
    assert!(action[..index_of(action, "fun cancelActedOn(")].contains(put));
    let alarm = &host[index_of(&host, "fun alarmIntent(")..];
    assert!(alarm[..index_of(alarm, "fun forget(")].contains(put));

    let deliver = body(&host, "fun deliverTap(");
    let report = index_of(deliver, "nativeOnActionTap(");
    for check in [
        "hasToken(activity, intent) &&",
        "intent.getBooleanExtra(EXTRA_FOREGROUND, false)",
        "cancelActedOn(",
    ] {
        assert!(index_of(deliver, check) < report, "{check}");
    }
    assert!(host.contains("intent.hasExtra(EXTRA_ACTION_ID) && hasToken(context, intent)"));
    let receiver = code(ACTION_RECEIVER);
    let receive = body(&receiver, "fun onReceive(");
    assert!(index_of(receive, "isAction(app, intent)) return") < index_of(receive, "goAsync()"));
}

#[test]
fn a_post_prunes_the_slots_that_are_neither_shown_nor_pending() {
    let host = code(HOST);
    assert!(body(&host, "fun post(").contains("prune(context)"));
    assert!(!body(&host, "fun post(").contains("commit()"));
    let prune = body(&host, "fun prune(");
    for source in [
        "activeNotifications",
        "pendingIds(",
        "TAGGED_KEY_PREFIX",
        "CODE_KEY_PREFIX",
    ] {
        assert!(prune.contains(source), "{source}");
    }
}

/// `notify` is asynchronous, so the active list may not show a post made a moment ago.
#[test]
fn pruning_spares_a_slot_that_was_just_posted() {
    let host = code(HOST);
    assert!(host.contains("private const val JUST_POSTED_MS = "));
    let post = body(&host, "fun post(");
    let stamp = index_of(post, "SystemClock.elapsedRealtime()");
    assert!(index_of(post, ".notify(") < stamp && stamp < index_of(post, "prune(context)"));
    let prune = body(&host, "fun prune(");
    assert!(prune.contains("now - it.at < JUST_POSTED_MS"));
}

/// A count per slot would restart once the slot is pruned, and could then repeat.
#[test]
fn the_value_compared_across_a_handler_run_never_repeats() {
    let host = code(HOST);
    assert!(body(&host, "fun post(").contains("Post(++lastSequence,"));
    // Only ever incremented: its declaration is the one assignment.
    assert_eq!(host.matches("lastSequence = ").count(), 1);
    assert!(host.contains("private var lastSequence = 0L"));
    assert!(!host.contains("posts.keys.retainAll") && !host.contains("postsTo(slot) + 1"));
    assert!(host.contains("posts[codeKey(slot)]?.sequence"));
}

/// The app may replace its categories while a notification with their buttons is shown.
#[test]
fn a_foreground_action_is_marked_when_built_and_does_not_need_the_stored_categories() {
    let host = code(HOST);
    let marker = "putExtra(EXTRA_FOREGROUND, true)";
    assert_eq!(host.matches(marker).count(), 1);
    let action = &host[index_of(&host, "fun actionIntent(")..];
    let action = &action[..index_of(action, "fun cancelActedOn(")];
    // On the launcher's intent only, not on the background broadcast.
    assert!(index_of(action, "launchIntent(context, id, payload)") < index_of(action, marker));
    assert!(index_of(action, marker) < index_of(action, "Intent(context, FrustNotifications"));
    let deliver = body(&host, "fun deliverTap(");
    assert!(deliver.contains("intent.getBooleanExtra(EXTRA_FOREGROUND, false)"));
    assert!(!deliver.contains("buttons(") && !deliver.contains("CATEGOR"));
}

/// The receiver cancels on this answer, so both sides must declare it.
#[test]
fn the_background_action_native_answers_whether_the_handler_completed() {
    let host = code(HOST);
    let declaration = &host[index_of(&host, "external fun nativeOnBackgroundAction(")..];
    assert!(declaration[index_of(declaration, ")")..].starts_with("): Boolean"));
    let rust = code(RUST_ANDROID);
    let export = &rust[index_of(&rust, "_nativeOnBackgroundAction<")..];
    assert!(export[..index_of(export, "{")].contains("budget_millis: jlong,\n) -> jboolean"));
    assert!(body(&rust, "fn run_background(").contains("outcome == BackgroundOutcome::Completed"));
}
