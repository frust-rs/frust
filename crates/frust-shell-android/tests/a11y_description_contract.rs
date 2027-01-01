//! Node-description (semantics hint) contract, checked on the host.
//!
//! accesskit_android publishes no node description, so the vendored
//! `Delegate.java` adds it, asking the Rust side through the host view's probe,
//! the same one that lists a node's custom actions. No host cargo gate compiles
//! either end, so this file pins on the source the natives' names and
//! signatures, the store's wiring into the publish, the one probe per node, the
//! order of the delegate's patch steps and what each step does.

const GLUE: &str = include_str!("../src/jni_glue.rs");
const A11Y: &str = include_str!("../src/app/a11y.rs");
const LIB: &str = include_str!("../src/lib.rs");
const SURFACE: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);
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
/// until a screen reader asks for a node. The hosted twins are pinned in
/// `hosted_surface.rs`.
#[test]
fn the_probe_natives_match_the_rust_exports() {
    let surface = code(SURFACE);
    let lib = code(LIB);
    for (declared, export, parameters, returns) in [
        (
            "private external fun nativeA11yArmCustomActions(handle: Long): Boolean",
            "Java_dev_frust_FrustSurfaceView_nativeA11yArmCustomActions<'local>(",
            "handle: $crate::__jni::jlong, )",
            ") -> $crate::__jni::jboolean {",
        ),
        (
            "private external fun nativeA11yTakeCustomActions(handle: Long): Array<String>?",
            "Java_dev_frust_FrustSurfaceView_nativeA11yTakeCustomActions<'local>(",
            "handle: $crate::__jni::jlong, )",
            ") -> $crate::__jni::jobjectArray {",
        ),
    ] {
        assert_has(&surface, declared);
        let body = block(&lib, export);
        assert_has(body, parameters);
        assert_has(body, returns);
    }
}

/// The delegate's own natives are the adapter's, which it registers itself: the
/// bridge adds none to the class.
#[test]
fn the_delegate_declares_no_native_of_its_own() {
    let delegate = code(DELEGATE);
    let natives: Vec<&str> = delegate
        .split("private static native ")
        .skip(1)
        .map(|rest| {
            let signature = &rest[..rest.find('(').expect("a parameter list")];
            signature.rsplit(' ').next().expect("a name")
        })
        .collect();
    assert_eq!(
        natives,
        [
            "runCallback",
            "createAccessibilityNodeInfo",
            "findFocus",
            "performAction",
            "onHoverEvent",
        ]
    );
    assert!(!code(GLUE).contains("Java_dev_accesskit_android_Delegate_"));
}

#[test]
fn every_publish_replaces_the_descriptions_the_probe_answers_from() {
    let a11y = code(A11Y);
    let push = block(&a11y, "fn push_tree(");
    assert_has(push, "bridge.descriptions.replace_all(");
    assert_has(push, "node.live().map(own_live)");
    assert_has(push, "node.description()");
    assert!(
        at(push, "bridge.descriptions.replace_all(") < at(push, "adapter.update_if_active("),
        "the descriptions are in place before the adapter serves the tree"
    );
    assert_has(
        block(&a11y, "fn arm(&mut self) -> bool {"),
        ".arm(self.has_custom, !self.descriptions.is_empty())",
    );
    assert_has(
        block(&a11y, "fn take_reply("),
        "probe_reply(self.descriptions.get(node), &actions)",
    );
}

/// `AccessibilityNodeInfo` cannot tell a node that sets a live value from one
/// that inherits it, so the store decides, on the node's own data.
#[test]
fn the_store_withholds_the_description_of_a_node_that_is_itself_live() {
    let lib = code(LIB);
    assert_has(
        block(&lib, "pub(crate) fn stored_description("),
        "Some(OwnLive::Polite | OwnLive::Assertive) => None,",
    );
    assert_has(
        block(&lib, "pub(crate) fn replace_all<'a>("),
        "stored_description(own_live, description)?",
    );
}

#[test]
fn one_probe_per_node_and_the_probe_is_always_taken() {
    let delegate = code(DELEGATE);
    assert_eq!(
        delegate
            .matches("AccessibilityNodeInfo.ACTION_FOCUS")
            .count(),
        1,
        "node creation probes once"
    );
    let lookup = block(&delegate, "private String probeNode(");
    assert_has(
        lookup,
        "virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID",
    );
    let arm = at(lookup, "!bridge.armCustomActions()");
    let probe = at(lookup, "Delegate.performAction(");
    let focus = at(lookup, "AccessibilityNodeInfo.ACTION_FOCUS");
    let finally = at(lookup, "} finally {");
    let take = at(lookup, "reply = bridge.takeCustomActions();");
    assert!(arm < probe && probe < focus && focus < finally && finally < take);
    assert_has(lookup, "for (int i = 1; i + 1 < reply.length; i += 2) {");
    assert_has(lookup, "return reply[0].isEmpty() ? null : reply[0];");
    let create = block(
        &delegate,
        "public AccessibilityNodeInfo createAccessibilityNodeInfo(",
    );
    assert_has(
        create,
        "return patch(info, probeNode(host, virtualViewId, info));",
    );
    assert_eq!(create.matches("probeNode(").count(), 1);
    assert_eq!(delegate.matches("probeNode(").count(), 2, "one call site");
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
fn a_field_gets_hint_text_and_only_a_named_or_childless_node_is_described() {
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
    assert!(
        !step.contains("getLiveRegion"),
        "a node inside a live region reports live too, and keeps its hint"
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
    assert!(empty < editable && editable < children && children < describe);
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
