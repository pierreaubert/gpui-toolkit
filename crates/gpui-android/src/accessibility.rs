#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use accesskit::{Action, ActionRequest, Node, NodeId, TreeId, TreeUpdate};
use gpui::A11yCallbacks;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

#[derive(Default)]
struct AccessibilityTree {
    nodes: HashMap<NodeId, Node>,
    root: Option<NodeId>,
    focus: Option<NodeId>,
    #[cfg(test)]
    prune_passes: usize,
}

fn encode_node_id(id: NodeId) -> String {
    format!("{:016x}", id.0)
}

fn child_list_lost_member(old_children: &[NodeId], new_children: &[NodeId]) -> bool {
    if old_children.is_empty() || old_children == new_children {
        return false;
    }
    if new_children.len() < old_children.len() {
        return true;
    }
    old_children
        .iter()
        .any(|old_child| !new_children.contains(old_child))
}

impl AccessibilityTree {
    fn apply(&mut self, update: TreeUpdate) {
        if update.tree_id != TreeId::ROOT {
            return;
        }
        let prev_root = self.root;
        if let Some(tree) = update.tree {
            self.root = Some(tree.root);
        }
        let root_replaced = prev_root.is_some() && self.root != prev_root;
        let mut child_removed = false;
        for (id, new_node) in update.nodes {
            if !child_removed
                && let Some(old_node) = self.nodes.get(&id)
                && child_list_lost_member(old_node.children(), new_node.children())
            {
                child_removed = true;
            }
            self.nodes.insert(id, new_node);
        }
        self.focus = Some(update.focus);
        if root_replaced || child_removed {
            self.retain_reachable_nodes();
        }
    }

    #[cfg(test)]
    fn record_prune_pass(&mut self) {
        self.prune_passes += 1;
    }

    #[cfg(not(test))]
    fn record_prune_pass(&mut self) {}

    /// Tree updates are incremental, so removed nodes are absent from an
    /// update. Prune nodes no longer reachable from the current root when a
    /// child list shrank/replaced a child or the root changed, avoiding full
    /// graph walks on purely additive or property-only updates.
    fn retain_reachable_nodes(&mut self) {
        self.record_prune_pass();
        let Some(root) = self.root else {
            return;
        };

        let mut reachable = HashSet::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if !reachable.insert(id) {
                continue;
            }
            if let Some(node) = self.nodes.get(&id) {
                pending.extend(node.children().iter().copied());
            }
        }
        self.nodes.retain(|id, _| reachable.contains(id));
    }

    fn snapshot(&self) -> String {
        let nodes: Vec<Value> = self
            .nodes
            .iter()
            .map(|(id, node)| {
                let bounds = node
                    .bounds()
                    .map(|bounds| json!([bounds.x0, bounds.y0, bounds.x1, bounds.y1]));
                json!({
                    "id": encode_node_id(*id),
                    "role": format!("{:?}", node.role()),
                    "label": node.label(),
                    "value": node.value(),
                    "description": node.description(),
                    "disabled": node.is_disabled(),
                    "selected": node.is_selected(),
                    "row_count": node.row_count(),
                    "row_index": node.row_index(),
                    "bounds": bounds,
                    "children": node.children().iter().map(|child| encode_node_id(*child)).collect::<Vec<_>>(),
                    "click": node.supports_action(Action::Click),
                    "focus": node.supports_action(Action::Focus),
                    "increment": node.supports_action(Action::Increment),
                    "decrement": node.supports_action(Action::Decrement),
                })
            })
            .collect();
        json!({
            "root": self.root.map(encode_node_id),
            "focus": self.focus.map(encode_node_id),
            "nodes": nodes,
        })
        .to_string()
    }
}

#[derive(Default)]
struct AccessibilityState {
    tree: AccessibilityTree,
    callbacks: Option<A11yCallbacks>,
}

static STATE: OnceLock<Mutex<AccessibilityState>> = OnceLock::new();

