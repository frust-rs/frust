//! Semantics-only views: [`semantics(child)`](semantics) annotates a child's
//! accessibility subtree without changing how it lays out or paints, and
//! [`semantics_label(text)`](semantics_label) announces a piece of text with no
//! visible widget.
//!
//! # The wrapper
//!
//! [`SemanticsView`] lays out, paints and routes events exactly as its child
//! does. Its only contribution is to the accessibility tree: the child's
//! nodes are published beneath one container node, optionally carrying a
//! [`label`](SemanticsView::label), [`value`](SemanticsView::value),
//! [`hint`](SemanticsView::hint), a [`role`](SemanticsView::role) or a
//! [`heading`](SemanticsView::heading) level.
//!
//! # Default role
//!
//! With no explicit role the node is [`Role::Group`] as soon as a label,
//! value or hint is set, and [`Role::GenericContainer`] only for a wrapper
//! that sets none of them. Phone accessibility adapters filter
//! `GenericContainer` nodes out of the tree, so a labelled wrapper left as a
//! generic container would never become an accessibility element.
//!
//! # Merging
//!
//! [`merged(true)`](SemanticsView::merged) publishes the wrapper as ONE leaf
//! node carrying its role, label, value, hint, level and actions, and does not
//! descend into the child's semantics. The child's own nodes, including any
//! control inside, are then no longer separately reachable.
//!
//! [`heading`](SemanticsView::heading), [`image`](SemanticsView::image) and
//! [`button`](SemanticsView::button) only IMPLY merging, and only when the
//! wrapper has its own label or value: without one the wrapper stays a
//! container over the child's nodes, so the child's text is still announced.
//! An explicit `merged(..)` always wins, whatever the call order.
//!
//! # Hiding
//!
//! [`hidden(true)`](SemanticsView::hidden) does **not** mark nodes hidden. The
//! wrapper simply does not descend into the child's semantics, so neither the
//! container node nor any node of the subtree is present in the published
//! tree. The child still lays out, paints and receives events.
//!
//! # Live regions
//!
//! [`live(..)`](SemanticsView::live) marks the node so a screen reader speaks
//! its label when it appears or changes, wherever focus is.
//!
//! # Adjustable controls
//!
//! The step builders ([`on_increment`](SemanticsView::on_increment), Flutter's `onIncrease`, and
//! its siblings) make the wrapper, typically over a [`canvas`](crate::canvas), a control a screen
//! reader steps. The action reaches the wrapper itself, not as a tap at the centre as
//! [`tappable`](SemanticsView::tappable) does. Unroled it is a [`Role::Slider`], the one role
//! both iOS and Android make adjustable.
//!
//! # Activation
//!
//! [`on_click`](SemanticsView::on_click) advertises [`Action::Click`] and runs a callback on the
//! wrapper itself when a screen reader, Switch Access or Voice Control activates the node. The
//! answered activation never reaches the child as a tap, while a real finger tap still does.
//! Without `on_click`, an activation of a [`tappable`](SemanticsView::tappable) wrapper falls back
//! to a tap at the centre of the node.

use std::rc::Rc;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsAction, SemanticsCtx, View, Widget, any,
};
use kurbo::{Point, Size};

use frust_core::accesskit::{Action, CustomAction, Live, Node, Role};

use crate::authoring::{
    ErasedArgCallback, ErasedCallback, TypedArgCallback, erase_callback, erase_callback_arg,
};

/// A view-held step callback, erased on build.
type StepCallback<State> = Rc<dyn Fn(&mut State)>;

/// The values a [`SemanticsView`] publishes, shared by the view and its widget.
#[derive(Clone, PartialEq)]
struct Published {
    label: Option<String>,
    value: Option<String>,
    hint: Option<String>,
    /// `None` until set; resolved to a default at publish time.
    role: Option<Role>,
    level: Option<usize>,
    hidden: bool,
    /// The explicit request made by `merged(bool)`; wins over `merge_implied`.
    merged: Option<bool>,
    /// True exactly while the role is one a convenience builder set
    /// (heading, image, button); cleared by `role`.
    merge_implied: bool,
    tappable: bool,
    /// Whether an `on_click` callback is installed.
    click: bool,
    /// Whether a step or set-value callback is installed (closures are not
    /// comparable, so the diff sees these instead).
    increment: bool,
    decrement: bool,
    set_value: bool,
    /// `[value, min, max]`.
    numeric: Option<[f64; 3]>,
    /// Only a positive, finite step is kept.
    step: Option<f64>,
    disabled: bool,
    /// `None` for a node that is not a disclosure.
    expanded: Option<bool>,
    /// `None` publishes no live-region setting.
    live: Option<Live>,
    /// `(id, label)` in call order, ids unique.
    custom_actions: Vec<(i32, String)>,
}

impl Published {
    /// Whether any adjustable-control callback is installed.
    fn adjustable(&self) -> bool {
        self.increment || self.decrement || self.set_value
    }

    /// Whether the unroled wrapper is implied to be a merged control.
    fn implies_control(&self) -> bool {
        self.adjustable() || self.click
    }

    /// Whether the wrapper is published as one leaf. An explicit request
    /// decides alone; an implied one also needs a label or value, so the
    /// child's text is not lost behind a nameless leaf.
    fn is_merged(&self) -> bool {
        let implied = self.merge_implied || (self.role.is_none() && self.implies_control());
        match self.merged {
            Some(explicit) => explicit,
            None => implied && (self.label.is_some() || self.value.is_some()),
        }
    }

    /// The explicit role, else [`Role::Slider`] for an adjustable wrapper, else [`Role::Button`]
    /// for one with `on_click`, else [`Role::Group`] when any descriptive text is set, else
    /// [`Role::GenericContainer`] (a pure pass-through).
    fn resolved_role(&self) -> Role {
        match self.role {
            Some(role) => role,
            None if self.adjustable() => Role::Slider,
            None if self.click => Role::Button,
            None if self.label.is_some()
                || self.value.is_some()
                || self.hint.is_some()
                || !self.custom_actions.is_empty() =>
            {
                Role::Group
            }
            None => Role::GenericContainer,
        }
    }

    fn fill(&self, node: &mut Node) {
        if let Some([value, min, max]) = self.numeric {
            node.set_numeric_value(value);
            node.set_min_numeric_value(min);
            node.set_max_numeric_value(max);
        }
        if let Some(step) = self.step {
            node.set_numeric_value_step(step);
        }
        if self.disabled {
            node.set_disabled();
        } else {
            self.add_actions(node);
        }
        if let Some(label) = &self.label {
            node.set_label(label.as_str());
        }
        if let Some(value) = &self.value {
            node.set_value(value.as_str());
        }
        if let Some(hint) = &self.hint {
            node.set_description(hint.as_str());
        }
        if let Some(level) = self.level {
            node.set_level(level);
        }
        if let Some(expanded) = self.expanded {
            node.set_expanded(expanded);
        }
        if let Some(live) = self.live {
            node.set_live(live);
        }
    }

