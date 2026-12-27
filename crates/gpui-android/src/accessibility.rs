#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate};
use gpui::A11yCallbacks;
use gpui::private::serde::{Serialize, Serializer};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

/// Threshold below which linear child-slice membership checks beat building a hash set.
const LINEAR_CHILD_DIFF_THRESHOLD: usize = 8;

#[derive(Default)]
struct AccessibilityTree {
    nodes: HashMap<NodeId, Node>,
    root: Option<NodeId>,
    focus: Option<NodeId>,
    /// Reusable scratch set for O(C) child diffs and reachability pruning.
    scratch_nodes: HashSet<NodeId>,
    #[cfg(test)]
    prune_passes: usize,
}

#[cfg(test)]
fn encode_node_id(id: NodeId) -> String {
    format!("{:016x}", id.0)
}

#[derive(Clone, Copy)]
struct HexNodeId(NodeId);

impl Serialize for HexNodeId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut buf = [0u8; 16];
        let mut value = self.0.0;
        for slot in buf.iter_mut().rev() {
            *slot = HEX[(value & 0xf) as usize];
            value >>= 4;
        }
        let encoded = std::str::from_utf8(&buf).unwrap_or_default();
        serializer.serialize_str(encoded)
    }
}

#[derive(Clone, Copy)]
struct DebugRole(Role);

impl Serialize for DebugRole {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{:?}", self.0))
    }
}

struct SerializedChildren<'a>(&'a [NodeId]);

impl Serialize for SerializedChildren<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().copied().map(HexNodeId))
    }
}

#[derive(gpui::private::serde::Serialize)]
#[serde(crate = "gpui::private::serde")]
struct SerializedNode<'a> {
    id: HexNodeId,
    role: DebugRole,
    label: Option<&'a str>,
    value: Option<&'a str>,
    description: Option<&'a str>,
    disabled: bool,
    selected: Option<bool>,
    row_count: Option<usize>,
    row_index: Option<usize>,
    bounds: Option<[f64; 4]>,
    children: SerializedChildren<'a>,
    click: bool,
    focus: bool,
    increment: bool,
    decrement: bool,
}

impl<'a> SerializedNode<'a> {
    fn from_node(id: NodeId, node: &'a Node) -> Self {
        Self {
            id: HexNodeId(id),
            role: DebugRole(node.role()),
            label: node.label(),
            value: node.value(),
            description: node.description(),
            disabled: node.is_disabled(),
            selected: node.is_selected(),
            row_count: node.row_count(),
            row_index: node.row_index(),
            bounds: node
                .bounds()
                .map(|bounds| [bounds.x0, bounds.y0, bounds.x1, bounds.y1]),
            children: SerializedChildren(node.children()),
            click: node.supports_action(Action::Click),
            focus: node.supports_action(Action::Focus),
            increment: node.supports_action(Action::Increment),
            decrement: node.supports_action(Action::Decrement),
        }
    }
}

struct SerializedNodes<'a>(&'a HashMap<NodeId, Node>);

impl Serialize for SerializedNodes<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            self.0
                .iter()
                .map(|(id, node)| SerializedNode::from_node(*id, node)),
        )
    }
}

#[derive(gpui::private::serde::Serialize)]
#[serde(crate = "gpui::private::serde")]
struct SerializedSnapshot<'a> {
    root: Option<HexNodeId>,
    focus: Option<HexNodeId>,
    nodes: SerializedNodes<'a>,
}

