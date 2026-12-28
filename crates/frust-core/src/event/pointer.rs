//! Pointer, cursor, scroll and scale vocabulary: what a hit-tested event carries.

use kurbo::Point;

/// Which button a pointer event carries; touch and pen contacts report `Primary`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

/// A gesture's phase: `Down`, zero or more `Move`s, then `Up` or `Cancel` (the platform stole
/// the gesture). Both terminal phases release capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// One pointer event: phase, position, button; tool, pressure and tilt ride beside it, in
/// [`EventCtx::pointer_details`](crate::event::EventCtx::pointer_details).
/// `position` is logical pixels in the receiving widget's local space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    pub phase: PointerPhase,
    pub position: Point,
    pub button: PointerButton,
}

/// The kind of device a pointer contact comes from — one half of a [`PointerId`]. A pen is
/// `Touch`; read its tool from [`EventCtx::pointer_details`](crate::event::EventCtx::pointer_details).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerSource {
    Mouse,
    Touch,
}

/// A contact's identity: its source plus the shell's slot (`0` is the gesture's first contact;
/// the mouse only has `0`). It rides beside a [`PointerEvent`], never inside it; see
/// [`InputEvent::PointerContact`](crate::event::InputEvent::PointerContact) for the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PointerId {
    pub source: PointerSource,
    pub slot: u32,
}

impl PointerId {
    /// The mouse: the identity a bare `InputEvent::Pointer` carries.
    pub const MOUSE: PointerId = PointerId {
        source: PointerSource::Mouse,
        slot: 0,
    };

    /// The touch contact in `slot` (`0` for the gesture's first finger).
    pub const fn touch(slot: u32) -> PointerId {
        PointerId {
            source: PointerSource::Touch,
            slot,
        }
    }
}

/// What is touching. `#[non_exhaustive]`: an out-of-tree `match` needs a wildcard arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerTool {
    Finger,
    Pen,
    /// The other end of a pen. Only Android reports it.
    Eraser,
    Mouse,
}

/// How a pen is held, in radians — the convention Flutter and Android use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenTilt {
    /// The angle from the perpendicular to the screen: `0.0` is upright, `PI/2` lies flat on the
    /// screen.
    pub tilt: f32,
    /// Where the pen points, projected on the screen, in `(-PI, PI]`: `0.0` is up the screen from
    /// the contact point, `PI/4` up and right, `-PI/2` left, `PI` down.
    pub orientation: f32,
}

/// What a contact reports beside its [`PointerEvent`]; see
/// [`InputEvent::PointerContactDetailed`](crate::event::InputEvent::PointerContactDetailed).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PointerDetails {
    pub tool: PointerTool,
    /// `0.0..=1.0`. `None`: no pressure is reported (a finger, the mouse), neither zero nor one.
    pub pressure: Option<f32>,
    /// How a pen is held; `None` when the contact reports no tilt.
    pub tilt: Option<PenTilt>,
}

impl PointerDetails {
    /// A contact made by `tool`, with no pressure and no tilt.
    pub const fn new(tool: PointerTool) -> PointerDetails {
        PointerDetails {
            tool,
            pressure: None,
            tilt: None,
        }
    }

    /// The same contact reporting `pressure`, clamped to `0.0..=1.0`; a NaN reports none.
    pub fn with_pressure(self, pressure: f32) -> PointerDetails {
        PointerDetails {
            pressure: (!pressure.is_nan()).then(|| pressure.clamp(0.0, 1.0)),
            ..self
        }
    }

    /// The same contact reporting `tilt`.
    pub fn with_tilt(self, tilt: PenTilt) -> PointerDetails {
        PointerDetails {
            tilt: Some(tilt),
            ..self
        }
    }

    /// What a contact known only by its id is: `Mouse` or `Finger`, no pressure, no tilt.
    pub const fn for_pointer(pointer_id: PointerId) -> PointerDetails {
        PointerDetails::new(match pointer_id.source {
            PointerSource::Mouse => PointerTool::Mouse,
            PointerSource::Touch => PointerTool::Finger,
        })
    }
}

/// The platform-neutral cursor a widget requests through `EventCtx::set_cursor`; the desktop and
/// web shells honour it, the iOS and Android shells do not read it. `#[non_exhaustive]`: an
/// out-of-tree `match` degrades an unknown variant to [`CursorIcon::Default`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CursorIcon {
    /// The host arrow; what a pass in which no widget asked resolves to.
    #[default]
    Default,
    /// The clickable hand.
    Pointer,
    Text,
    Grab,
    Grabbing,
    ColResize,
    RowResize,
    /// A diagonal resize from the top-left to the bottom-right corner (`nwse-resize`).
    NwseResize,
    /// A diagonal resize from the top-right to the bottom-left corner (`nesw-resize`).
    NeswResize,
    /// A refused action: a disabled control, or a drop target rejecting the drag.
    NotAllowed,
    Crosshair,
    Move,
    ZoomIn,
    ZoomOut,
}

/// A scroll amount `(x, y)`: `Lines` from a mouse wheel, `Pixels` (logical) from a precision
/// trackpad or touch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollDelta {
    Lines(f64, f64),
    Pixels(f64, f64),
}

/// A scale gesture's phase. No `Cancel`: every shipped source reports a clean bracket, or a lone
/// `Update` for a notch wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalePhase {
    Begin,
    Update,
    End,
}

/// A pinch/zoom event — [`InputEvent::Scroll`](crate::event::InputEvent::Scroll)'s hit-tested
/// sibling, carrying a multiplicative delta and a focal point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleEvent {
    pub phase: ScalePhase,
    /// This event's multiplicative change, not a running total: `1.0` is a no-op.
    pub scale_delta: f64,
    /// The fixed point of the zoom, in local logical space; translated like a pointer position.
    pub focal: Point,
    /// Rate of scale change per second; `0.0` from every shipped source, which reports none.
    pub velocity: f64,
    /// Radians since the previous event, clockwise-positive (y down); `0.0` if unreported or Begin/End.
    pub rotation_delta: f64,
}
