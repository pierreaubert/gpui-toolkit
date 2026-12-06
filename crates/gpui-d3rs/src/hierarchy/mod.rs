//! Hierarchical data structures and algorithms
//!
//! This module provides tools for visualizing hierarchical data, such as trees,
//! treemaps, pack layouts, and partitions.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::hash::Hash;
use std::rc::{Rc, Weak};

pub mod layouts;
pub mod tree;
pub use layouts::{
    ClusterLayout, HierarchyCircle, HierarchyRect, PackCircle, PackLayout, PartitionLayout,
    TreemapLayout, TreemapTileMethod, hierarchy_circle, hierarchy_rect, pack_enclose,
    pack_siblings,
};
pub use tree::TreeLayout;

/// Recoverable errors for checked hierarchy operations.
#[derive(Debug, Clone, PartialEq)]
pub enum HierarchyError {
    /// Hierarchy value accessors must return finite values.
    NonFiniteValue { node_index: usize, value: f64 },
    /// Checked hierarchy value sums require non-negative values.
    NegativeValue { node_index: usize, value: f64 },
    /// Tree layout dimensions must be finite.
    NonFiniteLayoutSize {
        coordinate: &'static str,
        value: f64,
    },
    /// Tree layout dimensions cannot be negative.
    NegativeLayoutSize {
        coordinate: &'static str,
        value: f64,
    },
    /// Layout padding must be finite.
    NonFiniteLayoutPadding { value: f64 },
    /// Layout padding cannot be negative.
    NegativeLayoutPadding { value: f64 },
    /// Tree layout separation accessors must return finite values.
    NonFiniteLayoutSeparation { value: f64 },
    /// Tree layout separation accessors cannot return negative values.
    NegativeLayoutSeparation { value: f64 },
}

impl fmt::Display for HierarchyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteValue { node_index, value } => write!(
                f,
                "hierarchy value at traversal index {node_index} is not finite: {value}"
            ),
            Self::NegativeValue { node_index, value } => write!(
                f,
                "hierarchy value at traversal index {node_index} is negative: {value}"
            ),
            Self::NonFiniteLayoutSize { coordinate, value } => write!(
                f,
                "hierarchy layout dimension {coordinate} is not finite: {value}"
            ),
            Self::NegativeLayoutSize { coordinate, value } => write!(
                f,
                "hierarchy layout dimension {coordinate} is negative: {value}"
            ),
            Self::NonFiniteLayoutPadding { value } => {
                write!(f, "hierarchy layout padding is not finite: {value}")
            }
            Self::NegativeLayoutPadding { value } => {
                write!(f, "hierarchy layout padding is negative: {value}")
            }
            Self::NonFiniteLayoutSeparation { value } => {
                write!(f, "hierarchy tree separation is not finite: {value}")
            }
            Self::NegativeLayoutSeparation { value } => {
                write!(f, "hierarchy tree separation is negative: {value}")
            }
        }
    }
}

impl std::error::Error for HierarchyError {}

/// Errors returned by [`stratify`] when building a tree from flat tabular records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StratifyError {
    /// Input iterator contained no items.
    EmptyInput,
    /// Two items produced the same identifier.
    DuplicateId { id: String },
    /// An item referenced a parent identifier that does not exist.
    MissingParent { id: String, parent_id: String },
    /// Every item declared a parent, leaving no root.
    NoRoot,
    /// More than one item had `None` as its parent.
    MultipleRoots,
    /// Input parent links formed a cycle.
    Cycle,
}

impl fmt::Display for StratifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "cannot stratify empty input"),
            Self::DuplicateId { id } => write!(f, "duplicate stratify id: {id}"),
            Self::MissingParent { id, parent_id } => {
                write!(f, "missing parent {parent_id} for node {id}")
            }
            Self::NoRoot => write!(f, "stratify input has no root node"),
            Self::MultipleRoots => write!(f, "stratify input has multiple root nodes"),
            Self::Cycle => write!(f, "stratify input contains a cycle"),
        }
    }
}

