//! The notice a root shows once its root build closure or a view panicked (`RenderRoot::rebuild`),
//! built from baseline widgets with fixed colours so it reads with or without a theme. It appears on
//! Android and iOS only, in unwinding builds: their shells catch the panic and rebuild the same root
//! on the next frame. A desktop app exits at the panic, and the browser traps before the root
//! records it.

use std::sync::Once;

use frust_core::{AnyView, BuildCtx, RebuildFailure, RebuildStage, View, Widget};
use frust_text::{FontFamily, FontWeight, GenericSlot, OverflowWrap};
use frust_widgets::{EdgeInsets, Padding, column, container, safe_area, scroll_view, text};
use peniko::Color;

/// The notice's ground, an opaque dark red.
const GROUND: Color = Color::from_rgb8(0x5A, 0x14, 0x14);
/// The notice's near-white text.
const INK: Color = Color::from_rgb8(0xFA, 0xF5, 0xF5);
/// Space between the safe area and the text.
const PADDING: f64 = 16.0;
/// Space between two paragraphs.
const GAP: f64 = 12.0;

/// The last paragraph after a first build, which had no tree yet.
const CLOSING_BUILD: &str = "Nothing was built. The log has the file and line. Restart the app.";
/// The last paragraph after a later rebuild.
const CLOSING_REBUILD: &str =
    "The previous tree was torn down. The log has the file and line. Restart the app.";

/// Claimed by the first of [`install`] and [`set_rebuild_failure_notice`].
static INSTALL: Once = Once::new();

/// Install the notice, once per process, unless the app chose its own first.
pub(crate) fn install() {
    INSTALL.call_once(|| frust_core::set_rebuild_failure_notice(notice));
}

/// Replace the notice shown in place of a tree whose build or rebuild panicked. By default an app
/// started with [`app!`](crate::app) shows the panic message on a dark red ground.
///
/// The notice appears on Android and iOS, in unwinding builds, for a panic in the root's build
/// closure or in a view's build or rebuild. The very first build is covered too: the app still
/// starts, and its first frame shows the notice. Nothing is shown elsewhere: a desktop app exits
/// at the panic, the browser traps, and release profiles abort.
///
/// An app that calls [`android_app!`](crate::android_app) or [`ios_app!`](crate::ios_app) itself
/// gets a blank notice unless it calls this. The `testing` driver installs none.
///
/// `build` is process-wide and the last call wins, whether it runs before or after the app starts.
/// The widget it returns must be static: it outlives the app's view, so none of its callbacks may
/// need app state.
pub fn set_rebuild_failure_notice(
    build: fn(&RebuildFailure, &mut BuildCtx<'_>) -> Box<dyn Widget>,
) {
    // Claimed first, so that a later `install` keeps the app's choice.
    INSTALL.call_once(|| {});
    frust_core::set_rebuild_failure_notice(build);
}

fn notice(failure: &RebuildFailure, ctx: &mut BuildCtx<'_>) -> Box<dyn Widget> {
    let (heading, closing) = match failure.during {
        RebuildStage::Build => ("The UI panicked while building", CLOSING_BUILD),
        _ => ("The UI panicked while rebuilding", CLOSING_REBUILD),
    };
    let monospace =
        FontFamily::stack_with_generic(std::iter::empty::<String>(), GenericSlot::Monospace);
    let paragraphs = column()
        .gap(GAP)
        .child(text(heading).color(INK).weight(FontWeight::BOLD))
        .child(
            text(failure.message.as_str())
                .color(INK)
                .family(monospace)
                // Paths and type names are long unbroken tokens.
                .overflow_wrap(OverflowWrap::Anywhere),
        )
        .child(text(closing).color(INK));
    let scrolling = scroll_view(Padding(EdgeInsets::all(PADDING), paragraphs));
    let ground = container(safe_area(scrolling)).fill(GROUND);
    AnyView::<()>::new(ground).build(ctx)
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use frust_core::{BoxConstraints, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, RenderRoot};
    use kurbo::Size;

    use super::*;

    struct Own;

    impl Widget for Own {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    impl View<()> for Own {
        type Element = Own;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> Own {
            panic!("broken on purpose")
        }
        fn rebuild(&self, _prev: &Self, _el: &mut Own, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    fn own_notice(_failure: &RebuildFailure, _ctx: &mut BuildCtx<'_>) -> Box<dyn Widget> {
        Box::new(Own)
    }

    // This binary's only test of the process-wide builder; the default notice is covered by
    // `tests/rebuild_failure_notice.rs`, in a process of its own.
    #[test]
    fn a_builder_the_app_chose_before_starting_survives_the_install() {
        set_rebuild_failure_notice(own_notice);
        install();

        let mut root: RenderRoot<(), Own> = RenderRoot::new();
        let first = catch_unwind(AssertUnwindSafe(|| root.rebuild(&mut |_| Own, &mut ())));
        assert!(first.is_err());
        root.rebuild(&mut |_| Own, &mut ());

        // The default notice is a tree of several widgets; the app's own is a single leaf.
        assert_eq!(root.inspect().len(), 1);
    }
}
