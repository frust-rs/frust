//! Source-scan contract between `frust-background-task`'s Rust side and its Android
//! Kotlin, because no cargo gate compiles Kotlin (only a real Gradle build does). A plain
//! `std::fs` scan with comments stripped, correct for the hand-written shapes these files
//! take.
//!
//! Pinned here: the JNI names and signatures on both sides; the `shortService` type, the
//! channel, notification id and watchdog constant; that nothing can escape either start
//! call; that the service reaches `startForeground` before any stop; the deferred
//! notification; the manifest; and the R8 keep rules.

use std::fs;
use std::path::Path;

const HOST: &str =
    "platform/android/src/main/kotlin/dev/frust/backgroundtask/FrustBackgroundTaskHost.kt";
const SERVICE: &str =
    "platform/android/src/main/kotlin/dev/frust/backgroundtask/FrustBackgroundTaskService.kt";
const MANIFEST: &str = "platform/android/src/main/AndroidManifest.xml";
const CONSUMER_RULES: &str = "platform/android/consumer-rules.pro";
const RUST_ANDROID: &str = "src/android.rs";

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// `src` without its comment lines.
fn code(src: &str) -> String {
    src.lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The brace-matched body following the first occurrence of `signature` in `src`.
fn body<'a>(src: &'a str, signature: &str) -> &'a str {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("no `{signature}`"));
    let open = start + src[start..].find('{').unwrap_or_else(|| panic!("no body"));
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

#[test]
fn host_declares_the_jni_contract() {
    let host = code(&read(HOST));
    assert!(host.contains("package dev.frust.backgroundtask"));
    assert!(host.contains("object FrustBackgroundTaskHost"));
    assert!(
        host.contains(
            "@JvmStatic\n    fun begin(context: Context, id: Long, name: String): Boolean"
        )
    );
    assert!(host.contains("@JvmStatic\n    fun end(context: Context, id: Long)"));
    assert!(host.contains("@JvmStatic\n    external fun nativeOnTimeout(ids: LongArray)"));
}

#[test]
fn rust_calls_match_the_kotlin_contract() {
    let rust = read(RUST_ANDROID);
    assert!(rust.contains("\"dev.frust.backgroundtask.FrustBackgroundTaskHost\""));
    assert!(rust.contains("jni_sig!(\"(Landroid/content/Context;JLjava/lang/String;)Z\")"));
    assert!(rust.contains("jni_sig!(\"(Landroid/content/Context;J)V\")"));
    assert!(rust.contains(
        "pub extern \"system\" fn Java_dev_frust_backgroundtask_FrustBackgroundTaskHost_nativeOnTimeout"
    ));
    assert!(rust.contains("ids: JLongArray<'local>"));
}

#[test]
fn begin_does_no_classloader_lookup() {
    let rust = code(&read(RUST_ANDROID));
    let begin = body(&rust, "fn host_begin");
    assert!(!begin.contains("loadClass") && !begin.contains("load_host_class"));
    assert!(begin.contains("HOST_CLASS.get()"));
}

#[test]
fn a_pending_exception_is_cleared_after_the_static_calls() {
    let rust = code(&read(RUST_ANDROID));
    for function in ["fn host_begin", "fn host_end"] {
        let scope = body(&rust, function);
        assert!(scope.contains("env.exception_clear()"), "{function}");
    }
}

#[test]
fn constants_are_the_agreed_values() {
    let host = code(&read(HOST));
    assert!(host.contains("const val CHANNEL_ID = \"frust_background_work\""));
    assert!(host.contains("const val NOTIFICATION_ID = 0x46525354"));
    assert!(host.contains("const val WATCHDOG_MS = 150_000L"));
}

