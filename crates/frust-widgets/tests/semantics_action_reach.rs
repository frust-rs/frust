//! A routed accessibility action reaches an adjustable `semantics` wrapper
//! through every container that forwards the broadcast: a scroll view, a list
//! view row, the top navigator page, the selected indexed-stack child, a clip
//! and a fully faded-out opacity, which still publishes its child. A covered
//! navigator page publishes no node, so nothing reaches it.

use frust_core::accesskit::{Action, NodeId};
use frust_core::{DiscardScene, EventOutcome, FrameTime, RenderRoot, SemanticsUpdate, View};
use frust_widgets::motion::animated_opacity;
use frust_widgets::{
    NavigatorController, NavigatorView, SemanticsView, SizedBox, clip, indexed_stack, list_view,
    navigator, scroll_view, semantics,
};
use kurbo::Size;

const SIZE: Size = Size::new(200.0, 400.0);

/// The labels of the wrappers whose increment callback ran, in order.
#[derive(Default)]
struct Hits {
    log: Vec<&'static str>,
}

/// An adjustable wrapper over a plain box, labelled `name`.
fn dial(name: &'static str) -> SemanticsView<Hits> {
    semantics(SizedBox::<Hits>(Some(100.0), Some(40.0)))
        .label(name)
        .on_increment(move |hits: &mut Hits| hits.log.push(name))
}

fn node_labelled(update: &SemanticsUpdate, label: &str) -> Option<NodeId> {
    update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label))
        .map(|(id, _)| *id)
}

/// Mount `logic`, run two frames (a list view materializes its window on the
/// second), and step the node labelled `label` up.
fn increment_in<V: View<Hits>>(
    mut logic: impl FnMut(&mut Hits) -> V,
    label: &str,
) -> (EventOutcome, Hits) {
    let mut root: RenderRoot<Hits, V> = RenderRoot::new();
    let mut hits = Hits::default();
    for _ in 0..2 {
        root.rebuild(&mut logic, &mut hits);
        root.layout(SIZE);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
    }
    let id = node_labelled(&root.semantics(), label).expect("the wrapper publishes its node");
    let outcome = root.perform_accessibility_action(&mut hits, id, Action::Increment);
    (outcome, hits)
}

fn assert_reached(outcome: EventOutcome, hits: &Hits, label: &'static str) {
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(hits.log, vec![label], "exactly the target ran, once");
}

#[test]
fn an_action_reaches_a_wrapper_inside_a_scroll_view() {
    let (outcome, hits) = increment_in(|_: &mut Hits| scroll_view(dial("scrolled")), "scrolled");
    assert_reached(outcome, &hits, "scrolled");
}

#[test]
fn an_action_reaches_a_wrapper_in_a_list_view_row() {
    const ROWS: [&str; 4] = ["row 0", "row 1", "row 2", "row 3"];
    let (outcome, hits) = increment_in(
        |_: &mut Hits| list_view(ROWS.len(), 48.0, |i| dial(ROWS[i])),
        "row 2",
    );
    assert_reached(outcome, &hits, "row 2");
}

#[test]
fn an_action_reaches_a_wrapper_on_the_top_navigator_page() {
    let controller: NavigatorController<Hits> = NavigatorController::new();
    controller.push(|| dial("top"));
    let (outcome, hits) = increment_in(
        move |_: &mut Hits| navigator(&controller, || dial("root")),
        "top",
    );
    assert_reached(outcome, &hits, "top");
}

#[test]
fn an_action_reaches_the_selected_indexed_stack_child() {
    let (outcome, hits) = increment_in(
        |_: &mut Hits| {
            indexed_stack(Some(1))
                .child(dial("first"))
                .child(dial("second"))
        },
        "second",
    );
    assert_reached(outcome, &hits, "second");
}

#[test]
fn an_action_reaches_a_wrapper_inside_a_clip() {
    let (outcome, hits) = increment_in(|_: &mut Hits| clip(dial("clipped")), "clipped");
    assert_reached(outcome, &hits, "clipped");
}

#[test]
fn a_fully_faded_out_child_answers_the_actions_it_publishes() {
    let (outcome, hits) =
        increment_in(|_: &mut Hits| animated_opacity(0.0, dial("faded")), "faded");
    assert_reached(outcome, &hits, "faded");
}

#[test]
fn a_covered_navigator_page_receives_nothing() {
    let controller: NavigatorController<Hits> = NavigatorController::new();
    let mut app = {
        let controller = controller.clone();
        move |_: &mut Hits| navigator(&controller, || dial("root"))
    };
    let mut root: RenderRoot<Hits, NavigatorView<Hits>> = RenderRoot::new();
    let mut hits = Hits::default();
    root.rebuild(&mut app, &mut hits);
    root.layout(SIZE);
    let covered = node_labelled(&root.semantics(), "root").expect("the root page is published");

    controller.push(|| dial("top"));
    root.rebuild(&mut app, &mut hits);
    root.layout(SIZE);
    let update = root.semantics();
    assert!(
        node_labelled(&update, "root").is_none(),
        "a covered page publishes no node"
    );
    assert!(node_labelled(&update, "top").is_some());

    let outcome = root.perform_accessibility_action(&mut hits, covered, Action::Increment);
    assert!(!outcome.handled, "{outcome:?}");
    assert!(hits.log.is_empty(), "the covered page's callback never ran");
}
