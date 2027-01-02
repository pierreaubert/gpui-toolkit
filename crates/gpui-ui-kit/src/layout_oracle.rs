//! Deterministic layout-geometry, accessibility, and non-blank canvas oracle.
//!
//! Validates rendered UI element bounding boxes, accessibility bridge snapshots,
//! grid packing efficiency, and off-screen RGBA plot luminance variance without
//! relying on OS-dependent font subpixel snapshots.

use crate::accessibility::AccessibilityBridgeSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

/// Default WCAG 2.5.8 minimum pointer/touch target dimension in logical pixels.
pub const WCAG_MIN_TARGET_PX: f32 = 24.0; // intentional: canonical WCAG 2.5.8 target floor

/// Sub-pixel tolerance in logical pixels for flex/rem rounding at container edges.
pub const CONTAINMENT_TOLERANCE_PX: f32 = 1.0; // intentional: sub-pixel rounding tolerance

/// Maximum tolerated sibling bounding-box overlap area in square logical pixels.
pub const OVERLAP_AREA_TOLERANCE_PX2: f32 = 0.5; // intentional: sub-pixel overlap tolerance

/// Minimum RGB luminance standard deviation inside a non-empty plot or meter region.
pub const MIN_CANVAS_LUMINANCE_STDDEV: f32 = 2.0;

/// Tracked rendered element bounding box and semantic audit hints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutBox {
    pub selector: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Optional explicit container right boundary; defaults to `viewport_width`.
    pub container_right: Option<f32>,
    /// Optional explicit container bottom boundary; defaults to `viewport_height`.
    pub container_bottom: Option<f32>,
    /// Elements sharing the same `sibling_group` must not overlap one another.
    pub sibling_group: Option<String>,
    /// Whether WCAG minimum target sizing applies to this box.
    pub interactive: bool,
    /// Whether this box bounds a retained chart, histogram, or meter canvas.
    pub is_canvas: bool,
    /// Whether this box sits inside an intentional horizontal scroll container (carousel/shelf).
    pub scrollable_x: bool,
    /// Optional override for minimum target dimension (defaults to [`WCAG_MIN_TARGET_PX`]).
    pub min_target_px: Option<f32>,
}

impl LayoutBox {
    #[must_use]
    pub fn new(selector: impl Into<String>, x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            selector: selector.into(),
            x,
            y,
            width,
            height,
            container_right: None,
            container_bottom: None,
            sibling_group: None,
            interactive: false,
            is_canvas: false,
            scrollable_x: false,
            min_target_px: None,
        }
    }

    #[must_use]
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    #[must_use]
    pub fn intersection_area(&self, other: &Self) -> f32 {
        let ix = (self.right().min(other.right()) - self.x.max(other.x)).max(0.0);
        let iy = (self.bottom().min(other.bottom()) - self.y.max(other.y)).max(0.0);
        ix * iy
    }
}

/// Measured shelf or card-grid packing row for horizontal dead-space verification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelfPackingSample {
    pub selector: String,
    pub occupied_width_px: f32,
    pub available_width_px: f32,
    pub card_width_px: f32,
    pub min_gap_px: f32,
}

/// Measured pixel luminance variance inside a rendered chart or meter rectangle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CanvasLuminanceSample {
    pub selector: String,
    pub width: f32,
    pub height: f32,
    pub luminance_stddev: f32,
}

/// Geometric, identity, accessibility, or canvas-paint invariant failure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayoutViolation {
    HorizontalOverflow {
        selector: String,
        child_right: f32,
        limit_right: f32,
    },
    VerticalOverflow {
        selector: String,
        child_bottom: f32,
        limit_bottom: f32,
    },
    SiblingOverlap {
        group: String,
        first: String,
        second: String,
        area_px2: f32,
    },
    TargetTooSmall {
        selector: String,
        width: f32,
        height: f32,
        min_px: f32,
    },
    UnnamedAccessibleNode {
        element_key: String,
    },
    DuplicateSelector {
        selector: String,
    },
    BlankCanvasRegion {
        selector: String,
        width: f32,
        height: f32,
        luminance_stddev: f32,
    },
    ExcessiveTrailingShelfGap {
        selector: String,
        trailing_px: f32,
        max_allowed_px: f32,
    },
}

/// Complete single-frame audit payload evaluated by [`audit_layout`].
pub struct LayoutAuditInput<'a> {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub boxes: &'a [LayoutBox],
    pub duplicate_selectors: &'a [String],
    pub accessibility: Option<&'a AccessibilityBridgeSnapshot>,
    pub shelves: &'a [ShelfPackingSample],
    pub canvases: &'a [CanvasLuminanceSample],
}