#[test]
fn service_runs_as_a_short_service_and_handles_both_timeouts() {
    let service = code(&read(SERVICE));
    assert!(service.contains("class FrustBackgroundTaskService : Service()"));
    assert!(service.contains("ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE"));
    assert!(service.contains("Build.VERSION_CODES.UPSIDE_DOWN_CAKE"));
    assert!(service.contains("START_NOT_STICKY"));
    for signature in [
        "override fun onTimeout(startId: Int) {",
        "override fun onTimeout(startId: Int, fgsType: Int) {",
    ] {
        assert!(
            body(&service, signature).contains("FrustBackgroundTaskHost.timeout()"),
            "{signature}"
        );
    }
}

#[test]
fn nothing_escapes_the_begin_start_call() {
    let host = code(&read(HOST));
    let begin = body(&host, "fun begin(");
    let start = index_of(begin, "context.startForegroundService(");
    assert!(index_of(begin, "try {") < start);
    assert!(start < index_of(begin, "catch (e: Exception)"));
}

#[test]
fn a_null_component_is_a_refusal() {
    let host = code(&read(HOST));
    let begin = body(&host, "fun begin(");
    let start = index_of(begin, "context.startForegroundService(");
    let null_check = index_of(begin, ") != null");
    assert!(start < null_check);
    assert!(null_check < index_of(begin, "catch (e: Exception)"));
    assert!(begin.contains("return false"));
}

#[test]
fn start_foreground_is_guarded_and_precedes_any_stop() {
    let service = code(&read(SERVICE));
    let command = body(&service, "override fun onStartCommand");
    let start = index_of(command, "ServiceCompat.startForeground(");
    let first_stop = command
        .find("stop")
        .expect("onStartCommand stops when idle");
    assert!(start < first_stop, "a stop precedes startForeground");
    assert!(index_of(command, "try {") < start);
    assert!(start < index_of(command, "catch (e: Exception)"));
    assert!(command.contains("FrustBackgroundTaskHost.isIdle()"));
}

#[test]
fn a_late_refusal_expires_the_live_tasks_and_stops() {
    let service = code(&read(SERVICE));
    let command = body(&service, "override fun onStartCommand");
    let catch = body(command, "catch (e: Exception)");
    assert!(catch.contains("FrustBackgroundTaskHost.expireLive()"));
    assert!(catch.contains("stopSelf(lastStartId)"));
    let host = code(&read(HOST));
    assert!(body(&host, "fun expireLive()").contains("nativeOnTimeout(ids)"));
}

#[test]
fn end_only_stops_a_service_already_in_the_foreground() {
    let host = code(&read(HOST));
    let end = body(&host, "fun end(");
    assert!(end.contains("mainHandler.post"));
    assert!(end.contains("stopIfForeground()"));
    assert!(!end.contains("stopNow") && !end.contains("stopSelf"));
    let service = code(&read(SERVICE));
    assert!(body(&service, "fun stopIfForeground()").contains("if (inForeground) stopNow()"));
}

#[test]
fn stopping_names_the_last_start_id() {
    let service = code(&read(SERVICE));
    assert!(body(&service, "fun stopNow()").contains("stopSelf(lastStartId)"));
    assert!(
        !service.contains("stopSelf()"),
        "a bare stopSelf drops an in-flight begin"
    );
}

#[test]
fn the_notification_is_deferred_and_never_immediate() {
    let service = read(SERVICE);
    assert!(
        service.contains(
            "setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_DEFERRED)"
        )
    );
    for file in [HOST, SERVICE] {
        assert!(
            !read(file).contains("FOREGROUND_SERVICE_IMMEDIATE"),
            "{file}"
        );
    }
    let service = code(&service);
    assert!(!service.contains("addAction"));
    assert!(!service.contains("setCategory"));
}

#[test]
fn the_channel_is_built_by_the_service_not_by_begin() {
    let host = code(&read(HOST));
    assert!(!body(&host, "fun begin(").contains("Notification"));
    let service = code(&read(SERVICE));
    assert!(service.contains("IMPORTANCE_LOW"));
    assert!(service.contains("PRIORITY_LOW"));
}