fn state() -> &'static Mutex<AccessibilityState> {
    STATE.get_or_init(|| Mutex::new(AccessibilityState::default()))
}

pub(crate) fn init(callbacks: A11yCallbacks) {
    let initial = (callbacks.activation)();
    let mut state = state().lock();
    state.callbacks = Some(callbacks);
    if let Some(update) = initial {
        state.tree.apply(update);
    }
}

pub(crate) fn update(update: TreeUpdate) {
    state().lock().tree.apply(update);
    #[cfg(target_os = "android")]
    crate::android::jni::notify_accessibility_changed();
}

pub(crate) fn snapshot() -> String {
    state().lock().tree.snapshot()
}

pub(crate) fn perform_action(node_id: u64, action_code: i32) -> bool {
    let action = match action_code {
        1 => Action::Click,
        2 => Action::Focus,
        3 => Action::Increment,
        4 => Action::Decrement,
        _ => return false,
    };
    let callbacks = state().lock().callbacks.take();
    let Some(callbacks) = callbacks else {
        return false;
    };
    (callbacks.action)(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: NodeId(node_id),
        data: None,
    });
    let mut state = state().lock();
    if state.callbacks.is_none() {
        state.callbacks = Some(callbacks);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::{Node, Rect, Role, TreeInfo};

    #[test]
    fn snapshot_contains_gpui_nodes_actions_and_bounds() {
        let root_id = NodeId(1);
        let button_id = NodeId(2);
        let mut root = Node::new(Role::List);
        root.set_children(vec![button_id]);
        root.set_row_count(100);
        let mut button = Node::new(Role::Button);
        button.set_label("Play");
        button.set_selected(true);
        button.set_row_index(42);
        button.set_bounds(Rect::new(10.0, 20.0, 110.0, 70.0));
        button.add_action(Action::Click);

        let mut tree = AccessibilityTree::default();
        tree.apply(TreeUpdate {
            nodes: vec![(root_id, root), (button_id, button)],
            tree: Some(TreeInfo::new(root_id)),
            tree_id: TreeId::ROOT,
            focus: button_id,
        });
        let snapshot: Value = serde_json::from_str(&tree.snapshot()).unwrap();

        assert_eq!(snapshot["root"], "0000000000000001");
        assert_eq!(snapshot["focus"], "0000000000000002");
        let nodes = snapshot["nodes"].as_array().unwrap();
        let list = nodes
            .iter()
            .find(|node| node["id"] == "0000000000000001")
            .unwrap();
        assert_eq!(list["row_count"], 100);
        let button = nodes
            .iter()
            .find(|node| node["id"] == "0000000000000002")
            .unwrap();
        assert_eq!(button["row_index"], 42);
        assert_eq!(button["label"], "Play");
        assert_eq!(button["bounds"], json!([10.0, 20.0, 110.0, 70.0]));
        assert_eq!(button["click"], true);
        assert_eq!(button["selected"], true);
    }

    #[test]
    fn snapshot_drops_nodes_disconnected_by_an_incremental_update() {
        let root_id = NodeId(1);
        let removed_id = NodeId(2);
        let retained_id = NodeId(3);

        let mut root = Node::new(Role::Window);
        root.set_children(vec![removed_id]);
        let mut tree = AccessibilityTree::default();
        tree.apply(TreeUpdate {
            nodes: vec![(root_id, root), (removed_id, Node::new(Role::Button))],
            tree: Some(TreeInfo::new(root_id)),
            tree_id: TreeId::ROOT,
            focus: removed_id,
        });

        let mut updated_root = Node::new(Role::Window);
        updated_root.set_children(vec![retained_id]);
        tree.apply(TreeUpdate {
            nodes: vec![
                (root_id, updated_root),
                (retained_id, Node::new(Role::Button)),
            ],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: retained_id,
        });

        let snapshot: Value = serde_json::from_str(&tree.snapshot()).unwrap();
        let node_ids = snapshot["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(node_ids.len(), 2);
        assert!(node_ids.contains(&encode_node_id(root_id)));
        assert!(node_ids.contains(&encode_node_id(retained_id)));
        assert!(!node_ids.contains(&encode_node_id(removed_id)));
    }

    #[test]
    fn snapshot_preserves_full_width_node_ids_and_click_actions() {
        let root_id = NodeId(0x8000_0000_0000_0001);
        let cell_id = NodeId(u64::MAX - 1);
        let mut root = Node::new(Role::Window);
        root.set_children(vec![cell_id]);
        let mut cell = Node::new(Role::GridCell);
        cell.set_label("Row 1, column 1");
        cell.set_bounds(Rect::new(20.0, 30.0, 50.0, 60.0));
        cell.add_action(Action::Click);

        let mut tree = AccessibilityTree::default();
        tree.apply(TreeUpdate {
            nodes: vec![(root_id, root), (cell_id, cell)],
            tree: Some(TreeInfo::new(root_id)),
            tree_id: TreeId::ROOT,
            focus: cell_id,
        });
        let snapshot: Value = serde_json::from_str(&tree.snapshot()).unwrap();
        let nodes = snapshot["nodes"].as_array().unwrap();
        let cell = nodes
            .iter()
            .find(|node| node["id"] == encode_node_id(cell_id))
            .expect("cell node survives unsigned ID serialization");
        let root = nodes
            .iter()
            .find(|node| node["id"] == encode_node_id(root_id))
            .expect("root node survives unsigned ID serialization");

        assert_eq!(snapshot["root"], "8000000000000001");
        assert_eq!(snapshot["focus"], "fffffffffffffffe");
        assert_eq!(cell["label"], "Row 1, column 1");
        assert_eq!(cell["bounds"], json!([20.0, 30.0, 50.0, 60.0]));
        assert_eq!(cell["click"], true);
        assert_eq!(root["children"][0], encode_node_id(cell_id));
    }

    #[test]
    fn incremental_updates_skip_reachability_prune_when_no_child_removed() {
        let root_id = NodeId(1);
        let child_a = NodeId(2);
        let child_b = NodeId(3);

        let mut root = Node::new(Role::Window);
        root.set_children(vec![child_a]);
        let mut tree = AccessibilityTree::default();
        tree.apply(TreeUpdate {
            nodes: vec![(root_id, root), (child_a, Node::new(Role::Button))],
            tree: Some(TreeInfo::new(root_id)),
            tree_id: TreeId::ROOT,
            focus: child_a,
        });
        assert_eq!(tree.prune_passes, 0);

        // Property-only update on leaf node: no child list shrank.
        let mut updated_a = Node::new(Role::Button);
        updated_a.set_label("Updated");
        tree.apply(TreeUpdate {
            nodes: vec![(child_a, updated_a)],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: child_a,
        });
        assert_eq!(tree.prune_passes, 0);

        // Purely additive child update `[2] -> [2, 3]`: no child removed.
        let mut grown_root = Node::new(Role::Window);
        grown_root.set_children(vec![child_a, child_b]);
        tree.apply(TreeUpdate {
            nodes: vec![(root_id, grown_root), (child_b, Node::new(Role::Button))],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: child_b,
        });
        assert_eq!(tree.prune_passes, 0);
        assert_eq!(tree.nodes.len(), 3);

        // Shrinking child list `[2, 3] -> [3]` triggers exactly one prune pass.
        let mut shrunk_root = Node::new(Role::Window);
        shrunk_root.set_children(vec![child_b]);
        tree.apply(TreeUpdate {
            nodes: vec![(root_id, shrunk_root)],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: child_b,
        });
        assert_eq!(tree.prune_passes, 1);
        assert_eq!(tree.nodes.len(), 2);
        assert!(!tree.nodes.contains_key(&child_a));
    }
}