/// Evaluate all geometric, accessibility, identity, and canvas invariants on one frame.
#[must_use]
pub fn audit_layout(input: &LayoutAuditInput<'_>) -> Vec<LayoutViolation> {
    let mut violations = Vec::new();

    let mut seen_dups = BTreeSet::new();
    for dup in input.duplicate_selectors {
        if seen_dups.insert(dup.clone()) {
            violations.push(LayoutViolation::DuplicateSelector {
                selector: dup.clone(),
            });
        }
    }

    let mut seen_box_ids = BTreeSet::new();
    let mut groups: HashMap<&str, Vec<&LayoutBox>> = HashMap::new();

    for b in input.boxes {
        if !seen_box_ids.insert(b.selector.as_str()) && seen_dups.insert(b.selector.clone()) {
            violations.push(LayoutViolation::DuplicateSelector {
                selector: b.selector.clone(),
            });
        }

        if b.width <= 0.0 || b.height <= 0.0 {
            continue;
        }

        let max_right = b.container_right.unwrap_or(input.viewport_width);
        if !b.scrollable_x && b.right() > max_right + CONTAINMENT_TOLERANCE_PX {
            violations.push(LayoutViolation::HorizontalOverflow {
                selector: b.selector.clone(),
                child_right: b.right(),
                limit_right: max_right,
            });
        }

        if let Some(max_bottom) = b.container_bottom
            && b.bottom() > max_bottom + CONTAINMENT_TOLERANCE_PX
        {
            violations.push(LayoutViolation::VerticalOverflow {
                selector: b.selector.clone(),
                child_bottom: b.bottom(),
                limit_bottom: max_bottom,
            });
        }

        if b.interactive {
            let min_px = b.min_target_px.unwrap_or(WCAG_MIN_TARGET_PX);
            if b.width + 0.5 < min_px || b.height + 0.5 < min_px {
                violations.push(LayoutViolation::TargetTooSmall {
                    selector: b.selector.clone(),
                    width: b.width,
                    height: b.height,
                    min_px,
                });
            }
        }

        if let Some(group) = b.sibling_group.as_deref() {
            groups.entry(group).or_default().push(b);
        }
    }

    let mut group_names: Vec<&str> = groups.keys().copied().collect();
    group_names.sort_unstable();
    for group in group_names {
        let members = &groups[group];
        for i in 0..members.len() {
            for j in (i + 1)..members.len() {
                let area = members[i].intersection_area(members[j]);
                if area > OVERLAP_AREA_TOLERANCE_PX2 {
                    violations.push(LayoutViolation::SiblingOverlap {
                        group: group.to_owned(),
                        first: members[i].selector.clone(),
                        second: members[j].selector.clone(),
                        area_px2: area,
                    });
                }
            }
        }
    }

    if let Some(snapshot) = input.accessibility {
        for node in snapshot.blocking_entries() {
            violations.push(LayoutViolation::UnnamedAccessibleNode {
                element_key: node.element_key(),
            });
        }
    }

    for shelf in input.shelves {
        let trailing = (shelf.available_width_px - shelf.occupied_width_px).max(0.0);
        let max_allowed = shelf.card_width_px + shelf.min_gap_px;
        if trailing >= max_allowed {
            violations.push(LayoutViolation::ExcessiveTrailingShelfGap {
                selector: shelf.selector.clone(),
                trailing_px: trailing,
                max_allowed_px: max_allowed,
            });
        }
    }

    for canvas in input.canvases {
        if canvas.width < 80.0
            || canvas.height < 48.0
            || canvas.luminance_stddev < MIN_CANVAS_LUMINANCE_STDDEV
        {
            violations.push(LayoutViolation::BlankCanvasRegion {
                selector: canvas.selector.clone(),
                width: canvas.width,
                height: canvas.height,
                luminance_stddev: canvas.luminance_stddev,
            });
        }
    }

    violations
}

