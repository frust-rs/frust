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
const MANIFEST: &str = "platform/android/src/main/AndroidManifest.xml";
const GRADLE: &str = "platform/android/build.gradle.kts";
const CONSUMER_RULES: &str = "platform/android/consumer-rules.pro";
const RUST_ANDROID: &str = "src/android.rs";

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
    let note = text.repeat(5);
    let expected = [
        ("cancel", format!("({context}I)I")),
        ("cancelAll", format!("({context})I")),
        ("createChannel", format!("({context}{text}{text}I)I")),
        ("nativeOnTap", format!("(I{text})V")),
        ("schedule", format!("({context}I{note}ZJ)I")),
        ("show", format!("({context}I{note})I")),
    ];
    let expected: BTreeMap<String, String> = expected
        .into_iter()
        .map(|(name, sig)| (name.to_owned(), sig))
        .collect();
    assert_eq!(kotlin, expected);

    let rust = code(RUST_ANDROID);
    for (method, signature) in &expected {
        if method != "nativeOnTap" {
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
            &["title:", "body:", "payload:", "channel:", "smallIcon:"],
        );
        ordered(
            &rust[index_of(&rust, &format!("jni_str!(\"{method}\")"))..],
            &[
                "text.title",
                "text.body",
                "text.payload",
                "text.channel",
                "text.small_icon",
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
    assert_eq!(intents, 2);
    assert_eq!(
        host.matches("PendingIntent.FLAG_IMMUTABLE").count(),
        intents
    );
}

#[test]
fn the_manifest_declares_the_two_components_and_no_permission() {
    let manifest = read(MANIFEST);
    for forbidden in ["uses-permission", "POST_NOTIFICATIONS", "EXACT_ALARM"] {
        assert!(!manifest.contains(forbidden), "{forbidden}");
    }
    for (tag, class) in [
        ("<provider", "FrustNotificationsInitProvider"),
        ("<receiver", "FrustNotificationsReceiver"),
    ] {
        let element = &manifest[index_of(&manifest, tag)..];
        let element = &element[..index_of(element, "/>")];
        assert!(element.contains(&format!("android:name=\"dev.frust.notifications.{class}\"")));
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
