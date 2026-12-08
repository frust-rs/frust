//! Test fixtures shared by the overlay modules' `#[cfg(test)]` suites
//! (`sheet`, `side_sheet`, `dialog`): the pointer-recording probe leaf and
//! the frame-pump loop. Each module keeps its own navigator rig, because the
//! rigs differ in state shape and area; only what is genuinely identical
//! lives here.

use std::cell::Cell;
use std::rc::Rc;

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx,
    PaintScene, PointerPhase, View, Widget,
};
use kurbo::Size;

/// What a [`Probe`] saw: its paints, the `Down`s routed to it, and the taps it
/// completed (an `Up` after one of those `Down`s).
#[derive(Default)]
pub(crate) struct ProbeHits {
    pub(crate) paints: Cell<u32>,
    pub(crate) downs: Cell<u32>,
    pub(crate) taps: Cell<u32>,
}

/// A fixed-size leaf recording into shared [`ProbeHits`]: the "this page is
/// built" probe, and a content row with a tap handler.
pub(crate) struct Probe {
    size: Size,
    hits: Rc<ProbeHits>,
}

pub(crate) struct ProbeWidget {
    size: Size,
    hits: Rc<ProbeHits>,
    pressed: bool,
}

pub(crate) fn probe(width: f64, height: f64, hits: &Rc<ProbeHits>) -> Probe {
    Probe {
        size: Size::new(width, height),
        hits: hits.clone(),
    }
}

impl<State: 'static> View<State> for Probe {
    type Element = ProbeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
        ProbeWidget {
            size: self.size,
            hits: self.hits.clone(),
            pressed: false,
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut ProbeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.hits = self.hits.clone();
        ChangeFlags::NONE
    }
}

impl Widget for ProbeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(self.size)
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        self.hits.paints.set(self.hits.paints.get() + 1);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        match p.phase {
            PointerPhase::Down => {
                self.hits.downs.set(self.hits.downs.get() + 1);
                self.pressed = true;
                ctx.capture_pointer();
            }
            PointerPhase::Up => {
                if self.pressed {
                    self.hits.taps.set(self.hits.taps.get() + 1);
                }
                self.pressed = false;
            }
            PointerPhase::Cancel => self.pressed = false,
            PointerPhase::Move => {}
        }
        EventResult::Handled
    }
}

/// The app's frame loop: `frame(t)` at every 50ms from `from_ms` through
/// `to_ms`. Each rig passes its own paint-then-flush body.
pub(crate) fn pump_frames(from_ms: f64, to_ms: f64, mut frame: impl FnMut(f64)) {
    let mut t = from_ms;
    while t <= to_ms {
        frame(t);
        t += 50.0;
    }
}