    fn add_actions(&self, node: &mut Node) {
        for (on, action) in [
            (self.tappable || self.click, Action::Click),
            (self.increment, Action::Increment),
            (self.decrement, Action::Decrement),
            (self.set_value, Action::SetValue),
        ] {
            if on {
                node.add_action(action);
            }
        }
        if !self.custom_actions.is_empty() {
            node.add_action(Action::CustomAction);
            node.set_custom_actions(
                self.custom_actions
                    .iter()
                    .map(|(id, label)| CustomAction {
                        id: *id,
                        description: label.as_str().into(),
                    })
                    .collect::<Vec<_>>(),
            );
        }
    }
}

/// A declarative semantics wrapper. See the [module docs](self).
pub struct SemanticsView<State: 'static> {
    child: frust_core::AnyView<State>,
    props: Published,
    on_click: Option<StepCallback<State>>,
    on_increment: Option<StepCallback<State>>,
    on_decrement: Option<StepCallback<State>>,
    on_set_value: Option<TypedArgCallback<State, f64>>,
    custom: Vec<(i32, StepCallback<State>)>,
}

/// Wrap `child` so its accessibility subtree sits under one container node
/// that this view can label, re-role, merge or omit. Layout and paint are the
/// child's own.
pub fn semantics<State: 'static, V: View<State>>(child: V) -> SemanticsView<State> {
    SemanticsView {
        child: any(child),
        props: Published {
            label: None,
            value: None,
            hint: None,
            role: None,
            level: None,
            hidden: false,
            merged: None,
            merge_implied: false,
            tappable: false,
            click: false,
            increment: false,
            decrement: false,
            set_value: false,
            numeric: None,
            step: None,
            disabled: false,
            expanded: None,
            live: None,
            custom_actions: Vec::new(),
        },
        on_click: None,
        on_increment: None,
        on_decrement: None,
        on_set_value: None,
        custom: Vec::new(),
    }
}