#[test]
fn manifest_declares_the_permission_and_a_private_short_service() {
    let manifest = code(&read(MANIFEST));
    assert!(
        manifest
            .contains("<uses-permission android:name=\"android.permission.FOREGROUND_SERVICE\"")
    );
    assert!(manifest.contains("android:name=\".FrustBackgroundTaskService\""));
    assert!(manifest.contains("android:foregroundServiceType=\"shortService\""));
    assert!(manifest.contains("android:exported=\"false\""));
    assert!(!manifest.contains("POST_NOTIFICATIONS"));
}

#[test]
fn keep_rules_cover_both_classes() {
    let rules = read(CONSUMER_RULES);
    assert!(rules.contains("-keep class dev.frust.backgroundtask.FrustBackgroundTaskHost { *; }"));
    assert!(
        rules.contains("-keep class dev.frust.backgroundtask.FrustBackgroundTaskService { *; }")
    );
}

#[test]
fn a_covered_begin_is_granted() {
    let host = code(&read(HOST));
    let begin = body(&host, "fun begin(");
    assert!(begin.contains("val covered = tasks.isNotEmpty()"));
    assert!(
        begin.contains("if (started || covered) return true"),
        "a failed start must still be granted while a running service covers the task"
    );
}

#[test]
fn only_a_service_not_yet_in_the_foreground_expires_on_late_refusal() {
    let service = code(&read(SERVICE));
    let command = body(&service, "override fun onStartCommand");
    let catch = body(command, "catch (e: Exception)");
    let guard = index_of(catch, "if (!inForeground)");
    assert!(guard < index_of(catch, "FrustBackgroundTaskHost.expireLive()"));
    assert!(guard < index_of(catch, "stopSelf(lastStartId)"));
}

#[test]
fn begin_logs_a_refusal_only_when_it_returns_false() {
    let host = code(&read(HOST));
    let begin = body(&host, "fun begin(");
    let catch = body(begin, "catch (e: Exception)");
    assert!(
        !catch.contains("logRefusal"),
        "the catch block runs before the covered check"
    );
    assert!(catch.contains("failure = e"));
    let covered_return = index_of(begin, "if (started || covered) return true");
    let log = index_of(begin, "logRefusal(\"startForegroundService\", failure)");
    assert!(
        covered_return < log,
        "the log must follow the covered return"
    );
    assert!(begin[log..].contains("return false"));
}

#[test]
fn begin_refuses_without_the_foreground_permission_before_anything_else() {
    let host = code(&read(HOST));
    let begin = body(&host, "fun begin(");
    let check = "if (context.checkSelfPermission(Manifest.permission.FOREGROUND_SERVICE) !=";
    assert!(
        begin.trim_start().starts_with(check),
        "the permission check must be the first statement of `begin`"
    );
    let refusal = body(begin, check);
    assert!(refusal.contains("logRefusal("));
    assert!(refusal.contains("return false"));
    assert!(!refusal.contains("tasks"), "a refused id is never tracked");
    assert_eq!(
        host.matches("startForegroundService(").count(),
        1,
        "`begin` holds the only start call"
    );
    assert!(index_of(begin, check) < index_of(begin, "context.startForegroundService("));
}

#[test]
fn a_refused_begin_keeps_no_id_and_its_end_makes_no_jni_call() {
    let rust = code(&read(RUST_ANDROID));
    let begin = body(&rust, "fn begin(&self");
    let refused = index_of(begin, "state.set_refused()");
    assert!(refused < index_of(begin, "self.registry().take(id)"));
    let end = body(&rust, "fn end(&self");
    let guard = body(end, "if taken.is_some()");
    assert!(guard.contains("host_end(id)"));
    assert_eq!(end.matches("host_end(").count(), 1);
}

#[test]
fn the_notification_is_secret_on_the_lock_screen() {
    let service = code(&read(SERVICE));
    assert!(service.contains("setVisibility(NotificationCompat.VISIBILITY_SECRET)"));
}

const LONG_HOST: &str =
    "platform/android-long/src/main/kotlin/dev/frust/backgroundtask/FrustLongTaskHost.kt";