impl std::error::Error for StratifyError {}

/// A parent-to-child link in a hierarchy (`d3.hierarchy.links()`).
#[derive(Debug, Clone)]
pub struct HierarchyLink<T> {
    pub source: Rc<RefCell<HierarchyNode<T>>>,
    pub target: Rc<RefCell<HierarchyNode<T>>>,
}

/// Build a [`HierarchyNode`] tree from flat items with `id` and `parent_id` accessors (`d3.stratify()`).
pub fn stratify<T, Id, FId, FParent>(
    items: impl IntoIterator<Item = T>,
    id_fn: FId,
    parent_id_fn: FParent,
) -> Result<Rc<RefCell<HierarchyNode<T>>>, StratifyError>
where
    Id: Eq + Hash + Clone + fmt::Debug,
    FId: Fn(&T) -> Id,
    FParent: Fn(&T) -> Option<Id>,
{
    let raw_items: Vec<T> = items.into_iter().collect();
    if raw_items.is_empty() {
        return Err(StratifyError::EmptyInput);
    }

    let n = raw_items.len();
    let mut id_to_index: HashMap<Id, usize> = HashMap::with_capacity(n);
    let mut parent_ids: Vec<Option<Id>> = Vec::with_capacity(n);
    let mut item_ids: Vec<Id> = Vec::with_capacity(n);
    let mut nodes: Vec<Rc<RefCell<HierarchyNode<T>>>> = Vec::with_capacity(n);

    for (idx, item) in raw_items.into_iter().enumerate() {
        let id = id_fn(&item);
        let pid = parent_id_fn(&item);
        if id_to_index.insert(id.clone(), idx).is_some() {
            return Err(StratifyError::DuplicateId {
                id: format!("{id:?}"),
            });
        }
        item_ids.push(id);
        parent_ids.push(pid);
        nodes.push(HierarchyNode::new(item));
    }

    let mut root_index: Option<usize> = None;
    let mut child_lists: Vec<Vec<usize>> = vec![Vec::new(); n];

    for (idx, maybe_pid) in parent_ids.iter().enumerate() {
        match maybe_pid {
            None => {
                if root_index.is_some() {
                    return Err(StratifyError::MultipleRoots);
                }
                root_index = Some(idx);
            }
            Some(pid) => {
                let Some(&p_idx) = id_to_index.get(pid) else {
                    return Err(StratifyError::MissingParent {
                        id: format!("{:?}", item_ids[idx]),
                        parent_id: format!("{pid:?}"),
                    });
                };
                if p_idx == idx {
                    return Err(StratifyError::Cycle);
                }
                child_lists[p_idx].push(idx);
            }
        }
    }

    let Some(root_idx) = root_index else {
        return Err(StratifyError::NoRoot);
    };

    // Verify acyclicity and connectivity from root via BFS, while recording depths.
    let mut visited = vec![false; n];
    let mut order: Vec<usize> = Vec::with_capacity(n);
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
    visited[root_idx] = true;
    queue.push_back((root_idx, 0));

    while let Some((u, depth)) = queue.pop_front() {
        order.push(u);
        nodes[u].borrow_mut().depth = depth;
        for &v in &child_lists[u] {
            if visited[v] {
                return Err(StratifyError::Cycle);
            }
            visited[v] = true;
            queue.push_back((v, depth + 1));
        }
    }

    if order.len() != n {
        return Err(StratifyError::Cycle);
    }

    // Wire parent/children and heights in reverse BFS (bottom-up) order.
    for &u in order.iter().rev() {
        if child_lists[u].is_empty() {
            nodes[u].borrow_mut().height = 0;
        } else {
            let mut max_child_h = 0usize;
            let mut rc_children = Vec::with_capacity(child_lists[u].len());
            for &v in &child_lists[u] {
                nodes[v].borrow_mut().parent = Some(Rc::downgrade(&nodes[u]));
                max_child_h = max_child_h.max(nodes[v].borrow().height);
                rc_children.push(nodes[v].clone());
            }
            let mut u_borrow = nodes[u].borrow_mut();
            u_borrow.height = max_child_h + 1;
            u_borrow.children = Some(rc_children);
        }
    }

    Ok(nodes[root_idx].clone())
}