fn child_list_lost_member(
    old_children: &[NodeId],
    new_children: &[NodeId],
    scratch: &mut HashSet<NodeId>,
) -> bool {
    if old_children.is_empty() || old_children == new_children {
        return false;
    }
    if new_children.len() < old_children.len() {
        return true;
    }
    // Common purely-additive append case (`[a, b] -> [a, b, c]`): O(old.len()), zero alloc.
    if new_children.starts_with(old_children) {
        return false;
    }
    if old_children.len() <= LINEAR_CHILD_DIFF_THRESHOLD
        && new_children.len() <= LINEAR_CHILD_DIFF_THRESHOLD * 2
    {
        return old_children
            .iter()
            .any(|old_child| !new_children.contains(old_child));
    }
    scratch.clear();
    scratch.reserve(new_children.len().saturating_sub(scratch.capacity()));
    scratch.extend(new_children.iter().copied());
    old_children
        .iter()
        .any(|old_child| !scratch.contains(old_child))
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
                && child_list_lost_member(
                    old_node.children(),
                    new_node.children(),
                    &mut self.scratch_nodes,
                )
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

        let mut reachable = std::mem::take(&mut self.scratch_nodes);
        reachable.clear();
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
        reachable.clear();
        self.scratch_nodes = reachable;
    }

    fn snapshot(&self) -> String {
        let mut buf = Vec::with_capacity(self.nodes.len().saturating_mul(256).saturating_add(64));
        let payload = SerializedSnapshot {
            root: self.root.map(HexNodeId),
            focus: self.focus.map(HexNodeId),
            nodes: SerializedNodes(&self.nodes),
        };
        if serde_json::to_writer(&mut buf, &payload).is_ok() {
            String::from_utf8(buf).unwrap_or_else(|_| String::from("{}"))
        } else {
            String::from("{}")
        }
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
    struct RestoreCallbacks(Option<A11yCallbacks>);
    impl Drop for RestoreCallbacks {
        fn drop(&mut self) {
            if let Some(callbacks) = self.0.take() {
                let mut state = state().lock();
                if state.callbacks.is_none() {
                    state.callbacks = Some(callbacks);
                }
            }
        }
    }
    let guard = RestoreCallbacks(Some(callbacks));
    if let Some(callbacks) = guard.0.as_ref() {
        (callbacks.action)(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: NodeId(node_id),
            data: None,
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::{Node, Rect, Role, TreeInfo};
    use serde_json::{Value, json};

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

    #[test]
    fn large_child_list_hash_diff_detects_reorders_appends_and_replacements() {
        let root_id = NodeId(1);
        let initial_children: Vec<NodeId> = (10..522).map(NodeId).collect();
        let mut root = Node::new(Role::List);
        root.set_children(initial_children.clone());
        let mut nodes = vec![(root_id, root)];
        for &child_id in &initial_children {
            nodes.push((child_id, Node::new(Role::ListItem)));
        }

        let mut tree = AccessibilityTree::default();
        tree.apply(TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(root_id)),
            tree_id: TreeId::ROOT,
            focus: root_id,
        });
        assert_eq!(tree.prune_passes, 0);

        // Pure append (prefix fast-path): no prune pass.
        let extra_a = NodeId(1000);
        let mut appended_children = initial_children.clone();
        appended_children.push(extra_a);
        let mut appended_root = Node::new(Role::List);
        appended_root.set_children(appended_children.clone());
        tree.apply(TreeUpdate {
            nodes: vec![
                (root_id, appended_root),
                (extra_a, Node::new(Role::ListItem)),
            ],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: root_id,
        });
        assert_eq!(tree.prune_passes, 0);

        // Reorder + insert in the middle (hash-indexed path, no member lost): no prune pass.
        let extra_b = NodeId(1001);
        let mut reordered_children = appended_children;
        reordered_children.reverse();
        reordered_children.insert(100, extra_b);
        let mut reordered_root = Node::new(Role::List);
        reordered_root.set_children(reordered_children.clone());
        tree.apply(TreeUpdate {
            nodes: vec![
                (root_id, reordered_root),
                (extra_b, Node::new(Role::ListItem)),
            ],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: root_id,
        });
        assert_eq!(tree.prune_passes, 0);

        // Replacing one child while keeping the same length must trigger a prune pass.
        let removed_id = reordered_children[50];
        let replacement_id = NodeId(2000);
        reordered_children[50] = replacement_id;
        let mut replaced_root = Node::new(Role::List);
        replaced_root.set_children(reordered_children);
        tree.apply(TreeUpdate {
            nodes: vec![
                (root_id, replaced_root),
                (replacement_id, Node::new(Role::ListItem)),
            ],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: root_id,
        });
        assert_eq!(tree.prune_passes, 1);
        assert!(!tree.nodes.contains_key(&removed_id));
        assert!(tree.nodes.contains_key(&replacement_id));
    }
}