const LONG_SERVICE: &str =
    "platform/android-long/src/main/kotlin/dev/frust/backgroundtask/FrustLongTaskService.kt";
const LONG_MANIFEST: &str = "platform/android-long/src/main/AndroidManifest.xml";
const LONG_CONSUMER_RULES: &str = "platform/android-long/consumer-rules.pro";
const RUST_ANDROID_LONG: &str = "src/android_long.rs";

/// `xml` without its `<!-- -->` comments.
fn without_xml_comments(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some((before, comment)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = comment.split_once("-->").expect("unclosed comment").1;
    }
    out + rest
}

#[test]
fn long_host_entry_points_match_the_rust_calls() {
    let host = code(&read(LONG_HOST));
    let rust = code(&read(RUST_ANDROID_LONG));
    assert!(host.contains("package dev.frust.backgroundtask\n"));
    assert!(host.contains("object FrustLongTaskHost {"));
    assert!(rust.contains("\"dev.frust.backgroundtask.FrustLongTaskHost\""));
    for (name, kotlin, signature) in [
        (
            "available",
            "(context: Context): Int",
            "(Landroid/content/Context;)I",
        ),
        (
            "begin",
            "(context: Context, id: Long, title: String, subtitle: String?): Boolean",
            "(Landroid/content/Context;JLjava/lang/String;Ljava/lang/String;)Z",
        ),
        (
            "setProgress",
            "(id: Long, done: Long, total: Long)",
            "(JJJ)V",
        ),
        (
            "setText",
            "(id: Long, title: String, subtitle: String?)",
            "(JLjava/lang/String;Ljava/lang/String;)V",
        ),
        (
            "finish",
            "(context: Context, id: Long, success: Boolean)",
            "(Landroid/content/Context;JZ)V",
        ),
    ] {
        assert!(
            host.contains(&format!("@JvmStatic\n    fun {name}{kotlin}")),
            "{name}"
        );
        let call = &rust[index_of(&rust, &format!("jni_str!(\"{name}\")"))..];
        let end = index_of(call, "&[");
        assert!(
            call[..end].contains(&format!("jni_sig!(\"{signature}\")")),
            "{name}"
        );
    }
}

#[test]
fn long_native_callbacks_match_their_rust_exports() {
    let host = code(&read(LONG_HOST));
    let rust = code(&read(RUST_ANDROID_LONG));
    for (name, kotlin, args) in [
        (
            "nativeOnLongTaskStop",
            "(id: Long, reason: Int)",
            "id: jlong,\n    reason: jint,\n)",
        ),
        ("nativeOnLongTaskRefused", "(id: Long)", "id: jlong,\n)"),
    ] {
        assert!(
            host.contains(&format!("@JvmStatic\n    external fun {name}{kotlin}")),
            "{name}"
        );
        let export = format!(
            "#[unsafe(no_mangle)]\npub extern \"system\" fn \
             Java_dev_frust_backgroundtask_FrustLongTaskHost_{name}<"
        );
        let export = &rust[index_of(&rust, &export)..];
        assert!(export[..index_of(export, " {\n")].contains(args), "{name}");
    }
}

#[test]
fn long_host_codes_match_on_both_sides() {
    let host = code(&read(LONG_HOST));
    let rust = code(&read(RUST_ANDROID_LONG));
    for (name, value) in [
        ("GRANT_LONG", 1),
        ("STOP_USER_CANCELLED", 1),
        ("STOP_EXPIRED", 2),
    ] {
        assert!(
            host.contains(&format!("const val {name} = {value}\n")),
            "{name}"
        );
        assert!(
            rust.contains(&format!("const {name}: jint = {value};")),
            "{name}"
        );
    }
}

#[test]
fn every_long_host_call_clears_a_pending_exception() {
    let rust = code(&read(RUST_ANDROID_LONG));
    for function in ["fn call_host", "fn pin_host_class"] {
        let scope = body(&rust, function);
        assert!(scope.contains("env.exception_clear()"), "{function}");
    }
    let calls = rust.matches("env.call_static_method(").count();
    assert_eq!(calls, rust.matches(" call_host(\"").count());
}