impl<State: 'static> SemanticsView<State> {
    /// Set the accessible label of the node.
    pub fn label(mut self, text: impl Into<String>) -> Self {
        self.props.label = Some(text.into());
        self
    }

    /// Set the accessible value of the node.
    pub fn value(mut self, text: impl Into<String>) -> Self {
        self.props.value = Some(text.into());
        self
    }

    /// Set the accessible hint of the node (published as the description,
    /// which iOS reads as the hint).
    ///
    /// On Android a text field gets it as hint text. Any other node with a
    /// label or text gets it appended to the content description after a
    /// comma, and a leaf with neither gets it as the description. A node with
    /// children and no label or text of its own gets none, and neither does a
    /// node that is itself a live region ([`live`](Self::live)); a node beneath
    /// one keeps its hint.
    pub fn hint(mut self, text: impl Into<String>) -> Self {
        self.props.hint = Some(text.into());
        self
    }

    /// Set the role of the node. Unset, the role is [`Role::Slider`] when a
    /// step or set-value callback is installed, [`Role::Button`] with
    /// [`on_click`](Self::on_click), [`Role::Group`] when a label,
    /// value or hint is set and [`Role::GenericContainer`] otherwise.
    /// A role other than [`Role::Heading`] drops any level set earlier by
    /// [`heading`](Self::heading), so the last call wins. Setting a role also
    /// drops the merging that [`heading`](Self::heading),
    /// [`image`](Self::image), [`button`](Self::button),
    /// [`slider`](Self::slider) or a step callback implied; an explicit
    /// [`merged`](Self::merged) is kept.
    pub fn role(mut self, role: Role) -> Self {
        if role != Role::Heading {
            self.props.level = None;
        }
        self.props.merge_implied = false;
        self.props.role = Some(role);
        self
    }

    /// Mark the node as a heading of `level` (1 is the top level, as in
    /// HTML). Sets the role to [`Role::Heading`]; the platform level is
    /// zero-based, so `level - 1` is stored. A `level` of 0 is clamped to 1,
    /// the same node as `heading(1)`.
    ///
    /// Implies [`merged`](Self::merged): with a [`label`](Self::label) or
    /// [`value`](Self::value) the heading is published as ONE leaf. Without
    /// either it stays a heading container over the child's nodes, so the
    /// child's text is still announced; on iOS a container over an exposed
    /// child may be dropped, so the child is then announced without the
    /// heading level. Give the heading a `.label(..)` to get one leaf. An
    /// explicit `merged(..)` wins in either call order, and a later
    /// [`role`](Self::role) drops the implied merging.
    pub fn heading(mut self, level: usize) -> Self {
        self.props.role = Some(Role::Heading);
        self.props.level = Some(level.saturating_sub(1));
        self.props.merge_implied = true;
        self
    }

    /// Request or refuse merging, overriding what [`heading`](Self::heading),
    /// [`image`](Self::image) and [`button`](Self::button) imply, whatever the
    /// call order.
    ///
    /// `merged(true)` publishes ONE leaf node carrying this wrapper's role,
    /// label, value, hint, level and actions, without descending into the
    /// child's semantics. The child's own nodes, including any control
    /// inside, are no longer separately reachable. With no label or value
    /// that leaf has no name. `merged(false)` always publishes a container
    /// over the child's nodes.
    ///
    /// Merging that is only implied by a convenience builder applies just when
    /// the wrapper has its own label or value; see
    /// [`heading`](Self::heading).
    pub fn merged(mut self, merged: bool) -> Self {
        self.props.merged = Some(merged);
        self
    }

    /// Add [`Action::Click`] to the node. Unless [`on_click`](Self::on_click)
    /// is set, the framework delivers a click as a tap at the centre of the
    /// node's bounds, so the tappable child (a gesture detector or a button)
    /// must cover the wrapper's centre.
    pub fn tappable(mut self, tappable: bool) -> Self {
        self.props.tappable = tappable;
        self
    }

    /// An image: [`Role::Image`], implying [`merged`](Self::merged). It
    /// becomes one leaf only with a [`label`](Self::label) or
    /// [`value`](Self::value); without either it stays a container whose
    /// child is announced (on iOS a container over an exposed child may be
    /// dropped, so the child is announced without the image role).
    pub fn image(mut self) -> Self {
        self.props.role = Some(Role::Image);
        self.props.level = None;
        self.props.merge_implied = true;
        self
    }

    /// A button: [`Role::Button`], implying [`merged`](Self::merged), and
    /// [`tappable`](Self::tappable). It becomes one leaf, whose child nodes
    /// are not separately reachable, only with a [`label`](Self::label) or
    /// [`value`](Self::value); without either it stays a button container
    /// whose child is announced (on iOS a container over an exposed child may
    /// be dropped, so the child is announced without the button role). See
    /// [`tappable`](Self::tappable) for how the tap lands.
    pub fn button(mut self) -> Self {
        self.props.role = Some(Role::Button);
        self.props.level = None;
        self.props.merge_implied = true;
        self.props.tappable = true;
        self
    }

    /// Advertise [`Action::Click`] and run `f` when a screen reader, Switch
    /// Access or Voice Control activates the node. The activation reaches this
    /// wrapper directly and never taps the child; a real finger tap still
    /// goes to the child. Use it when a plain tap and an accessibility
    /// activation must differ, and prefer `button().on_click(..)` for a
    /// labelled key.
    ///
    /// With `on_click` set the callback always answers the activation,
    /// whatever [`tappable`](Self::tappable) or [`button`](Self::button) say;
    /// `tappable(false)` does not remove the advertisement. With no explicit
    /// [`role`](Self::role) the node is a [`Role::Button`], merged into one
    /// leaf when it has a [`label`](Self::label) or [`value`](Self::value).
    /// [`disabled(true)`](Self::disabled) advertises nothing and the callback
    /// is not run. With `merged(false)`, or no label or value, the wrapper is
    /// a container that still answers Click while the child's nodes stay
    /// separately reachable; on iOS a container over an exposed child may be
    /// dropped, so give the wrapper a `.label(..)` to get one leaf.
    pub fn on_click<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
        self.on_click = Some(Rc::new(f));
        self.props.click = true;
        self
    }

    /// Publish a named custom accessibility action and run `handler` when a
    /// screen reader invokes it (TalkBack's actions menu, VoiceOver's actions
    /// rotor). Repeatable; actions are offered in call order. Ids are scoped
    /// to this node, so there are no reserved ids, but they must be stable
    /// across rebuilds. A repeated `id` replaces the earlier action (last
    /// wins). A [`disabled`](Self::disabled) wrapper offers none. An unroled
    /// wrapper with an action is a [`Role::Group`].
    ///
    /// In a [`Tester`](crate::testing) invoke one with
    /// `tester.perform_action_with(target, Action::CustomAction,
    /// ActionData::CustomAction(id))`, and assert the offer with
    /// `custom_actions()` on the node in `tester.semantics()`.
    pub fn custom_action<F: Fn(&mut State) + 'static>(
        mut self,
        id: i32,
        label: impl Into<String>,
        handler: F,
    ) -> Self {
        self.props.custom_actions.retain(|(i, _)| *i != id);
        self.custom.retain(|(i, _)| *i != id);
        self.props.custom_actions.push((id, label.into()));
        self.custom.push((id, Rc::new(handler)));
        self
    }

    /// Omit the whole subtree, container included, from the accessibility
    /// tree. The subtree is omitted, not marked hidden: no node of it is
    /// published. The child still lays out, paints and handles events.
    pub fn hidden(mut self, hidden: bool) -> Self {
        self.props.hidden = hidden;
        self
    }

    /// Advertise [`Action::Increment`] and run `f` when a screen reader steps
    /// the control up (a swipe up on iOS). Flutter calls
    /// this `onIncrease`. The action reaches this wrapper directly, never as a
    /// tap on the child. With no explicit [`role`](Self::role) the node is a
    /// [`Role::Slider`], merged into one leaf when it has a
    /// [`label`](Self::label) or [`value`](Self::value).
    pub fn on_increment<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
        self.on_increment = Some(Rc::new(f));
        self.props.increment = true;
        self
    }

    /// Advertise [`Action::Decrement`] and run `f` when a screen reader steps
    /// the control down. Flutter calls this `onDecrease`. See
    /// [`on_increment`](Self::on_increment).
    pub fn on_decrement<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
        self.on_decrement = Some(Rc::new(f));
        self.props.decrement = true;
        self
    }

    /// Advertise [`Action::SetValue`] and run `f` with the number a platform
    /// asks for (Android's set-progress). `f` is called only with a finite
    /// number, clamped into the range [`numeric_value`](Self::numeric_value)
    /// publishes; with no range published it is passed through and the app
    /// clamps it into its own. See [`on_increment`](Self::on_increment).
    pub fn on_set_value<F: Fn(&mut State, f64) + 'static>(mut self, f: F) -> Self {
        self.on_set_value = Some(Rc::new(f));
        self.props.set_value = true;
        self
    }

    /// Publish a numeric `value` within `min..=max`. The spoken value text
    /// stays [`value`](Self::value); on Android a value text replaces the
    /// percent this range would otherwise be read as.
    pub fn numeric_value(mut self, value: f64, min: f64, max: f64) -> Self {
        self.props.numeric = Some([value, min, max]);
        self
    }

    /// Publish the size of one step of the numeric value. Ignored unless
    /// positive and finite.
    pub fn step(mut self, step: f64) -> Self {
        self.props.step = (step.is_finite() && step > 0.0).then_some(step);
        self
    }

    /// An adjustable slider: [`Role::Slider`], implying
    /// [`merged`](Self::merged) as [`button`](Self::button) does.
    pub fn slider(mut self) -> Self {
        self.props.role = Some(Role::Slider);
        self.props.level = None;
        self.props.merge_implied = true;
        self
    }

    /// Mark the node disabled. A disabled wrapper advertises no action, so a screen reader offers
    /// neither activation nor stepping, and `on_click` is not called. A Click sent to the node
    /// anyway falls back to a tap at its centre, so disable the child as well.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Publish whether the node is an expanded or collapsed disclosure: a row
    /// or button that opens a section in place. `Some(true)` (or `true`) means
    /// expanded and `Some(false)` collapsed; `None`, the default, means the
    /// node is not a disclosure and nothing is published.
    ///
    /// Only the state is published: it changes neither the role nor merging,
    /// and does not open or close anything. Set it on a wrapper that is an
    /// element in its own right, such as `button().label(..)`, and pass the
    /// new value on each rebuild.
    ///
    /// Through the pinned accessibility adapters iOS and Windows announce the
    /// state today; Android, macOS and Linux do not yet. An app that needs it
    /// spoken there can also set a [`value`](Self::value) string.
    ///
    /// On Windows a node with this state offers expand and collapse in place
    /// of invoke, and this wrapper does not answer those two requests.
    pub fn expanded(mut self, expanded: impl Into<Option<bool>>) -> Self {
        self.props.expanded = expanded.into();
        self
    }

    /// Mark the node as a live region, so that a screen reader speaks its text
    /// while focus is somewhere else: a status such as "Done, five steps" or
    /// "Download finished". [`Live::Polite`] waits for the current speech to
    /// finish and [`Live::Assertive`] interrupts it. Unset, the default, the
    /// node publishes no live setting.
    ///
    /// The text spoken is the node's [`label`](Self::label), so put it there
    /// and not only in [`value`](Self::value). Nodes beneath a live wrapper
    /// are live too: add [`merged(true)`](Self::merged) to a status line, or a
    /// child that shows the same text is announced as well. On Android a
    /// [`hint`](Self::hint) on the node that sets `live` is not published; a
    /// node beneath it keeps its own hint.
    ///
    /// An announcement happens when the node appears or its text changes, so
    /// the same text twice in a row is silent: change the text, or remove the
    /// node and add it again on a later rebuild. Nothing is spoken when no
    /// screen reader is running. A [`hidden`](Self::hidden) wrapper, or one
    /// inside a merged ancestor, publishes no node and announces nothing.
    ///
    /// ```
    /// use frust_widgets::{Live, SemanticsView, semantics, text};
    ///
    /// fn status_line(status: &str) -> SemanticsView<()> {
    ///     semantics(text(status))
    ///         .label(status)
    ///         .merged(true)
    ///         .live(Live::Polite)
    /// }
    /// # let _ = status_line("Download finished");
    /// ```
    pub fn live(mut self, level: Live) -> Self {
        self.props.live = Some(level);
        self
    }

    fn erase_handlers(&self) -> Handlers {
        Handlers {
            click: self.on_click.as_ref().map(erase_callback),
            increment: self.on_increment.as_ref().map(erase_callback),
            decrement: self.on_decrement.as_ref().map(erase_callback),
            set_value: self.on_set_value.as_ref().map(erase_callback_arg),
            custom: self
                .custom
                .iter()
                .map(|(id, f)| (*id, erase_callback(f)))
                .collect(),
        }
    }
}

