//! The one reconcile rule every optional child-view slot in this crate uses
//! (the accordion's and list row's leading/trailing views, the dialog's title
//! and title-trailing slot, the side sheet's footer): a slot is born, torn
//! down, or diffed in place, and a slot whose view stays present but whose pod
//! is missing is built rather than skipped.

use frust::authoring::{BuildCtx, ChangeFlags, ChildPod, View};

/// Reconcile one optional view slot in place.
///
/// - `None -> Some`: build the pod; layout and paint.
/// - `Some -> None`: tear the pod down (when there is one) and drop it; layout
///   and paint.
/// - `Some -> Some` with a pod: diff it, returning what the diff reports.
/// - `Some -> Some` with no pod: build it, exactly like a newly born slot.
/// - `None -> None`: nothing.
pub(crate) fn reconcile_view_slot<State: 'static, V: View<State>>(
    prev: Option<&V>,
    next: Option<&V>,
    pod: &mut Option<ChildPod>,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    if let (Some(a), Some(b), Some(p)) = (prev, next, pod.as_mut()) {
        return frust::authoring::rebuild_child(a, b, p, ctx);
    }
    match (prev, next) {
        (_, Some(v)) => {
            *pod = Some(frust::authoring::build_child(v, ctx));
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (Some(v), None) => {
            if let Some(p) = pod.as_mut() {
                frust::authoring::teardown_child(v, p, ctx);
            }
            *pod = None;
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (None, None) => ChangeFlags::NONE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    use frust::authoring::{BoxConstraints, LayoutCtx, PaintCtx, PaintScene, Widget};
    use kurbo::Size;

    /// What a newly born (or dropped) slot reports.
    const LAYOUT_PAINT: ChangeFlags = ChangeFlags::LAYOUT.union(ChangeFlags::PAINT);

    /// How often a [`Leaf`] was built and torn down.
    #[derive(Default)]
    struct Counts {
        builds: Cell<u32>,
        teardowns: Cell<u32>,
    }

    /// A fixed-size leaf counting its builds and teardowns.
    struct Leaf {
        width: f64,
        counts: Rc<Counts>,
    }

    struct LeafWidget {
        width: f64,
    }

    impl View<()> for Leaf {
        type Element = LeafWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget {
            self.counts.builds.set(self.counts.builds.get() + 1);
            LeafWidget { width: self.width }
        }
        fn rebuild(&self, prev: &Self, e: &mut LeafWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            e.width = self.width;
            if prev.width == self.width {
                ChangeFlags::NONE
            } else {
                ChangeFlags::LAYOUT
            }
        }
        fn teardown(&self, _e: &mut LeafWidget, _ctx: &mut BuildCtx<'_>) {
            self.counts.teardowns.set(self.counts.teardowns.get() + 1);
        }
    }

    impl Widget for LeafWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(self.width, 10.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    fn leaf(width: f64, counts: &Rc<Counts>) -> Leaf {
        Leaf {
            width,
            counts: counts.clone(),
        }
    }

    /// The width the slot's pod lays out at, or `None` with no pod.
    fn laid_width(pod: &mut Option<ChildPod>) -> Option<f64> {
        let mut ctx = LayoutCtx::new();
        let bc = BoxConstraints::new(Size::ZERO, Size::new(500.0, 500.0));
        pod.as_mut().map(|p| p.layout_child(&mut ctx, &bc).width)
    }

    #[test]
    fn a_slot_toggled_on_off_and_on_again_is_built_torn_down_and_rebuilt() {
        let counts = Rc::new(Counts::default());
        let mut counter = 0u64;
        let mut pod: Option<ChildPod> = None;

        // On.
        let first = leaf(40.0, &counts);
        let mut ctx = BuildCtx::new(&mut counter);
        let flags = reconcile_view_slot(None, Some(&first), &mut pod, &mut ctx);
        assert_eq!(flags, LAYOUT_PAINT);
        assert_eq!(laid_width(&mut pod), Some(40.0));

        // Diffed in place: same view type, a new width, no rebuild of the pod.
        let wider = leaf(60.0, &counts);
        let flags = reconcile_view_slot(Some(&first), Some(&wider), &mut pod, &mut ctx);
        assert_eq!(flags, ChangeFlags::LAYOUT, "the child's own diff flags");
        assert_eq!(laid_width(&mut pod), Some(60.0));
        assert_eq!(counts.builds.get(), 1, "diffed, not rebuilt");

        // Off.
        let flags = reconcile_view_slot(Some(&wider), None, &mut pod, &mut ctx);
        assert_eq!(flags, LAYOUT_PAINT);
        assert!(pod.is_none());
        assert_eq!(counts.teardowns.get(), 1, "the dropped pod was torn down");

        // Still off.
        let flags = reconcile_view_slot::<(), Leaf>(None, None, &mut pod, &mut ctx);
        assert_eq!(flags, ChangeFlags::NONE);
        assert!(pod.is_none());

        // On again.
        let again = leaf(30.0, &counts);
        let flags = reconcile_view_slot(None, Some(&again), &mut pod, &mut ctx);
        assert_eq!(flags, LAYOUT_PAINT);
        assert_eq!(laid_width(&mut pod), Some(30.0));
        assert_eq!((counts.builds.get(), counts.teardowns.get()), (2, 1));
    }

    #[test]
    fn a_present_slot_with_a_missing_pod_is_built_like_a_new_slot() {
        let counts = Rc::new(Counts::default());
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let mut pod: Option<ChildPod> = None;
        let prev = leaf(20.0, &counts);
        let next = leaf(50.0, &counts);

        let flags = reconcile_view_slot(Some(&prev), Some(&next), &mut pod, &mut ctx);

        assert_eq!(flags, LAYOUT_PAINT, "the flags a newly born slot returns");
        assert_eq!(laid_width(&mut pod), Some(50.0), "built from the next view");
        assert_eq!((counts.builds.get(), counts.teardowns.get()), (1, 0));
    }
}