#[test]
fn the_long_backend_does_not_change_what_install_returns() {
    let rust = code(&read(RUST_ANDROID));
    let install = body(&rust, "pub(crate) fn install() -> bool");
    let lines: Vec<&str> = install.trim().lines().map(str::trim).collect();
    assert_eq!(
        lines,
        [
            "let installed = install_short();",
            "crate::android_long::install();",
            "installed",
        ]
    );
}

#[test]
fn long_manifest_declares_one_private_typed_service_and_no_permission() {
    let manifest = without_xml_comments(&read(LONG_MANIFEST));
    assert_eq!(manifest.matches("<service").count(), 1);
    assert!(manifest.contains("android:name=\"dev.frust.backgroundtask.FrustLongTaskService\""));
    assert!(manifest.contains("android:foregroundServiceType=\"mediaProcessing|dataSync\""));
    assert!(manifest.contains("android:exported=\"false\""));
    assert!(!manifest.contains("uses-permission"));
}

#[test]
fn the_base_manifest_gains_no_long_service() {
    let manifest = without_xml_comments(&read(MANIFEST));
    assert_eq!(manifest.matches("<service").count(), 1);
    assert_eq!(manifest.matches("<uses-permission").count(), 1);
    assert!(!manifest.contains("mediaProcessing"));
    assert!(!manifest.contains("dataSync"));
}

#[test]
fn long_service_handles_both_timeouts_by_reporting_then_stopping() {
    let service = code(&read(LONG_SERVICE));
    for signature in [
        "override fun onTimeout(startId: Int) {",
        "override fun onTimeout(startId: Int, fgsType: Int) {",
    ] {
        assert_eq!(body(&service, signature).trim(), "expire()", "{signature}");
    }
    let expire = body(&service, "private fun expire()");
    assert!(index_of(expire, "FrustLongTaskHost.expired()") < index_of(expire, "stopNow()"));
    let stop = body(&service, "private fun stopNow()");
    assert!(index_of(stop, "stopForeground(") < index_of(stop, "stopSelf(lastStartId)"));
}

/// `ServiceCompat.startForeground` masks out types newer than its androidx.core release,
/// `mediaProcessing` among them, so the service must call the platform method.
#[test]
fn long_start_foreground_is_guarded_and_keeps_its_type() {
    let service = code(&read(LONG_SERVICE));
    assert!(!service.contains("ServiceCompat.startForeground"));
    let command = body(&service, "override fun onStartCommand");
    let guarded = body(command, "try {");
    assert!(guarded.contains("startForeground(NOTIFICATION_ID, buildNotification(), type)"));
    let newer = index_of(guarded, "Build.VERSION_CODES.VANILLA_ICE_CREAM");
    let media = index_of(guarded, "FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING");
    let data = index_of(guarded, "FOREGROUND_SERVICE_TYPE_DATA_SYNC");
    assert!(newer < media && media < data);
    let refusal = body(command, "catch (e: Exception)");
    assert!(index_of(refusal, "FrustLongTaskHost.refused(e)") < index_of(refusal, "stopNow()"));
    assert!(!command.contains("START_STICKY"));
}

#[test]
fn long_begin_is_guarded_and_forgets_a_refused_task() {
    let host = code(&read(LONG_HOST));
    let begin = body(&host, "fun begin(");
    let permitted = body(begin, "if (available(context) == GRANT_NONE)");
    assert!(permitted.contains("return false"));
    assert!(body(begin, "try {").contains("context.startForegroundService("));
    let accepted = index_of(begin, "if (started) return true");
    let cleared = index_of(begin, "synchronized(lock) { task = null }");
    assert!(accepted < cleared && begin[cleared..].contains("return false"));
}

