//! Tree layouts (Tidy Tree D3)
//!
//! The tree layout produces node-link diagrams of tree-like structures.

use super::{HierarchyError, HierarchyNode, validate_layout_dimension};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

type NodeRef<T> = Rc<RefCell<HierarchyNode<T>>>;

/// Tree layout configuration
#[derive(Clone, Debug)]
pub struct TreeLayout<T = ()> {
    pub size: (f64, f64),
    pub node_size: Option<(f64, f64)>,
    pub separation: fn(&HierarchyNode<T>, &HierarchyNode<T>) -> f64,
}

impl<T> Default for TreeLayout<T> {
    fn default() -> Self {
        Self {
            size: (1.0, 1.0),
            node_size: None,
            separation: default_separation,
        }
    }
}

fn default_separation<T>(a: &HierarchyNode<T>, b: &HierarchyNode<T>) -> f64 {
    if a.parent
        .as_ref()
        .and_then(std::rc::Weak::upgrade)
        .map(|p| p.as_ptr())
        == b.parent
            .as_ref()
            .and_then(std::rc::Weak::upgrade)
            .map(|p| p.as_ptr())
    {
        1.0
    } else {
        2.0
    }
}

struct SubtreeContour<T> {
    offset: f64,
    levels: VecDeque<(f64, NodeRef<T>, f64, NodeRef<T>)>,
}

