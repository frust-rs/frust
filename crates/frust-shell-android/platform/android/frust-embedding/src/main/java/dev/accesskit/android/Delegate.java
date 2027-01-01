// Copyright 2025 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.
//
// Vendored from accesskit_android 0.9.1's `java/` directory with four frust
// patches, `labelAsText`, `valueAsState`, `descriptionAsHint` and
// `CustomActionHost` below (marked "frust patch"); the rest is verbatim. The
// `frust-shell-android` crate's `InjectingAdapter` locates this
// class at runtime via `env.find_class("dev/accesskit/android/Delegate")` and
// registers its native methods dynamically, so the package and class name
// (`dev.accesskit.android.Delegate`) are load-bearing — do not rename or move.
// The `embedded-dex` Cargo feature is deliberately NOT used, so the class ships
// as source compiled into the app instead, and may call any API up to the
// embedding's minSdk 29 unguarded. Release/profile builds enable
// R8 minification + resource shrinking; the generated
// `android/app/proguard-rules.pro` keeps `dev.accesskit.android.**` whole for
// exactly this dynamic-lookup reason — see that file's comments.

package dev.accesskit.android;

import android.os.Build;
import android.os.Bundle;
import android.text.TextUtils;
import android.view.MotionEvent;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;

public final class Delegate extends View.AccessibilityDelegate implements View.OnHoverListener {
    private final long adapterHandle;

    private Delegate(long adapterHandle) {
        super();
        this.adapterHandle = adapterHandle;
    }

    private static native void runCallback(View host, long handle);

    private static native AccessibilityNodeInfo createAccessibilityNodeInfo(
            long adapterHandle, View host, int virtualViewId);

    private static native AccessibilityNodeInfo findFocus(
            long adapterHandle, View host, int focusType);

    private static native boolean performAction(
            long adapterHandle, View host, int virtualViewId, int action, Bundle arguments);

    private static native boolean onHoverEvent(
            long adapterHandle, View host, int action, float x, float y);

    public static Runnable newCallback(final View host, final long handle) {
        return new Runnable() {
            @Override
            public void run() {
                runCallback(host, handle);
            }
        };
    }

    // frust patch (not upstream). A static text node is `Role::Label` with its
    // text in `value`. Since accesskit_android 0.9 the adapter reports that as the
    // node's content description and leaves its text null; up to 0.7 it was the
    // node's text. Screen readers read either, but UI tests select by text, so
    // put it back: only `android.widget.TextView` (the adapter's class for
    // `Role::Label` alone), only when the text is null.
    private static AccessibilityNodeInfo labelAsText(AccessibilityNodeInfo info) {
        if (info == null || info.getText() != null) {
            return info;
        }
        CharSequence label = info.getContentDescription();
        CharSequence className = info.getClassName();
        if (label != null
                && className != null
                && "android.widget.TextView".contentEquals(className)) {
            info.setText(label);
            info.setContentDescription(null);
        }
        return info;
    }

    // frust patch (not upstream). A node with both a label and a value gets the
    // label as its content description and the value as its text, and TalkBack
    // reads only the content description once one is set: on a Pixel 5 (Android
    // 14) a button labelled "All, 8" with the value "Selected" was announced
    // "All 8, button" and a role-less "Volume" / "40 percent" node as "Volume".
    // Move the value into the state description (API 30+), which TalkBack reads
    // after the name. Editable fields keep their text.
    private static AccessibilityNodeInfo valueAsState(AccessibilityNodeInfo info) {
        if (info == null
                || Build.VERSION.SDK_INT < Build.VERSION_CODES.R
                || info.isEditable()) {
            return info;
        }
        CharSequence label = info.getContentDescription();
        CharSequence value = info.getText();
        if (label != null && label.length() > 0 && value != null && value.length() > 0) {
            info.setStateDescription(value);
            info.setText(null);
        }
        return info;
    }

    /**
     * frust patch (not upstream). The adapter publishes no node description (a
     * semantics hint), so a screen reader is never told it. This adds it. The
     * first rule that applies wins:
     *
     * <ol>
     *   <li>An empty or null description changes nothing.
     *   <li>A text field gets it as its hint text. Its content description
     *       already carries its label, so the hint text is the description alone.
     *   <li>A live region is left unchanged: its spoken text is its label.
     *   <li>A node with no content description and no text, but with children, is
     *       left unchanged: a content description would replace what a screen
     *       reader derives from the children.
     *   <li>Any other node gets it at the end of its content description, after
     *       ", ", or alone if the node has no name.
     * </ol>
     *
     * This step runs last: {@code labelAsText} acts only on a node whose text is
     * null and moves its content description, and {@code valueAsState} moves a
     * value to the state description, so only after both is it settled which of
     * the two names the node.
     */
    private static AccessibilityNodeInfo descriptionAsHint(
            AccessibilityNodeInfo info, String description) {
        if (info == null || description == null || description.isEmpty()) {
            return info;
        }
        if (info.isEditable()) {
            info.setHintText(description);
            return info;
        }
        if (info.getLiveRegion() != View.ACCESSIBILITY_LIVE_REGION_NONE) {
            return info;
        }
        CharSequence label = info.getContentDescription();
        CharSequence text = info.getText();
        if (TextUtils.isEmpty(label) && TextUtils.isEmpty(text) && info.getChildCount() > 0) {
            return info;
        }
        info.setContentDescription(describedName(label, text, description));
        return info;
    }