/// A node in a hierarchy
///
/// Wraps the generic data `T` and provides tree traversal/layout properties.
#[derive(Debug, Clone)]
pub struct HierarchyNode<T> {
    /// The associated data
    pub data: T,
    /// Parent node (weak reference to avoid cycles)
    pub parent: Option<Weak<RefCell<HierarchyNode<T>>>>,
    /// Children nodes
    pub children: Option<Vec<Rc<RefCell<HierarchyNode<T>>>>>,
    /// Accumulated value (e.g. sum of children values)
    pub value: Option<f64>,
    /// Depth of the node (root is 0)
    pub depth: usize,
    /// Height of the node (leaf is 0)
    pub height: usize,
    /// X coordinate (computed by layouts)
    pub x: f64,
    /// Y coordinate (computed by layouts)
    pub y: f64,
}

impl<T> HierarchyNode<T> {
    /// Create a new hierarchy node
    pub fn new(data: T) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            data,
            parent: None,
            children: None,
            value: None,
            depth: 0,
            height: 0,
            x: 0.0,
            y: 0.0,
        }))
    }

    /// Build a [`HierarchyNode`] tree from flat items (`d3.stratify()`).
    pub fn stratify<Id, FId, FParent>(
        items: impl IntoIterator<Item = T>,
        id_fn: FId,
        parent_id_fn: FParent,
    ) -> Result<Rc<RefCell<Self>>, StratifyError>
    where
        Id: Eq + Hash + Clone + fmt::Debug,
        FId: Fn(&T) -> Id,
        FParent: Fn(&T) -> Option<Id>,
    {
        stratify(items, id_fn, parent_id_fn)
    }

    /// Compute the node's value by summing a value accessor over descendants.
    /// Also updates `height` across the subtree.
    pub fn sum<F>(node: Rc<RefCell<Self>>, value_fn: F) -> Rc<RefCell<Self>>
    where
        F: Fn(&T) -> f64 + Copy,
    {
        let mut node_borrow = node.borrow_mut();
        let mut sum = value_fn(&node_borrow.data);
        let mut max_child_height: Option<usize> = None;

        if let Some(children) = &node_borrow.children {
            for child in children {
                Self::sum(child.clone(), value_fn);
                let child_ref = child.borrow();
                if let Some(child_val) = child_ref.value {
                    sum += child_val;
                }
                max_child_height =
                    Some(max_child_height.map_or(child_ref.height, |h| h.max(child_ref.height)));
            }
        }

        node_borrow.height = max_child_height.map_or(0, |h| h + 1);
        node_borrow.value = Some(sum);
        drop(node_borrow);
        node
    }

    /// Compute the node's value after validating all accessor outputs.
    ///
    /// This checked variant leaves existing `value` fields unchanged when any
    /// node returns a non-finite or negative value.
    pub fn try_sum<F>(
        node: Rc<RefCell<Self>>,
        value_fn: F,
    ) -> Result<Rc<RefCell<Self>>, HierarchyError>
    where
        F: Fn(&T) -> f64 + Copy,
    {
        let mut node_index = 0;
        let mut values = Vec::new();
        Self::collect_checked_sum(node.clone(), value_fn, &mut node_index, &mut values)?;

        for (n, value, height) in values {
            let mut nb = n.borrow_mut();
            nb.value = Some(value);
            nb.height = height;
        }

        Ok(node)
    }

    /// Compute the number of descendant leaf nodes (`d3.hierarchy.count()`).
    ///
    /// Leaf nodes receive `value = Some(1.0)` and internal nodes receive the sum
    /// of their children's leaf counts. Also updates `height` across the subtree.
    pub fn count(node: Rc<RefCell<Self>>) -> Rc<RefCell<Self>> {
        let children = node.borrow().children.clone();
        match children {
            Some(children) if !children.is_empty() => {
                let mut total = 0.0;
                let mut max_child_height = 0usize;
                for child in children {
                    Self::count(child.clone());
                    let child_ref = child.borrow();
                    total += child_ref.value.unwrap_or(0.0);
                    max_child_height = max_child_height.max(child_ref.height);
                }
                let mut nb = node.borrow_mut();
                nb.value = Some(total);
                nb.height = max_child_height + 1;
            }
            _ => {
                let mut nb = node.borrow_mut();
                nb.value = Some(1.0);
                nb.height = 0;
            }
        }
        node
    }

    /// Sort children based on a comparator
    pub fn sort<F>(node: Rc<RefCell<Self>>, compare_fn: F) -> Rc<RefCell<Self>>
    where
        F: Fn(&HierarchyNode<T>, &HierarchyNode<T>) -> std::cmp::Ordering + Copy,
    {
        let mut node_borrow = node.borrow_mut();

        if let Some(children) = &mut node_borrow.children {
            for child in children.iter() {
                Self::sort(child.clone(), compare_fn);
            }
            children.sort_by(|a, b| compare_fn(&a.borrow(), &b.borrow()));
        }

        drop(node_borrow);
        node
    }

    /// Traverse the tree in pre-order
    pub fn each<F>(node: Rc<RefCell<Self>>, mut callback: F)
    where
        F: FnMut(Rc<RefCell<Self>>),
    {
        Self::each_recursive(node, &mut callback);
    }

    /// Traverse the tree in pre-order (`d3.hierarchy.eachBefore()`).
    pub fn each_before<F>(node: Rc<RefCell<Self>>, mut callback: F)
    where
        F: FnMut(Rc<RefCell<Self>>),
    {
        Self::each_recursive(node, &mut callback);
    }

    /// Traverse the tree in post-order (`d3.hierarchy.eachAfter()`).
    pub fn each_after<F>(node: Rc<RefCell<Self>>, mut callback: F)
    where
        F: FnMut(Rc<RefCell<Self>>),
    {
        Self::each_after_recursive(node, &mut callback);
    }

    fn each_recursive<F>(node: Rc<RefCell<Self>>, callback: &mut F)
    where
        F: FnMut(Rc<RefCell<Self>>),
    {
        callback(node.clone());
        let children = node.borrow().children.clone();
        if let Some(children) = children {
            for child in children {
                Self::each_recursive(child, callback);
            }
        }
    }

    fn each_after_recursive<F>(node: Rc<RefCell<Self>>, callback: &mut F)
    where
        F: FnMut(Rc<RefCell<Self>>),
    {
        let children = node.borrow().children.clone();
        if let Some(children) = children {
            for child in children {
                Self::each_after_recursive(child, callback);
            }
        }
        callback(node);
    }

    /// Return the chain of ancestors starting with `node` and ending at the root (`d3.hierarchy.ancestors()`).
    pub fn ancestors(node: Rc<RefCell<Self>>) -> Vec<Rc<RefCell<Self>>> {
        let mut out = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut current = Some(node);
        while let Some(curr) = current {
            let ptr = curr.as_ptr() as usize;
            if !seen.insert(ptr) {
                break;
            }
            let next = curr.borrow().parent.as_ref().and_then(Weak::upgrade);
            out.push(curr);
            current = next;
        }
        out
    }

    /// Return all descendant nodes starting with `node` in breadth-first order (`d3.hierarchy.descendants()`).
    pub fn descendants(node: Rc<RefCell<Self>>) -> Vec<Rc<RefCell<Self>>> {
        let mut out = Vec::new();
        let mut queue = VecDeque::new();
        queue.push_back(node);
        while let Some(curr) = queue.pop_front() {
            if let Some(children) = curr.borrow().children.as_ref() {
                for child in children {
                    queue.push_back(child.clone());
                }
            }
            out.push(curr);
        }
        out
    }

    /// Return all leaf nodes in traversal order (`d3.hierarchy.leaves()`).
    pub fn leaves(node: Rc<RefCell<Self>>) -> Vec<Rc<RefCell<Self>>> {
        let mut out = Vec::new();
        Self::each(node, |curr| {
            let is_leaf = curr
                .borrow()
                .children
                .as_ref()
                .is_none_or(std::vec::Vec::is_empty);
            if is_leaf {
                out.push(curr);
            }
        });
        out
    }

    /// Return all `(source, target)` parent-child links in the subtree (`d3.hierarchy.links()`).
    pub fn links(node: Rc<RefCell<Self>>) -> Vec<HierarchyLink<T>> {
        let mut out = Vec::new();
        Self::each(node, |curr| {
            if let Some(children) = curr.borrow().children.as_ref() {
                for child in children {
                    out.push(HierarchyLink {
                        source: curr.clone(),
                        target: child.clone(),
                    });
                }
            }
        });
        out
    }

    /// Return the shortest path along the hierarchy from `source` to `target` (`d3.hierarchy.path()`).
    pub fn path(source: Rc<RefCell<Self>>, target: Rc<RefCell<Self>>) -> Vec<Rc<RefCell<Self>>> {
        let source_ancestors = Self::ancestors(source);
        let target_ancestors = Self::ancestors(target);

        for (i, sa) in source_ancestors.iter().enumerate() {
            if let Some(j) = target_ancestors.iter().position(|ta| Rc::ptr_eq(sa, ta)) {
                let mut result = Vec::with_capacity(i + 1 + j);
                result.extend(source_ancestors[..=i].iter().cloned());
                result.extend(target_ancestors[..j].iter().rev().cloned());
                return result;
            }
        }

        Vec::new()
    }

    /// Return the first node in breadth-first order matching `predicate` (`d3.hierarchy.find()`).
    pub fn find<P>(node: Rc<RefCell<Self>>, mut predicate: P) -> Option<Rc<RefCell<Self>>>
    where
        P: FnMut(&HierarchyNode<T>) -> bool,
    {
        let mut queue = VecDeque::new();
        queue.push_back(node);
        while let Some(curr) = queue.pop_front() {
            if predicate(&curr.borrow()) {
                return Some(curr);
            }
            if let Some(children) = curr.borrow().children.as_ref() {
                for child in children {
                    queue.push_back(child.clone());
                }
            }
        }
        None
    }

    /// Helper to attach children to a parent (updates child depths and subtree/ancestor heights).
    pub fn set_children(&mut self, self_rc: &Rc<RefCell<Self>>, children: Vec<Rc<RefCell<Self>>>) {
        let mut max_child_height: Option<usize> = None;
        for child in &children {
            child.borrow_mut().parent = Some(Rc::downgrade(self_rc));
            let ch_height = Self::set_subtree_depth_and_height(child.clone(), self.depth + 1);
            max_child_height = Some(max_child_height.map_or(ch_height, |h| h.max(ch_height)));
        }
        self.height = max_child_height.map_or(0, |h| h + 1);
        self.children = Some(children);

        // Propagate updated height up to ancestors without re-borrowing `self_rc`.
        let mut updated_ptr = self_rc.as_ptr() as usize;
        let mut updated_height = self.height;
        let mut next_parent = self.parent.as_ref().and_then(Weak::upgrade);
        let mut seen = HashSet::new();
        seen.insert(updated_ptr);

        while let Some(ancestor) = next_parent {
            let anc_ptr = ancestor.as_ptr() as usize;
            if !seen.insert(anc_ptr) {
                break;
            }
            let (new_anc_height, grand_parent) = {
                let mut anc = ancestor.borrow_mut();
                let max_h = anc
                    .children
                    .as_ref()
                    .and_then(|cs| {
                        cs.iter()
                            .map(|c| {
                                if c.as_ptr() as usize == updated_ptr {
                                    updated_height
                                } else {
                                    c.borrow().height
                                }
                            })
                            .max()
                    })
                    .map_or(0, |h| h + 1);
                anc.height = max_h;
                (max_h, anc.parent.as_ref().and_then(Weak::upgrade))
            };
            updated_ptr = anc_ptr;
            updated_height = new_anc_height;
            next_parent = grand_parent;
        }
    }

    fn set_subtree_depth_and_height(node: Rc<RefCell<Self>>, depth: usize) -> usize {
        let children = {
            let mut nb = node.borrow_mut();
            nb.depth = depth;
            nb.children.clone().unwrap_or_default()
        };
        if children.is_empty() {
            node.borrow_mut().height = 0;
            0
        } else {
            let mut max_h = 0usize;
            for child in children {
                max_h = max_h.max(Self::set_subtree_depth_and_height(child, depth + 1));
            }
            let h = max_h + 1;
            node.borrow_mut().height = h;
            h
        }
    }

    fn collect_checked_sum<F>(
        node: Rc<RefCell<Self>>,
        value_fn: F,
        node_index: &mut usize,
        values: &mut Vec<(Rc<RefCell<Self>>, f64, usize)>,
    ) -> Result<(f64, usize), HierarchyError>
    where
        F: Fn(&T) -> f64 + Copy,
    {
        let current_index = *node_index;
        *node_index += 1;

        let (mut sum, children) = {
            let node_borrow = node.borrow();
            let value = value_fn(&node_borrow.data);
            if !value.is_finite() {
                return Err(HierarchyError::NonFiniteValue {
                    node_index: current_index,
                    value,
                });
            }
            if value < 0.0 {
                return Err(HierarchyError::NegativeValue {
                    node_index: current_index,
                    value,
                });
            }
            (value, node_borrow.children.clone())
        };

        let mut max_child_height: Option<usize> = None;
        if let Some(children) = children {
            for child in children {
                let (child_sum, child_h) =
                    Self::collect_checked_sum(child, value_fn, node_index, values)?;
                sum += child_sum;
                max_child_height = Some(max_child_height.map_or(child_h, |h| h.max(child_h)));
            }
        }

        let height = max_child_height.map_or(0, |h| h + 1);
        values.push((node, sum, height));
        Ok((sum, height))
    }
}

