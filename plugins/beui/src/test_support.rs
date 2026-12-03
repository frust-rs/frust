//! Test-only helpers the block tests share to check what a block publishes to
//! assistive technology: static text carried in `value`, and one distinct
//! frame per node.
//!
//! Collect the walk with `RenderRoot::semantics()` after a layout and pass its
//! `nodes` slice in.

use frust::accesskit::Role;
use frust::accesskit::{Node, NodeId, Rect};

/// The `(value, label)` of every [`Role::Label`] node of a collected semantics
/// walk (`SemanticsUpdate::nodes`), in collection order.
pub(crate) fn label_nodes(nodes: &[(NodeId, Node)]) -> Vec<(Option<String>, Option<String>)> {
    nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label)
        .map(|(_, n)| (n.value().map(str::to_owned), n.label().map(str::to_owned)))
        .collect()
}

/// The nodes of `role` in a collected walk, for [`assert_own_frames`].
pub(crate) fn nodes_of(nodes: &[(NodeId, Node)], role: Role) -> Vec<&Node> {
    nodes
        .iter()
        .filter(|(_, n)| n.role() == role)
        .map(|(_, n)| n)
        .collect()
}

/// Static text nodes carry their text in `value`, never a label.
///
/// Every node of `nodes` (from [`label_nodes`]) must have an empty label and a
/// non-empty value, and the values must contain each string of `expect`.
/// Panics when `expect` is empty, so a test cannot check no text at all.
#[track_caller]
pub(crate) fn assert_text_in_value(nodes: &[(Option<String>, Option<String>)], expect: &[&str]) {
    assert!(
        !expect.is_empty(),
        "assert_text_in_value needs at least one expected text; an empty list checks nothing"
    );
    for (value, label) in nodes {
        assert!(label.is_none(), "a Label node with a label: {nodes:?}");
        assert!(
            value.as_deref().is_some_and(|v| !v.is_empty()),
            "a Label node without a value: {nodes:?}"
        );
    }
    for text in expect {
        assert!(
            nodes
                .iter()
                .any(|(v, _)| v.as_deref().is_some_and(|v| v.contains(text))),
            "a Label valued {text:?}: {nodes:?}"
        );
    }
}

/// The role and text of `node`, for failure messages.
fn describe(node: &Node) -> String {
    let text = node.value().or_else(|| node.label()).unwrap_or("");
    format!("{:?} {text:?}", node.role())
}

/// Whether `role` is one a block's own container publishes, which may span the
/// whole block.
fn is_container(role: Role) -> bool {
    matches!(
        role,
        Role::Form
            | Role::Group
            | Role::GenericContainer
            | Role::Window
            | Role::Article
            | Role::Region
            | Role::Main
    )
}

/// Every node carries its own frame inside the block.
///
/// Each of `nodes` must have bounds lying inside `block_rect`; none may have
/// bounds equal to `block_rect` unless it is the block's container (a
/// container role such as `Form` or `Group`); and no two may share bounds.
/// Failures name the node by role and text.
#[track_caller]
pub(crate) fn assert_own_frames(block_rect: Rect, nodes: &[&Node]) {
    const EPS: f64 = 0.01;
    let same = |a: Rect, b: Rect| {
        (a.x0 - b.x0).abs() < EPS
            && (a.y0 - b.y0).abs() < EPS
            && (a.x1 - b.x1).abs() < EPS
            && (a.y1 - b.y1).abs() < EPS
    };
    let mut frames: Vec<(Rect, &Node)> = Vec::new();
    for node in nodes {
        let name = describe(node);
        let b = node
            .bounds()
            .unwrap_or_else(|| panic!("{name} has no bounds"));
        assert!(
            b.x0 >= block_rect.x0 - EPS
                && b.y0 >= block_rect.y0 - EPS
                && b.x1 <= block_rect.x1 + EPS
                && b.y1 <= block_rect.y1 + EPS,
            "{name} lies outside the block: {b:?} vs {block_rect:?}"
        );
        assert!(
            is_container(node.role()) || !same(b, block_rect),
            "{name} takes the whole block's frame {block_rect:?}"
        );
        if let Some((_, other)) = frames.iter().find(|(f, _)| same(*f, b)) {
            panic!("{name} shares the frame {b:?} with {}", describe(other));
        }
        frames.push((b, node));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    fn node(role: Role, text: &str, bounds: Rect) -> Node {
        let mut n = Node::new(role);
        n.set_value(text);
        n.set_bounds(bounds);
        n
    }

    #[test]
    fn label_nodes_picks_only_labels() {
        let walk = vec![
            (NodeId(1), node(Role::Label, "a", rect(0.0, 0.0, 1.0, 1.0))),
            (NodeId(2), node(Role::Button, "b", rect(0.0, 0.0, 1.0, 1.0))),
        ];
        assert_eq!(label_nodes(&walk), vec![(Some("a".to_owned()), None)]);
        assert_eq!(nodes_of(&walk, Role::Button).len(), 1);
    }

    #[test]
    fn text_in_value_passes() {
        let nodes = vec![(Some("Send 1 ETH".to_owned()), None)];
        assert_text_in_value(&nodes, &["ETH"]);
    }

    #[test]
    #[should_panic(expected = "checks nothing")]
    fn text_in_value_rejects_an_empty_expectation() {
        assert_text_in_value(&[(Some("x".to_owned()), None)], &[]);
    }

    #[test]
    #[should_panic(expected = "with a label")]
    fn text_in_value_rejects_a_label() {
        assert_text_in_value(&[(Some("x".to_owned()), Some("x".to_owned()))], &["x"]);
    }

    #[test]
    #[should_panic(expected = "a Label valued")]
    fn text_in_value_rejects_missing_text() {
        assert_text_in_value(&[(Some("x".to_owned()), None)], &["y"]);
    }

    #[test]
    fn own_frames_passes() {
        let block = rect(0.0, 0.0, 100.0, 100.0);
        let container = node(Role::Form, "card", block);
        let a = node(Role::Label, "a", rect(0.0, 0.0, 50.0, 20.0));
        let b = node(Role::Label, "b", rect(0.0, 20.0, 50.0, 40.0));
        assert_own_frames(block, &[&container, &a, &b]);
    }

    #[test]
    #[should_panic(expected = "outside the block")]
    fn own_frames_rejects_an_escaping_node() {
        let a = node(Role::Label, "a", rect(0.0, 0.0, 150.0, 20.0));
        assert_own_frames(rect(0.0, 0.0, 100.0, 100.0), &[&a]);
    }

    #[test]
    #[should_panic(expected = "whole block")]
    fn own_frames_rejects_a_label_with_the_block_frame() {
        let block = rect(0.0, 0.0, 100.0, 100.0);
        let a = node(Role::Label, "a", block);
        assert_own_frames(block, &[&a]);
    }

    #[test]
    #[should_panic(expected = "shares the frame")]
    fn own_frames_rejects_shared_bounds() {
        let a = node(Role::Label, "a", rect(0.0, 0.0, 50.0, 20.0));
        let b = node(Role::Label, "b", rect(0.0, 0.0, 50.0, 20.0));
        assert_own_frames(rect(0.0, 0.0, 100.0, 100.0), &[&a, &b]);
    }
}
