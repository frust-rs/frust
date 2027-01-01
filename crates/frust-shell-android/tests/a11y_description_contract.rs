//! Node-description (semantics hint) contract, checked on the host.
//!
//! accesskit_android publishes no node description, so the vendored
//! `Delegate.java` adds it, asking the Rust side through two natives of its
//! own. No host cargo gate compiles either end, so this file pins on the source
//! the natives' names and signatures, the store's wiring into the publish, the
//! order of the delegate's patch steps and what each step does.

const GLUE: &str = include_str!("../src/jni_glue.rs");
const A11Y: &str = include_str!("../src/app/a11y.rs");
const DELEGATE: &str = include_str!(
    "../platform/android/frust-embedding/src/main/java/dev/accesskit/android/Delegate.java"
);

/// `source` with every comment-only line dropped and whitespace collapsed.
fn code(source: &str) -> String {
    source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text from the first occurrence of `signature` to the end of the brace
/// block that follows it.
fn block<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("`{signature}` not found"));
    let open = start + source[start..].find('{').expect("block opens");
    let mut depth = 0usize;
    for (offset, ch) in source[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..open + offset + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unterminated block after `{signature}`");
}

fn assert_has(haystack: &str, needle: &str) {
    assert!(
        haystack.contains(needle),
        "missing `{needle}` in: {haystack}"
    );
}

/// The offset of `needle` in `haystack`, or a panic naming it.
fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

/// The natives bind by name, so a signature changed on one side only is silent
/// until a screen reader asks for a node.
#[test]
fn the_delegate_natives_match_the_rust_exports() {
    let delegate = code(DELEGATE);
    let glue = code(GLUE);
    for (declared, export, returns, bridged) in [
        (
            "private static native boolean armDescriptionProbe(View host);",
            "Java_dev_accesskit_android_Delegate_armDescriptionProbe<'local>(",
            ") -> jboolean {",
            "AndroidAppHandle::a11y_arm_description(&ak_env, &ak_host)",
        ),
        (
            "private static native String takeDescription(View host);",
            "Java_dev_accesskit_android_Delegate_takeDescription<'local>(",
            ") -> jstring {",
            "AndroidAppHandle::a11y_take_description(&ak_env, &ak_host)",
        ),
    ] {
        assert_has(&delegate, declared);
        let body = block(&glue, export);
        assert_has(
            body,
            "env: EnvUnowned<'local>, _class: JClass<'local>, host: JObject<'local>, )",
        );
        assert_has(body, returns);
        assert_has(body, "guard(");
        assert_has(body, bridged);
    }
}

#[test]
fn every_publish_replaces_the_descriptions_and_each_view_finds_its_own() {
    let a11y = code(A11Y);
    let push = block(&a11y, "fn push_tree(");
    assert_has(push, "bridge.descriptions.replace_all(");
    assert_has(push, "node.description()");
    assert!(
        at(push, "bridge.descriptions.replace_all(") < at(push, "adapter.update_if_active("),
        "the descriptions are in place before the adapter serves the tree"
    );
    assert_has(
        block(&a11y, "impl HostedA11y {"),
        "register_view_bridge(env, host, &bridge);",
    );
    assert_has(
        block(&a11y, "fn view_bridge_for("),
        "view.is_same_object(env, host)",
    );
}

#[test]
fn the_description_is_probed_and_the_probe_is_always_taken() {
    let delegate = code(DELEGATE);
    let lookup = block(&delegate, "private String nodeDescription(");
    assert_has(
        lookup,
        "virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID",
    );
    let arm = at(lookup, "!armDescriptionProbe(host)");
    let probe = at(lookup, "Delegate.performAction(");
    let finally = at(lookup, "} finally {");
    let take = at(lookup, "description = takeDescription(host);");
    assert!(arm < probe && probe < finally && finally < take);
    assert_has(
        block(
            &delegate,
            "public AccessibilityNodeInfo createAccessibilityNodeInfo(",
        ),
        "return patch(info, nodeDescription(host, virtualViewId, info));",
    );
}

/// Label first, value second, description last: the last step appends to
/// whichever name the first two left.
#[test]
fn patch_applies_the_three_steps_in_order() {
    let delegate = code(DELEGATE);
    assert_has(
        block(&delegate, "private static AccessibilityNodeInfo patch("),
        "return descriptionAsHint(valueAsState(labelAsText(info)), description);",
    );
}

#[test]
fn a_field_gets_hint_text_and_only_a_named_or_childless_still_node_is_described() {
    let delegate = code(DELEGATE);
    let step = block(
        &delegate,
        "private static AccessibilityNodeInfo descriptionAsHint(",
    );
    let empty = at(step, "description == null || description.isEmpty()");
    let editable = at(
        step,
        "if (info.isEditable()) { info.setHintText(description); return info; }",
    );
    let live = at(
        step,
        "if (info.getLiveRegion() != View.ACCESSIBILITY_LIVE_REGION_NONE) { return info; }",
    );
    let children = at(
        step,
        "if (TextUtils.isEmpty(label) && TextUtils.isEmpty(text) && \
         info.getChildCount() > 0) { return info; }",
    );
    let describe = at(
        step,
        "info.setContentDescription(describedName(label, text, description));",
    );
    assert!(empty < editable && editable < live && live < children && children < describe);
    assert_has(step, "CharSequence label = info.getContentDescription();");
    assert_has(step, "CharSequence text = info.getText();");
    let name = block(&delegate, "static String describedName(");
    assert_has(
        name,
        "CharSequence name = label != null && label.length() > 0 ? label : text;",
    );
    assert_has(name, "return description;");
    assert_has(name, "return name + \", \" + description;");
}

#[test]
fn the_two_earlier_patches_do_what_they_did() {
    let delegate = code(DELEGATE);
    assert_has(
        block(
            &delegate,
            "private static AccessibilityNodeInfo labelAsText(",
        ),
        "if (label != null && className != null && \
         \"android.widget.TextView\".contentEquals(className)) { info.setText(label); \
         info.setContentDescription(null); }",
    );
    let value = block(
        &delegate,
        "private static AccessibilityNodeInfo valueAsState(",
    );
    assert_has(
        value,
        "Build.VERSION.SDK_INT < Build.VERSION_CODES.R || info.isEditable()",
    );
    assert_has(
        value,
        "info.setStateDescription(value); info.setText(null);",
    );
}