/// The erased adjustable-control callbacks a [`SemanticsWidget`] runs.
struct Handlers {
    click: Option<ErasedCallback>,
    increment: Option<ErasedCallback>,
    decrement: Option<ErasedCallback>,
    set_value: Option<ErasedArgCallback<f64>>,
    custom: Vec<(i32, ErasedCallback)>,
}

/// The retained widget for a [`SemanticsView`].
pub struct SemanticsWidget {
    child: ChildPod,
    props: Published,
    handlers: Handlers,
}

/// `value` clamped into the published `min..=max`, either order; passed through with no
/// range, or with any NaN bound, which orders nothing.
fn clamp_to_published(value: f64, numeric: Option<[f64; 3]>) -> f64 {
    let Some([_, min, max]) = numeric else {
        return value;
    };
    // Checked first: `f64::min`/`max` return the non-NaN operand, so one NaN bound would
    // otherwise collapse every value onto the other bound.
    if min.is_nan() || max.is_nan() {
        return value;
    }
    value.clamp(min.min(max), min.max(max))
}

impl SemanticsWidget {
    /// Run the callback matching a routed action on this wrapper's own node.
    fn perform(&mut self, ctx: &mut EventCtx, routed: &SemanticsAction) -> EventResult {
        if self.props.disabled {
            return EventResult::Ignored;
        }
        let handlers = &mut self.handlers;
        let ran = match routed.action {
            Action::Click => handlers.click.as_mut().map(|f| f(ctx)).is_some(),
            Action::Increment => handlers.increment.as_mut().map(|f| f(ctx)).is_some(),
            Action::Decrement => handlers.decrement.as_mut().map(|f| f(ctx)).is_some(),
            Action::SetValue => match (handlers.set_value.as_mut(), routed.numeric_value()) {
                (Some(f), Some(value)) => {
                    f(ctx, clamp_to_published(value, self.props.numeric));
                    true
                }
                _ => false,
            },
            Action::CustomAction => match routed.custom_action_id() {
                Some(id) => handlers
                    .custom
                    .iter_mut()
                    .find(|(i, _)| *i == id)
                    .map(|(_, f)| f(ctx))
                    .is_some(),
                None => false,
            },
            _ => false,
        };
        if !ran {
            return EventResult::Ignored;
        }
        ctx.request_redraw();
        EventResult::Handled
    }
}