pub(crate) fn validate_layout_dimension(
    coordinate: &'static str,
    value: f64,
) -> Result<(), HierarchyError> {
    if !value.is_finite() {
        return Err(HierarchyError::NonFiniteLayoutSize { coordinate, value });
    }
    if value < 0.0 {
        return Err(HierarchyError::NegativeLayoutSize { coordinate, value });
    }
    Ok(())
}

pub(crate) fn validate_layout_padding(value: f64) -> Result<(), HierarchyError> {
    if !value.is_finite() {
        return Err(HierarchyError::NonFiniteLayoutPadding { value });
    }
    if value < 0.0 {
        return Err(HierarchyError::NegativeLayoutPadding { value });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{HierarchyError, HierarchyNode, StratifyError, stratify};
    use std::rc::Rc;

    #[test]
    fn try_sum_matches_permissive_sum_for_valid_values() {
        let root = HierarchyNode::new(1.0);
        let left = HierarchyNode::new(2.0);
        let right = HierarchyNode::new(3.0);
        root.borrow_mut()
            .set_children(&root, vec![left.clone(), right.clone()]);

        let checked = HierarchyNode::try_sum(root.clone(), |value| *value).unwrap();

        assert!(Rc::ptr_eq(&checked, &root));
        assert_eq!(root.borrow().value, Some(6.0));
        assert_eq!(left.borrow().value, Some(2.0));
        assert_eq!(right.borrow().value, Some(3.0));
        assert_eq!(root.borrow().height, 1);
        assert_eq!(left.borrow().height, 0);
    }

    #[test]
    fn try_sum_rejects_non_finite_values_without_mutating_existing_values() {
        let root = HierarchyNode::new(1.0);
        let child = HierarchyNode::new(f64::NAN);
        root.borrow_mut().value = Some(42.0);
        child.borrow_mut().value = Some(7.0);
        root.borrow_mut().set_children(&root, vec![child.clone()]);

        assert!(matches!(
            HierarchyNode::try_sum(root.clone(), |value| *value),
            Err(HierarchyError::NonFiniteValue {
                node_index: 1,
                value,
            }) if value.is_nan()
        ));
        assert_eq!(root.borrow().value, Some(42.0));
        assert_eq!(child.borrow().value, Some(7.0));
    }

    #[test]
    fn try_sum_rejects_negative_values_without_mutating_existing_values() {
        let root = HierarchyNode::new(1.0);
        let child = HierarchyNode::new(-1.0);
        root.borrow_mut().value = Some(42.0);
        child.borrow_mut().value = Some(7.0);
        root.borrow_mut().set_children(&root, vec![child.clone()]);

        assert_eq!(
            HierarchyNode::try_sum(root.clone(), |value| *value)
                .err()
                .unwrap(),
            HierarchyError::NegativeValue {
                node_index: 1,
                value: -1.0
            }
        );
        assert_eq!(root.borrow().value, Some(42.0));
        assert_eq!(child.borrow().value, Some(7.0));
    }

    #[test]
    fn count_counts_leaf_nodes_and_maintains_heights() {
        let root = HierarchyNode::new("root");
        let branch = HierarchyNode::new("branch");
        let leaf_a = HierarchyNode::new("a");
        let leaf_b = HierarchyNode::new("b");
        let leaf_c = HierarchyNode::new("c");

        // Top-down attachment should still propagate height to `root`.
        root.borrow_mut()
            .set_children(&root, vec![branch.clone(), leaf_c.clone()]);
        branch
            .borrow_mut()
            .set_children(&branch, vec![leaf_a.clone(), leaf_b.clone()]);

        assert_eq!(root.borrow().height, 2);
        assert_eq!(branch.borrow().height, 1);
        assert_eq!(leaf_a.borrow().height, 0);
        assert_eq!(leaf_c.borrow().height, 0);

        HierarchyNode::count(root.clone());
        assert_eq!(root.borrow().value, Some(3.0));
        assert_eq!(branch.borrow().value, Some(2.0));
        assert_eq!(leaf_a.borrow().value, Some(1.0));
        assert_eq!(leaf_c.borrow().value, Some(1.0));
    }

    #[test]
    fn stratify_and_traversals_match_d3_hierarchy() {
        let rows = vec![
            ("root", None),
            ("a", Some("root")),
            ("b", Some("root")),
            ("a1", Some("a")),
            ("a2", Some("a")),
        ];

        let root = stratify(rows, |r| r.0, |r| r.1).unwrap();
        assert_eq!(root.borrow().height, 2);
        assert_eq!(HierarchyNode::descendants(root.clone()).len(), 5);
        assert_eq!(HierarchyNode::leaves(root.clone()).len(), 3);
        assert_eq!(HierarchyNode::links(root.clone()).len(), 4);

        let a1 = HierarchyNode::find(root.clone(), |n| n.data.0 == "a1").unwrap();
        let b = HierarchyNode::find(root.clone(), |n| n.data.0 == "b").unwrap();

        let anc: Vec<&str> = HierarchyNode::ancestors(a1.clone())
            .into_iter()
            .map(|n| n.borrow().data.0)
            .collect();
        assert_eq!(anc, vec!["a1", "a", "root"]);

        let path_ids: Vec<&str> = HierarchyNode::path(a1, b)
            .into_iter()
            .map(|n| n.borrow().data.0)
            .collect();
        assert_eq!(path_ids, vec!["a1", "a", "root", "b"]);

        let cyclic = vec![("root", None), ("x", Some("y")), ("y", Some("x"))];
        assert_eq!(
            stratify(cyclic, |r| r.0, |r| r.1).unwrap_err(),
            StratifyError::Cycle
        );
    }
}