impl<T> TreeLayout<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn size(mut self, size: (f64, f64)) -> Self {
        self.size = size;
        self.node_size = None;
        self
    }

    pub fn node_size(mut self, size: (f64, f64)) -> Self {
        self.node_size = Some(size);
        self.size = size;
        self
    }

    pub fn separation(
        mut self,
        separation: fn(&HierarchyNode<T>, &HierarchyNode<T>) -> f64,
    ) -> Self {
        self.separation = separation;
        self
    }

    pub fn layout(&self, root: NodeRef<T>)
    where
        T: Clone + 'static,
    {
        let _ = self.layout_internal(root, false);
    }

    /// Run the tree layout after validating configured dimensions and separation outputs.
    pub fn try_layout(&self, root: NodeRef<T>) -> Result<(), HierarchyError>
    where
        T: Clone + 'static,
    {
        if let Some((node_width, node_height)) = self.node_size {
            validate_layout_dimension("node_width", node_width)?;
            validate_layout_dimension("node_height", node_height)?;
        } else {
            validate_layout_dimension("width", self.size.0)?;
            validate_layout_dimension("height", self.size.1)?;
        }

        // Probe root self-separation so single-node trees still reject invalid callbacks.
        let self_sep = {
            let r = root.borrow();
            (self.separation)(&r, &r)
        };
        validate_separation_value(self_sep)?;

        self.layout_internal(root, true)
    }

    // Linear O(N) contour-apportioned tidy tree layout with lazy modifier shifts.
    fn layout_internal(&self, root: NodeRef<T>, checked: bool) -> Result<(), HierarchyError>
    where
        T: Clone + 'static,
    {
        let mut prelim_y: HashMap<usize, f64> = HashMap::new();
        let mut mod_shift: HashMap<usize, f64> = HashMap::new();

        self.position_tidy_linear(root.clone(), checked, &mut prelim_y, &mut mod_shift)?;

        // Check extreme-pair separation before mutating node coordinates in checked mode.
        let mut resolved_y: HashMap<usize, f64> = HashMap::with_capacity(prelim_y.len());
        let mut max_depth = 0usize;
        let mut min: Option<(NodeRef<T>, f64)> = None;
        let mut max: Option<(NodeRef<T>, f64)> = None;

        Self::resolve_shifts(
            root.clone(),
            0.0,
            &prelim_y,
            &mod_shift,
            &mut resolved_y,
            &mut max_depth,
            &mut min,
            &mut max,
        );

        let ((min_node, min_breadth), (max_node, max_breadth)) = min
            .zip(max)
            .expect("layout root always visits at least one node");

        let padding = if self.node_size.is_none() {
            let same_extreme = Rc::ptr_eq(&min_node, &max_node);
            if same_extreme {
                1.0
            } else {
                let sep = {
                    let (left, right) = (min_node.borrow(), max_node.borrow());
                    (self.separation)(&left, &right)
                };
                if checked {
                    validate_separation_value(sep)?;
                }
                sep / 2.0
            }
        } else {
            0.0
        };

        // Commit count & final coordinates.
        HierarchyNode::count(root.clone());

        if let Some((node_width, node_height)) = self.node_size {
            HierarchyNode::each(root, |node| {
                let ptr = node.as_ptr() as usize;
                let y = resolved_y.get(&ptr).copied().unwrap_or(0.0);
                let mut nb = node.borrow_mut();
                nb.x = nb.depth as f64 * node_width;
                nb.y = y * node_height;
            });
            return Ok(());
        }

        let (width, height) = self.size;
        let translate = padding - min_breadth;
        let denom = max_breadth - min_breadth + 2.0 * padding;
        let breadth_scale = if denom.is_finite() && denom != 0.0 {
            height / denom
        } else {
            0.0
        };
        let depth_scale = width / (max_depth as f64).max(1.0);

        HierarchyNode::each(root, |node| {
            let ptr = node.as_ptr() as usize;
            let y = resolved_y.get(&ptr).copied().unwrap_or(0.0);
            let mut nb = node.borrow_mut();
            nb.x = nb.depth as f64 * depth_scale;
            nb.y = (y + translate) * breadth_scale;
        });

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_shifts(
        node: NodeRef<T>,
        acc_shift: f64,
        prelim_y: &HashMap<usize, f64>,
        mod_shift: &HashMap<usize, f64>,
        resolved_y: &mut HashMap<usize, f64>,
        max_depth: &mut usize,
        min: &mut Option<(NodeRef<T>, f64)>,
        max: &mut Option<(NodeRef<T>, f64)>,
    ) {
        let ptr = node.as_ptr() as usize;
        let next_acc = acc_shift + mod_shift.get(&ptr).copied().unwrap_or(0.0);
        let breadth = prelim_y.get(&ptr).copied().unwrap_or(0.0) + next_acc;
        resolved_y.insert(ptr, breadth);

        let (depth, children) = {
            let nb = node.borrow();
            (nb.depth, nb.children.clone().unwrap_or_default())
        };
        *max_depth = (*max_depth).max(depth);
        if min.as_ref().is_none_or(|(_, b)| breadth < *b) {
            *min = Some((node.clone(), breadth));
        }
        if max.as_ref().is_none_or(|(_, b)| breadth > *b) {
            *max = Some((node, breadth));
        }

        for child in children {
            Self::resolve_shifts(
                child, next_acc, prelim_y, mod_shift, resolved_y, max_depth, min, max,
            );
        }
    }

    fn position_tidy_linear(
        &self,
        node: NodeRef<T>,
        checked: bool,
        prelim_y: &mut HashMap<usize, f64>,
        mod_shift: &mut HashMap<usize, f64>,
    ) -> Result<SubtreeContour<T>, HierarchyError> {
        let ptr = node.as_ptr() as usize;
        let children = node.borrow().children.clone().unwrap_or_default();
        if children.is_empty() {
            prelim_y.insert(ptr, 0.0);
            let mut levels = VecDeque::with_capacity(1);
            levels.push_back((0.0, node.clone(), 0.0, node));
            return Ok(SubtreeContour {
                offset: 0.0,
                levels,
            });
        }

        let mut combined: Option<SubtreeContour<T>> = None;

        for child in &children {
            let mut contour = self.position_tidy_linear(child.clone(), checked, prelim_y, mod_shift)?;

            let Some(mut comb) = combined.take() else {
                combined = Some(contour);
                continue;
            };

            let overlap = comb.levels.len().min(contour.levels.len());
            let mut shift = 0.0_f64;
            for depth in 0..overlap {
                let (_, _, raw_right, ref right_node) = comb.levels[depth];
                let (raw_left, ref left_node, _, _) = contour.levels[depth];
                let sep = {
                    let r_ref = right_node.borrow();
                    let l_ref = left_node.borrow();
                    (self.separation)(&r_ref, &l_ref)
                };
                if checked {
                    validate_separation_value(sep)?;
                    let rev_sep = {
                        let r_ref = right_node.borrow();
                        let l_ref = left_node.borrow();
                        (self.separation)(&l_ref, &r_ref)
                    };
                    validate_separation_value(rev_sep)?;
                }
                let right = raw_right + comb.offset;
                let left = raw_left + contour.offset;
                shift = shift.max(right + sep - left);
            }

            if shift > 0.0 {
                mod_shift.insert(child.as_ptr() as usize, shift);
                contour.offset += shift;
            }

            // Small-to-large contour merge in O(min(len(comb), len(contour))).
            if comb.levels.len() >= contour.levels.len() {
                let delta = contour.offset - comb.offset;
                for depth in 0..overlap {
                    let (c_left, ref c_left_node, c_right, ref c_right_node) = contour.levels[depth];
                    let adj_left = c_left + delta;
                    let adj_right = c_right + delta;
                    let existing = &mut comb.levels[depth];
                    if adj_left < existing.0 {
                        existing.0 = adj_left;
                        existing.1 = c_left_node.clone();
                    }
                    if adj_right > existing.2 {
                        existing.2 = adj_right;
                        existing.3 = c_right_node.clone();
                    }
                }
                combined = Some(comb);
            } else {
                let delta = comb.offset - contour.offset;
                for depth in 0..overlap {
                    let (e_left, ref e_left_node, e_right, ref e_right_node) = comb.levels[depth];
                    let adj_left = e_left + delta;
                    let adj_right = e_right + delta;
                    let target = &mut contour.levels[depth];
                    // Preserve left-to-right tie-breaking (`existing` was to the left of `contour`).
                    if adj_left <= target.0 {
                        target.0 = adj_left;
                        target.1 = e_left_node.clone();
                    }
                    if adj_right > target.2 {
                        target.2 = adj_right;
                        target.3 = e_right_node.clone();
                    }
                }
                combined = Some(contour);
            }
        }

        let mut comb = combined.expect("non-empty children produces contour");
        let first_ptr = children.first().unwrap().as_ptr() as usize;
        let last_ptr = children.last().unwrap().as_ptr() as usize;
        let first_y =
            prelim_y.get(&first_ptr).copied().unwrap_or(0.0) + mod_shift.get(&first_ptr).copied().unwrap_or(0.0);
        let last_y =
            prelim_y.get(&last_ptr).copied().unwrap_or(0.0) + mod_shift.get(&last_ptr).copied().unwrap_or(0.0);
        let position = f64::midpoint(first_y, last_y);
        prelim_y.insert(ptr, position);

        let rel_pos = position - comb.offset;
        comb.levels
            .push_front((rel_pos, node.clone(), rel_pos, node));
        Ok(comb)
    }
}

