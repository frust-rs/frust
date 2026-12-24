//! Source-scan contract between `frust-share`'s Rust side and its Android Kotlin, because
//! no cargo gate compiles Kotlin (only a real Gradle build does). A plain `std::fs` scan
//! with comment lines dropped, correct for the hand-written shapes these files take.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const HOST: &str = "platform/android/src/main/kotlin/dev/frust/share/FrustShareHost.kt";
const RECEIVER: &str =
    "platform/android/src/main/kotlin/dev/frust/share/FrustShareResultReceiver.kt";
const MANIFEST: &str = "platform/android/src/main/AndroidManifest.xml";
const CONSUMER_RULES: &str = "platform/android/consumer-rules.pro";
const RUST_ANDROID: &str = "src/android.rs";
/// Holds the `requests` module: the result kinds and what the host's codes mean.
const RUST_ROOT: &str = "src/lib.rs";

/// The one Kotlin function Rust implements.
const NATIVE: &str = "nativeOnShareResult";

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

fn index_of(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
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

/// The types of a `name: Type, ...` parameter list, in order.
fn param_types(params: &str) -> impl Iterator<Item = &str> {
    params
        .split(',')
        .filter(|param| !param.trim().is_empty())
        .map(|param| param.split_once(':').expect("a typed parameter").1.trim())
}

fn jni_type(kotlin: &str) -> &'static str {
    match kotlin.trim_end_matches('?') {
        "Context" => "Landroid/content/Context;",
        "String" => "Ljava/lang/String;",
        "Array<String>" => "[Ljava/lang/String;",
        "Int" => "I",
        "Long" => "J",
        other => panic!("no JNI type known for `{other}`"),
    }
}

/// The JNI signature of every `@JvmStatic` function of the host, by name.
fn kotlin_signatures(host: &str) -> BTreeMap<&str, String> {
    host.split("@JvmStatic")
        .skip(1)
        .map(|rest| {
            let declaration = &rest[index_of(rest, "fun ") + "fun ".len()..];
            let open = index_of(declaration, "(");
            let close = index_of(declaration, ")");
            let params: String = param_types(&declaration[open + 1..close])
                .map(jni_type)
                .collect();
            let after = declaration[close + 1..].lines().next().unwrap_or_default();
            let result = after.trim_start().strip_prefix(':').map_or("V", |ty| {
                jni_type(ty.split_whitespace().next().expect("a return type"))
            });
            (&declaration[..open], format!("({params}){result}"))
        })
        .collect()
}

/// The first string literal after `from` in `src`.
fn literal_after<'a>(src: &'a str, from: &str) -> &'a str {
    let rest = &src[index_of(src, from)..];
    rest.split('"').nth(1).expect("a string literal")
}

/// Every host method the Rust side calls, with the signature string it uses.
fn rust_calls(rust: &str) -> BTreeMap<&str, &str> {
    rust.split("call_static_method(")
        .skip(1)
        // The other static call is `Intent.createChooser`, on a class it names.
        .filter(|call| call.trim_start().starts_with("class,"))
        .map(|call| {
            (
                literal_after(call, "jni_str!("),
                literal_after(call, "jni_sig!("),
            )
        })
        .collect()
}

/// `const val NAME = <int>` (Kotlin) and `const NAME: i32 = <int>;` (Rust), by name.
fn int_consts(src: &str) -> BTreeMap<&str, i32> {
    src.lines()
        .filter_map(|line| {
            let (_, declaration) = line.split_once("const ")?;
            let (name, value) = declaration.split_once('=')?;
            let name = name.trim().trim_start_matches("val ");
            let name = name.trim_end_matches(": i32");
            Some((name, value.trim().trim_end_matches(';').parse().ok()?))
        })
        .collect()
}

/// The manifest element declaring `class`, up to its first `>`; its tag must be `tag`.
fn element<'a>(manifest: &'a str, tag: &str, class: &str) -> &'a str {
    let name = format!("android:name=\"dev.frust.share.{class}\"");
    let at = index_of(manifest, &name);
    let start = manifest[..at].rfind('<').expect("an open tag");
    let element = &manifest[start..];
    assert!(element.starts_with(tag), "{class} is not a {tag}");
    &element[..index_of(element, ">")]
}

#[test]
fn every_host_method_rust_calls_exists_with_its_signature() {
    let host = code(HOST);
    let kotlin = kotlin_signatures(&host);
    let rust = code(RUST_ANDROID);
    let calls = rust_calls(&rust);
    assert_eq!(
        calls.keys().copied().collect::<Vec<_>>(),
        ["shareFiles", "shareFilesForResult", "shareTextForResult"]
    );
    for (method, signature) in calls {
        assert_eq!(
            kotlin.get(method).map(String::as_str),
            Some(signature),
            "{method}"
        );
    }
}

#[test]
fn the_native_method_and_the_rust_export_agree() {
    let host = code(HOST);
    assert!(host.contains("package dev.frust.share\n"));
    assert!(host.contains("object FrustShareHost {"));
    assert_eq!(host.matches("external fun ").count(), 1);
    assert!(host.contains(&format!("external fun {NATIVE}(")));

    let rust = code(RUST_ANDROID);
    let export = format!(
        "#[unsafe(no_mangle)]\n\
         pub extern \"system\" fn Java_dev_frust_share_FrustShareHost_{NATIVE}<"
    );
    let declaration = &rust[index_of(&rust, &export) + export.len()..];
    let open = index_of(declaration, "(");
    let close = index_of(declaration, "\n)");
    assert!(declaration[close..].starts_with("\n) {"), "returns nothing");
    let mut types = param_types(&declaration[open + 1..close]);
    assert_eq!(types.next(), Some("EnvUnowned<'local>"));
    // The receiver of a `@JvmStatic` function is its class.
    assert_eq!(types.next(), Some("JClass<'local>"));
    let params: String = types
        .map(|ty| match ty {
            "jlong" => "J",
            "jint" => "I",
            "JString<'local>" => "Ljava/lang/String;",
            other => panic!("no JNI type known for `{other}`"),
        })
        .collect();
    assert_eq!(kotlin_signatures(&host)[NATIVE], format!("({params})V"));
}