    // A content description replaces the text for a screen reader, so a node
    // named by its text alone keeps that name in front.
    static String describedName(CharSequence label, CharSequence text, String description) {
        CharSequence name = label != null && label.length() > 0 ? label : text;
        if (name == null || name.length() == 0) {
            return description;
        }
        return name + ", " + description;
    }

    private static AccessibilityNodeInfo patch(AccessibilityNodeInfo info, String description) {
        return descriptionAsHint(valueAsState(labelAsText(info)), description);
    }

    // The description of the node behind a virtual view id, or null. Only the
    // adapter maps that id to a node, so `armDescriptionProbe` arms the Rust
    // side, the adapter is sent ACTION_FOCUS for the id as a probe (the node it
    // names is recorded instead of focused), and `takeDescription` answers for
    // that node. False from the first means no node has a description.
    private static native boolean armDescriptionProbe(View host);

    private static native String takeDescription(View host);

    private String nodeDescription(View host, int virtualViewId, AccessibilityNodeInfo info) {
        if (info == null
                || virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID
                || !armDescriptionProbe(host)) {
            return null;
        }
        String description;
        try {
            Delegate.performAction(
                    adapterHandle, host, virtualViewId, AccessibilityNodeInfo.ACTION_FOCUS, null);
        } finally {
            // Taking is what disarms the probe, so it must run even if the probe throws.
            description = takeDescription(host);
        }
        return description;
    }

    // frust patch (not upstream). The adapter lists no custom actions, so the
    // host view (`dev.frust.FrustSurfaceView`) supplies them. Java sees only a
    // virtual view id, so `addCustomActions` arms the host, sends the adapter
    // ACTION_FOCUS for that id as a probe (the host records the node it names
    // instead of focusing it), and adds the actions the host returns as
    // `[id, label, ..]`. Their ids carry 0x46 in the top byte, and
    // `performAction` hands any such id to the host instead of the adapter.
    // `findFocus` gets none: it returns a focused node for navigation, and the
    // list TalkBack shows comes from `createAccessibilityNodeInfo`.
    public interface CustomActionHost {
        boolean armCustomActions();

        String[] takeCustomActions();

        boolean performCustomAction(int actionId);
    }

    private static final int CUSTOM_ACTION_TAG_MASK = 0xFF000000;
    private static final int CUSTOM_ACTION_TAG = 0x46000000;

    private AccessibilityNodeInfo addCustomActions(
            View host, int virtualViewId, AccessibilityNodeInfo info) {
        if (info == null
                || virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID
                || !(host instanceof CustomActionHost)) {
            return info;
        }
        CustomActionHost actions = (CustomActionHost) host;
        if (!actions.armCustomActions()) {
            return info;
        }
        String[] pairs;
        try {
            Delegate.performAction(
                    adapterHandle, host, virtualViewId, AccessibilityNodeInfo.ACTION_FOCUS, null);
        } finally {
            // Taking is what disarms the host, so it must run even if the probe throws.
            pairs = actions.takeCustomActions();
        }
        if (pairs == null) {
            return info;
        }
        for (int i = 0; i + 1 < pairs.length; i += 2) {
            try {
                int id = Integer.parseInt(pairs[i]);
                info.addAction(new AccessibilityNodeInfo.AccessibilityAction(id, pairs[i + 1]));
            } catch (NumberFormatException e) {
                // Not an id the host issued: skip it.
            }
        }
        return info;
    }

    @Override
    public AccessibilityNodeProvider getAccessibilityNodeProvider(final View host) {
        return new AccessibilityNodeProvider() {
            @Override
            public AccessibilityNodeInfo createAccessibilityNodeInfo(int virtualViewId) {
                AccessibilityNodeInfo info =
                        addCustomActions(
                                host,
                                virtualViewId,
                                Delegate.createAccessibilityNodeInfo(
                                        adapterHandle, host, virtualViewId));
                return patch(info, nodeDescription(host, virtualViewId, info));
            }

            @Override
            public AccessibilityNodeInfo findFocus(int focusType) {
                // No description: the found node's virtual view id is not known here.
                return patch(Delegate.findFocus(adapterHandle, host, focusType), null);
            }

            @Override
            public boolean performAction(int virtualViewId, int action, Bundle arguments) {
                if ((action & CUSTOM_ACTION_TAG_MASK) == CUSTOM_ACTION_TAG
                        && host instanceof CustomActionHost) {
                    return ((CustomActionHost) host).performCustomAction(action);
                }
                return Delegate.performAction(
                        adapterHandle, host, virtualViewId, action, arguments);
            }
        };
    }

    @Override
    public boolean onHover(View v, MotionEvent event) {
        return onHoverEvent(adapterHandle, v, event.getAction(), event.getX(), event.getY());
    }
}