impl<State: 'static> View<State> for SemanticsView<State> {
    type Element = SemanticsWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> SemanticsWidget {
        SemanticsWidget {
            child: crate::authoring::build_child(&self.child, ctx),
            props: self.props.clone(),
            handlers: self.erase_handlers(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut SemanticsWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // The published node is read from this widget when the tree is
        // published, and the semantics generation advances only on a non-empty
        // rebuild. A change to any published value therefore raises PAINT, as
        // `IconButtonWidget::rebuild` does for its label.
        let published_changed = prev.props != self.props;
        if published_changed {
            element.props = self.props.clone();
        }
        // Closures are not comparable: reinstall them on every rebuild.
        element.handlers = self.erase_handlers();
        let mut flags =
            crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx);
        if published_changed {
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut SemanticsWidget, ctx: &mut BuildCtx<'_>) {
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for SemanticsWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Slot 0 is this wrapper's own node; any deeper target is the child's.
        if let InputEvent::Semantics(routed) = event
            && ctx.semantics_slot() == Some(0)
        {
            return self.perform(ctx, routed);
        }
        crate::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if self.props.hidden {
            return;
        }
        let role = self.props.resolved_role();
        if self.props.is_merged() {
            ctx.push_node(role, |node| self.props.fill(node));
            return;
        }
        let child = &self.child;
        ctx.push_container(
            role,
            |node| self.props.fill(node),
            |ctx| child.semantics_child(ctx),
        );
    }

    // Draws nothing of its own.
    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(child);
}

/// A declarative zero-size leaf that announces `text`. See [`semantics_label`].
pub struct SemanticsLabelView {
    text: String,
}

/// A zero-size leaf with no visible output that publishes one
/// [`Role::Label`] node carrying `text` (as its value, which is what
/// platforms read for a static-text node). Use it to announce a screen title
/// without a visible widget.
pub fn semantics_label(text: impl Into<String>) -> SemanticsLabelView {
    SemanticsLabelView { text: text.into() }
}

/// The retained widget for a [`SemanticsLabelView`].
pub struct SemanticsLabelWidget {
    text: String,
}

impl<State: 'static> View<State> for SemanticsLabelView {
    type Element = SemanticsLabelWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> SemanticsLabelWidget {
        SemanticsLabelWidget {
            text: self.text.clone(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut SemanticsLabelWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        if prev.text != self.text {
            element.text = self.text.clone();
            // The announced text is published from this widget, so a change
            // raises PAINT to advance the semantics generation.
            return ChangeFlags::PAINT;
        }
        ChangeFlags::NONE
    }
}

impl Widget for SemanticsLabelWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::ZERO)
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_node(Role::Label, |node| {
            node.set_value(self.text.as_str());
        });
    }

    fn hit_test_self(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{RecordingScene, leaf};
    use frust_core::RenderRoot;
    use frust_core::accesskit::Action;
    use std::any::Any;

    fn semantics_of<V: View<()>>(
        mut logic: impl FnMut(&mut ()) -> V,
    ) -> frust_core::SemanticsUpdate {
        let mut root: RenderRoot<(), V> = RenderRoot::new();
        root.rebuild(&mut logic, &mut ());
        let mut tcx = frust_text::TextContext::new();
        root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
        root.semantics()
    }

    fn count(update: &frust_core::SemanticsUpdate, role: Role) -> usize {
        update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == role)
            .count()
    }

    #[test]
    fn publishes_label_and_role_and_keeps_child_nodes_beneath() {
        let update = semantics_of(|_| {
            semantics(crate::button("go", |_: &mut ()| {}))
                .label("group")
                .role(Role::Group)
        });
        let (gid, group) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group)
            .expect("wrapper publishes its container");
        assert_eq!(group.label(), Some("group"));
        let (bid, _) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button)
            .expect("child's node is kept");
        let (parent_id, _) = update
            .nodes
            .iter()
            .find(|(_, n)| n.children().contains(bid))
            .expect("child's node has a parent");
        assert_eq!(parent_id, gid, "the container is the child's parent");
    }

    #[test]
    fn heading_sets_role_and_zero_based_level() {
        let update = semantics_of(|_| semantics(leaf(10.0, 10.0)).heading(2));
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Heading)
            .expect("heading node");
        assert_eq!(node.level(), Some(1));
    }

    #[test]
    fn hidden_leaves_no_node_from_the_subtree() {
        let update = semantics_of(|_| {
            semantics(crate::button("go", |_: &mut ()| {}))
                .label("group")
                .hidden(true)
        });
        assert_eq!(count(&update, Role::Button), 0);
        assert_eq!(count(&update, Role::GenericContainer), 0);
        assert!(update.nodes.iter().all(|(_, n)| n.label() != Some("group")));
    }

    #[test]
    fn semantics_label_is_zero_size_with_one_node() {
        let update = semantics_of(|_| semantics_label("Settings"));
        let labels: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Label)
            .collect();
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].1.value(), Some("Settings"));

        let mut w = <SemanticsLabelView as View<()>>::build(
            &semantics_label("x"),
            &mut BuildCtx::new(&mut 0u64),
        );
        let size = w.layout(
            &mut LayoutCtx::new(),
            &BoxConstraints::loose(Size::new(200.0, 200.0)),
        );
        assert_eq!(size, Size::ZERO);
    }

    #[test]
    fn layout_and_paint_match_the_bare_child() {
        let bc = BoxConstraints::loose(Size::new(200.0, 200.0));

        let mut bare = <crate::test_support::Leaf as View<()>>::build(
            &leaf(30.0, 12.0),
            &mut BuildCtx::new(&mut 0u64),
        );
        let bare_size = bare.layout(&mut LayoutCtx::new(), &bc);
        let mut bare_scene = RecordingScene::default();
        bare.paint(&mut PaintCtx::new(Point::ZERO, bare_size), &mut bare_scene);

        let view: SemanticsView<()> = semantics(leaf(30.0, 12.0)).label("x");
        let mut wrapped = view.build(&mut BuildCtx::new(&mut 0u64));
        let wrapped_size = wrapped.layout(&mut LayoutCtx::new(), &bc);
        let mut wrapped_scene = RecordingScene::default();
        wrapped.paint(
            &mut PaintCtx::new(Point::ZERO, wrapped_size),
            &mut wrapped_scene,
        );

        assert_eq!(bare_size, wrapped_size);
        assert_eq!(bare_scene.rects, wrapped_scene.rects);
        assert_eq!(bare_scene.layers, wrapped_scene.layers);
        assert_eq!(bare_scene.transforms, wrapped_scene.transforms);
    }

    #[test]
    fn role_after_heading_drops_the_level() {
        let update = semantics_of(|_| semantics(leaf(10.0, 10.0)).heading(2).role(Role::Group));
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group)
            .expect("container keeps the later role");
        assert_eq!(node.level(), None);
    }

    #[test]
    fn heading_zero_is_clamped_to_level_one() {
        let update = semantics_of(|_| semantics(leaf(10.0, 10.0)).heading(0));
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Heading)
            .expect("heading node");
        assert_eq!(node.level(), Some(0));
    }

    /// The values a generation-gated test turns one at a time.
    #[derive(Clone)]
    struct Knobs {
        label: &'static str,
        role: Role,
        heading: Option<usize>,
        hidden: bool,
        text: &'static str,
        value: Option<&'static str>,
        hint: Option<&'static str>,
        merged: bool,
        tappable: bool,
        numeric: f64,
    }

    fn base() -> Knobs {
        Knobs {
            label: "group",
            role: Role::Group,
            heading: None,
            hidden: false,
            text: "3 unread",
            value: None,
            hint: None,
            merged: false,
            tappable: false,
            numeric: 0.4,
        }
    }

    fn wrapper(k: &Knobs) -> SemanticsView<Knobs> {
        let view = semantics(crate::button("go", |_: &mut Knobs| {}))
            .label(k.label)
            .role(k.role)
            .hidden(k.hidden);
        match k.heading {
            Some(level) => view.heading(level),
            None => view,
        }
    }

    fn announce(k: &Knobs) -> SemanticsLabelView {
        semantics_label(k.text)
    }

    /// Build `first`, lay out, then rebuild the same root with `second` and
    /// lay out again. Returns the update a shell would pull, or `None` when
    /// the generation gate says the tree is unchanged.
    fn gated_update<V: View<Knobs>>(
        view: fn(&Knobs) -> V,
        first: &Knobs,
        second: &Knobs,
    ) -> Option<frust_core::SemanticsUpdate> {
        let mut root: RenderRoot<Knobs, V> = RenderRoot::new();
        let mut tcx = frust_text::TextContext::new();
        let mut state = first.clone();
        root.rebuild(&mut |k: &mut Knobs| view(k), &mut state);
        root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
        let seen = root.semantics_generation();
        state = second.clone();
        root.rebuild(&mut |k: &mut Knobs| view(k), &mut state);
        root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
        root.semantics_if_changed(seen)
    }

    #[test]
    fn label_only_change_reaches_the_gated_tree() {
        let second = Knobs {
            label: "renamed",
            ..base()
        };
        let update = gated_update(wrapper, &base(), &second).expect("label change is published");
        let (_, group) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group)
            .expect("container");
        assert_eq!(group.label(), Some("renamed"));
    }

    #[test]
    fn role_only_change_reaches_the_gated_tree() {
        let second = Knobs {
            role: Role::Navigation,
            ..base()
        };
        let update = gated_update(wrapper, &base(), &second).expect("role change is published");
        assert_eq!(count(&update, Role::Navigation), 1);
        assert_eq!(count(&update, Role::Group), 0);
    }

    #[test]
    fn heading_level_only_change_reaches_the_gated_tree() {
        let first = Knobs {
            heading: Some(1),
            ..base()
        };
        let second = Knobs {
            heading: Some(2),
            ..base()
        };
        let update = gated_update(wrapper, &first, &second).expect("level change is published");
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Heading)
            .expect("heading node");
        assert_eq!(node.level(), Some(1));
    }

    #[test]
    fn hidden_only_change_reaches_the_gated_tree() {
        let second = Knobs {
            hidden: true,
            ..base()
        };
        let update = gated_update(wrapper, &base(), &second).expect("hidden change is published");
        assert_eq!(count(&update, Role::Group), 0);
    }

    #[test]
    fn label_text_only_change_reaches_the_gated_tree() {
        let second = Knobs {
            text: "4 unread",
            ..base()
        };
        let update = gated_update(announce, &base(), &second).expect("text change is published");
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Label)
            .expect("label node");
        assert_eq!(node.value(), Some("4 unread"));
    }

    #[test]
    fn unchanged_rebuild_does_not_advance_the_gate() {
        assert!(gated_update(wrapper, &base(), &base()).is_none());
        assert!(gated_update(announce, &base(), &base()).is_none());
    }

    #[test]
    fn default_role_is_group_with_text_and_generic_without() {
        let labelled = semantics_of(|_| semantics(leaf(10.0, 10.0)).label("x"));
        assert_eq!(count(&labelled, Role::Group), 1);
        assert_eq!(count(&labelled, Role::GenericContainer), 0);
        let valued = semantics_of(|_| semantics(leaf(10.0, 10.0)).value("x"));
        assert_eq!(count(&valued, Role::Group), 1);
        let hinted = semantics_of(|_| semantics(leaf(10.0, 10.0)).hint("x"));
        assert_eq!(count(&hinted, Role::Group), 1);
        let bare = semantics_of(|_| semantics(leaf(10.0, 10.0)));
        assert_eq!(count(&bare, Role::GenericContainer), 1);
        assert_eq!(count(&bare, Role::Group), 0);
    }

    #[test]
    fn value_and_hint_are_published() {
        let update = semantics_of(|_| semantics(leaf(10.0, 10.0)).value("3").hint("opens it"));
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group)
            .expect("group");
        assert_eq!(node.value(), Some("3"));
        assert_eq!(node.description(), Some("opens it"));
    }

    #[test]
    fn merged_publishes_one_node_and_none_of_the_child() {
        let update = semantics_of(|_| {
            semantics(crate::button("go", |_: &mut ()| {}))
                .label("tile")
                .merged(true)
        });
        assert_eq!(count(&update, Role::Button), 0);
        let (gid, group) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group)
            .expect("merged node");
        assert_eq!(group.label(), Some("tile"));
        assert!(group.children().is_empty());
        // The window root plus exactly one wrapper node.
        assert_eq!(update.nodes.len(), 2);
        let (_, root) = update
            .nodes
            .iter()
            .find(|(id, _)| *id == update.root)
            .expect("root");
        assert!(root.children().contains(gid));
    }

    #[test]
    fn tappable_adds_click() {
        let plain = semantics_of(|_| semantics(leaf(10.0, 10.0)).label("x"));
        let (_, node) = plain
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group)
            .expect("group");
        assert!(!node.supports_action(Action::Click));
        let tap = semantics_of(|_| semantics(leaf(10.0, 10.0)).label("x").tappable(true));
        let (_, node) = tap
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group)
            .expect("group");
        assert!(node.supports_action(Action::Click));
    }

    #[test]
    fn image_and_button_publish_leaves_with_their_role() {
        let image = semantics_of(|_| {
            semantics(crate::button("go", |_: &mut ()| {}))
                .image()
                .label("photo")
        });
        assert_eq!(count(&image, Role::Image), 1);
        assert_eq!(count(&image, Role::Button), 0);
        let button = semantics_of(|_| {
            semantics(crate::button("go", |_: &mut ()| {}))
                .button()
                .label("Open")
        });
        let (_, node) = button
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button)
            .expect("button");
        assert_eq!(node.label(), Some("Open"));
        assert!(node.supports_action(Action::Click));
        assert!(node.children().is_empty());
        assert_eq!(button.nodes.len(), 2);
    }

    #[test]
    fn heading_is_a_leaf() {
        let update = semantics_of(|_| {
            semantics(crate::button("go", |_: &mut ()| {}))
                .heading(3)
                .label("Title")
        });
        assert_eq!(count(&update, Role::Button), 0);
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Heading)
            .expect("heading");
        assert_eq!(node.level(), Some(2));
        assert!(node.children().is_empty());
        assert_eq!(update.nodes.len(), 2);
    }

    fn knob_wrapper(k: &Knobs) -> SemanticsView<Knobs> {
        let mut view = semantics(crate::button("go", |_: &mut Knobs| {})).label("group");
        if let Some(v) = k.value {
            view = view.value(v);
        }
        if let Some(h) = k.hint {
            view = view.hint(h);
        }
        view.merged(k.merged).tappable(k.tappable)
    }

    #[test]
    fn value_hint_merged_tappable_each_advance_the_generation() {
        let cases = [
            Knobs {
                value: Some("v"),
                ..base()
            },
            Knobs {
                hint: Some("h"),
                ..base()
            },
            Knobs {
                merged: true,
                ..base()
            },
            Knobs {
                tappable: true,
                ..base()
            },
        ];
        for second in cases {
            assert!(
                gated_update(knob_wrapper, &base(), &second).is_some(),
                "a single changed value must be published"
            );
        }
        assert!(gated_update(knob_wrapper, &base(), &base()).is_none());
    }

    fn child_text() -> impl View<()> {
        crate::text("X")
    }

    fn find_role(update: &frust_core::SemanticsUpdate, role: Role) -> Vec<&Node> {
        update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == role)
            .map(|(_, n)| n)
            .collect()
    }

    #[test]
    fn unlabelled_heading_stays_a_container_over_the_child_text() {
        let update = semantics_of(|_| semantics(child_text()).heading(1));
        let headings = find_role(&update, Role::Heading);
        assert_eq!(headings.len(), 1);
        assert_eq!(headings[0].level(), Some(0));
        assert_eq!(headings[0].children().len(), 1);
        let labels = find_role(&update, Role::Label);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].value(), Some("X"));
    }

    #[test]
    fn labelled_heading_is_one_leaf() {
        let update = semantics_of(|_| semantics(child_text()).heading(1).label("X"));
        let headings = find_role(&update, Role::Heading);
        assert_eq!(headings.len(), 1);
        assert!(headings[0].children().is_empty());
        assert_eq!(headings[0].label(), Some("X"));
        assert_eq!(count(&update, Role::Label), 0);
    }

    #[test]
    fn unlabelled_button_stays_a_container_and_labelled_is_one_leaf() {
        let bare = semantics_of(|_| semantics(child_text()).button());
        let buttons = find_role(&bare, Role::Button);
        assert_eq!(buttons.len(), 1);
        assert_eq!(buttons[0].children().len(), 1);
        assert!(buttons[0].supports_action(Action::Click));
        assert_eq!(find_role(&bare, Role::Label)[0].value(), Some("X"));
        let named = semantics_of(|_| semantics(child_text()).button().label("X"));
        let buttons = find_role(&named, Role::Button);
        assert_eq!(buttons.len(), 1);
        assert!(buttons[0].children().is_empty());
        assert_eq!(count(&named, Role::Label), 0);
    }

    #[test]
    fn role_after_heading_drops_the_implied_merge() {
        let update = semantics_of(|_| {
            semantics(child_text())
                .heading(2)
                .label("X")
                .role(Role::Group)
        });
        let groups = find_role(&update, Role::Group);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].children().len(), 1);
        assert_eq!(count(&update, Role::Label), 1);
    }

    #[test]
    fn explicit_merged_false_wins_in_either_order() {
        for update in [
            semantics_of(|_| semantics(child_text()).merged(false).heading(1).label("X")),
            semantics_of(|_| semantics(child_text()).heading(1).label("X").merged(false)),
        ] {
            let headings = find_role(&update, Role::Heading);
            assert_eq!(headings.len(), 1);
            assert_eq!(headings[0].children().len(), 1);
            assert_eq!(count(&update, Role::Label), 1);
        }
    }

    #[test]
    fn explicit_merged_true_without_a_label_is_one_unnamed_leaf() {
        let update = semantics_of(|_| semantics(child_text()).merged(true));
        assert_eq!(count(&update, Role::Label), 0);
        let nodes = find_role(&update, Role::GenericContainer);
        assert_eq!(nodes.len(), 1);
        assert!(nodes[0].children().is_empty());
        assert_eq!(nodes[0].label(), None);
        assert_eq!(update.nodes.len(), 2);
    }

    fn implied(k: &Knobs) -> SemanticsView<Knobs> {
        let view = semantics(crate::button("go", |_: &mut Knobs| {})).heading(1);
        if k.label.is_empty() {
            view
        } else {
            view.label(k.label)
        }
    }

    #[test]
    fn adding_a_label_to_an_implied_merge_advances_the_generation() {
        let bare = Knobs {
            label: "",
            ..base()
        };
        let update = gated_update(implied, &bare, &base()).expect("shape change is published");
        let headings = find_role(&update, Role::Heading);
        assert_eq!(headings.len(), 1);
        assert!(headings[0].children().is_empty());
        let update = gated_update(implied, &base(), &bare).expect("shape change is published");
        assert_eq!(find_role(&update, Role::Heading)[0].children().len(), 1);
    }

    #[derive(Default)]
    struct Dial {
        steps: i32,
        taps: u32,
        set: Vec<f64>,
    }

    fn dial_child() -> impl View<Dial> {
        crate::GestureDetector::<Dial, _>(crate::SizedBox::<Dial>(Some(100.0), Some(40.0)))
            .on_tap(|s: &mut Dial| s.taps += 1)
    }

    fn hue(_: &mut Dial) -> SemanticsView<Dial> {
        semantics(dial_child())
            .label("Hue")
            .value("40%")
            .numeric_value(40.0, 0.0, 100.0)
            .on_increment(|s: &mut Dial| s.steps += 1)
            .on_set_value(|s: &mut Dial, v| s.set.push(v))
    }

    /// Mount `view` and return the root, its state and the slider node's id.
    fn mount(
        mut view: impl FnMut(&mut Dial) -> SemanticsView<Dial>,
    ) -> (
        RenderRoot<Dial, SemanticsView<Dial>>,
        Dial,
        frust_core::accesskit::NodeId,
    ) {
        let mut root = RenderRoot::new();
        let mut state = Dial::default();
        root.rebuild(&mut view, &mut state);
        root.layout(Size::new(200.0, 200.0));
        let update = root.semantics();
        let (id, _) = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Hue"))
            .expect("the wrapper's node");
        (root, state, *id)
    }

    #[test]
    fn step_callbacks_default_the_role_to_slider_and_merge() {
        let update = semantics_of(|_| {
            semantics(crate::button("go", |_: &mut ()| {}))
                .label("Hue")
                .on_increment(|_: &mut ()| {})
                .on_decrement(|_: &mut ()| {})
        });
        let sliders = find_role(&update, Role::Slider);
        assert_eq!(sliders.len(), 1);
        assert!(sliders[0].children().is_empty(), "one leaf");
        assert!(sliders[0].supports_action(Action::Increment));
        assert!(sliders[0].supports_action(Action::Decrement));
        assert!(!sliders[0].supports_action(Action::SetValue));
        assert!(!sliders[0].supports_action(Action::Click));
        assert_eq!(count(&update, Role::Button), 0);
        assert_eq!(update.nodes.len(), 2);

        // Without a label or value the slider stays a container over the child.
        let bare = semantics_of(|_| semantics(child_text()).on_set_value(|_: &mut (), _| {}));
        let sliders = find_role(&bare, Role::Slider);
        assert_eq!(sliders.len(), 1);
        assert_eq!(sliders[0].children().len(), 1);
        assert!(sliders[0].supports_action(Action::SetValue));

        // An explicit `merged(false)` keeps a container that still carries the actions.
        let open = semantics_of(|_| {
            semantics(child_text())
                .label("Hue")
                .on_increment(|_: &mut ()| {})
                .merged(false)
        });
        let sliders = find_role(&open, Role::Slider);
        assert_eq!(sliders[0].children().len(), 1);
        assert!(sliders[0].supports_action(Action::Increment));
    }

    #[test]
    fn an_explicit_role_survives_step_callbacks() {
        for update in [
            semantics_of(|_| {
                semantics(leaf(10.0, 10.0))
                    .label("Count")
                    .role(Role::SpinButton)
                    .on_increment(|_: &mut ()| {})
            }),
            semantics_of(|_| {
                semantics(leaf(10.0, 10.0))
                    .label("Count")
                    .on_increment(|_: &mut ()| {})
                    .role(Role::SpinButton)
            }),
        ] {
            let spins = find_role(&update, Role::SpinButton);
            assert_eq!(spins.len(), 1);
            assert!(spins[0].supports_action(Action::Increment));
            assert_eq!(count(&update, Role::Slider), 0);
        }
        let slider = semantics_of(|_| semantics(child_text()).slider().label("Hue"));
        let sliders = find_role(&slider, Role::Slider);
        assert_eq!(sliders.len(), 1);
        assert!(sliders[0].children().is_empty(), "slider() implies merging");
    }

    #[test]
    fn increment_runs_the_callback_and_not_the_childs_pointer_path() {
        let (mut root, mut state, id) = mount(hue);
        let outcome = root.perform_accessibility_action(&mut state, id, Action::Increment);
        assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
        assert_eq!(state.steps, 1);
        assert_eq!(state.taps, 0, "no tap is synthesized at the centre");

        let outcome = root.perform_accessibility_action(&mut state, id, Action::Decrement);
        assert!(!outcome.handled, "an action without a callback is refused");
        assert_eq!(state.steps, 1);

        // A real tap still reaches the child.
        let outcome = root.perform_accessibility_action(&mut state, id, Action::Click);
        assert_eq!(state.taps, 1, "{outcome:?}");
        assert_eq!(state.steps, 1);
    }

    #[test]
    fn a_set_value_outside_the_published_range_is_clamped() {
        use frust_core::accesskit::ActionData;
        let (mut root, mut state, id) = mount(hue);
        for (asked, delivered) in [(250.0, 100.0), (-3.0, 0.0), (42.5, 42.5)] {
            let data = Some(ActionData::NumericValue(asked));
            let outcome =
                root.perform_accessibility_action_with_data(&mut state, id, Action::SetValue, data);
            assert!(outcome.handled, "{asked}");
            assert_eq!(state.set.last(), Some(&delivered), "{asked}");
        }

        // With no range published the number passes through for the app to clamp.
        let (mut root, mut state, id) = mount(|_| {
            semantics(dial_child())
                .label("Hue")
                .on_set_value(|s: &mut Dial, v| s.set.push(v))
        });
        let data = Some(ActionData::NumericValue(250.0));
        root.perform_accessibility_action_with_data(&mut state, id, Action::SetValue, data);
        assert_eq!(state.set, vec![250.0], "passed through, not clamped");
    }

    #[test]
    fn a_single_nan_bound_passes_the_value_through() {
        for (min, max) in [(f64::NAN, 100.0), (0.0, f64::NAN), (f64::NAN, f64::NAN)] {
            for value in [-3.0, 42.5, 250.0] {
                assert_eq!(
                    clamp_to_published(value, Some([0.0, min, max])),
                    value,
                    "{min}..{max} orders nothing, so {value} passes"
                );
            }
        }
        assert_eq!(clamp_to_published(250.0, Some([0.0, 100.0, 0.0])), 100.0);
    }

    #[test]
    fn set_value_passes_only_a_finite_number() {
        use frust_core::accesskit::ActionData;
        let (mut root, mut state, id) = mount(hue);
        let outcome = root.perform_accessibility_action_with_data(
            &mut state,
            id,
            Action::SetValue,
            Some(ActionData::NumericValue(25.0)),
        );
        assert!(outcome.handled);
        assert_eq!(state.set, vec![25.0]);
        for data in [Some(ActionData::NumericValue(f64::NAN)), None] {
            let outcome =
                root.perform_accessibility_action_with_data(&mut state, id, Action::SetValue, data);
            assert!(
                !outcome.handled,
                "only a finite number reaches the callback"
            );
        }
        assert_eq!(state.set, vec![25.0]);
    }

    #[test]
    fn a_disabled_wrapper_advertises_no_actions() {
        let (mut root, mut state, id) = mount(|s| {
            hue(s)
                .on_decrement(|s: &mut Dial| s.steps -= 1)
                .tappable(true)
                .disabled(true)
        });
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(nid, _)| *nid == id)
            .expect("node");
        assert!(node.is_disabled());
        for action in [
            Action::Click,
            Action::Increment,
            Action::Decrement,
            Action::SetValue,
        ] {
            assert!(!node.supports_action(action), "{action:?}");
        }
        let outcome = root.perform_accessibility_action(&mut state, id, Action::Increment);
        assert!(!outcome.handled);
        assert_eq!(state.steps, 0);
    }

    #[test]
    fn on_click_advertises_click() {
        let update = semantics_of(|_| semantics(leaf(10.0, 10.0)).on_click(|_: &mut ()| {}));
        let buttons = find_role(&update, Role::Button);
        assert_eq!(buttons.len(), 1);
        assert!(buttons[0].supports_action(Action::Click));
        // `tappable(false)` does not remove it.
        let update = semantics_of(|_| {
            semantics(leaf(10.0, 10.0))
                .on_click(|_: &mut ()| {})
                .tappable(false)
        });
        assert!(find_role(&update, Role::Button)[0].supports_action(Action::Click));
    }

    #[test]
    fn an_unroled_labelled_on_click_wrapper_is_one_button_leaf() {
        let update = semantics_of(|_| {
            semantics(child_text())
                .label("Key")
                .on_click(|_: &mut ()| {})
        });
        let buttons = find_role(&update, Role::Button);
        assert_eq!(buttons.len(), 1);
        assert!(buttons[0].children().is_empty());
        assert_eq!(count(&update, Role::Label), 0);
        assert_eq!(update.nodes.len(), 2);
    }

    #[test]
    fn a_disabled_wrapper_advertises_nothing() {
        let update = semantics_of(|_| {
            semantics(leaf(10.0, 10.0))
                .label("Key")
                .on_click(|_: &mut ()| {})
                .disabled(true)
        });
        let buttons = find_role(&update, Role::Button);
        assert_eq!(buttons.len(), 1);
        assert!(buttons[0].is_disabled());
        assert!(!buttons[0].supports_action(Action::Click));
    }

    fn clicky(k: &Knobs) -> SemanticsView<Knobs> {
        let view = semantics(leaf_knobs()).label("Key");
        if k.tappable {
            view.on_click(|_: &mut Knobs| {})
        } else {
            view
        }
    }

    #[test]
    fn a_change_in_click_republishes() {
        let second = Knobs {
            tappable: true,
            ..base()
        };
        let update = gated_update(clicky, &base(), &second).expect("click change is published");
        assert!(find_role(&update, Role::Button)[0].supports_action(Action::Click));
        assert!(gated_update(clicky, &second, &second).is_none());
    }

    fn customs(k: &Knobs) -> SemanticsView<Knobs> {
        semantics(leaf_knobs())
            .label("Key")
            .custom_action(1, if k.tappable { "Renamed" } else { "Archive" }, |_| {})
            .custom_action(2, "Delete", |_| {})
    }

    fn custom_of(update: &frust_core::SemanticsUpdate) -> Vec<(i32, String)> {
        let node = &find_role(update, Role::Group)[0];
        node.custom_actions()
            .iter()
            .map(|a| (a.id, a.description.to_string()))
            .collect()
    }

    #[test]
    fn custom_actions_publish_in_call_order_with_labels() {
        let update = semantics_of(|_| {
            semantics(leaf(10.0, 10.0))
                .label("Key")
                .custom_action(7, "Archive", |_: &mut ()| {})
                .custom_action(3, "Delete", |_: &mut ()| {})
        });
        let node = &find_role(&update, Role::Group)[0];
        assert!(node.supports_action(Action::CustomAction));
        assert_eq!(
            custom_of(&update),
            vec![(7, "Archive".to_string()), (3, "Delete".to_string())]
        );
    }

    #[test]
    fn a_duplicate_custom_action_id_keeps_the_last() {
        let update = semantics_of(|_| {
            semantics(leaf(10.0, 10.0))
                .label("Key")
                .custom_action(1, "First", |_: &mut ()| {})
                .custom_action(2, "Other", |_: &mut ()| {})
                .custom_action(1, "Second", |_: &mut ()| {})
        });
        assert_eq!(
            custom_of(&update),
            vec![(2, "Other".to_string()), (1, "Second".to_string())]
        );
    }

    #[test]
    fn a_custom_action_label_change_republishes() {
        let second = Knobs {
            tappable: true,
            ..base()
        };
        let update = gated_update(customs, &base(), &second).expect("label change is published");
        assert_eq!(custom_of(&update)[0], (1, "Renamed".to_string()));
        assert!(gated_update(customs, &second, &second).is_none());
    }

    #[test]
    fn a_disabled_wrapper_publishes_no_custom_actions() {
        let update = semantics_of(|_| {
            semantics(leaf(10.0, 10.0))
                .label("Key")
                .custom_action(1, "Archive", |_: &mut ()| {})
                .disabled(true)
        });
        let node = &find_role(&update, Role::Group)[0];
        assert!(!node.supports_action(Action::CustomAction));
        assert!(node.custom_actions().is_empty());
    }

    #[test]
    fn an_unroled_unlabelled_wrapper_with_a_custom_action_is_a_group() {
        let update = semantics_of(|_| {
            semantics(leaf(10.0, 10.0)).custom_action(1, "Archive", |_: &mut ()| {})
        });
        assert_eq!(find_role(&update, Role::Group).len(), 1);
        assert_eq!(count(&update, Role::GenericContainer), 0);
    }

    fn numeric(k: &Knobs) -> SemanticsView<Knobs> {
        semantics(leaf_knobs())
            .label("Hue")
            .numeric_value(k.numeric, 0.0, 1.0)
            .step(0.1)
            .on_increment(|_: &mut Knobs| {})
    }

    fn leaf_knobs() -> impl View<Knobs> {
        crate::SizedBox::<Knobs>(Some(10.0), Some(10.0))
    }

    #[test]
    fn a_changed_numeric_value_republishes() {
        let second = Knobs {
            numeric: 0.6,
            ..base()
        };
        let update = gated_update(numeric, &base(), &second).expect("value change is published");
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Slider)
            .expect("slider");
        assert_eq!(node.numeric_value(), Some(0.6));
        assert_eq!(node.min_numeric_value(), Some(0.0));
        assert_eq!(node.max_numeric_value(), Some(1.0));
        assert_eq!(node.numeric_value_step(), Some(0.1));
        assert!(gated_update(numeric, &base(), &base()).is_none());
    }

    #[test]
    fn a_step_that_is_not_positive_and_finite_is_dropped() {
        for step in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let update = semantics_of(|_| semantics(leaf(10.0, 10.0)).slider().step(step));
            assert_eq!(
                find_role(&update, Role::Slider)[0].numeric_value_step(),
                None
            );
        }
    }
}