/// The README's opt-out removes `FOREGROUND_SERVICE`. A service started without it cannot
/// reach the foreground, and the system crashes the app for that.
#[test]
fn long_available_requires_the_foreground_service_permission_first() {
    let host = code(&read(LONG_HOST));
    let available = body(&host, "fun available(");
    let first = available.trim().lines().next().unwrap();
    assert_eq!(
        first,
        "if (!holds(context, Manifest.permission.FOREGROUND_SERVICE)) return GRANT_NONE"
    );
    let holds = &host[index_of(&host, "private fun holds(")..];
    let check = "context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED";
    assert_eq!(holds.lines().nth(1).unwrap().trim(), check);
}

#[test]
fn long_begin_never_starts_the_service_without_the_permissions() {
    let host = code(&read(LONG_HOST));
    assert_eq!(host.matches("startForegroundService(").count(), 1);
    let begin = body(&host, "fun begin(");
    let first = begin.trim().lines().next().unwrap();
    assert_eq!(first, "if (available(context) == GRANT_NONE) {");
    let refusal = body(begin, "if (available(context) == GRANT_NONE)");
    assert!(refusal.trim().ends_with("return false"));
    assert!(!refusal.contains("startForegroundService"));
}

#[test]
fn the_readme_opt_out_removes_the_permission_and_both_services() {
    let readme = read("README.md");
    let section = &readme[index_of(&readme, "## Opting out on Android")..];
    let snippet = section.split("```").nth(1).expect("a manifest snippet");
    for name in [
        "android.permission.FOREGROUND_SERVICE",
        "dev.frust.backgroundtask.FrustBackgroundTaskService",
        "dev.frust.backgroundtask.FrustLongTaskService",
    ] {
        let entry = &snippet[index_of(snippet, &format!("android:name=\"{name}\""))..];
        let entry = &entry[..index_of(entry, "/>")];
        assert!(entry.contains("tools:node=\"remove\""), "{name}");
    }
}

#[test]
fn the_cancel_intent_is_explicit_and_immutable() {
    let service = code(&read(LONG_SERVICE));
    let intent = &service[index_of(&service, "PendingIntent.getService(")..];
    let intent = &intent[..index_of(intent, "\n    )")];
    assert!(intent.contains("Intent(this, FrustLongTaskService::class.java)"));
    assert!(intent.contains(".setAction(ACTION_CANCEL)"));
    assert!(intent.contains("PendingIntent.FLAG_IMMUTABLE"));
    assert!(!service.contains("FLAG_MUTABLE"));
    assert!(service.contains("getString(android.R.string.cancel), cancelIntent(task.id)"));
}

#[test]
fn the_long_notification_has_its_own_channel_and_id() {
    let service = code(&read(LONG_SERVICE));
    assert!(service.contains("const val CHANNEL_ID = \"frust_long_task\""));
    assert!(service.contains("const val NOTIFICATION_ID = 0x46524C54"));
    assert!(service.contains("\"Ongoing work\""));
    assert!(service.contains("NotificationManager.IMPORTANCE_LOW"));
}

#[test]
fn long_updates_are_spaced_and_a_finish_cancels_a_pending_one() {
    let host = code(&read(LONG_HOST));
    assert!(host.contains("const val UPDATE_INTERVAL_MS = 500L"));
    let change = body(&host, "private fun change(");
    assert!(index_of(change, "if (updatePending) return") < index_of(change, "postDelayed(update"));
    assert!(body(&host, "fun clearLocked()").contains("removeCallbacks(update)"));
    let finish = body(&host, "fun finish(");
    assert!(finish.contains("mainHandler.post"));
    assert!(finish.contains("clearLocked()") && finish.contains("stopIfForeground()"));
}

#[test]
fn long_keep_rules_cover_both_classes() {
    let rules = read(LONG_CONSUMER_RULES);
    for class in ["FrustLongTaskHost", "FrustLongTaskService"] {
        let rule = format!("\n-keep class dev.frust.backgroundtask.{class} {{ *; }}");
        assert!(rules.contains(&rule), "{class}");
    }
}
