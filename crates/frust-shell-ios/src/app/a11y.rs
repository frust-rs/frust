//! Accessibility: the lazily-attached accesskit adapter and the
//! generation-gated post-layout semantics push.
//!
//! The queued-action drain that feeds this adapter's activations back into the
//! tree runs inside the frame body ([`super::frame`]), before the rebuild.
//!
//! **Hosted surfaces.** Each hosted surface's view gets an adapter of its own,
//! fed its subtree split off the one tree ([`split_hosted_semantics`]): node ids
//! are kept and every adapter queues into the main one's action queue, so an
//! action on a hosted node takes the main surface's path. The main adapter is
//! served the rest, so no node is offered twice. With no hosted record and no
//! hosted adapter the push is exactly the unsplit one.

use std::collections::BTreeMap;

use frust_core::SemanticsUpdate;
use frust_shell_common::hosted_surface::split_hosted_semantics;

use crate::accessibility::IosA11yAdapter;

use super::IosAppHandle;

impl IosAppHandle {
    /// Store the accesskit adapter for the app's `FrustView`.
    ///
    /// Called once from [`crate::ffi_glue::init_accessibility`] on the first
    /// layout, after `frust_init` returned this handle. The `unsafe`
    /// construction of the [`IosA11yAdapter`] (dynamically subclassing the view to
    /// implement the UIKit accessibility methods) happens at the FFI boundary in
    /// `ffi_glue` — the sanctioned zone for raw-pointer work — so this method is a
    /// plain, safe store: it just takes the already-constructed adapter. From the
    /// next frame on, `frame()` pushes semantics to it and routes its queued
    /// actions.
    pub(crate) fn attach_accessibility(&mut self, adapter: IosA11yAdapter) {
        self.a11y = Some(adapter);
    }

    /// The main adapter, for [`crate::ffi_glue::hosted_init_accessibility`] to
    /// build a hosted surface's adapter over its action queue. `None` before
    /// `frust_init_accessibility`.
    pub(crate) fn main_accessibility(&self) -> Option<&IosA11yAdapter> {
        self.a11y.as_ref()
    }

    /// Hold hosted surface `surface_id`'s adapter beside the main one
    /// (`frust_hosted_init_accessibility`); the next publish serves it its
    /// subtree. A no-op without the main adapter, whose queue it was built over.
    pub(crate) fn attach_hosted_accessibility(&mut self, surface_id: u64, adapter: IosA11yAdapter) {
        if let Some(a11y) = self.a11y.as_mut() {
            a11y.attach_hosted(surface_id, adapter);
        }
    }

    /// Drop hosted surface `surface_id`'s adapter
    /// (`frust_hosted_drop_accessibility`), restoring its view's class. A
    /// no-op for a surface with none.
    pub(crate) fn detach_hosted_accessibility(&mut self, surface_id: u64) {
        if let Some(a11y) = self.a11y.as_mut() {
            a11y.detach_hosted(surface_id);
        }
    }

    /// Publish the current accessibility tree to the iOS accesskit adapter, if it
    /// changed since the last push (generation-gated).
    /// Must run **after** [`Self::frame`]'s layout so node bounds are valid.
    ///
    /// Gated on the semantics generation exactly like the desktop/Android
    /// adapters (see `docs/CODE_STANDARDS.md`'s Semantics Conventions): the
    /// `AppTree::semantics_if_changed` check skips reassembling+re-pushing an
    /// unchanged tree, so a static screen pays no per-frame semantics cost — this
    /// closes the iOS adapter's former "recompute-on-every-active-frame" fallback.
    /// The adapter's own `update_if_active` is a second, finer gate: it pushes
    /// only while an assistive technology is active. The assembled tree is also
    /// snapshotted inside [`IosA11yAdapter::publish`] so a late-activating AT
    /// (one that connects on a static screen this gate would otherwise skip) is
    /// served real content immediately — the Android adapter's `tree_snapshot`
    /// design. A hosted adapter attached since the last push forces the walk.
    ///
    /// While a hosted record or a hosted adapter exists, the tree is split per
    /// view ([`split_hosted_semantics`]): the main adapter gets it without the
    /// hosted subtrees, each hosted adapter its own subtree with bounds local to
    /// its view (or a bare window while that is not published).
    pub(super) fn publish_semantics(&mut self) {
        // Cheap generation gate first (immutable `a11y` borrow, released before
        // the `&mut self.app` call below), mirroring the Android shell's
        // `publish_semantics`.
        let (last_gen, owes_push, has_hosted) = match self.a11y.as_ref() {
            Some(a11y) => (a11y.last_pushed_gen(), a11y.owes_push(), a11y.has_hosted()),
            None => return,
        };
        let update = if owes_push {
            Some(self.app.semantics())
        } else {
            self.app.semantics_if_changed(last_gen)
        };
        let Some(update) = update else {
            return; // tree unchanged since the last push
        };
        let current_gen = self.app.semantics_generation();
        let scale = self.display_scale();
        let hosting = has_hosted || !self.app.hosted_surface_frames().is_empty();
        let Some(a11y) = self.a11y.as_mut() else {
            return;
        };
        if !hosting {
            a11y.publish(update, current_gen, scale);
            return;
        }
        let split = split_hosted_semantics(update);
        let mut hosted_trees: BTreeMap<u64, SemanticsUpdate> = split.hosted.into_iter().collect();
        a11y.publish(split.main, current_gen, scale);
        for (surface_id, adapter) in a11y.hosted_mut() {
            let parts = hosted_trees.remove(&surface_id).map(|tree| {
                let focus = tree.focus_id();
                (tree.nodes, tree.root, focus)
            });
            adapter.publish_tree(crate::ffi_support::hosted_tree_update(parts, scale));
        }
        a11y.mark_pushed(current_gen);
    }
}