/// Compute Rec. 709 pixel luminance standard deviation over a sub-rectangle of an RGBA8 buffer.
///
/// Insets the rectangle by 6 px on each edge when possible so outer card borders do not
/// mask a blank interior plot canvas.
#[must_use]
pub fn luminance_stddev_rgba(
    rgba: &[u8],
    img_width: u32,
    img_height: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> f32 {
    if img_width == 0 || img_height == 0 || width == 0 || height == 0 {
        return 0.0;
    }
    let expected_len = (img_width as usize)
        .saturating_mul(img_height as usize)
        .saturating_mul(4);
    if rgba.len() < expected_len {
        return 0.0;
    }

    let inset_x = if width > 16 { 6 } else { 0 };
    let inset_y = if height > 16 { 6 } else { 0 };
    let x0 = x.saturating_add(inset_x).min(img_width);
    let y0 = y.saturating_add(inset_y).min(img_height);
    let x1 = x
        .saturating_add(width)
        .saturating_sub(inset_x)
        .min(img_width);
    let y1 = y
        .saturating_add(height)
        .saturating_sub(inset_y)
        .min(img_height);
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }

    let mut count = 0_u64;
    let mut mean = 0.0_f64;
    let mut m2 = 0.0_f64;

    for py in y0..y1 {
        let row_offset = (py as usize) * (img_width as usize) * 4;
        for px_x in x0..x1 {
            let idx = row_offset + (px_x as usize) * 4;
            let r = f64::from(rgba[idx]);
            let g = f64::from(rgba[idx + 1]);
            let b = f64::from(rgba[idx + 2]);
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            count += 1;
            let delta = lum - mean;
            mean += delta / (count as f64);
            let delta2 = lum - mean;
            m2 += delta * delta2;
        }
    }

    if count < 2 {
        0.0
    } else {
        ((m2 / (count as f64)).sqrt()) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_overflow_overlap_small_target_duplicates_and_blank_canvas() {
        let mut chart = LayoutBox::new("spinorama.chart", 120.0, 40.0, 1400.0, 320.0);
        chart.container_right = Some(1152.0); // 72rem cap exceeded

        let mut footer_title = LayoutBox::new("footer.title", 200.0, 660.0, 180.0, 28.0);
        footer_title.sibling_group = Some("footer".into());

        let mut footer_timer = LayoutBox::new("footer.timer", 360.0, 660.0, 64.0, 28.0);
        footer_timer.sibling_group = Some("footer".into());

        let mut tiny_btn = LayoutBox::new("rack.tiny-btn", 16.0, 16.0, 18.0, 18.0);
        tiny_btn.interactive = true;

        let boxes = vec![chart, footer_title, footer_timer, tiny_btn];
        let dups = vec!["plugin-layout-choice-5-8".to_string()];
        let shelves = vec![ShelfPackingSample {
            selector: "home.shelf".into(),
            occupied_width_px: 1080.0,
            available_width_px: 1356.0,
            card_width_px: 180.0,
            min_gap_px: 12.0,
        }];
        let canvases = vec![CanvasLuminanceSample {
            selector: "spinorama-tonal-hist-on".into(),
            width: 320.0,
            height: 180.0,
            luminance_stddev: 0.0,
        }];

        let violations = audit_layout(&LayoutAuditInput {
            viewport_width: 1440.0,
            viewport_height: 900.0,
            boxes: &boxes,
            duplicate_selectors: &dups,
            accessibility: None,
            shelves: &shelves,
            canvases: &canvases,
        });

        assert!(violations.iter().any(|v| matches!(v, LayoutViolation::HorizontalOverflow { selector, .. } if selector == "spinorama.chart")));
        assert!(violations.iter().any(
            |v| matches!(v, LayoutViolation::SiblingOverlap { group, .. } if group == "footer")
        ));
        assert!(violations.iter().any(|v| matches!(v, LayoutViolation::TargetTooSmall { selector, .. } if selector == "rack.tiny-btn")));
        assert!(violations.iter().any(|v| matches!(v, LayoutViolation::DuplicateSelector { selector } if selector == "plugin-layout-choice-5-8")));
        assert!(violations.iter().any(|v| matches!(v, LayoutViolation::ExcessiveTrailingShelfGap { selector, .. } if selector == "home.shelf")));
        assert!(violations.iter().any(|v| matches!(v, LayoutViolation::BlankCanvasRegion { selector, .. } if selector == "spinorama-tonal-hist-on")));
    }

    #[test]
    fn luminance_stddev_distinguishes_blank_and_painted_plots() {
        let uniform = vec![32_u8; 64 * 64 * 4];
        assert_eq!(luminance_stddev_rgba(&uniform, 64, 64, 0, 0, 64, 64), 0.0);

        let mut painted = uniform;
        for idx in (0..painted.len()).step_by(16) {
            painted[idx] = 240;
            painted[idx + 1] = 180;
            painted[idx + 2] = 60;
        }
        assert!(
            luminance_stddev_rgba(&painted, 64, 64, 0, 0, 64, 64) > MIN_CANVAS_LUMINANCE_STDDEV
        );
    }
}