fn validate_separation_value(value: f64) -> Result<(), HierarchyError> {
    if !value.is_finite() {
        return Err(HierarchyError::NonFiniteLayoutSeparation { value });
    }
    if value < 0.0 {
        return Err(HierarchyError::NegativeLayoutSeparation { value });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{HierarchyError, HierarchyNode, TreeLayout};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn try_layout_matches_permissive_layout_for_valid_dimensions() {
        let root = HierarchyNode::new(());
        let left = HierarchyNode::new(());
        let right = HierarchyNode::new(());
        root.borrow_mut().set_children(&root, vec![left, right]);

        TreeLayout::new()
            .size((200.0, 100.0))
            .try_layout(root.clone())
            .unwrap();

        assert_eq!(root.borrow().x, 0.0);
        assert!(root.borrow().y.is_finite());
    }

    #[test]
    fn try_layout_rejects_non_finite_layout_dimensions() {
        let root = HierarchyNode::new(());

        assert_eq!(
            TreeLayout::new()
                .size((f64::INFINITY, 100.0))
                .try_layout(root)
                .err()
                .unwrap(),
            HierarchyError::NonFiniteLayoutSize {
                coordinate: "width",
                value: f64::INFINITY
            }
        );
    }

    #[test]
    fn try_layout_rejects_negative_node_dimensions() {
        let root = HierarchyNode::new(());

        assert_eq!(
            TreeLayout::new()
                .node_size((10.0, -1.0))
                .try_layout(root)
                .err()
                .unwrap(),
            HierarchyError::NegativeLayoutSize {
                coordinate: "node_height",
                value: -1.0
            }
        );
    }

    #[test]
    fn layout_applies_custom_leaf_separation() {
        let (root, first_leaf, second_leaf, third_leaf) = sample_tree();

        TreeLayout::new()
            .size((200.0, 120.0))
            .separation(|_, _| 1.0)
            .try_layout(root)
            .unwrap();

        assert_eq!(first_leaf.borrow().y, 24.0);
        assert_eq!(second_leaf.borrow().y, 72.0);
        assert_eq!(third_leaf.borrow().y, 96.0);
    }

    #[test]
    fn default_separation_keeps_non_siblings_farther_apart() {
        let root = HierarchyNode::new(());
        let left = HierarchyNode::new(());
        let right = HierarchyNode::new(());
        let first_leaf = HierarchyNode::new(());
        let second_leaf = HierarchyNode::new(());
        let third_leaf = HierarchyNode::new(());
        let fourth_leaf = HierarchyNode::new(());
        left.borrow_mut()
            .set_children(&left, vec![first_leaf.clone(), second_leaf.clone()]);
        right
            .borrow_mut()
            .set_children(&right, vec![third_leaf.clone(), fourth_leaf.clone()]);
        root.borrow_mut().set_children(&root, vec![left, right]);

        TreeLayout::new()
            .size((200.0, 120.0))
            .try_layout(root)
            .unwrap();

        assert_eq!(first_leaf.borrow().y, 20.0);
        assert_eq!(second_leaf.borrow().y, 40.0);
        assert_eq!(third_leaf.borrow().y, 80.0);
        assert_eq!(fourth_leaf.borrow().y, 100.0);
    }

    #[test]
    fn separation_callback_receives_typed_nodes() {
        let root = HierarchyNode::new("root");
        let first = HierarchyNode::new("first");
        let second = HierarchyNode::new("second");
        root.borrow_mut()
            .set_children(&root, vec![first.clone(), second.clone()]);

        TreeLayout::<&str>::new()
            .size((100.0, 100.0))
            .separation(|left, right| {
                if left.data == "first" && right.data == "second" {
                    4.0
                } else {
                    1.0
                }
            })
            .try_layout(root)
            .unwrap();

        assert_eq!(first.borrow().y, 25.0);
        assert_eq!(second.borrow().y, 75.0);
    }

    #[test]
    fn node_size_is_applied_per_depth_and_per_separation_unit() {
        let (root, first_leaf, second_leaf, third_leaf) = sample_tree();
        let group = root.borrow().children.as_ref().unwrap()[0].clone();

        TreeLayout::new()
            .node_size((40.0, 12.0))
            .separation(|_, _| 1.0)
            .try_layout(root.clone())
            .unwrap();

        assert_eq!(root.borrow().x, 0.0);
        assert_eq!(group.borrow().x, 40.0);
        assert_eq!(first_leaf.borrow().x, 80.0);
        assert_eq!(second_leaf.borrow().x, 80.0);
        assert_eq!(third_leaf.borrow().x, 40.0);
        assert_eq!(second_leaf.borrow().y - first_leaf.borrow().y, 12.0);
        assert_eq!(third_leaf.borrow().y - group.borrow().y, 12.0);
    }

    #[test]
    fn try_layout_rejects_non_finite_separation() {
        let (root, _, _, _) = sample_tree();

        assert!(matches!(
            TreeLayout::new()
                .separation(|_, _| f64::NAN)
                .try_layout(root),
            Err(HierarchyError::NonFiniteLayoutSeparation { value }) if value.is_nan()
        ));
    }

    #[test]
    fn try_layout_rejects_negative_separation() {
        let (root, _, _, _) = sample_tree();

        assert_eq!(
            TreeLayout::new()
                .separation(|_, _| -1.0)
                .try_layout(root)
                .err()
                .unwrap(),
            HierarchyError::NegativeLayoutSeparation { value: -1.0 }
        );
    }

    type UnitNode = Rc<RefCell<HierarchyNode<()>>>;

    fn sample_tree() -> (UnitNode, UnitNode, UnitNode, UnitNode) {
        let root = HierarchyNode::new(());
        let group = HierarchyNode::new(());
        let first_leaf = HierarchyNode::new(());
        let second_leaf = HierarchyNode::new(());
        let third_leaf = HierarchyNode::new(());

        group
            .borrow_mut()
            .set_children(&group, vec![first_leaf.clone(), second_leaf.clone()]);
        root.borrow_mut()
            .set_children(&root, vec![group, third_leaf.clone()]);

        (root, first_leaf, second_leaf, third_leaf)
    }
}
