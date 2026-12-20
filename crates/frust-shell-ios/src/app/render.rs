//! Hosted surfaces on the render side: one painted frame's hosted scenes
//! ([`HostedScenes`]) and the pass that draws each on its own hosted surface
//! after the main frame ([`render_hosted_scenes`]).
//!
//! Both executor arms reach it through [`super::render_scene`], whatever the
//! overlay switch says; nothing hosted is ever encoded into the main surface's
//! frame, and a draw with no live surface is drawn nowhere. Spoke doc:
//! `docs/shells/native-view-hosting.md` (Hosted surfaces).

use frust_render::DeferredPresent;
use frust_render::overlay::OverlayFrame;
use frust_shell_common::hosted_surface::{HostedDraw, assemble_hosted_draws};

use crate::ffi_glue::FrameHosted;

/// One painted frame's hosted scenes (`frust_shell_common::hosted_surface::
/// hosted_draws`, one per record that carries a scene) and the device scale
/// they are drawn at. Rides the frame to the render side beside the main scene
/// ([`super::PaintedScene`] in the split); empty, and allocation-free, while
/// nothing is hosted. `Send` like the rest of the frame.
#[derive(Debug)]
pub(crate) struct HostedScenes {
    /// The drawable scenes, in paint order.
    pub(crate) draws: Vec<HostedDraw>,
    /// Logical to physical px: the same sanitised value the main scene's root
    /// transform used.
    pub(crate) scale: f64,
}

/// Draw one frame's hosted scenes on the hosted surfaces taken out for it,
/// after the main frame: [`assemble_hosted_draws`] pairs each draw with its
/// live surface (ascending id), and each pair is drawn whole at origin zero
/// with `OverlaySurface::render_scene` at the device scale.
///
/// `defer` is the present-sync arm: armed, each drawn frame is handed back as
/// a [`DeferredPresent`] under its surface id, for the caller to park with the
/// main frame so the UI thread presents them all inside its `CATransaction`;
/// unarmed, each is presented here at once and nothing is returned. A live
/// surface with no draw this frame keeps its last frame. An engine refusal
/// leaves that surface's previous frame on screen and is noted for the log
/// its land writes.
pub(crate) fn render_hosted_scenes(
    hosted: &HostedScenes,
    surfaces: &mut FrameHosted,
    defer: bool,
) -> Vec<(u64, DeferredPresent)> {
    let mut deferred = Vec::new();
    for draw in assemble_hosted_draws(&hosted.draws, surfaces.live_ids()) {
        let Some(surface) = surfaces.surface_mut(draw.surface_id) else {
            continue;
        };
        match surface.render_scene(&draw.scene, hosted.scale) {
            Ok(OverlayFrame::Rendered(_)) => {
                if defer {
                    if let Some(frame) = surface.take_deferred_present() {
                        deferred.push((draw.surface_id, frame));
                    }
                } else {
                    surface.present();
                }
            }
            // A stale swapchain was reconfigured, or no image this time: the
            // next frame draws again.
            Ok(OverlayFrame::Reconfigured | OverlayFrame::Skipped) => {}
            Err(error) => surfaces.note_refusal(draw.surface_id, &error),
        }
    }
    deferred
}