#[test]
fn the_result_kinds_are_the_same_on_both_sides() {
    let (host, root) = (code(HOST), code(RUST_ROOT));
    let (kotlin, rust) = (int_consts(&host), int_consts(&root));
    for kind in ["KIND_COMPLETED", "KIND_UNKNOWN"] {
        assert!(kotlin.contains_key(kind), "{kind}");
        assert_eq!(kotlin.get(kind), rust.get(kind), "{kind}");
    }
    // Rust maps a failure kind as it maps the host's return code.
    assert_eq!(kotlin["KIND_COPY_FAILED"], kotlin["ERR_COPY_FAILED"]);
    assert_eq!(kotlin["KIND_LAUNCH_FAILED"], kotlin["ERR_LAUNCH_FAILED"]);
    let host_error = body(&root, "fn host_error(");
    for (kind, meaning) in [
        ("KIND_COPY_FAILED", "could not stage a file for sharing"),
        ("KIND_LAUNCH_FAILED", "could not start the share chooser"),
    ] {
        let arm = format!("{} => \"{meaning}\"", kotlin[kind]);
        assert!(host_error.contains(&arm), "{kind}: `{arm}`");
    }
}

#[test]
fn the_manifest_declares_an_unexported_receiver_and_the_provider() {
    let manifest = read(MANIFEST);
    assert!(!manifest.contains("uses-permission"));
    let receiver = element(&manifest, "<receiver", "FrustShareResultReceiver");
    assert!(receiver.contains("android:exported=\"false\""));
    let provider = element(&manifest, "<provider", "FrustShareFileProvider");
    assert!(provider.contains("android:exported=\"false\""));
    let authority = "android:authorities=\"${applicationId}.frustshare.fileprovider\"";
    assert!(provider.contains(authority));
    assert!(code(RECEIVER).contains("class FrustShareResultReceiver : BroadcastReceiver()"));
}

#[test]
fn the_result_intent_is_mutable_explicit_and_checked() {
    let host = code(HOST);
    assert_eq!(host.matches("PendingIntent.get").count(), 1);
    let intent = body(&host, "fun resultIntent(");
    assert!(intent.contains("PendingIntent.getBroadcast("));
    assert!(intent.contains("Intent(context, FrustShareResultReceiver::class.java)"));
    for flag in ["ONE_SHOT", "UPDATE_CURRENT", "MUTABLE"] {
        assert!(
            intent.contains(&format!("PendingIntent.FLAG_{flag}")),
            "{flag}"
        );
    }
    assert!(intent.contains(".putExtra(EXTRA_TOKEN, token)"));
    let check = &host[index_of(&host, "fun requestOf(")..];
    assert!(check.contains("intent.getStringExtra(EXTRA_TOKEN) == token"));
}

#[test]
fn the_receiver_claims_the_share_before_its_thread_loads_and_reports() {
    let receiver = code(RECEIVER);
    let receive = body(&receiver, "fun onReceive(");
    let order = [
        "FrustShareHost.requestOf(intent) ?: return",
        "if (!FrustShareHost.claim(requestId)) return",
        "goAsync()",
        "Thread({",
        "FrustNativeLibrary.ensureLoaded(",
        "FrustShareHost.reportChoice(requestId, ",
        "unreported(requestId, e)",
        "pending.finish()",
    ]
    .map(|step| index_of(receive, step));
    assert!(order.is_sorted(), "{order:?}");
    assert!(
        body(&receiver, "fun unreported(").contains("FrustShareHost.reportUnknown(requestId)"),
        "a claimed share whose choice is lost still ends"
    );
}

#[test]
fn a_started_share_is_reported_once_and_stops_watching() {
    let host = code(HOST);
    let claim = body(&host, "fun claim(");
    let order = [
        "waiting.remove(requestId) ?: return false",
        "silentEnd.stop()",
        "return true",
    ]
    .map(|step| index_of(claim, step));
    assert!(order.is_sorted(), "{order:?}");
    assert_eq!(host.matches("waiting.remove(").count(), 1);
    // The silent end reports only what it claimed, and retires the intent.
    let end = body(&host, "val end = Runnable");
    let order = [
        "if (claim(requestId)) {",
        "result.cancel()",
        "reportUnknown(requestId)",
    ]
    .map(|step| index_of(end, step));
    assert!(order.is_sorted(), "{order:?}");
    assert!(body(&host, "fun reportUnknown(").contains("(requestId, KIND_UNKNOWN, null)"));
    assert!(host.contains("nativeOnShareResult(requestId, KIND_COMPLETED, activity)"));
    let stop = body(&host, "fun stop()");
    assert!(stop.contains("unregisterActivityLifecycleCallbacks(this)"));
    assert!(stop.contains("removeCallbacks(end)"));
    assert!(body(&host, "fun onActivityResumed(").contains("SILENT_END_GRACE_MS"));
}

#[test]
fn keep_rules_cover_every_class_reached_by_name() {
    let rules = read(CONSUMER_RULES);
    for class in [
        "FrustShareHost",
        "FrustShareFileProvider",
        "FrustShareResultReceiver",
    ] {
        let rule = format!("-keep class dev.frust.share.{class} {{ *; }}");
        assert!(rules.contains(&rule), "{rule}");
    }
    let native = format!("native void {NATIVE}(long, int, java.lang.String);");
    assert!(rules.contains(&native));
}
