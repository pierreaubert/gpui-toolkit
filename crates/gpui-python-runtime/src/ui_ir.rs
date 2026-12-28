use crate::scene2d::{Scene2DCache, Scene2DScene};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Current JSON schema version for Python-authored app IR payloads.
pub const PYTHON_APP_IR_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum UiIrError {
    #[error("unsupported {schema} schema version {version}; supported version is {supported}")]
    UnsupportedSchemaVersion {
        schema: &'static str,
        version: u32,
        supported: u32,
    },

    #[error("app requires at least one section")]
    EmptySections,

    #[error("section {section:?} has empty id")]
    EmptySectionId { section: String },

    #[error("chart {id:?} is missing required data: {field}")]
    MissingChartData { id: String, field: &'static str },

    #[error("chart {id:?} has mismatched lengths: {left}={left_len}, {right}={right_len}")]
    ChartLengthMismatch {
        id: String,
        left: &'static str,
        left_len: usize,
        right: &'static str,
        right_len: usize,
    },

    #[error("heatmap {id:?} has {z_len} values but expected {width} x {height} = {expected}")]
    HeatmapDimensionMismatch {
        id: String,
        z_len: usize,
        width: usize,
        height: usize,
        expected: usize,
    },
    #[error("unknown UI node id {id:?}")]
    UnknownNodeId { id: String },
    #[error("invalid patch operation: {message}")]
    InvalidPatch { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MiniAppShellConfig {
    pub title: String,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub app_name: String,
    #[serde(default = "default_miniapp_scrollable")]
    pub scrollable: bool,
    #[serde(default)]
    pub with_theme: bool,
    #[serde(default)]
    pub with_i18n: bool,
    #[serde(default = "default_miniapp_theme")]
    pub initial_theme: String,
    #[serde(default = "default_miniapp_language")]
    pub initial_language: String,
}

fn default_miniapp_scrollable() -> bool {
    true
}
fn default_miniapp_theme() -> String {
    "dark".into()
}
fn default_miniapp_language() -> String {
    "english".into()
}

impl MiniAppShellConfig {
    pub fn validate(&self) -> Result<(), UiIrError> {
        if self.title.trim().is_empty()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
            || self.app_name.trim().is_empty()
        {
            return Err(UiIrError::InvalidPatch {
                message: "miniapp shell requires title, app name, and positive finite dimensions"
                    .into(),
            });
        }
        if !matches!(
            self.initial_theme.to_ascii_lowercase().as_str(),
            "dark"
                | "light"
                | "midnight"
                | "forest"
                | "black_and_white"
                | "onyx"
                | "carbon_white"
                | "carbon_gray_10"
                | "carbon_gray_90"
                | "carbon_gray_100"
        ) || !matches!(
            self.initial_language.to_ascii_lowercase().as_str(),
            "english" | "french" | "german" | "spanish" | "japanese"
        ) {
            return Err(UiIrError::InvalidPatch {
                message: "miniapp shell has an unsupported theme or language".into(),
            });
        }
        Ok(())
    }
}

/// Host chrome mode requested by a Python application IR.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppChromeMode {
    #[default]
    Auto,
    None,
    Sidebar,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PythonAppIr {
    #[serde(default = "default_python_app_ir_schema_version")]
    pub schema_version: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(default = "default_sidebar_title")]
    pub sidebar_title: String,
    #[serde(default)]
    pub sidebar_subtitle: String,
    /// Optional host chrome mode (`auto`, `none`, `sidebar`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome: Option<AppChromeMode>,
    /// Optional native mini-app shell configuration. The host applies this to
    /// its existing window; Python never receives a raw window handle.
    #[serde(default)]
    pub miniapp: Option<MiniAppShellConfig>,
    /// Whether host events and ticks share one ordered reducer lane.
    #[serde(default)]
    pub serial_reducer: bool,
    /// Initial foreground tick cadence in seconds, when the app needs one.
    #[serde(default)]
    pub tick_interval: Option<f64>,
    /// Whether window closure should dispatch `close_requested` to Python even
    /// when no background jobs are running (for unsaved non-job state).
    #[serde(default)]
    pub close_guard: bool,
    #[serde(default)]
    pub sections: Vec<UiSection>,
}

impl PythonAppIr {
    pub fn validate(&self) -> Result<(), UiIrError> {
        if self.schema_version != PYTHON_APP_IR_SCHEMA_VERSION {
            return Err(UiIrError::UnsupportedSchemaVersion {
                schema: "python_app_ir",
                version: self.schema_version,
                supported: PYTHON_APP_IR_SCHEMA_VERSION,
            });
        }
        if self.sections.is_empty() {
            return Err(UiIrError::EmptySections);
        }
        if self
            .width
            .is_some_and(|width| !width.is_finite() || width <= 0.0)
            || self
                .height
                .is_some_and(|height| !height.is_finite() || height <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "app width and height must be finite and positive when specified".into(),
            });
        }
        if self
            .tick_interval
            .is_some_and(|interval| !interval.is_finite() || interval <= 0.0 || interval > 60.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "tick_interval must be finite and in 0..=60 seconds when specified".into(),
            });
        }
        if let Some(miniapp) = &self.miniapp {
            miniapp.validate()?;
        }
        {
            let _document_scope = DocumentValidateScope::enter();
            for section in &self.sections {
                section.validate()?;
            }
        }
        self.ensure_unique_ids()
    }

    /// Section ids must be unique among sections and component ids
    /// unique among components: patch ops and host events address
    /// nodes by id via a first-match JSON walk, so duplicates inside
    /// a namespace make targeting ambiguous. (A section and its root
    /// content deliberately share an id in the Python API.)
    fn ensure_unique_ids(&self) -> Result<(), UiIrError> {
        let mut section_ids: std::collections::HashSet<&str> =
            std::collections::HashSet::with_capacity(self.sections.len());
        for section in &self.sections {
            if !section_ids.insert(section.id.as_str()) {
                return Err(UiIrError::InvalidPatch {
                    message: format!("duplicate section id '{}'", section.id),
                });
            }
        }
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut stack: Vec<&UiNode> = self
            .sections
            .iter()
            .map(|section| &section.content)
            .collect();
        while let Some(node) = stack.pop() {
            if let Some(id) = node.node_id()
                && !seen.insert(id)
            {
                return Err(UiIrError::InvalidPatch {
                    message: format!("duplicate id '{id}' in UI tree"),
                });
            }
            node.push_children(&mut stack);
        }
        Ok(())
    }

    /// Apply a transaction of session patch operations directly on the typed IR
    /// using per-op undo records, so a bad operation never leaves a
    /// partially-mutated application snapshot behind.
    pub fn apply_patch_ops(&mut self, ops: &[crate::session::PatchOp]) -> Result<(), UiIrError> {
        self.apply_patch_ops_incremental(ops).map(|_| ())
    }

    /// Apply a transaction of session patch operations incrementally in place,
    /// returning touched-table/plot/scene metadata and rolling back in reverse
    /// order on validation or structural errors.
    pub fn apply_patch_ops_incremental(
        &mut self,
        ops: &[crate::session::PatchOp],
    ) -> Result<IncrementalPatchReport, UiIrError> {
        self.apply_patch_ops_with_undo(ops)
            .map(|(report, _undo)| report)
    }

    /// Apply a transaction of session patch operations incrementally in place
    /// and return both the change report and a reverse-order [`PatchUndoLog`]
    /// so external validators (such as host resource checks) can roll back.
    pub fn apply_patch_ops_with_undo(
        &mut self,
        ops: &[crate::session::PatchOp],
    ) -> Result<(IncrementalPatchReport, PatchUndoLog), UiIrError> {
        apply_patch_ops_incremental_impl(self, ops)
    }

    /// Visit every [`UiNode`] across all sections in depth-first order.
    pub fn visit_nodes(&self, mut visitor: impl FnMut(&UiNode)) {
        let mut stack: Vec<&UiNode> = Vec::new();
        for section in self.sections.iter().rev() {
            stack.push(&section.content);
        }
        while let Some(node) = stack.pop() {
            visitor(node);
            let start = stack.len();
            node.push_children(&mut stack);
            stack[start..].reverse();
        }
    }

    /// Locate the first [`UiNode`] matching `id` in pre-order traversal.
    #[must_use]
    pub fn find_node(&self, id: &str) -> Option<&UiNode> {
        fn find_in_node<'a>(node: &'a UiNode, id: &str) -> Option<&'a UiNode> {
            if node.node_id() == Some(id) {
                return Some(node);
            }
            let mut children = Vec::new();
            node.push_children(&mut children);
            for child in children {
                if let Some(found) = find_in_node(child, id) {
                    return Some(found);
                }
            }
            None
        }
        for section in &self.sections {
            if let Some(found) = find_in_node(&section.content, id) {
                return Some(found);
            }
        }
        None
    }

    /// Collect all `Scene2D` surface IDs across the entire IR.
    pub fn collect_scene2d_ids(&self, ids: &mut std::collections::HashSet<String>) {
        self.visit_nodes(|node| {
            if let UiNode::Scene2D(widget) = node {
                ids.insert(widget.id.clone());
            }
        });
    }

    /// Collect sorted `Scene2D` surface IDs within a single section.
    #[must_use]
    pub fn scene2d_surface_ids_in_section(&self, section_id: &str) -> Vec<String> {
        let Some(section) = self.sections.iter().find(|section| section.id == section_id) else {
            return Vec::new();
        };
        let mut ids = std::collections::HashSet::new();
        let mut stack = vec![&section.content];
        while let Some(node) = stack.pop() {
            if let UiNode::Scene2D(widget) = node {
                ids.insert(widget.id.clone());
            }
            node.push_children(&mut stack);
        }
        let mut result = ids.into_iter().collect::<Vec<_>>();
        result.sort();
        result
    }

    /// Collect all `MeshPlot` node IDs and inner spec IDs across the IR.
    pub fn collect_mesh_plot_ids(&self, ids: &mut std::collections::HashSet<String>) {
        self.visit_nodes(|node| {
            if let UiNode::MeshPlot(plot) = node {
                ids.insert(plot.id.clone());
                if let Some(spec_id) = plot.spec.get("id").and_then(Value::as_str) {
                    ids.insert(spec_id.to_owned());
                }
            }
        });
    }

    /// Collect all non-empty `PxChartV2` node IDs across the IR.
    pub fn collect_px_chart_ids(&self, live_ids: &mut std::collections::HashSet<String>) {
        self.visit_nodes(|node| {
            if let UiNode::PxChartV2(chart) = node
                && !chart.id.trim().is_empty()
            {
                live_ids.insert(chart.id.clone());
            }
        });
    }

    /// Return the inner `spec.id` for a `MeshPlot` node identified by `node_id`.
    #[must_use]
    pub fn mesh_plot_spec_id_for_node(&self, node_id: &str) -> Option<String> {
        let Some(UiNode::MeshPlot(plot)) = self.find_node(node_id) else {
            return None;
        };
        plot.spec
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    /// Apply operations to the canonical JSON transaction tree. Hosts that
    /// also need to inspect mesh-resource references can reuse this value for
    /// validation and commit, avoiding repeated typed-IR serialization.
    pub fn apply_patch_ops_to_value(
        tree: &mut Value,
        ops: &[crate::session::PatchOp],
    ) -> Result<(), UiIrError> {
        for op in ops {
            apply_patch_op(tree, op)?;
        }
        Ok(())
    }

    /// Deserialize and validate a successfully patched transaction tree.
    pub fn from_patched_value(tree: &Value) -> Result<Self, UiIrError> {
        let next = Self::deserialize(tree).map_err(|error| UiIrError::InvalidPatch {
            message: error.to_string(),
        })?;
        next.validate()?;
        Ok(next)
    }
}

fn node_id(value: &Value) -> Option<&str> {
    value.get("id")?.as_str()
}

fn find_node_mut<'a>(value: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    if node_id(value) == Some(id) {
        return Some(value);
    }
    match value {
        Value::Object(object) => {
            for child in object.values_mut() {
                if let Some(found) = find_node_mut(child, id) {
                    return Some(found);
                }
            }
        }
        Value::Array(values) => {
            for child in values {
                if let Some(found) = find_node_mut(child, id) {
                    return Some(found);
                }
            }
        }
        _ => {}
    }
    None
}

fn for_each_section_content_mut(value: &mut Value, mut f: impl FnMut(&mut Value) -> bool) -> bool {
    let Some(sections) = value.get_mut("sections").and_then(Value::as_array_mut) else {
        return false;
    };
    for section in sections {
        if let Some(content) = section.get_mut("content")
            && f(content)
        {
            return true;
        }
    }
    false
}

fn with_node_mut(
    value: &mut Value,
    id: &str,
    f: impl FnOnce(&mut Value) -> Result<(), UiIrError>,
) -> Result<(), UiIrError> {
    let mut callback = Some(f);
    let mut outcome = None;
    for_each_section_content_mut(value, |content| {
        if let Some(node) = find_node_mut(content, id)
            && let Some(first) = callback.take()
        {
            outcome = Some(first(node));
            return true;
        }
        false
    });
    // B5: the walk stops at the first node with this id, so `outcome` is
    // Some exactly when the node was found — a "matched more than once"
    // state cannot exist here, and duplicate ids are already rejected
    // upstream by ensure_unique_ids on every validate(). The old dead
    // error branch is replaced by the single not-found path (outcome is
    // None exactly when the id was absent).
    match outcome {
        Some(result) => result,
        None => Err(UiIrError::UnknownNodeId { id: id.into() }),
    }
}

fn apply_patch_op(tree: &mut Value, op: &crate::session::PatchOp) -> Result<(), UiIrError> {
    use crate::session::PatchOp;
    match op {
        PatchOp::Set {
            id,
            property,
            value,
        } => with_node_mut(tree, id, |node| {
            let object = node
                .as_object_mut()
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "node is not an object".into(),
                })?;
            if !object.contains_key(property) {
                return Err(UiIrError::InvalidPatch {
                    message: format!("unknown property {property:?} for node {id:?}"),
                });
            }
            object.insert(property.clone(), value.clone());
            Ok(())
        }),
        PatchOp::Replace { id, node } => with_node_mut(tree, id, |target| {
            if node.get("kind").is_none() {
                return Err(UiIrError::InvalidPatch {
                    message: "replacement node needs a kind".into(),
                });
            }
            *target = node.clone();
            Ok(())
        }),
        PatchOp::Insert {
            parent_id,
            index,
            node,
        } => with_node_mut(tree, parent_id, |parent| {
            if node.get("kind").is_none() {
                return Err(UiIrError::InvalidPatch {
                    message: "inserted node needs a kind".into(),
                });
            }
            let children = parent
                .get_mut("children")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: format!("node {parent_id:?} cannot contain children"),
                })?;
            if *index > children.len() {
                return Err(UiIrError::InvalidPatch {
                    message: "insert index is out of bounds".into(),
                });
            }
            children.insert(*index, node.clone());
            Ok(())
        }),
        PatchOp::Remove { id } => {
            let mut removed = false;
            for_each_section_content_mut(tree, |content| {
                removed = remove_child(content, id);
                removed
            });
            if removed {
                Ok(())
            } else {
                Err(UiIrError::UnknownNodeId { id: id.clone() })
            }
        }
        PatchOp::Reorder {
            parent_id,
            child_ids,
        } => with_node_mut(tree, parent_id, |parent| {
            let children = parent
                .get_mut("children")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: format!("node {parent_id:?} cannot contain children"),
                })?;
            if children.len() != child_ids.len() {
                return Err(UiIrError::InvalidPatch {
                    message: "reorder must name every child exactly once".into(),
                });
            }
            let mut ordered = Vec::with_capacity(children.len());
            for id in child_ids {
                let index = children
                    .iter()
                    .position(|child| node_id(child) == Some(id.as_str()))
                    .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                ordered.push(children[index].clone());
            }
            *children = ordered;
            Ok(())
        }),
        PatchOp::Scene2DReplace { id, scene } => with_node_mut(tree, id, |node| {
            if node.get("kind").and_then(Value::as_str) != Some("scene2d") {
                return Err(UiIrError::InvalidPatch {
                    message: format!("node {id:?} is not a scene2d surface"),
                });
            }
            let current_value = node.get("scene").ok_or_else(|| UiIrError::InvalidPatch {
                message: format!("scene2d node {id:?} has no scene"),
            })?;
            let current = Scene2DScene::deserialize(current_value).map_err(|error| {
                UiIrError::InvalidPatch {
                    message: error.to_string(),
                }
            })?;
            current
                .validate()
                .and_then(|()| scene.validate())
                .map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?;
            if scene.revision <= current.revision {
                return Err(UiIrError::InvalidPatch {
                    message: crate::scene2d::Scene2DError::StaleRevision {
                        received: scene.revision,
                        current: current.revision,
                    }
                    .to_string(),
                });
            }
            let object = node
                .as_object_mut()
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "scene2d node is not an object".into(),
                })?;
            object.insert(
                "scene".into(),
                serde_json::to_value(scene).map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?,
            );
            Ok(())
        }),
        PatchOp::Scene2DPatch { id, patch } => with_node_mut(tree, id, |node| {
            if node.get("kind").and_then(Value::as_str) != Some("scene2d") {
                return Err(UiIrError::InvalidPatch {
                    message: format!("node {id:?} is not a scene2d surface"),
                });
            }
            let current_value = node.get("scene").ok_or_else(|| UiIrError::InvalidPatch {
                message: format!("scene2d node {id:?} has no scene"),
            })?;
            let current = Scene2DScene::deserialize(current_value).map_err(|error| {
                UiIrError::InvalidPatch {
                    message: error.to_string(),
                }
            })?;
            let mut cache = Scene2DCache::default();
            cache
                .replace(current)
                .map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?;
            cache
                .apply_patch(patch)
                .map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?;
            let next = cache.scene().ok_or_else(|| UiIrError::InvalidPatch {
                message: "scene2d cache lost its committed snapshot".into(),
            })?;
            let object = node
                .as_object_mut()
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "scene2d node is not an object".into(),
                })?;
            object.insert(
                "scene".into(),
                serde_json::to_value(next).map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?,
            );
            Ok(())
        }),
        PatchOp::ReplaceMeshGeometry {
            plot_id, geometry, ..
        } => with_node_mut(tree, plot_id, |node| {
            if node.get("kind").and_then(Value::as_str) != Some("mesh_plot") {
                return Err(UiIrError::InvalidPatch {
                    message: format!("node {plot_id:?} is not a mesh_plot"),
                });
            }
            node.get_mut("spec")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "mesh_plot spec is not an object".into(),
                })?
                .insert("geometry".into(), geometry.clone());
            Ok(())
        }),
        PatchOp::ReplaceMeshField { plot_id, field, .. } => with_node_mut(tree, plot_id, |node| {
            if node.get("kind").and_then(Value::as_str) != Some("mesh_plot") {
                return Err(UiIrError::InvalidPatch {
                    message: format!("node {plot_id:?} is not a mesh_plot"),
                });
            }
            node.get_mut("spec")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "mesh_plot spec is not an object".into(),
                })?
                .insert("field".into(), field.clone());
            Ok(())
        }),
        PatchOp::SetMeshPlotProp {
            plot_id,
            property,
            value,
            ..
        } => with_node_mut(tree, plot_id, |node| {
            if node.get("kind").and_then(Value::as_str) != Some("mesh_plot") {
                return Err(UiIrError::InvalidPatch {
                    message: format!("node {plot_id:?} is not a mesh_plot"),
                });
            }
            let spec = node
                .get_mut("spec")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "mesh_plot spec is not an object".into(),
                })?;
            if !matches!(
                property.as_str(),
                "view"
                    | "mode"
                    | "color_scale"
                    | "color_range"
                    | "wireframe"
                    | "title"
                    | "width"
                    | "height"
                    | "selection"
                    | "camera"
                    | "viewport"
                    | "contour_levels"
                    | "equal_aspect"
                    | "axes"
                    | "missing_value_policy"
                    | "revolve"
                    | "interactions"
            ) {
                return Err(UiIrError::InvalidPatch {
                    message: format!("unknown mesh_plot property {property:?}"),
                });
            }
            spec.insert(property.clone(), value.clone());
            Ok(())
        }),
        PatchOp::SetMeshPlotSelection {
            plot_id, selection, ..
        } => with_node_mut(tree, plot_id, |node| {
            mesh_plot_spec_object(node, plot_id)?.insert("selection".into(), selection.clone());
            Ok(())
        }),
        PatchOp::ClearMeshPlotSelection { plot_id, .. } => with_node_mut(tree, plot_id, |node| {
            mesh_plot_spec_object(node, plot_id)?.remove("selection");
            Ok(())
        }),
        PatchOp::SetMeshPlotCamera {
            plot_id, camera, ..
        } => with_node_mut(tree, plot_id, |node| {
            mesh_plot_spec_object(node, plot_id)?.insert("camera".into(), camera.clone());
            Ok(())
        }),
        PatchOp::ResetMeshPlotCamera { plot_id, .. } => with_node_mut(tree, plot_id, |node| {
            mesh_plot_spec_object(node, plot_id)?.remove("camera");
            Ok(())
        }),
        PatchOp::SetMeshPlotViewport {
            plot_id, viewport, ..
        } => with_node_mut(tree, plot_id, |node| {
            mesh_plot_spec_object(node, plot_id)?.insert("viewport".into(), viewport.clone());
            Ok(())
        }),
        PatchOp::ResetMeshPlotViewport { plot_id, .. } => with_node_mut(tree, plot_id, |node| {
            mesh_plot_spec_object(node, plot_id)?.remove("viewport");
            Ok(())
        }),
    }
}

fn mesh_plot_spec_object<'a>(
    node: &'a mut Value,
    plot_id: &str,
) -> Result<&'a mut serde_json::Map<String, Value>, UiIrError> {
    if node.get("kind").and_then(Value::as_str) != Some("mesh_plot") {
        return Err(UiIrError::InvalidPatch {
            message: format!("node {plot_id:?} is not a mesh_plot"),
        });
    }
    node.get_mut("spec")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| UiIrError::InvalidPatch {
            message: "mesh_plot spec is not an object".into(),
        })
}

fn remove_child(value: &mut Value, id: &str) -> bool {
    let Some(children) = value.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    if let Some(index) = children.iter().position(|child| node_id(child) == Some(id)) {
        children.remove(index);
        return true;
    }
    children.iter_mut().any(|child| remove_child(child, id))
}

/// Summary of mutations performed by [`PythonAppIr::apply_patch_ops_incremental`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IncrementalPatchReport {
    /// IDs of named `Table` nodes affected (mutated, replaced, removed, or renamed).
    pub touched_table_ids: Vec<String>,
    /// Pointer addresses (`*const TableNode as usize`) of anonymous `Table` nodes
    /// removed, replaced, or living directly inside a mutated `Vec<UiNode>`.
    pub touched_table_ptrs: Vec<usize>,
    /// Component IDs removed or replaced during the transaction.
    pub removed_ids: Vec<String>,
    /// Whether any structural or ID mutation occurred.
    pub structural_mutation: bool,
    /// `MeshPlot` node IDs modified, inserted, or replaced.
    pub touched_mesh_plots: Vec<String>,
    /// Whether any `MeshPlot` node was added, removed, replaced, or had its ID/spec changed.
    pub mesh_plots_changed: bool,
    /// Whether any `Scene2D` node was added, removed, replaced, or had its ID changed.
    pub scene2d_ids_changed: bool,
    /// Whether an `Insert`, `Replace`, or child-bearing `Set` occurred.
    pub has_structural_insert: bool,
}

#[derive(Debug, Clone)]
enum ChildSlot {
    Children(usize),
    DialogContent(usize),
    DialogFooter(usize),
    PopoverContent(usize),
    AccordionItemChild { item_idx: usize, child_idx: usize },
    TooltipChild,
    EmptyStateAction,
    AppShellHeader,
    AppShellSidebar,
    AppShellContent,
    AppShellFooter,
    PopoverTrigger,
    FieldChild,
}

#[derive(Debug, Clone)]
struct NodePath {
    section_idx: usize,
    steps: Vec<ChildSlot>,
}

enum PatchUndo {
    RestoreNode {
        path: NodePath,
        prev_node: UiNode,
    },
    RestoreShallowNode {
        path: NodePath,
        prev_shallow: UiNode,
    },
    RemoveInserted {
        parent_path: NodePath,
        index: usize,
    },
    RestoreRemoved {
        parent_path: NodePath,
        index: usize,
        node: UiNode,
    },
    RestoreOrder {
        parent_path: NodePath,
        prev_indices: Vec<usize>,
    },
    RestoreScene2D {
        path: NodePath,
        prev_scene: Scene2DScene,
    },
    RestoreMeshPlotSpec {
        path: NodePath,
        prev_spec: Value,
    },
}

/// Reverse-order undo log produced by [`PythonAppIr::apply_patch_ops_with_undo`].
#[derive(Default)]
pub struct PatchUndoLog {
    entries: Vec<PatchUndo>,
}

impl PatchUndoLog {
    /// Revert every recorded mutation on `app` in reverse application order.
    pub fn rollback(self, app: &mut PythonAppIr) {
        for entry in self.entries.into_iter().rev() {
            match entry {
                PatchUndo::RestoreNode { path, prev_node } => {
                    if let Some(slot) = node_mut_at(app, &path) {
                        *slot = prev_node;
                    }
                }
                PatchUndo::RestoreShallowNode { path, prev_shallow } => {
                    if let Some(slot) = node_mut_at(app, &path) {
                        let children = take_children_shallow(slot);
                        *slot = prev_shallow;
                        restore_children_shallow(slot, children);
                    }
                }
                PatchUndo::RemoveInserted { parent_path, index } => {
                    if let Some(parent) = node_mut_at(app, &parent_path)
                        && let Some(children) = children_vec_mut(parent)
                        && index < children.len()
                    {
                        children.remove(index);
                    }
                }
                PatchUndo::RestoreRemoved {
                    parent_path,
                    index,
                    node,
                } => {
                    if let Some(parent) = node_mut_at(app, &parent_path)
                        && let Some(children) = children_vec_mut(parent)
                        && index <= children.len()
                    {
                        children.insert(index, node);
                    }
                }
                PatchUndo::RestoreOrder {
                    parent_path,
                    prev_indices,
                } => {
                    if let Some(parent) = node_mut_at(app, &parent_path)
                        && let Some(children) = children_vec_mut(parent)
                        && children.len() == prev_indices.len()
                    {
                        let mut ordered: Vec<Option<UiNode>> =
                            children.drain(..).map(Some).collect();
                        for &src_idx in &prev_indices {
                            if let Some(item) = ordered.get_mut(src_idx).and_then(Option::take) {
                                children.push(item);
                            }
                        }
                    }
                }
                PatchUndo::RestoreScene2D { path, prev_scene } => {
                    if let Some(UiNode::Scene2D(widget)) = node_mut_at(app, &path) {
                        widget.scene = prev_scene;
                    }
                }
                PatchUndo::RestoreMeshPlotSpec { path, prev_spec } => {
                    if let Some(UiNode::MeshPlot(plot)) = node_mut_at(app, &path) {
                        plot.spec = prev_spec;
                    }
                }
            }
        }
    }
}

enum SavedChildSlots {
    None,
    Children(Vec<UiNode>),
    Tooltip(Box<UiNode>),
    EmptyState(Option<Box<UiNode>>),
    Dialog(Vec<UiNode>, Vec<UiNode>),
    AppShell(
        Option<Box<UiNode>>,
        Option<Box<UiNode>>,
        Option<Box<UiNode>>,
        Option<Box<UiNode>>,
    ),
    Popover(Box<UiNode>, Vec<UiNode>),
    Accordion(Vec<Vec<UiNode>>),
    Field(Option<Box<UiNode>>),
}

fn take_children_shallow(node: &mut UiNode) -> SavedChildSlots {
    match node {
        UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n) => {
            SavedChildSlots::Children(std::mem::take(&mut n.children))
        }
        UiNode::Card(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::Form(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::Grid(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::Center(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::AspectRatio(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::Resizable(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::VisuallyHidden(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::Layer(n) => SavedChildSlots::Children(std::mem::take(&mut n.children)),
        UiNode::Tooltip(n) => SavedChildSlots::Tooltip(std::mem::replace(
            &mut n.child,
            Box::new(UiNode::Divider(SimpleNode::default())),
        )),
        UiNode::EmptyState(n) => SavedChildSlots::EmptyState(n.action.take()),
        UiNode::Dialog(n) => SavedChildSlots::Dialog(
            std::mem::take(&mut n.content),
            std::mem::take(&mut n.footer),
        ),
        UiNode::AppShell(n) => SavedChildSlots::AppShell(
            n.header.take(),
            n.sidebar.take(),
            n.content.take(),
            n.footer.take(),
        ),
        UiNode::Popover(n) => SavedChildSlots::Popover(
            std::mem::replace(
                &mut n.trigger,
                Box::new(UiNode::Divider(SimpleNode::default())),
            ),
            std::mem::take(&mut n.content),
        ),
        UiNode::Accordion(n) => SavedChildSlots::Accordion(
            n.items
                .iter_mut()
                .map(|item| std::mem::take(&mut item.children))
                .collect(),
        ),
        UiNode::Field(n) => SavedChildSlots::Field(n.child.take()),
        _ => SavedChildSlots::None,
    }
}

fn restore_children_shallow(node: &mut UiNode, saved: SavedChildSlots) {
    match (node, saved) {
        (UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n), SavedChildSlots::Children(c)) => {
            n.children = c;
        }
        (UiNode::Card(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::Form(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::Grid(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::Center(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::AspectRatio(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::Resizable(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::VisuallyHidden(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::Layer(n), SavedChildSlots::Children(c)) => n.children = c,
        (UiNode::Tooltip(n), SavedChildSlots::Tooltip(child)) => n.child = child,
        (UiNode::EmptyState(n), SavedChildSlots::EmptyState(action)) => n.action = action,
        (UiNode::Dialog(n), SavedChildSlots::Dialog(content, footer)) => {
            n.content = content;
            n.footer = footer;
        }
        (UiNode::AppShell(n), SavedChildSlots::AppShell(header, sidebar, content, footer)) => {
            n.header = header;
            n.sidebar = sidebar;
            n.content = content;
            n.footer = footer;
        }
        (UiNode::Popover(n), SavedChildSlots::Popover(trigger, content)) => {
            n.trigger = trigger;
            n.content = content;
        }
        (UiNode::Accordion(n), SavedChildSlots::Accordion(items_children)) => {
            for (item, children) in n.items.iter_mut().zip(items_children) {
                item.children = children;
            }
        }
        (UiNode::Field(n), SavedChildSlots::Field(child)) => n.child = child,
        (_, SavedChildSlots::None) => {}
        _ => {}
    }
}

fn children_vec(node: &UiNode) -> Option<&Vec<UiNode>> {
    match node {
        UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n) => Some(&n.children),
        UiNode::Card(n) => Some(&n.children),
        UiNode::Form(n) => Some(&n.children),
        UiNode::Grid(n) => Some(&n.children),
        UiNode::Center(n) => Some(&n.children),
        UiNode::AspectRatio(n) => Some(&n.children),
        UiNode::Resizable(n) => Some(&n.children),
        UiNode::VisuallyHidden(n) => Some(&n.children),
        UiNode::Layer(n) => Some(&n.children),
        _ => None,
    }
}

fn children_vec_mut(node: &mut UiNode) -> Option<&mut Vec<UiNode>> {
    match node {
        UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n) => Some(&mut n.children),
        UiNode::Card(n) => Some(&mut n.children),
        UiNode::Form(n) => Some(&mut n.children),
        UiNode::Grid(n) => Some(&mut n.children),
        UiNode::Center(n) => Some(&mut n.children),
        UiNode::AspectRatio(n) => Some(&mut n.children),
        UiNode::Resizable(n) => Some(&mut n.children),
        UiNode::VisuallyHidden(n) => Some(&mut n.children),
        UiNode::Layer(n) => Some(&mut n.children),
        _ => None,
    }
}

fn is_child_bearing_property(node: &UiNode, property: &str) -> bool {
    match node {
        UiNode::Vstack(_)
        | UiNode::Hstack(_)
        | UiNode::Wrap(_)
        | UiNode::Card(_)
        | UiNode::Form(_)
        | UiNode::Grid(_)
        | UiNode::Center(_)
        | UiNode::AspectRatio(_)
        | UiNode::Resizable(_)
        | UiNode::VisuallyHidden(_)
        | UiNode::Layer(_) => property == "children",
        UiNode::Tooltip(_) => property == "child",
        UiNode::EmptyState(_) => property == "action",
        UiNode::Dialog(_) => matches!(property, "content" | "footer"),
        UiNode::AppShell(_) => matches!(property, "header" | "sidebar" | "content" | "footer"),
        UiNode::Popover(_) => matches!(property, "trigger" | "content"),
        UiNode::Accordion(_) => property == "items",
        UiNode::Field(_) => property == "child",
        _ => false,
    }
}

fn child_at_slot_mut<'a>(node: &'a mut UiNode, slot: &ChildSlot) -> Option<&'a mut UiNode> {
    match (node, slot) {
        (
            UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n),
            ChildSlot::Children(index),
        ) => n.children.get_mut(*index),
        (UiNode::Card(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::Form(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::Grid(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::Center(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::AspectRatio(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::Resizable(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::VisuallyHidden(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::Layer(n), ChildSlot::Children(index)) => n.children.get_mut(*index),
        (UiNode::Dialog(n), ChildSlot::DialogContent(index)) => n.content.get_mut(*index),
        (UiNode::Dialog(n), ChildSlot::DialogFooter(index)) => n.footer.get_mut(*index),
        (UiNode::Popover(n), ChildSlot::PopoverContent(index)) => n.content.get_mut(*index),
        (UiNode::Popover(n), ChildSlot::PopoverTrigger) => Some(&mut n.trigger),
        (
            UiNode::Accordion(n),
            ChildSlot::AccordionItemChild {
                item_idx,
                child_idx,
            },
        ) => n
            .items
            .get_mut(*item_idx)
            .and_then(|item| item.children.get_mut(*child_idx)),
        (UiNode::Tooltip(n), ChildSlot::TooltipChild) => Some(&mut n.child),
        (UiNode::EmptyState(n), ChildSlot::EmptyStateAction) => n.action.as_deref_mut(),
        (UiNode::AppShell(n), ChildSlot::AppShellHeader) => n.header.as_deref_mut(),
        (UiNode::AppShell(n), ChildSlot::AppShellSidebar) => n.sidebar.as_deref_mut(),
        (UiNode::AppShell(n), ChildSlot::AppShellContent) => n.content.as_deref_mut(),
        (UiNode::AppShell(n), ChildSlot::AppShellFooter) => n.footer.as_deref_mut(),
        (UiNode::Field(n), ChildSlot::FieldChild) => n.child.as_deref_mut(),
        _ => None,
    }
}

fn node_mut_at<'a>(app: &'a mut PythonAppIr, path: &NodePath) -> Option<&'a mut UiNode> {
    let mut current = &mut app.sections.get_mut(path.section_idx)?.content;
    for step in &path.steps {
        current = child_at_slot_mut(current, step)?;
    }
    Some(current)
}

fn find_node_path(app: &PythonAppIr, id: &str) -> Option<(NodePath, usize)> {
    fn search_node(
        node: &UiNode,
        id: &str,
        steps: &mut Vec<ChildSlot>,
        depth: usize,
    ) -> Option<usize> {
        if node.node_id() == Some(id) {
            return Some(depth);
        }
        match node {
            UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Card(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Form(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Grid(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Center(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::AspectRatio(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Resizable(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::VisuallyHidden(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Layer(n) => {
                for (index, child) in n.children.iter().enumerate() {
                    steps.push(ChildSlot::Children(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Tooltip(n) => {
                steps.push(ChildSlot::TooltipChild);
                if let Some(found_depth) = search_node(&n.child, id, steps, depth + 1) {
                    return Some(found_depth);
                }
                steps.pop();
            }
            UiNode::EmptyState(n) => {
                if let Some(action) = &n.action {
                    steps.push(ChildSlot::EmptyStateAction);
                    if let Some(found_depth) = search_node(action, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Dialog(n) => {
                for (index, child) in n.content.iter().enumerate() {
                    steps.push(ChildSlot::DialogContent(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
                for (index, child) in n.footer.iter().enumerate() {
                    steps.push(ChildSlot::DialogFooter(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::AppShell(n) => {
                for (slot, child) in [
                    (ChildSlot::AppShellHeader, &n.header),
                    (ChildSlot::AppShellSidebar, &n.sidebar),
                    (ChildSlot::AppShellContent, &n.content),
                    (ChildSlot::AppShellFooter, &n.footer),
                ] {
                    if let Some(child) = child {
                        steps.push(slot);
                        if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                            return Some(found_depth);
                        }
                        steps.pop();
                    }
                }
            }
            UiNode::Popover(n) => {
                steps.push(ChildSlot::PopoverTrigger);
                if let Some(found_depth) = search_node(&n.trigger, id, steps, depth + 1) {
                    return Some(found_depth);
                }
                steps.pop();
                for (index, child) in n.content.iter().enumerate() {
                    steps.push(ChildSlot::PopoverContent(index));
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            UiNode::Accordion(n) => {
                for (item_idx, item) in n.items.iter().enumerate() {
                    for (child_idx, child) in item.children.iter().enumerate() {
                        steps.push(ChildSlot::AccordionItemChild {
                            item_idx,
                            child_idx,
                        });
                        if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                            return Some(found_depth);
                        }
                        steps.pop();
                    }
                }
            }
            UiNode::Field(n) => {
                if let Some(child) = &n.child {
                    steps.push(ChildSlot::FieldChild);
                    if let Some(found_depth) = search_node(child, id, steps, depth + 1) {
                        return Some(found_depth);
                    }
                    steps.pop();
                }
            }
            _ => {}
        }
        None
    }

    for (section_idx, section) in app.sections.iter().enumerate() {
        let mut steps = Vec::new();
        if let Some(depth) = search_node(&section.content, id, &mut steps, 1) {
            return Some((NodePath { section_idx, steps }, depth));
        }
    }
    None
}

fn find_remove_target_path(app: &PythonAppIr, id: &str) -> Option<(NodePath, usize)> {
    let (mut path, _depth) = find_node_path(app, id)?;
    let Some(ChildSlot::Children(index)) = path.steps.pop() else {
        return None;
    };
    Some((path, index))
}

#[derive(Default)]
struct TxIndex {
    initialized: bool,
    live_ids: std::collections::HashSet<String>,
    node_count: usize,
}

impl TxIndex {
    fn ensure(&mut self, app: &PythonAppIr) {
        if self.initialized {
            return;
        }
        self.live_ids.clear();
        self.node_count = 0;
        app.visit_nodes(|node| {
            self.node_count += 1;
            if let Some(id) = node.node_id() {
                self.live_ids.insert(id.to_owned());
            }
        });
        self.initialized = true;
    }
}

#[derive(Default)]
struct SubtreeStats {
    count: usize,
    ids: Vec<String>,
    table_ids: Vec<String>,
    table_ptrs: Vec<usize>,
    mesh_plot_ids: Vec<String>,
    has_scene2d: bool,
}

impl SubtreeStats {
    fn collect_node(&mut self, root: &UiNode) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            self.count += 1;
            if let Some(id) = node.node_id() {
                self.ids.push(id.to_owned());
            }
            if let UiNode::Table(table) = node {
                if let Some(id) = table.id.as_deref().filter(|s| !s.is_empty()) {
                    self.table_ids.push(id.to_owned());
                } else {
                    self.table_ptrs.push(std::ptr::from_ref(table) as usize);
                }
            }
            if let UiNode::MeshPlot(plot) = node {
                self.mesh_plot_ids.push(plot.id.clone());
            }
            if matches!(node, UiNode::Scene2D(_)) {
                self.has_scene2d = true;
            }
            node.push_children(&mut stack);
        }
    }

    fn collect_slot(&mut self, node: &UiNode, property: &str) {
        match (node, property) {
            (
                UiNode::Vstack(n)
                | UiNode::Hstack(n)
                | UiNode::Wrap(n),
                "children",
            ) => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::Card(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::Form(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::Grid(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::Center(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::AspectRatio(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::Resizable(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::VisuallyHidden(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::Layer(n), "children") => {
                for child in &n.children {
                    self.collect_node(child);
                }
            }
            (UiNode::Tooltip(n), "child") => self.collect_node(&n.child),
            (UiNode::EmptyState(n), "action") => {
                if let Some(action) = &n.action {
                    self.collect_node(action);
                }
            }
            (UiNode::Dialog(n), "content") => {
                for child in &n.content {
                    self.collect_node(child);
                }
            }
            (UiNode::Dialog(n), "footer") => {
                for child in &n.footer {
                    self.collect_node(child);
                }
            }
            (UiNode::AppShell(n), "header") => {
                if let Some(header) = &n.header {
                    self.collect_node(header);
                }
            }
            (UiNode::AppShell(n), "sidebar") => {
                if let Some(sidebar) = &n.sidebar {
                    self.collect_node(sidebar);
                }
            }
            (UiNode::AppShell(n), "content") => {
                if let Some(content) = &n.content {
                    self.collect_node(content);
                }
            }
            (UiNode::AppShell(n), "footer") => {
                if let Some(footer) = &n.footer {
                    self.collect_node(footer);
                }
            }
            (UiNode::Popover(n), "trigger") => self.collect_node(&n.trigger),
            (UiNode::Popover(n), "content") => {
                for child in &n.content {
                    self.collect_node(child);
                }
            }
            (UiNode::Accordion(n), "items") => {
                for item in &n.items {
                    for child in &item.children {
                        self.collect_node(child);
                    }
                }
            }
            (UiNode::Field(n), "child") => {
                if let Some(child) = &n.child {
                    self.collect_node(child);
                }
            }
            _ => {}
        }
    }
}

fn collect_direct_anon_table_ptrs(nodes: &[UiNode], out: &mut Vec<usize>) {
    for node in nodes {
        if let UiNode::Table(table) = node
            && table.id.as_deref().is_none_or(str::is_empty)
        {
            out.push(std::ptr::from_ref(table) as usize);
        }
    }
}

fn collect_slot_direct_anon_ptrs(node: &UiNode, property: &str, out: &mut Vec<usize>) {
    match (node, property) {
        (UiNode::Dialog(n), "content") => collect_direct_anon_table_ptrs(&n.content, out),
        (UiNode::Dialog(n), "footer") => collect_direct_anon_table_ptrs(&n.footer, out),
        (UiNode::Popover(n), "content") => collect_direct_anon_table_ptrs(&n.content, out),
        (UiNode::Accordion(n), "items") => {
            for item in &n.items {
                collect_direct_anon_table_ptrs(&item.children, out);
            }
        }
        (_, "children") => {
            if let Some(children) = children_vec(node) {
                collect_direct_anon_table_ptrs(children, out);
            }
        }
        _ => {}
    }
}

fn validate_slot_children_at_depth(
    node: &UiNode,
    property: &str,
    parent_depth: usize,
    base_count: usize,
) -> Result<(), UiIrError> {
    let _scope = SubtreeValidateScope::enter(parent_depth, base_count);
    match (node, property) {
        (
            UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n),
            "children",
        ) => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::Card(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::Form(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::Grid(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::Center(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::AspectRatio(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::Resizable(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::VisuallyHidden(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::Layer(n), "children") => {
            for child in &n.children {
                child.validate()?;
            }
        }
        (UiNode::Tooltip(n), "child") => n.child.validate()?,
        (UiNode::EmptyState(n), "action") => {
            if let Some(action) = &n.action {
                action.validate()?;
            }
        }
        (UiNode::Dialog(n), "content") => {
            for child in &n.content {
                child.validate()?;
            }
        }
        (UiNode::Dialog(n), "footer") => {
            for child in &n.footer {
                child.validate()?;
            }
        }
        (UiNode::AppShell(n), "header") => {
            if let Some(header) = &n.header {
                header.validate()?;
            }
        }
        (UiNode::AppShell(n), "sidebar") => {
            if let Some(sidebar) = &n.sidebar {
                sidebar.validate()?;
            }
        }
        (UiNode::AppShell(n), "content") => {
            if let Some(content) = &n.content {
                content.validate()?;
            }
        }
        (UiNode::AppShell(n), "footer") => {
            if let Some(footer) = &n.footer {
                footer.validate()?;
            }
        }
        (UiNode::Popover(n), "trigger") => n.trigger.validate()?,
        (UiNode::Popover(n), "content") => {
            for child in &n.content {
                child.validate()?;
            }
        }
        (UiNode::Accordion(n), "items") => {
            for item in &n.items {
                for child in &item.children {
                    child.validate()?;
                }
            }
        }
        (UiNode::Field(n), "child") => {
            if let Some(child) = &n.child {
                child.validate()?;
            }
        }
        _ => {}
    }
    Ok(())
}

impl UiNode {
    fn validate_shallow(&self, depth: usize) -> Result<(), UiIrError> {
        if depth > MAX_UI_NODE_DEPTH {
            return Err(UiIrError::InvalidPatch {
                message: format!(
                    "UI tree exceeds maximum of {MAX_UI_NODE_DEPTH} nesting levels / {MAX_UI_NODES} nodes"
                ),
            });
        }
        match self {
            Self::Vstack(node) | Self::Hstack(node) | Self::Wrap(node) => node.validate_self(),
            Self::Card(_)
            | Self::Center(_)
            | Self::VisuallyHidden(_)
            | Self::Layer(_) => Ok(()),
            Self::Grid(node) => node.validate_self(),
            Self::AspectRatio(node) => node.validate_self(),
            Self::Resizable(node) => node.validate_self(),
            Self::Form(node) => node.validate_self(),
            Self::Tooltip(node) => node.validate_self(),
            Self::EmptyState(node) => node.validate_self(),
            Self::Dialog(node) => node.validate_self(),
            Self::AppShell(node) => node.validate_self(),
            Self::Popover(node) => node.validate_self(),
            Self::Accordion(node) => node.validate_self(),
            Self::Field(_) => Ok(()),
            _ => self.validate_inner(),
        }
    }
}

fn validate_ancestor_forms(app: &PythonAppIr, path: &NodePath) -> Result<(), UiIrError> {
    let Some(section) = app.sections.get(path.section_idx) else {
        return Ok(());
    };
    let mut current = &section.content;
    if let UiNode::Form(form) = current {
        form.validate_self()?;
    }
    for step in &path.steps {
        current = match (current, step) {
            (
                UiNode::Vstack(n) | UiNode::Hstack(n) | UiNode::Wrap(n),
                ChildSlot::Children(i),
            ) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Card(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Form(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Grid(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Center(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::AspectRatio(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Resizable(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::VisuallyHidden(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Layer(n), ChildSlot::Children(i)) => match n.children.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Dialog(n), ChildSlot::DialogContent(i)) => match n.content.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Dialog(n), ChildSlot::DialogFooter(i)) => match n.footer.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Popover(n), ChildSlot::PopoverContent(i)) => match n.content.get(*i) {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Popover(n), ChildSlot::PopoverTrigger) => &n.trigger,
            (
                UiNode::Accordion(n),
                ChildSlot::AccordionItemChild {
                    item_idx,
                    child_idx,
                },
            ) => match n
                .items
                .get(*item_idx)
                .and_then(|item| item.children.get(*child_idx))
            {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Tooltip(n), ChildSlot::TooltipChild) => &n.child,
            (UiNode::EmptyState(n), ChildSlot::EmptyStateAction) => match n.action.as_deref() {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::AppShell(n), ChildSlot::AppShellHeader) => match n.header.as_deref() {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::AppShell(n), ChildSlot::AppShellSidebar) => match n.sidebar.as_deref() {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::AppShell(n), ChildSlot::AppShellContent) => match n.content.as_deref() {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::AppShell(n), ChildSlot::AppShellFooter) => match n.footer.as_deref() {
                Some(child) => child,
                None => return Ok(()),
            },
            (UiNode::Field(n), ChildSlot::FieldChild) => match n.child.as_deref() {
                Some(child) => child,
                None => return Ok(()),
            },
            _ => return Ok(()),
        };
        if let UiNode::Form(form) = current {
            form.validate_self()?;
        }
    }
    Ok(())
}

fn check_new_ids_unique(
    live_ids: &std::collections::HashSet<String>,
    removed_ids: &[String],
    added_ids: &[String],
) -> Result<(), UiIrError> {
    let mut seen_added = std::collections::HashSet::with_capacity(added_ids.len());
    for id in added_ids {
        if !seen_added.insert(id.as_str()) {
            return Err(UiIrError::InvalidPatch {
                message: format!("duplicate id '{id}' in UI tree"),
            });
        }
        if live_ids.contains(id.as_str()) && !removed_ids.iter().any(|removed| removed == id) {
            return Err(UiIrError::InvalidPatch {
                message: format!("duplicate id '{id}' in UI tree"),
            });
        }
    }
    Ok(())
}

fn apply_single_incremental_op(
    app: &mut PythonAppIr,
    op: &crate::session::PatchOp,
    tx: &mut TxIndex,
    undo: &mut PatchUndoLog,
    report: &mut IncrementalPatchReport,
) -> Result<(), UiIrError> {
    use crate::session::PatchOp;
    match op {
        PatchOp::Set {
            id,
            property,
            value,
        } => {
            let Some((path, depth)) = find_node_path(app, id) else {
                return Err(UiIrError::UnknownNodeId { id: id.clone() });
            };
            let target_is_child_bearing_or_kind = {
                let target = node_mut_at(app, &path)
                    .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                property == "kind" || is_child_bearing_property(target, property)
            };
            if property == "id" || target_is_child_bearing_or_kind {
                tx.ensure(app);
            }
            if target_is_child_bearing_or_kind {
                let (old_stats, prev_node, next_node) = {
                    let target = node_mut_at(app, &path)
                        .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                    let mut old_stats = SubtreeStats::default();
                    if property == "kind" {
                        old_stats.collect_node(target);
                        if let Some(children) = children_vec(target) {
                            collect_direct_anon_table_ptrs(children, &mut report.touched_table_ptrs);
                        }
                    } else {
                        old_stats.collect_slot(target, property);
                        collect_slot_direct_anon_ptrs(target, property, &mut report.touched_table_ptrs);
                    }
                    let mut serialized =
                        serde_json::to_value(&*target).map_err(|error| UiIrError::InvalidPatch {
                            message: error.to_string(),
                        })?;
                    let object =
                        serialized
                            .as_object_mut()
                            .ok_or_else(|| UiIrError::InvalidPatch {
                                message: "node is not an object".into(),
                            })?;
                    if !object.contains_key(property) {
                        return Err(UiIrError::InvalidPatch {
                            message: format!("unknown property {property:?} for node {id:?}"),
                        });
                    }
                    object.insert(property.clone(), value.clone());
                    let next_node: UiNode =
                        serde_json::from_value(serialized).map_err(|error| {
                            UiIrError::InvalidPatch {
                                message: error.to_string(),
                            }
                        })?;
                    let prev_node = target.clone();
                    (old_stats, prev_node, next_node)
                };

                let mut new_stats = SubtreeStats::default();
                if property == "kind" {
                    new_stats.collect_node(&next_node);
                    let base_count = tx.node_count.saturating_sub(old_stats.count);
                    let _scope = SubtreeValidateScope::enter(depth.saturating_sub(1), base_count);
                    next_node.validate()?;
                } else {
                    new_stats.collect_slot(&next_node, property);
                    let base_count = tx.node_count.saturating_sub(old_stats.count);
                    validate_slot_children_at_depth(&next_node, property, depth, base_count)?;
                    next_node.validate_shallow(depth)?;
                }

                let next_count = tx
                    .node_count
                    .saturating_sub(old_stats.count)
                    .saturating_add(new_stats.count);
                if next_count > MAX_UI_NODES {
                    return Err(UiIrError::InvalidPatch {
                        message: format!(
                            "UI tree exceeds maximum of {MAX_UI_NODE_DEPTH} nesting levels / {MAX_UI_NODES} nodes"
                        ),
                    });
                }
                check_new_ids_unique(&tx.live_ids, &old_stats.ids, &new_stats.ids)?;

                if let Some(target) = node_mut_at(app, &path) {
                    *target = next_node;
                }
                if let Err(error) = validate_ancestor_forms(app, &path) {
                    if let Some(target) = node_mut_at(app, &path) {
                        *target = prev_node;
                    }
                    return Err(error);
                }

                for removed_id in &old_stats.ids {
                    tx.live_ids.remove(removed_id);
                }
                for added_id in &new_stats.ids {
                    tx.live_ids.insert(added_id.clone());
                }
                tx.node_count = next_count;
                report.removed_ids.extend(old_stats.ids);
                report.touched_table_ids.extend(old_stats.table_ids);
                report.touched_table_ids.extend(new_stats.table_ids);
                report.touched_table_ptrs.extend(old_stats.table_ptrs);
                if !old_stats.mesh_plot_ids.is_empty() || !new_stats.mesh_plot_ids.is_empty() {
                    report.mesh_plots_changed = true;
                }
                report.touched_mesh_plots.extend(new_stats.mesh_plot_ids);
                if old_stats.has_scene2d || new_stats.has_scene2d {
                    report.scene2d_ids_changed = true;
                }
                report.structural_mutation = true;
                report.has_structural_insert = true;
                undo.entries.push(PatchUndo::RestoreNode { path, prev_node });
                Ok(())
            } else {
                let target = node_mut_at(app, &path)
                    .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                let saved_children = take_children_shallow(target);
                let prev_shallow = target.clone();
                let serialized_res = serde_json::to_value(&*target);
                let serialized = match serialized_res {
                    Ok(value) => value,
                    Err(error) => {
                        restore_children_shallow(target, saved_children);
                        return Err(UiIrError::InvalidPatch {
                            message: error.to_string(),
                        });
                    }
                };
                let Value::Object(mut obj) = serialized else {
                    restore_children_shallow(target, saved_children);
                    return Err(UiIrError::InvalidPatch {
                        message: "node is not an object".into(),
                    });
                };
                if !obj.contains_key(property) {
                    restore_children_shallow(target, saved_children);
                    return Err(UiIrError::InvalidPatch {
                        message: format!("unknown property {property:?} for node {id:?}"),
                    });
                }
                obj.insert(property.clone(), value.clone());
                let mut next_node: UiNode = match serde_json::from_value(Value::Object(obj)) {
                    Ok(node) => node,
                    Err(error) => {
                        restore_children_shallow(target, saved_children);
                        return Err(UiIrError::InvalidPatch {
                            message: error.to_string(),
                        });
                    }
                };
                let old_id = prev_shallow.node_id().map(str::to_owned);
                let new_id = next_node.node_id().map(str::to_owned);
                if property == "id"
                    && new_id != old_id
                    && let Some(ref candidate) = new_id
                    && tx.live_ids.contains(candidate.as_str())
                {
                    restore_children_shallow(target, saved_children);
                    return Err(UiIrError::InvalidPatch {
                        message: format!("duplicate id '{candidate}' in UI tree"),
                    });
                }
                restore_children_shallow(&mut next_node, saved_children);
                if let Err(error) = next_node.validate_shallow(depth) {
                    let saved = take_children_shallow(&mut next_node);
                    restore_children_shallow(target, saved);
                    return Err(error);
                }
                *target = next_node;
                if property == "id"
                    && old_id != new_id
                    && let Err(error) = validate_ancestor_forms(app, &path)
                {
                    if let Some(target) = node_mut_at(app, &path) {
                        let saved = take_children_shallow(target);
                        *target = prev_shallow;
                        restore_children_shallow(target, saved);
                    }
                    return Err(error);
                }

                if property == "id" && old_id != new_id {
                    if let Some(old) = old_id.as_ref() {
                        tx.live_ids.remove(old.as_str());
                        report.removed_ids.push(old.clone());
                    }
                    if let Some(new) = new_id.as_ref() {
                        tx.live_ids.insert(new.clone());
                    }
                    report.structural_mutation = true;
                }
                if let Some(target) = node_mut_at(app, &path) {
                    match target {
                        UiNode::Table(table) => {
                            if let Some(tid) = table.id.as_deref().filter(|s| !s.is_empty()) {
                                report.touched_table_ids.push(tid.to_owned());
                            } else {
                                report
                                    .touched_table_ptrs
                                    .push(std::ptr::from_ref(table) as usize);
                            }
                            if property == "id"
                                && let UiNode::Table(old_table) = &prev_shallow
                            {
                                if let Some(old_tid) =
                                    old_table.id.as_deref().filter(|s| !s.is_empty())
                                {
                                    report.touched_table_ids.push(old_tid.to_owned());
                                } else {
                                    report
                                        .touched_table_ptrs
                                        .push(std::ptr::from_ref(table) as usize);
                                }
                            }
                        }
                        UiNode::MeshPlot(plot) => {
                            report.touched_mesh_plots.push(plot.id.clone());
                            if property == "id" || property == "spec" {
                                report.mesh_plots_changed = true;
                            }
                        }
                        UiNode::Scene2D(_) if property == "id" => {
                            report.scene2d_ids_changed = true;
                        }
                        _ => {}
                    }
                }
                undo.entries.push(PatchUndo::RestoreShallowNode {
                    path,
                    prev_shallow,
                });
                Ok(())
            }
        }
        PatchOp::Replace { id, node } => {
            tx.ensure(app);
            let Some((path, depth)) = find_node_path(app, id) else {
                return Err(UiIrError::UnknownNodeId { id: id.clone() });
            };
            if node.get("kind").is_none() {
                return Err(UiIrError::InvalidPatch {
                    message: "replacement node needs a kind".into(),
                });
            }
            let replacement: UiNode =
                serde_json::from_value(node.clone()).map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?;
            let old_stats = {
                let target = node_mut_at(app, &path)
                    .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                let mut stats = SubtreeStats::default();
                stats.collect_node(target);
                stats
            };
            let base_count = tx.node_count.saturating_sub(old_stats.count);
            let validated = {
                let _scope = SubtreeValidateScope::enter(depth.saturating_sub(1), base_count);
                replacement.validate()
            };
            validated?;
            let mut new_stats = SubtreeStats::default();
            new_stats.collect_node(&replacement);
            let next_count = base_count.saturating_add(new_stats.count);
            if next_count > MAX_UI_NODES {
                return Err(UiIrError::InvalidPatch {
                    message: format!(
                        "UI tree exceeds maximum of {MAX_UI_NODE_DEPTH} nesting levels / {MAX_UI_NODES} nodes"
                    ),
                });
            }
            check_new_ids_unique(&tx.live_ids, &old_stats.ids, &new_stats.ids)?;

            let prev_node = {
                let target = node_mut_at(app, &path)
                    .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                std::mem::replace(target, replacement)
            };
            if let Err(error) = validate_ancestor_forms(app, &path) {
                if let Some(target) = node_mut_at(app, &path) {
                    *target = prev_node;
                }
                return Err(error);
            }

            for removed_id in &old_stats.ids {
                tx.live_ids.remove(removed_id);
            }
            for added_id in &new_stats.ids {
                tx.live_ids.insert(added_id.clone());
            }
            tx.node_count = next_count;
            report.removed_ids.extend(old_stats.ids);
            report.touched_table_ids.extend(old_stats.table_ids);
            report.touched_table_ids.extend(new_stats.table_ids);
            report.touched_table_ptrs.extend(old_stats.table_ptrs);
            if !old_stats.mesh_plot_ids.is_empty() || !new_stats.mesh_plot_ids.is_empty() {
                report.mesh_plots_changed = true;
            }
            report.touched_mesh_plots.extend(new_stats.mesh_plot_ids);
            if old_stats.has_scene2d || new_stats.has_scene2d {
                report.scene2d_ids_changed = true;
            }
            report.structural_mutation = true;
            report.has_structural_insert = true;
            undo.entries.push(PatchUndo::RestoreNode { path, prev_node });
            Ok(())
        }
        PatchOp::Insert {
            parent_id,
            index,
            node,
        } => {
            tx.ensure(app);
            let Some((parent_path, parent_depth)) = find_node_path(app, parent_id) else {
                return Err(UiIrError::UnknownNodeId {
                    id: parent_id.clone(),
                });
            };
            if node.get("kind").is_none() {
                return Err(UiIrError::InvalidPatch {
                    message: "inserted node needs a kind".into(),
                });
            }
            {
                let parent = node_mut_at(app, &parent_path).ok_or_else(|| {
                    UiIrError::UnknownNodeId {
                        id: parent_id.clone(),
                    }
                })?;
                let children = children_vec(parent).ok_or_else(|| UiIrError::InvalidPatch {
                    message: format!("node {parent_id:?} cannot contain children"),
                })?;
                if *index > children.len() {
                    return Err(UiIrError::InvalidPatch {
                        message: "insert index is out of bounds".into(),
                    });
                }
            }
            let inserted: UiNode =
                serde_json::from_value(node.clone()).map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?;
            let validated = {
                let _scope = SubtreeValidateScope::enter(parent_depth, tx.node_count);
                inserted.validate()
            };
            validated?;
            let mut new_stats = SubtreeStats::default();
            new_stats.collect_node(&inserted);
            let next_count = tx.node_count.saturating_add(new_stats.count);
            if next_count > MAX_UI_NODES {
                return Err(UiIrError::InvalidPatch {
                    message: format!(
                        "UI tree exceeds maximum of {MAX_UI_NODE_DEPTH} nesting levels / {MAX_UI_NODES} nodes"
                    ),
                });
            }
            check_new_ids_unique(&tx.live_ids, &[], &new_stats.ids)?;

            let parent = node_mut_at(app, &parent_path).ok_or_else(|| {
                UiIrError::UnknownNodeId {
                    id: parent_id.clone(),
                }
            })?;
            let children = children_vec_mut(parent).ok_or_else(|| UiIrError::InvalidPatch {
                message: format!("node {parent_id:?} cannot contain children"),
            })?;
            collect_direct_anon_table_ptrs(children, &mut report.touched_table_ptrs);
            children.insert(*index, inserted);

            for added_id in &new_stats.ids {
                tx.live_ids.insert(added_id.clone());
            }
            tx.node_count = next_count;
            report.touched_table_ids.extend(new_stats.table_ids);
            if !new_stats.mesh_plot_ids.is_empty() {
                report.mesh_plots_changed = true;
            }
            report.touched_mesh_plots.extend(new_stats.mesh_plot_ids);
            if new_stats.has_scene2d {
                report.scene2d_ids_changed = true;
            }
            report.structural_mutation = true;
            report.has_structural_insert = true;
            undo.entries.push(PatchUndo::RemoveInserted {
                parent_path,
                index: *index,
            });
            Ok(())
        }
        PatchOp::Remove { id } => {
            tx.ensure(app);
            let Some((parent_path, index)) = find_remove_target_path(app, id) else {
                return Err(UiIrError::UnknownNodeId { id: id.clone() });
            };
            let removed = {
                let parent = node_mut_at(app, &parent_path)
                    .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                let children = children_vec_mut(parent)
                    .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
                collect_direct_anon_table_ptrs(children, &mut report.touched_table_ptrs);
                children.remove(index)
            };
            if let Err(error) = validate_ancestor_forms(app, &parent_path) {
                if let Some(parent) = node_mut_at(app, &parent_path)
                    && let Some(children) = children_vec_mut(parent)
                {
                    children.insert(index, removed);
                }
                return Err(error);
            }
            let mut old_stats = SubtreeStats::default();
            old_stats.collect_node(&removed);
            for removed_id in &old_stats.ids {
                tx.live_ids.remove(removed_id);
            }
            tx.node_count = tx.node_count.saturating_sub(old_stats.count);
            report.removed_ids.extend(old_stats.ids);
            report.touched_table_ids.extend(old_stats.table_ids);
            report.touched_table_ptrs.extend(old_stats.table_ptrs);
            if !old_stats.mesh_plot_ids.is_empty() {
                report.mesh_plots_changed = true;
            }
            if old_stats.has_scene2d {
                report.scene2d_ids_changed = true;
            }
            report.structural_mutation = true;
            undo.entries.push(PatchUndo::RestoreRemoved {
                parent_path,
                index,
                node: removed,
            });
            Ok(())
        }
        PatchOp::Reorder {
            parent_id,
            child_ids,
        } => {
            let Some((parent_path, _depth)) = find_node_path(app, parent_id) else {
                return Err(UiIrError::UnknownNodeId {
                    id: parent_id.clone(),
                });
            };
            let parent = node_mut_at(app, &parent_path).ok_or_else(|| {
                UiIrError::UnknownNodeId {
                    id: parent_id.clone(),
                }
            })?;
            let children = children_vec_mut(parent).ok_or_else(|| UiIrError::InvalidPatch {
                message: format!("node {parent_id:?} cannot contain children"),
            })?;
            if children.len() != child_ids.len() {
                return Err(UiIrError::InvalidPatch {
                    message: "reorder must name every child exactly once".into(),
                });
            }
            let mut used = vec![false; children.len()];
            let mut permutation = Vec::with_capacity(children.len());
            for id in child_ids {
                let Some(index) = children
                    .iter()
                    .enumerate()
                    .position(|(idx, child)| !used[idx] && child.node_id() == Some(id.as_str()))
                else {
                    return Err(UiIrError::UnknownNodeId { id: id.clone() });
                };
                used[index] = true;
                permutation.push(index);
            }
            collect_direct_anon_table_ptrs(children, &mut report.touched_table_ptrs);
            let mut prev_indices = vec![0_usize; children.len()];
            for (new_idx, &old_idx) in permutation.iter().enumerate() {
                prev_indices[old_idx] = new_idx;
            }
            let mut staged: Vec<Option<UiNode>> = children.drain(..).map(Some).collect();
            for &src_idx in &permutation {
                if let Some(child) = staged[src_idx].take() {
                    children.push(child);
                }
            }
            report.structural_mutation = true;
            undo.entries.push(PatchUndo::RestoreOrder {
                parent_path,
                prev_indices,
            });
            Ok(())
        }
        PatchOp::Scene2DReplace { id, scene } => {
            let Some((path, _depth)) = find_node_path(app, id) else {
                return Err(UiIrError::UnknownNodeId { id: id.clone() });
            };
            let target = node_mut_at(app, &path)
                .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
            let UiNode::Scene2D(widget) = target else {
                return Err(UiIrError::InvalidPatch {
                    message: format!("node {id:?} is not a scene2d surface"),
                });
            };
            widget
                .scene
                .validate()
                .and_then(|()| scene.validate())
                .map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?;
            if scene.revision <= widget.scene.revision {
                return Err(UiIrError::InvalidPatch {
                    message: crate::scene2d::Scene2DError::StaleRevision {
                        received: scene.revision,
                        current: widget.scene.revision,
                    }
                    .to_string(),
                });
            }
            let prev_scene = std::mem::replace(&mut widget.scene, scene.clone());
            undo.entries
                .push(PatchUndo::RestoreScene2D { path, prev_scene });
            Ok(())
        }
        PatchOp::Scene2DPatch { id, patch } => {
            let Some((path, _depth)) = find_node_path(app, id) else {
                return Err(UiIrError::UnknownNodeId { id: id.clone() });
            };
            let target = node_mut_at(app, &path)
                .ok_or_else(|| UiIrError::UnknownNodeId { id: id.clone() })?;
            let UiNode::Scene2D(widget) = target else {
                return Err(UiIrError::InvalidPatch {
                    message: format!("node {id:?} is not a scene2d surface"),
                });
            };
            let prev_scene = widget.scene.clone();
            let mut cache = Scene2DCache::default();
            cache
                .replace(std::mem::replace(
                    &mut widget.scene,
                    Scene2DScene {
                        version: prev_scene.version,
                        revision: prev_scene.revision,
                        semantic: prev_scene.semantic.clone(),
                        background: prev_scene.background,
                        view_box: prev_scene.view_box,
                        grid: prev_scene.grid.clone(),
                        nodes: Vec::new(),
                        input: prev_scene.input,
                    },
                ))
                .map_err(|error| UiIrError::InvalidPatch {
                    message: error.to_string(),
                })?;
            if let Err(error) = cache.apply_patch(patch) {
                widget.scene = prev_scene;
                return Err(UiIrError::InvalidPatch {
                    message: error.to_string(),
                });
            }
            let next_scene = cache
                .scene()
                .cloned()
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "scene2d cache lost its committed snapshot".into(),
                })?;
            widget.scene = next_scene;
            undo.entries
                .push(PatchUndo::RestoreScene2D { path, prev_scene });
            Ok(())
        }
        PatchOp::ReplaceMeshGeometry {
            plot_id, geometry, ..
        } => mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
            spec.insert("geometry".into(), geometry.clone());
            Ok(())
        }),
        PatchOp::ReplaceMeshField { plot_id, field, .. } => {
            mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
                spec.insert("field".into(), field.clone());
                Ok(())
            })
        }
        PatchOp::SetMeshPlotProp {
            plot_id,
            property,
            value,
            ..
        } => mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
            if !matches!(
                property.as_str(),
                "view"
                    | "mode"
                    | "color_scale"
                    | "color_range"
                    | "wireframe"
                    | "title"
                    | "width"
                    | "height"
                    | "selection"
                    | "camera"
                    | "viewport"
                    | "contour_levels"
                    | "equal_aspect"
                    | "axes"
                    | "missing_value_policy"
                    | "revolve"
                    | "interactions"
            ) {
                return Err(UiIrError::InvalidPatch {
                    message: format!("unknown mesh_plot property {property:?}"),
                });
            }
            spec.insert(property.clone(), value.clone());
            Ok(())
        }),
        PatchOp::SetMeshPlotSelection {
            plot_id, selection, ..
        } => mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
            spec.insert("selection".into(), selection.clone());
            Ok(())
        }),
        PatchOp::ClearMeshPlotSelection { plot_id, .. } => {
            mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
                spec.remove("selection");
                Ok(())
            })
        }
        PatchOp::SetMeshPlotCamera {
            plot_id, camera, ..
        } => mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
            spec.insert("camera".into(), camera.clone());
            Ok(())
        }),
        PatchOp::ResetMeshPlotCamera { plot_id, .. } => {
            mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
                spec.remove("camera");
                Ok(())
            })
        }
        PatchOp::SetMeshPlotViewport {
            plot_id, viewport, ..
        } => mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
            spec.insert("viewport".into(), viewport.clone());
            Ok(())
        }),
        PatchOp::ResetMeshPlotViewport { plot_id, .. } => {
            mutate_mesh_plot_spec(app, plot_id, undo, report, |spec| {
                spec.remove("viewport");
                Ok(())
            })
        }
    }
}

fn mutate_mesh_plot_spec(
    app: &mut PythonAppIr,
    plot_id: &str,
    undo: &mut PatchUndoLog,
    report: &mut IncrementalPatchReport,
    mutate: impl FnOnce(&mut serde_json::Map<String, Value>) -> Result<(), UiIrError>,
) -> Result<(), UiIrError> {
    let Some((path, _depth)) = find_node_path(app, plot_id) else {
        return Err(UiIrError::UnknownNodeId {
            id: plot_id.to_owned(),
        });
    };
    let target = node_mut_at(app, &path).ok_or_else(|| UiIrError::UnknownNodeId {
        id: plot_id.to_owned(),
    })?;
    let UiNode::MeshPlot(plot) = target else {
        return Err(UiIrError::InvalidPatch {
            message: format!("node {plot_id:?} is not a mesh_plot"),
        });
    };
    let prev_spec = plot.spec.clone();
    let Some(spec_obj) = plot.spec.as_object_mut() else {
        return Err(UiIrError::InvalidPatch {
            message: "mesh_plot spec is not an object".into(),
        });
    };
    if let Err(error) = mutate(spec_obj) {
        plot.spec = prev_spec;
        return Err(error);
    }
    if let Err(error) = plot.validate() {
        plot.spec = prev_spec;
        return Err(error);
    }
    report.touched_mesh_plots.push(plot.id.clone());
    undo.entries.push(PatchUndo::RestoreMeshPlotSpec {
        path,
        prev_spec,
    });
    Ok(())
}

fn apply_patch_ops_incremental_impl(
    app: &mut PythonAppIr,
    ops: &[crate::session::PatchOp],
) -> Result<(IncrementalPatchReport, PatchUndoLog), UiIrError> {
    let mut report = IncrementalPatchReport::default();
    let mut undo = PatchUndoLog::default();
    if ops.is_empty() {
        return Ok((report, undo));
    }
    let mut tx = TxIndex::default();
    for op in ops {
        if let Err(error) = apply_single_incremental_op(app, op, &mut tx, &mut undo, &mut report) {
            undo.rollback(app);
            return Err(error);
        }
    }
    Ok((report, undo))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiSection {
    pub id: String,
    pub label: String,
    pub content: UiNode,
}

impl UiSection {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::EmptySectionId {
                section: self.label.clone(),
            });
        }
        self.content.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
// This is the public, serde-tagged wire model. Boxing only the largest variants
// would add per-node allocations and change the Rust construction API while
// leaving the JSON contract unchanged; retain the explicit inline layout.
#[allow(clippy::large_enum_variant)]
pub enum UiNode {
    Vstack(StackNode),
    Hstack(StackNode),
    Wrap(StackNode),
    Heading(TextNode),
    Text(TextNode),
    Code(TextNode),
    SectionHeader(SectionHeaderNode),
    Card(CardNode),
    Form(FormNode),
    Button(ButtonNode),
    Badge(BadgeNode),
    Metric(MetricNode),
    Progress(ProgressNode),
    Spinner(SpinnerNode),
    ThinkingOrb(ThinkingOrbNode),
    Breadcrumbs(BreadcrumbsNode),
    Alert(AlertNode),
    Toast(ToastNode),
    Tooltip(TooltipNode),
    EmptyState(EmptyStateNode),
    Dialog(DialogNode),
    ConfirmDialog(ConfirmDialogNode),
    Menu(MenuNode),
    MenuBar(MenuBarNode),
    ContextMenu(ContextMenuNode),
    AppShell(AppShellNode),
    TopNav(TopNavNode),
    MobileNav(MobileNavNode),
    Popover(PopoverNode),
    Tabs(TabsNode),
    Stepper(StepperNode),
    Accordion(AccordionNode),
    ListEditor(ListEditorNode),
    Table(TableNode),
    /// Resource-backed table declaration; payload values travel separately.
    TableV2(TableV2Node),
    TextInput(TextInputNode),
    NumberInput(NumberInputNode),
    Slider(SliderNode),
    AudioPotentiometer(AudioControlNode),
    AudioVerticalSlider(AudioControlNode),
    AudioVolumeKnob(AudioControlNode),
    AudioHorizontalMeter(AudioMeterNode),
    AudioLevelMeter(AudioMeterNode),
    AudioSpectrum(AudioSpectrumNode),
    Select(SelectNode),
    ColorPicker(ColorPickerNode),
    PathInput(PathInputNode),
    Checkbox(BooleanInputNode),
    Toggle(BooleanInputNode),
    DateRangeInput(DateRangeInputNode),
    TimeInput(TimeInputNode),
    DateTimeInput(DateTimeInputNode),
    Chat(ChatNode),
    Markdown(MarkdownNode),
    Blockquote(BlockquoteNode),
    Carousel(CarouselNode),
    SelectableCard(SelectableCardNode),
    Citation(CitationNode),
    Timestamp(TimestampNode),
    MetadataList(MetadataListNode),
    FileInput(FileInputNode),
    Tokenizer(TokenizerNode),
    Field(FieldNode),
    FieldStatus(FieldStatusNode),
    Skeleton(SkeletonNode),
    Lightbox(LightboxNode),
    HoverCard(HoverCardNode),
    Layer(LayerNode),
    Calendar(CalendarNode),
    Pagination(PaginationNode),
    List(ListNode),
    Divider(SimpleNode),
    Spacer(SimpleNode),
    Grid(GridNode),
    Center(CenterNode),
    AspectRatio(AspectRatioNode),
    Resizable(ResizableNode),
    VisuallyHidden(VisuallyHiddenNode),
    /// Removed v1 chart document. Deserialization is retained only to return a
    /// Resource-backed gpui-px declaration; payload values travel separately.
    PxChartV2(PxChartV2Node),
    Scene3d(Scene3dNode),
    #[serde(rename = "scene2d")]
    Scene2D(Scene2DWidgetNode),
    MeshPlot(MeshPlotNode),
    CustomSlot(CustomSlotNode),
}

/// Structural caps for untrusted IR: every container validation path
/// re-enters `UiNode::validate` per child node, so a scoped counter
/// there bounds recursion depth and total work for programmatic
/// trees (JSON input is additionally bounded by serde's own limits).
const MAX_UI_NODE_DEPTH: usize = 64;
const MAX_UI_NODES: usize = 10_000;

std::thread_local! {
    static VALIDATE_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static VALIDATE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static VALIDATE_DOC_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Document-level scope for `PythonAppIr::validate`; keeps `VALIDATE_COUNT`
/// accumulating across all sections and resets it when the outermost
/// document validation finishes (including on error).
struct DocumentValidateScope;

impl DocumentValidateScope {
    fn enter() -> Self {
        VALIDATE_DOC_DEPTH.with(|doc_depth| {
            let prev = doc_depth.get();
            if prev == 0 {
                VALIDATE_COUNT.with(|count| count.set(0));
            }
            doc_depth.set(prev + 1);
        });
        Self
    }
}

impl Drop for DocumentValidateScope {
    fn drop(&mut self) {
        VALIDATE_DOC_DEPTH.with(|doc_depth| {
            let next = doc_depth.get().saturating_sub(1);
            doc_depth.set(next);
            if next == 0 {
                VALIDATE_DEPTH.with(|depth| {
                    if depth.get() == 0 {
                        VALIDATE_COUNT.with(|count| count.set(0));
                    }
                });
            }
        });
    }
}

/// Depth scope for `UiNode::validate`; resets the node budget when
/// the outermost validation finishes (including on error), unless a
/// `DocumentValidateScope` spans multiple sections.
struct ValidateScope;

impl Drop for ValidateScope {
    fn drop(&mut self) {
        VALIDATE_DEPTH.with(|depth| {
            let next = depth.get().saturating_sub(1);
            depth.set(next);
            if next == 0 {
                VALIDATE_DOC_DEPTH.with(|doc_depth| {
                    if doc_depth.get() == 0 {
                        VALIDATE_COUNT.with(|count| count.set(0));
                    }
                });
            }
        });
    }
}

/// Incremental subtree validation scope starting at `(base_depth, base_count)`.
/// Restores thread-local validation counters on drop so nested or failed
/// incremental checks never corrupt caller state.
struct SubtreeValidateScope {
    depth: usize,
    count: usize,
    doc_depth: usize,
}

impl SubtreeValidateScope {
    fn enter(base_depth: usize, base_count: usize) -> Self {
        let depth = VALIDATE_DEPTH.with(|d| {
            let prev = d.get();
            d.set(base_depth);
            prev
        });
        let count = VALIDATE_COUNT.with(|c| {
            let prev = c.get();
            c.set(base_count);
            prev
        });
        let doc_depth = VALIDATE_DOC_DEPTH.with(|dd| {
            let prev = dd.get();
            dd.set(1);
            prev
        });
        Self {
            depth,
            count,
            doc_depth,
        }
    }
}

impl Drop for SubtreeValidateScope {
    fn drop(&mut self) {
        VALIDATE_DEPTH.with(|d| d.set(self.depth));
        VALIDATE_COUNT.with(|c| c.set(self.count));
        VALIDATE_DOC_DEPTH.with(|dd| dd.set(self.doc_depth));
    }
}

impl UiNode {
    /// Returns this component node's patch-addressable `id`, if present.
    ///
    /// Exhaustively matched (no wildcard) so any new `UiNode` variant must
    /// explicitly declare its id for `PythonAppIr::ensure_unique_ids`.
    fn node_id(&self) -> Option<&str> {
        match self {
            Self::Vstack(node) | Self::Hstack(node) | Self::Wrap(node) => node.id.as_deref(),
            Self::Heading(node) | Self::Text(node) | Self::Code(node) => node.id.as_deref(),
            Self::SectionHeader(node) => node.id.as_deref(),
            Self::Card(node) => node.id.as_deref(),
            Self::Form(node) => Some(node.id.as_str()),
            Self::Button(node) => node.id.as_deref(),
            Self::Badge(node) => node.id.as_deref(),
            Self::Metric(node) => node.id.as_deref(),
            Self::Progress(node) => node.id.as_deref(),
            Self::Spinner(node) => node.id.as_deref(),
            Self::ThinkingOrb(node) => Some(node.id.as_str()),
            Self::Breadcrumbs(node) => Some(node.id.as_str()),
            Self::Alert(node) => Some(node.id.as_str()),
            Self::Toast(node) => Some(node.id.as_str()),
            Self::Tooltip(node) => Some(node.id.as_str()),
            Self::EmptyState(node) => node.id.as_deref(),
            Self::Dialog(node) => Some(node.id.as_str()),
            Self::ConfirmDialog(node) => Some(node.id.as_str()),
            Self::Menu(node) => Some(node.id.as_str()),
            Self::MenuBar(node) => Some(node.id.as_str()),
            Self::ContextMenu(node) => Some(node.id.as_str()),
            Self::AppShell(node) => Some(node.id.as_str()),
            Self::TopNav(node) => Some(node.id.as_str()),
            Self::MobileNav(node) => Some(node.id.as_str()),
            Self::Popover(node) => Some(node.id.as_str()),
            Self::Tabs(node) => node.id.as_deref(),
            Self::Stepper(node) => Some(node.id.as_str()),
            Self::Accordion(node) => Some(node.id.as_str()),
            Self::ListEditor(node) => Some(node.id.as_str()),
            Self::Table(node) => node.id.as_deref(),
            Self::TableV2(node) => Some(node.id.as_str()),
            Self::TextInput(node) => Some(node.id.as_str()),
            Self::NumberInput(node) => Some(node.id.as_str()),
            Self::Slider(node) => Some(node.id.as_str()),
            Self::AudioPotentiometer(node)
            | Self::AudioVerticalSlider(node)
            | Self::AudioVolumeKnob(node) => Some(node.id.as_str()),
            Self::AudioHorizontalMeter(node) | Self::AudioLevelMeter(node) => {
                Some(node.id.as_str())
            }
            Self::AudioSpectrum(node) => Some(node.id.as_str()),
            Self::Select(node) => Some(node.id.as_str()),
            Self::ColorPicker(node) => Some(node.id.as_str()),
            Self::PathInput(node) => Some(node.id.as_str()),
            Self::Checkbox(node) | Self::Toggle(node) => Some(node.id.as_str()),
            Self::DateRangeInput(node) => Some(node.id.as_str()),
            Self::TimeInput(node) => Some(node.id.as_str()),
            Self::DateTimeInput(node) => Some(node.id.as_str()),
            Self::Chat(node) => Some(node.id.as_str()),
            Self::Markdown(node) => node.id.as_deref(),
            Self::Blockquote(node) => node.id.as_deref(),
            Self::Carousel(node) => node.id.as_deref(),
            Self::SelectableCard(node) => node.id.as_deref(),
            Self::Citation(node) => node.id.as_deref(),
            Self::Timestamp(node) => node.id.as_deref(),
            Self::MetadataList(node) => node.id.as_deref(),
            Self::FileInput(node) => Some(node.id.as_str()),
            Self::Tokenizer(node) => Some(node.id.as_str()),
            Self::Field(node) => node.id.as_deref(),
            Self::FieldStatus(node) => node.id.as_deref(),
            Self::Skeleton(node) => node.id.as_deref(),
            Self::Lightbox(node) => node.id.as_deref(),
            Self::HoverCard(node) => node.id.as_deref(),
            Self::Layer(node) => node.id.as_deref(),
            Self::Calendar(node) => node.id.as_deref(),
            Self::Pagination(node) => node.id.as_deref(),
            Self::List(node) => node.id.as_deref(),
            Self::Divider(node) | Self::Spacer(node) => node.id.as_deref(),
            Self::Grid(node) => node.id.as_deref(),
            Self::Center(node) => node.id.as_deref(),
            Self::AspectRatio(node) => node.id.as_deref(),
            Self::Resizable(node) => node.id.as_deref(),
            Self::VisuallyHidden(node) => node.id.as_deref(),
            Self::PxChartV2(node) => Some(node.id.as_str()),
            Self::Scene3d(node) => Some(node.id.as_str()),
            Self::Scene2D(node) => Some(node.id.as_str()),
            Self::MeshPlot(node) => Some(node.id.as_str()),
            Self::CustomSlot(node) => Some(node.id.as_str()),
        }
    }

    /// Pushes all nested child `UiNode`s onto `stack` for iterative traversal.
    ///
    /// Exhaustively matched (no wildcard) so any new container variant must
    /// enumerate its child `UiNode` slots here.
    pub fn push_children<'a>(&'a self, stack: &mut Vec<&'a Self>) {
        match self {
            Self::Vstack(node) | Self::Hstack(node) | Self::Wrap(node) => {
                stack.extend(&node.children);
            }
            Self::Card(node) => stack.extend(&node.children),
            Self::Form(node) => stack.extend(&node.children),
            Self::Grid(node) => stack.extend(&node.children),
            Self::Center(node) => stack.extend(&node.children),
            Self::AspectRatio(node) => stack.extend(&node.children),
            Self::Resizable(node) => stack.extend(&node.children),
            Self::VisuallyHidden(node) => stack.extend(&node.children),
            Self::Layer(node) => stack.extend(&node.children),
            Self::Tooltip(node) => stack.push(&node.child),
            Self::EmptyState(node) => {
                if let Some(action) = &node.action {
                    stack.push(action);
                }
            }
            Self::Dialog(node) => {
                stack.extend(&node.content);
                stack.extend(&node.footer);
            }
            Self::AppShell(node) => {
                for slot in [&node.header, &node.sidebar, &node.content, &node.footer]
                    .into_iter()
                    .flatten()
                {
                    stack.push(slot);
                }
            }
            Self::Popover(node) => {
                stack.push(&node.trigger);
                stack.extend(&node.content);
            }
            Self::Accordion(node) => {
                for item in &node.items {
                    stack.extend(&item.children);
                }
            }
            Self::Field(node) => {
                if let Some(child) = &node.child {
                    stack.push(child);
                }
            }
            Self::Heading(_)
            | Self::Text(_)
            | Self::Code(_)
            | Self::SectionHeader(_)
            | Self::Button(_)
            | Self::Badge(_)
            | Self::Metric(_)
            | Self::Progress(_)
            | Self::Spinner(_)
            | Self::ThinkingOrb(_)
            | Self::Breadcrumbs(_)
            | Self::Alert(_)
            | Self::Toast(_)
            | Self::ConfirmDialog(_)
            | Self::Menu(_)
            | Self::MenuBar(_)
            | Self::ContextMenu(_)
            | Self::TopNav(_)
            | Self::MobileNav(_)
            | Self::Tabs(_)
            | Self::Stepper(_)
            | Self::ListEditor(_)
            | Self::Table(_)
            | Self::TableV2(_)
            | Self::TextInput(_)
            | Self::NumberInput(_)
            | Self::Slider(_)
            | Self::AudioPotentiometer(_)
            | Self::AudioVerticalSlider(_)
            | Self::AudioVolumeKnob(_)
            | Self::AudioHorizontalMeter(_)
            | Self::AudioLevelMeter(_)
            | Self::AudioSpectrum(_)
            | Self::Select(_)
            | Self::ColorPicker(_)
            | Self::PathInput(_)
            | Self::Checkbox(_)
            | Self::Toggle(_)
            | Self::DateRangeInput(_)
            | Self::TimeInput(_)
            | Self::DateTimeInput(_)
            | Self::Chat(_)
            | Self::Markdown(_)
            | Self::Blockquote(_)
            | Self::Carousel(_)
            | Self::SelectableCard(_)
            | Self::Citation(_)
            | Self::Timestamp(_)
            | Self::MetadataList(_)
            | Self::FileInput(_)
            | Self::Tokenizer(_)
            | Self::FieldStatus(_)
            | Self::Skeleton(_)
            | Self::Lightbox(_)
            | Self::HoverCard(_)
            | Self::Calendar(_)
            | Self::Pagination(_)
            | Self::List(_)
            | Self::Divider(_)
            | Self::Spacer(_)
            | Self::PxChartV2(_)
            | Self::Scene3d(_)
            | Self::Scene2D(_)
            | Self::MeshPlot(_)
            | Self::CustomSlot(_) => {}
        }
    }

    fn validate(&self) -> Result<(), UiIrError> {
        let depth = VALIDATE_DEPTH.with(|d| {
            d.set(d.get() + 1);
            d.get()
        });
        let _scope = ValidateScope;
        let count = VALIDATE_COUNT.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        if depth > MAX_UI_NODE_DEPTH || count > MAX_UI_NODES {
            return Err(UiIrError::InvalidPatch {
                message: format!(
                    "UI tree exceeds maximum of {MAX_UI_NODE_DEPTH} nesting levels / {MAX_UI_NODES} nodes"
                ),
            });
        }
        self.validate_inner()
    }

    fn validate_inner(&self) -> Result<(), UiIrError> {
        match self {
            Self::Vstack(node) | Self::Hstack(node) | Self::Wrap(node) => {
                node.validate_self()?;
                for child in &node.children {
                    child.validate()?;
                }
                Ok(())
            }
            Self::Card(node) => {
                for child in &node.children {
                    child.validate()?;
                }
                Ok(())
            }
            Self::Grid(node) => node.validate(),
            Self::Center(node) => node.validate(),
            Self::AspectRatio(node) => node.validate(),
            Self::Resizable(node) => node.validate(),
            Self::VisuallyHidden(node) => node.validate(),
            Self::Form(node) => node.validate(),
            Self::Button(node) => node.validate(),
            Self::Breadcrumbs(node) => node.validate(),
            Self::Alert(node) => node.validate(),
            Self::Toast(node) => node.validate(),
            Self::Tooltip(node) => node.validate(),
            Self::EmptyState(node) => node.validate(),
            Self::Dialog(node) => node.validate(),
            Self::ConfirmDialog(node) => node.validate(),
            Self::Menu(node) => node.validate(),
            Self::MenuBar(node) => node.validate(),
            Self::ContextMenu(node) => node.validate(),
            Self::AppShell(node) => node.validate(),
            Self::TopNav(node) => node.validate(),
            Self::MobileNav(node) => node.validate(),
            Self::Popover(node) => node.validate(),
            Self::Tabs(node) => node.validate(),
            Self::Accordion(node) => node.validate(),
            Self::ListEditor(node) => node.validate(),
            Self::Stepper(node) => node.validate(),
            Self::PxChartV2(node) => node.validate(),
            Self::Scene3d(node) => node.validate(),
            Self::Scene2D(node) => node.validate(),
            Self::MeshPlot(node) => node.validate(),
            Self::CustomSlot(node) => node.validate(),
            Self::TextInput(node) => node.validate(),
            Self::NumberInput(node) => node.validate(),
            Self::Slider(node) => node.validate(),
            Self::ThinkingOrb(node) => node.validate(),
            Self::AudioPotentiometer(node)
            | Self::AudioVerticalSlider(node)
            | Self::AudioVolumeKnob(node) => node.validate(),
            Self::AudioHorizontalMeter(node) | Self::AudioLevelMeter(node) => node.validate(),
            Self::AudioSpectrum(node) => node.validate(),
            Self::Table(node) => node.validate(),
            Self::TableV2(node) => node.validate(),
            Self::Select(node) => node.validate(),
            Self::ColorPicker(node) => node.validate(),
            Self::PathInput(node) => node.validate(),
            Self::Checkbox(node) | Self::Toggle(node) => node.validate(),
            Self::DateRangeInput(node) => node.validate(),
            Self::TimeInput(node) => node.validate(),
            Self::DateTimeInput(node) => node.validate(),
            Self::Chat(node) => node.validate(),
            Self::Markdown(node) => node.validate(),
            Self::Blockquote(node) => node.validate(),
            Self::Carousel(node) => node.validate(),
            Self::SelectableCard(node) => node.validate(),
            Self::Citation(node) => node.validate(),
            Self::Timestamp(node) => node.validate(),
            Self::MetadataList(node) => node.validate(),
            Self::FileInput(node) => node.validate(),
            Self::Tokenizer(node) => node.validate(),
            Self::Field(node) => node.validate(),
            Self::FieldStatus(node) => node.validate(),
            Self::Skeleton(node) => node.validate(),
            Self::Lightbox(node) => node.validate(),
            Self::HoverCard(node) => node.validate(),
            Self::Layer(node) => node.validate(),
            Self::Calendar(node) => node.validate(),
            Self::Pagination(node) => node.validate(),
            Self::List(node) => node.validate(),
            // Leaf nodes with no invariants beyond their serde shape.
            // Enumerated (no wildcard) so a future variant cannot
            // silently skip validation — it must land here or in a
            // validating arm above.
            Self::Heading(_)
            | Self::Text(_)
            | Self::Code(_)
            | Self::SectionHeader(_)
            | Self::Badge(_)
            | Self::Metric(_)
            | Self::Progress(_)
            | Self::Spinner(_)
            | Self::Divider(_)
            | Self::Spacer(_) => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SimpleNode {
    #[serde(default)]
    pub id: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

/// Host-rendered custom extension slot (for example an embedded editor pane,
/// sanitized HTML view, or live PTY terminal inside an embedding application).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomSlotNode {
    pub id: String,
    pub slot_kind: String,
    #[serde(default)]
    pub props: serde_json::Map<String, Value>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

impl CustomSlotNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "custom_slot requires a non-empty id".into(),
            });
        }
        if self.slot_kind.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: format!("custom_slot {:?} requires a non-empty slot_kind", self.id),
            });
        }
        if self.width.is_some_and(|w| !w.is_finite() || w <= 0.0)
            || self.height.is_some_and(|h| !h.is_finite() || h <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: format!(
                    "custom_slot {:?} width and height must be positive finite numbers",
                    self.id
                ),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StackNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    pub gap: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    #[serde(default)]
    pub padding: Option<f32>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub border_color: Option<String>,
    #[serde(default)]
    pub border_width: Option<f32>,
    #[serde(default)]
    pub corner_radius: Option<f32>,
    #[serde(default)]
    pub flex_grow: Option<f32>,
}

impl StackNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        for (name, value) in [
            ("padding", self.padding),
            ("border_width", self.border_width),
            ("corner_radius", self.corner_radius),
            ("flex_grow", self.flex_grow),
        ] {
            if value.is_some_and(|v| !v.is_finite() || v < 0.0) {
                return Err(UiIrError::InvalidPatch {
                    message: format!("stack {name} must be finite and non-negative"),
                });
            }
        }
        for (name, color) in [
            ("background", &self.background),
            ("border_color", &self.border_color),
        ] {
            if color.as_ref().is_some_and(|value| value.trim().is_empty()) {
                return Err(UiIrError::InvalidPatch {
                    message: format!("stack {name} must not be empty"),
                });
            }
        }
        Ok(())
    }
}

fn default_grid_columns() -> u32 {
    2
}

/// Fixed-column grid layout declaration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_grid_columns")]
    pub columns: u32,
    #[serde(default)]
    pub rows: Option<u32>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    pub gap: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

impl GridNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.columns == 0 {
            return Err(UiIrError::InvalidPatch {
                message: "grid columns must be at least 1".into(),
            });
        }
        if self.rows == Some(0) {
            return Err(UiIrError::InvalidPatch {
                message: "grid rows must be at least 1".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        for child in &self.children {
            child.validate()?;
        }
        Ok(())
    }
}

/// Single-child centering container declaration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CenterNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    pub max_width: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

impl CenterNode {
    fn validate(&self) -> Result<(), UiIrError> {
        for child in &self.children {
            child.validate()?;
        }
        Ok(())
    }
}

fn default_aspect_ratio() -> f32 {
    16.0 / 9.0
}

/// Fixed aspect-ratio box declaration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AspectRatioNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_aspect_ratio")]
    pub ratio: f32,
    #[serde(default)]
    pub children: Vec<UiNode>,
}

impl AspectRatioNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if !self.ratio.is_finite() || self.ratio <= 0.0 {
            return Err(UiIrError::InvalidPatch {
                message: "aspect ratio must be a positive finite number".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        for child in &self.children {
            child.validate()?;
        }
        Ok(())
    }
}

fn default_resizable_handle() -> String {
    "corner".into()
}

/// User-resizable panel declaration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResizableNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    #[serde(default = "default_resizable_handle")]
    pub handle: String,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub min_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
}

impl ResizableNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if !matches!(self.handle.as_str(), "right" | "bottom" | "corner") {
            return Err(UiIrError::InvalidPatch {
                message: "resizable handle must be right, bottom, or corner".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        for child in &self.children {
            child.validate()?;
        }
        Ok(())
    }
}

/// Screen-reader-only content declaration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VisuallyHiddenNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    #[serde(default)]
    pub focusable: bool,
    #[serde(default)]
    pub label: Option<String>,
}

impl VisuallyHiddenNode {
    fn validate(&self) -> Result<(), UiIrError> {
        for child in &self.children {
            child.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextNode {
    #[serde(default)]
    pub id: Option<String>,
    pub text: String,
    #[serde(default = "default_tone")]
    pub tone: String,
    pub level: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SectionHeaderNode {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CardNode {
    #[serde(default)]
    pub id: Option<String>,
    pub title: Option<String>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

/// Application-declared form layout and cross-control validation summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormNode {
    pub id: String,
    pub label: Option<String>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    #[serde(default)]
    pub errors: Vec<FormValidationError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormValidationError {
    pub control_id: String,
    pub message: String,
    #[serde(default = "default_validation_severity")]
    pub severity: String,
}

fn default_validation_severity() -> String {
    "error".into()
}

impl FormNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form id is empty".into(),
            });
        }
        if self.errors.iter().any(|error| {
            error.control_id.trim().is_empty()
                || error.message.trim().is_empty()
                || !self
                    .children
                    .iter()
                    .any(|child| child_contains_id(child, &error.control_id))
        }) {
            return Err(UiIrError::InvalidPatch {
                message: "form validation errors require an existing control ID and message".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form id is empty".into(),
            });
        }
        for child in &self.children {
            child.validate()?;
        }
        self.validate_self()
    }
}

fn child_contains_id(node: &UiNode, target: &str) -> bool {
    match node {
        UiNode::MeshPlot(_) => false,
        UiNode::CustomSlot(slot) => slot.id == target,
        UiNode::Scene2D(scene) => scene.id == target,
        UiNode::Vstack(stack) | UiNode::Hstack(stack) | UiNode::Wrap(stack) => stack
            .children
            .iter()
            .any(|child| child_contains_id(child, target)),
        UiNode::Card(card) => card
            .children
            .iter()
            .any(|child| child_contains_id(child, target)),
        UiNode::Grid(grid) => grid
            .children
            .iter()
            .any(|child| child_contains_id(child, target)),
        UiNode::Center(center) => center
            .children
            .iter()
            .any(|child| child_contains_id(child, target)),
        UiNode::AspectRatio(ratio) => ratio
            .children
            .iter()
            .any(|child| child_contains_id(child, target)),
        UiNode::Resizable(resizable) => resizable
            .children
            .iter()
            .any(|child| child_contains_id(child, target)),
        UiNode::VisuallyHidden(hidden) => hidden
            .children
            .iter()
            .any(|child| child_contains_id(child, target)),
        UiNode::Form(form) => {
            form.id == target
                || form
                    .children
                    .iter()
                    .any(|child| child_contains_id(child, target))
        }
        UiNode::Accordion(accordion) => accordion.items.iter().any(|item| {
            item.id == target
                || item
                    .children
                    .iter()
                    .any(|child| child_contains_id(child, target))
        }),
        UiNode::Tooltip(tooltip) => child_contains_id(&tooltip.child, target),
        UiNode::EmptyState(empty) => empty
            .action
            .as_ref()
            .is_some_and(|action| child_contains_id(action, target)),
        UiNode::Dialog(dialog) => dialog
            .content
            .iter()
            .chain(dialog.footer.iter())
            .any(|child| child_contains_id(child, target)),
        UiNode::Popover(popover) => {
            child_contains_id(&popover.trigger, target)
                || popover
                    .content
                    .iter()
                    .any(|child| child_contains_id(child, target))
        }
        UiNode::MenuBar(menu_bar) => menu_bar.items.iter().any(|item| {
            item.id == target || item.items.iter().any(|menu_item| menu_item.id == target)
        }),
        UiNode::AppShell(shell) => [&shell.header, &shell.sidebar, &shell.content, &shell.footer]
            .iter()
            .filter_map(|slot| slot.as_ref())
            .any(|child| child_contains_id(child, target)),
        UiNode::TopNav(nav) => nav.items.iter().any(|item| item.id == target),
        UiNode::MobileNav(nav) => nav.items.iter().any(|item| item.id == target),
        UiNode::DateRangeInput(input) => input.id == target,
        UiNode::TimeInput(input) => input.id == target,
        UiNode::DateTimeInput(input) => input.id == target,
        UiNode::Chat(chat) => chat.id == target,
        UiNode::FileInput(input) => input.id == target,
        UiNode::Tokenizer(tokens) => tokens.id == target,
        UiNode::Field(field) => {
            field.id.as_deref() == Some(target)
                || field
                    .child
                    .as_ref()
                    .is_some_and(|child| child_contains_id(child, target))
        }
        UiNode::FieldStatus(status) => status.id.as_deref() == Some(target),
        UiNode::Skeleton(bones) => bones.id.as_deref() == Some(target),
        UiNode::Lightbox(viewer) => viewer.id.as_deref() == Some(target),
        UiNode::HoverCard(card) => card.id.as_deref() == Some(target),
        UiNode::Layer(layer) => {
            layer.id.as_deref() == Some(target)
                || layer
                    .children
                    .iter()
                    .any(|child| child_contains_id(child, target))
        }
        UiNode::Calendar(calendar) => calendar.id.as_deref() == Some(target),
        UiNode::Pagination(pager) => pager.id.as_deref() == Some(target),
        UiNode::List(list) => list.id.as_deref() == Some(target),
        UiNode::TextInput(input) => input.id == target,
        UiNode::NumberInput(input) => input.id == target,
        UiNode::Slider(slider) => slider.id == target,
        UiNode::Select(select) => select.id == target,
        UiNode::PathInput(input) => input.id == target,
        UiNode::Checkbox(input) | UiNode::Toggle(input) => input.id == target,
        UiNode::ListEditor(list) => list.id == target,
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonNode {
    #[serde(default)]
    pub id: Option<String>,
    pub label: String,
    pub action: Option<String>,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub disabled: bool,
}

impl ButtonNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.label.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "button label is empty".into(),
            });
        }
        // `select:<section>` is the legacy host-navigation shorthand. Every
        // Python-directed click is correlated through an application ID.
        if self
            .action
            .as_deref()
            .is_some_and(|action| !action.starts_with("select:"))
            && self.id.as_deref().is_none_or(str::is_empty)
        {
            return Err(UiIrError::InvalidPatch {
                message: "interactive button requires a stable id".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BadgeNode {
    #[serde(default)]
    pub id: Option<String>,
    pub label: String,
    #[serde(default = "default_tone")]
    pub tone: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricNode {
    #[serde(default)]
    pub id: Option<String>,
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressNode {
    #[serde(default)]
    pub id: Option<String>,
    pub value: f32,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpinnerNode {
    #[serde(default)]
    pub id: Option<String>,
    pub label: Option<String>,
}

fn default_thinking_orb_size() -> f32 {
    96.0
}

fn default_thinking_orb_points() -> f32 {
    256.0
}

fn default_thinking_orb_speed() -> f32 {
    0.5
}

fn default_thinking_orb_dot_scale() -> f64 {
    1.0
}

fn default_thinking_orb_dot_color() -> String {
    "#60a5fa".into()
}

/// Animated dotted-sphere status indicator rendered by the native
/// `gpui-ui-kit` `ThinkingOrb` component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThinkingOrbNode {
    pub id: String,
    pub state: String,
    #[serde(default = "default_thinking_orb_size")]
    pub size: f32,
    #[serde(default = "default_thinking_orb_points")]
    pub points_per_sphere: f32,
    #[serde(default = "default_thinking_orb_speed")]
    pub speed: f32,
    #[serde(default = "default_thinking_orb_dot_scale")]
    pub dot_scale: f64,
    #[serde(default = "default_thinking_orb_dot_color")]
    pub dot_color: String,
    #[serde(default)]
    pub paused: bool,
    pub aria_label: Option<String>,
}

impl ThinkingOrbNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "thinking orb id must not be empty".into(),
            });
        }
        if !matches!(
            self.state.as_str(),
            "working"
                | "searching"
                | "solving"
                | "listening"
                | "connecting"
                | "weaving"
                | "composing"
                | "breathing"
                | "shaping"
        ) {
            return Err(UiIrError::InvalidPatch {
                message: format!("unknown thinking orb state {:?}", self.state),
            });
        }
        if !self.size.is_finite()
            || self.size <= 0.0
            || !self.points_per_sphere.is_finite()
            || self.points_per_sphere <= 0.0
            || !self.speed.is_finite()
            || self.speed < 0.0
            || !self.dot_scale.is_finite()
            || self.dot_scale <= 0.0
        {
            return Err(UiIrError::InvalidPatch {
                message: format!("thinking orb {:?} has invalid numeric properties", self.id),
            });
        }
        let color = self.dot_color.strip_prefix('#').unwrap_or(&self.dot_color);
        if !matches!(color.len(), 6 | 8) || !color.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(UiIrError::InvalidPatch {
                message: "thinking orb dot_color must be #RRGGBB or #RRGGBBAA".into(),
            });
        }
        Ok(())
    }
}

/// Native navigation breadcrumbs.  Items use application-stable IDs so the
/// host can return semantic navigation events without exposing pointer data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreadcrumbItemNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub href: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreadcrumbsNode {
    pub id: String,
    #[serde(default)]
    pub items: Vec<BreadcrumbItemNode>,
    #[serde(default = "default_breadcrumb_separator")]
    pub separator: String,
    #[serde(default)]
    pub action: Option<String>,
}

fn default_breadcrumb_separator() -> String {
    "chevron".into()
}

impl BreadcrumbsNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() || self.items.is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "breadcrumbs require an id and at least one item".into(),
            });
        }
        if !matches!(self.separator.as_str(), "slash" | "chevron" | "dot") {
            return Err(UiIrError::InvalidPatch {
                message: "breadcrumbs have an unsupported separator".into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        if self.items.iter().any(|item| {
            item.id.trim().is_empty() || item.label.trim().is_empty() || !ids.insert(&item.id)
        }) {
            return Err(UiIrError::InvalidPatch {
                message: "breadcrumb item IDs and labels must be unique and non-empty".into(),
            });
        }
        Ok(())
    }
}

/// Native contextual feedback. Close events are correlated to the declared
/// alert ID and never leak raw window handles into the Python session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlertNode {
    pub id: String,
    pub message: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_alert_variant")]
    pub variant: String,
    #[serde(default)]
    pub closeable: bool,
    #[serde(default)]
    pub action: Option<String>,
}

fn default_alert_variant() -> String {
    "info".into()
}

impl AlertNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() || self.message.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "alert requires a stable id and non-empty message".into(),
            });
        }
        if !matches!(
            self.variant.as_str(),
            "info" | "success" | "warning" | "error"
        ) {
            return Err(UiIrError::InvalidPatch {
                message: "alert has an unsupported variant".into(),
            });
        }
        if self.action.is_some() && !self.closeable {
            return Err(UiIrError::InvalidPatch {
                message: "an alert action requires a closeable alert".into(),
            });
        }
        Ok(())
    }
}

/// A native non-blocking feedback item. The host owns visual rendering and
/// accessibility announcement; Python only receives an explicit close event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToastNode {
    pub id: String,
    pub message: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_alert_variant")]
    pub variant: String,
    #[serde(default = "default_true")]
    pub closeable: bool,
    #[serde(default)]
    pub duration_secs: Option<f32>,
    #[serde(default)]
    pub action: Option<String>,
}

fn default_true() -> bool {
    true
}

impl ToastNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() || self.message.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "toast requires a stable id and non-empty message".into(),
            });
        }
        if !matches!(
            self.variant.as_str(),
            "info" | "success" | "warning" | "error"
        ) {
            return Err(UiIrError::InvalidPatch {
                message: "toast has an unsupported variant".into(),
            });
        }
        if self
            .duration_secs
            .is_some_and(|duration| !duration.is_finite() || duration <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "toast duration must be positive and finite".into(),
            });
        }
        if self.action.is_some() && !self.closeable {
            return Err(UiIrError::InvalidPatch {
                message: "a toast action requires a closeable toast".into(),
            });
        }
        Ok(())
    }
}

/// Native hover/focus tooltip around exactly one retained child. The host owns
/// timing and placement, so pointer-rate hover state never crosses the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TooltipNode {
    pub id: String,
    pub content: String,
    #[serde(default = "default_tooltip_placement")]
    pub placement: String,
    #[serde(default = "default_tooltip_delay")]
    pub delay_ms: u32,
    #[serde(default)]
    pub show: Option<bool>,
    pub child: Box<UiNode>,
}

fn default_tooltip_placement() -> String {
    "top".into()
}

fn default_tooltip_delay() -> u32 {
    200
}

impl TooltipNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() || self.content.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "tooltip requires a stable id and non-empty content".into(),
            });
        }
        if !matches!(self.placement.as_str(), "top" | "bottom" | "left" | "right") {
            return Err(UiIrError::InvalidPatch {
                message: "tooltip has an unsupported placement".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        self.child.validate()
    }
}

/// Host-rendered empty-state presentation, optionally with one declarative
/// action element such as a Python-directed button.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmptyStateNode {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub action: Option<Box<UiNode>>,
}

impl EmptyStateNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.title.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "empty state title is empty".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        if let Some(action) = &self.action {
            action.validate()?;
        }
        Ok(())
    }
}

/// Retained native dialog with typed content/footer slots. Backdrop, escape,
/// focus restoration and modal accessibility are owned by gpui-ui-kit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogNode {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_dialog_size")]
    pub size: String,
    #[serde(default)]
    pub content: Vec<UiNode>,
    #[serde(default)]
    pub footer: Vec<UiNode>,
    #[serde(default = "default_true")]
    pub show_close_button: bool,
    #[serde(default = "default_true")]
    pub close_on_backdrop: bool,
    #[serde(default)]
    pub close_action: Option<String>,
}

fn default_dialog_size() -> String {
    "md".into()
}

impl DialogNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "dialog id is empty".into(),
            });
        }
        if !matches!(self.size.as_str(), "sm" | "md" | "lg" | "xl" | "full") {
            return Err(UiIrError::InvalidPatch {
                message: "dialog has an unsupported size".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        for child in self.content.iter().chain(self.footer.iter()) {
            child.validate()?;
        }
        Ok(())
    }
}

/// Native confirmation dialog; keyboard dismissal and focus restoration remain
/// host-owned while Python receives typed confirm or cancel actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfirmDialogNode {
    pub id: String,
    pub message: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_confirm_variant")]
    pub variant: String,
    #[serde(default = "default_confirm_label")]
    pub confirm_label: String,
    #[serde(default = "default_cancel_label")]
    pub cancel_label: String,
    #[serde(default)]
    pub confirm_action: Option<String>,
    #[serde(default)]
    pub cancel_action: Option<String>,
}

fn default_confirm_variant() -> String {
    "default".into()
}
fn default_confirm_label() -> String {
    "Confirm".into()
}
fn default_cancel_label() -> String {
    "Cancel".into()
}

impl ConfirmDialogNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || self.message.trim().is_empty()
            || self.confirm_label.trim().is_empty()
            || self.cancel_label.trim().is_empty()
            || !matches!(self.variant.as_str(), "default" | "destructive" | "warning")
        {
            return Err(UiIrError::InvalidPatch {
                message:
                    "confirmation dialog requires an ID, message, labels, and supported variant"
                        .into(),
            });
        }
        Ok(())
    }
}

/// Inline native menu with semantic selection and normalized keyboard events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuNode {
    pub id: String,
    #[serde(default)]
    pub items: Vec<MenuItemNode>,
    #[serde(default = "default_context_menu_width")]
    pub min_width: f32,
    #[serde(default)]
    pub focused_index: Option<usize>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub close_action: Option<String>,
    #[serde(default)]
    pub focus_action: Option<String>,
}

impl MenuNode {
    fn validate(&self) -> Result<(), UiIrError> {
        ContextMenuNode {
            id: self.id.clone(),
            items: self.items.clone(),
            position: [0.0, 0.0],
            min_width: self.min_width,
            focused_index: self.focused_index,
            action: self.action.clone(),
            close_action: self.close_action.clone(),
            focus_action: self.focus_action.clone(),
        }
        .validate()
    }
}

/// Typed top-level menu bar and child menus. The active menu is application
/// state; host pointer and keyboard interactions emit semantic IDs only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuBarItemNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub items: Vec<MenuItemNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuBarNode {
    pub id: String,
    #[serde(default)]
    pub items: Vec<MenuBarItemNode>,
    #[serde(default)]
    pub active_menu: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub toggle_action: Option<String>,
}

impl MenuBarNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() || self.items.is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "menu bar requires an ID and at least one menu".into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for item in &self.items {
            if item.id.trim().is_empty() || item.label.trim().is_empty() || !ids.insert(&item.id) {
                return Err(UiIrError::InvalidPatch {
                    message: "menu bar IDs and labels must be unique and non-empty".into(),
                });
            }
            let mut item_ids = std::collections::HashSet::new();
            for menu_item in &item.items {
                menu_item.validate()?;
                if !menu_item.separator && !item_ids.insert(&menu_item.id) {
                    return Err(UiIrError::InvalidPatch {
                        message: "menu sibling IDs must be unique".into(),
                    });
                }
            }
        }
        if self
            .active_menu
            .as_ref()
            .is_some_and(|active| !ids.contains(active))
        {
            return Err(UiIrError::InvalidPatch {
                message: "active menu is not declared by this menu bar".into(),
            });
        }
        Ok(())
    }
}

/// Edge the retained shell sidebar hugs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppShellSidebarSide {
    #[default]
    Left,
    Right,
}

/// Retained application frame with header, sidebar, content, and footer slots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppShellNode {
    pub id: String,
    #[serde(default)]
    pub sidebar_side: AppShellSidebarSide,
    #[serde(default)]
    pub header: Option<Box<UiNode>>,
    #[serde(default)]
    pub sidebar: Option<Box<UiNode>>,
    #[serde(default)]
    pub content: Option<Box<UiNode>>,
    #[serde(default)]
    pub footer: Option<Box<UiNode>>,
}

impl AppShellNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "app shell requires a stable ID".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        for child in [&self.header, &self.sidebar, &self.content, &self.footer]
            .into_iter()
            .flatten()
        {
            child.validate()?;
        }
        Ok(())
    }
}

/// One link in a retained top navigation bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopNavItemNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub disabled: bool,
}

/// Retained top navigation bar with brand, items, and one select action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopNavNode {
    pub id: String,
    #[serde(default)]
    pub brand: Option<String>,
    #[serde(default)]
    pub items: Vec<TopNavItemNode>,
    #[serde(default)]
    pub action: Option<String>,
}

impl TopNavNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "top nav requires a stable ID".into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for item in &self.items {
            if item.id.trim().is_empty() || item.label.trim().is_empty() || !ids.insert(&item.id) {
                return Err(UiIrError::InvalidPatch {
                    message: "top nav IDs and labels must be unique and non-empty".into(),
                });
            }
        }
        Ok(())
    }
}

/// One tab in a retained mobile navigation bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobileNavItemNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
}

/// Retained mobile bottom tab bar with parent-owned selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobileNavNode {
    pub id: String,
    #[serde(default)]
    pub items: Vec<MobileNavItemNode>,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
}

impl MobileNavNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() || self.items.is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "mobile nav requires an ID and at least one tab".into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for item in &self.items {
            if item.id.trim().is_empty() || item.label.trim().is_empty() || !ids.insert(&item.id) {
                return Err(UiIrError::InvalidPatch {
                    message: "mobile nav IDs and labels must be unique and non-empty".into(),
                });
            }
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| !ids.contains(selected))
        {
            return Err(UiIrError::InvalidPatch {
                message: "selected tab is not declared by this mobile nav".into(),
            });
        }
        Ok(())
    }
}

/// Retained date range field showing start/end bounds without range selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DateRangeInputNode {
    pub id: String,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub clearable: bool,
    #[serde(default)]
    pub action: Option<String>,
}

impl DateRangeInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "date range input requires a stable ID".into(),
            });
        }
        for bound in [self.start.as_ref(), self.end.as_ref()]
            .into_iter()
            .flatten()
        {
            if !is_ymd_date(bound) {
                return Err(UiIrError::InvalidPatch {
                    message: "date range bounds must use YYYY-MM-DD".into(),
                });
            }
        }
        if let (Some(start), Some(end)) = (self.start.as_ref(), self.end.as_ref())
            && start > end
        {
            return Err(UiIrError::InvalidPatch {
                message: "date range start must not fall after the end".into(),
            });
        }
        Ok(())
    }
}

/// Retained clock-time field showing an `HH:MM` value without time selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeInputNode {
    pub id: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub clearable: bool,
    #[serde(default)]
    pub action: Option<String>,
}

impl TimeInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "time input requires a stable ID".into(),
            });
        }
        if let Some(value) = self.value.as_ref()
            && !is_hm_time(value)
        {
            return Err(UiIrError::InvalidPatch {
                message: "time input value must use HH:MM".into(),
            });
        }
        Ok(())
    }
}

/// Retained date-time field showing date and time parts without selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DateTimeInputNode {
    pub id: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub time: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub clearable: bool,
    #[serde(default)]
    pub action: Option<String>,
}

impl DateTimeInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "date time input requires a stable ID".into(),
            });
        }
        if let Some(date) = self.date.as_ref()
            && !is_ymd_date(date)
        {
            return Err(UiIrError::InvalidPatch {
                message: "date time date part must use YYYY-MM-DD".into(),
            });
        }
        if let Some(time) = self.time.as_ref()
            && !is_hm_time(time)
        {
            return Err(UiIrError::InvalidPatch {
                message: "date time time part must use HH:MM".into(),
            });
        }
        Ok(())
    }
}

/// One retained chat transcript entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessageNode {
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub role: String,
}

impl ChatMessageNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if !matches!(self.role.as_str(), "user" | "assistant" | "system") {
            return Err(UiIrError::InvalidPatch {
                message: "chat message role must be user, assistant, or system".into(),
            });
        }
        if self.body.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "chat message body is empty".into(),
            });
        }
        Ok(())
    }
}

/// Retained conversation transcript with role-based bubbles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatNode {
    pub id: String,
    #[serde(default)]
    pub messages: Vec<ChatMessageNode>,
}

impl ChatNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "chat requires a stable ID".into(),
            });
        }
        for message in &self.messages {
            message.validate()?;
        }
        Ok(())
    }
}

/// Retained Markdown source rendered into blocks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkdownNode {
    #[serde(default)]
    pub id: Option<String>,
    pub source: String,
}

impl MarkdownNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.source.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "markdown source is empty".into(),
            });
        }
        Ok(())
    }
}

/// Retained quotation with an optional citation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockquoteNode {
    #[serde(default)]
    pub id: Option<String>,
    pub quote: String,
    #[serde(default)]
    pub cite: Option<String>,
}

impl BlockquoteNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.quote.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "blockquote quote is empty".into(),
            });
        }
        Ok(())
    }
}

/// One titled slide inside a carousel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarouselSlideNode {
    pub title: String,
    #[serde(default)]
    pub body: String,
}

impl CarouselSlideNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.title.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "carousel slide title is empty".into(),
            });
        }
        Ok(())
    }
}

/// Retained slide rotation with a parent-owned index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarouselNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub slides: Vec<CarouselSlideNode>,
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub change_action: Option<String>,
}

impl CarouselNode {
    fn validate(&self) -> Result<(), UiIrError> {
        for slide in &self.slides {
            slide.validate()?;
        }
        Ok(())
    }
}

/// Retained card with selected state and click activation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectableCardNode {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub action: Option<String>,
}

impl SelectableCardNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.title.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "selectable card title is empty".into(),
            });
        }
        Ok(())
    }
}

/// Retained source reference with attribution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CitationNode {
    #[serde(default)]
    pub id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub variant: Option<String>,
}

impl CitationNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.text.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "citation text is empty".into(),
            });
        }
        if let Some(variant) = &self.variant
            && !matches!(variant.as_str(), "inline" | "block")
        {
            return Err(UiIrError::InvalidPatch {
                message: "citation variant must be inline or block".into(),
            });
        }
        Ok(())
    }
}

/// Retained muted time label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimestampNode {
    #[serde(default)]
    pub id: Option<String>,
    pub text: String,
}

impl TimestampNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.text.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "timestamp text is empty".into(),
            });
        }
        Ok(())
    }
}

/// One label/value row inside a metadata list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetadataEntryNode {
    pub label: String,
    #[serde(default)]
    pub value: String,
}

impl MetadataEntryNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.label.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "metadata entry label is empty".into(),
            });
        }
        Ok(())
    }
}

/// Retained label/value detail list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetadataListNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub entries: Vec<MetadataEntryNode>,
}

impl MetadataListNode {
    fn validate(&self) -> Result<(), UiIrError> {
        for entry in &self.entries {
            entry.validate()?;
        }
        Ok(())
    }
}

/// Retained file picker trigger row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileInputNode {
    pub id: String,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub accept: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub action: Option<String>,
}

impl FileInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "file input requires a stable ID".into(),
            });
        }
        Ok(())
    }
}

/// Retained multi-value token editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenizerNode {
    pub id: String,
    #[serde(default)]
    pub tokens: Vec<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub action: Option<String>,
}

impl TokenizerNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "tokenizer requires a stable ID".into(),
            });
        }
        Ok(())
    }
}

/// Retained field wrapper with one control slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub child: Option<Box<UiNode>>,
}

impl FieldNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if let Some(child) = &self.child {
            child.validate()?;
        }
        Ok(())
    }
}

/// Retained validation message with severity styling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldStatusNode {
    #[serde(default)]
    pub id: Option<String>,
    pub message: String,
    #[serde(default)]
    pub variant: Option<String>,
}

impl FieldStatusNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.message.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "field status message is empty".into(),
            });
        }
        if let Some(variant) = self.variant.as_deref()
            && !matches!(variant, "info" | "success" | "warning" | "error")
        {
            return Err(UiIrError::InvalidPatch {
                message: "field status variant must be info, success, warning, or error".into(),
            });
        }
        Ok(())
    }
}

/// Retained loading placeholder reserving content shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkeletonNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
}

impl SkeletonNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if let Some(variant) = self.variant.as_deref()
            && !matches!(variant, "text" | "rectangular" | "circular")
        {
            return Err(UiIrError::InvalidPatch {
                message: "skeleton variant must be text, rectangular, or circular".into(),
            });
        }
        if let Some(size) = self.size.as_deref()
            && !matches!(size, "sm" | "md" | "lg")
        {
            return Err(UiIrError::InvalidPatch {
                message: "skeleton size must be sm, md, or lg".into(),
            });
        }
        for dimension in [self.width, self.height].into_iter().flatten() {
            if dimension.is_nan() || dimension <= 0.0 {
                return Err(UiIrError::InvalidPatch {
                    message: "skeleton dimensions must be positive".into(),
                });
            }
        }
        Ok(())
    }
}

/// Retained display-only image overlay with a caption.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightboxNode {
    #[serde(default)]
    pub id: Option<String>,
    pub src: String,
    #[serde(default)]
    pub alt: String,
    #[serde(default)]
    pub caption: Option<String>,
}

impl LightboxNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.src.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "lightbox src is empty".into(),
            });
        }
        Ok(())
    }
}

/// Retained text-only card shown next to a target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoverCardNode {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub placement: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
}

impl HoverCardNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.title.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "hover card title is empty".into(),
            });
        }
        if let Some(placement) = self.placement.as_deref()
            && !matches!(placement, "top" | "bottom" | "left" | "right")
        {
            return Err(UiIrError::InvalidPatch {
                message: "hover card placement must be top, bottom, left, or right".into(),
            });
        }
        if let Some(size) = self.size.as_deref()
            && !matches!(size, "sm" | "md" | "lg")
        {
            return Err(UiIrError::InvalidPatch {
                message: "hover card size must be sm, md, or lg".into(),
            });
        }
        Ok(())
    }
}

/// Retained minimal overlay container with owned children.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub children: Vec<UiNode>,
    #[serde(default = "default_true")]
    pub show_backdrop: bool,
}

impl LayerNode {
    fn validate(&self) -> Result<(), UiIrError> {
        for child in &self.children {
            child.validate()?;
        }
        Ok(())
    }
}

/// Retained month-grid calendar with an optional selection and bounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarNode {
    #[serde(default)]
    pub id: Option<String>,
    pub year: i32,
    pub month: u8,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub min: Option<String>,
    #[serde(default)]
    pub max: Option<String>,
    #[serde(default)]
    pub select_action: Option<String>,
}

impl CalendarNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if !(1..=9999).contains(&self.year) || !(1..=12).contains(&self.month) {
            return Err(UiIrError::InvalidPatch {
                message: "calendar needs a year 1-9999 and a month 1-12".into(),
            });
        }
        for date in [&self.selected, &self.min, &self.max].into_iter().flatten() {
            if !is_ymd_date(date) {
                return Err(UiIrError::InvalidPatch {
                    message: "calendar dates must use YYYY-MM-DD".into(),
                });
            }
        }
        Ok(())
    }
}

/// Retained page-button control for long result sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaginationNode {
    #[serde(default)]
    pub id: Option<String>,
    pub page: usize,
    pub total_pages: usize,
    #[serde(default = "default_pagination_siblings")]
    pub siblings: usize,
    #[serde(default)]
    pub change_action: Option<String>,
}

fn default_pagination_siblings() -> usize {
    1
}

impl PaginationNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.total_pages < 1 || self.page < 1 || self.page > self.total_pages {
            return Err(UiIrError::InvalidPatch {
                message: "pagination needs total_pages >= 1 with 1 <= page <= total".into(),
            });
        }
        Ok(())
    }
}

/// One retained list row: stable id, label, and optional description.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListItemNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub disabled: bool,
}

/// Retained static selectable row list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListNode {
    #[serde(default)]
    pub id: Option<String>,
    pub items: Vec<ListItemNode>,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub select_action: Option<String>,
}

impl ListNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.items.is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "list needs at least one row".into(),
            });
        }
        for item in &self.items {
            if item.id.trim().is_empty() || item.label.trim().is_empty() {
                return Err(UiIrError::InvalidPatch {
                    message: "list rows need non-blank ids and labels".into(),
                });
            }
        }
        Ok(())
    }
}

/// Whether `value` looks like a `HH:MM` clock time.
fn is_hm_time(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return false;
    }
    if !(bytes[0..2].iter().all(u8::is_ascii_digit) && bytes[3..5].iter().all(u8::is_ascii_digit)) {
        return false;
    }
    let hour: u32 = value[0..2].parse().unwrap_or(24);
    let minute: u32 = value[3..5].parse().unwrap_or(60);
    hour <= 23 && minute <= 59
}

/// Whether `value` looks like a `YYYY-MM-DD` calendar date.
fn is_ymd_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let day: u32 = value[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// One semantic item in a native menu or context menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuItemNode {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub checkbox: bool,
    #[serde(default)]
    pub checked: bool,
    #[serde(default)]
    pub danger: bool,
    #[serde(default)]
    pub separator: bool,
    #[serde(default)]
    pub children: Vec<MenuItemNode>,
}

impl MenuItemNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.separator {
            if !self.id.is_empty() || !self.label.is_empty() || !self.children.is_empty() {
                return Err(UiIrError::InvalidPatch {
                    message: "menu separators cannot have an ID, label, or children".into(),
                });
            }
            return Ok(());
        }
        if self.id.trim().is_empty() || self.label.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "menu items require a stable ID and label".into(),
            });
        }
        if self.checked && !self.checkbox {
            return Err(UiIrError::InvalidPatch {
                message: "only checkbox menu items can be checked".into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for child in &self.children {
            child.validate()?;
            if !child.separator && !ids.insert(&child.id) {
                return Err(UiIrError::InvalidPatch {
                    message: "menu sibling IDs must be unique".into(),
                });
            }
        }
        Ok(())
    }
}

/// Retained host-native context menu. Pointer coordinates and focus stay in
/// Rust; Python receives only semantic item, close, and focus events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextMenuNode {
    pub id: String,
    #[serde(default)]
    pub items: Vec<MenuItemNode>,
    #[serde(default)]
    pub position: [f32; 2],
    #[serde(default = "default_context_menu_width")]
    pub min_width: f32,
    #[serde(default)]
    pub focused_index: Option<usize>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub close_action: Option<String>,
    #[serde(default)]
    pub focus_action: Option<String>,
}

fn default_context_menu_width() -> f32 {
    180.0
}

impl ContextMenuNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || self.items.is_empty()
            || !self.min_width.is_finite()
            || self.min_width <= 0.0
            || self.position.iter().any(|value| !value.is_finite())
        {
            return Err(UiIrError::InvalidPatch {
                message: "context menu requires an ID, items, finite position, and positive width"
                    .into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for item in &self.items {
            item.validate()?;
            if !item.separator && !ids.insert(&item.id) {
                return Err(UiIrError::InvalidPatch {
                    message: "menu sibling IDs must be unique".into(),
                });
            }
        }
        if self
            .focused_index
            .is_some_and(|index| index >= self.items.len())
        {
            return Err(UiIrError::InvalidPatch {
                message: "context menu focused index is out of range".into(),
            });
        }
        Ok(())
    }
}

/// Anchored native popover with explicit trigger and content slots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopoverNode {
    pub id: String,
    pub trigger: Box<UiNode>,
    #[serde(default)]
    pub content: Vec<UiNode>,
    #[serde(default = "default_popover_placement")]
    pub placement: String,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default = "default_true")]
    pub show_backdrop: bool,
    #[serde(default)]
    pub close_action: Option<String>,
}

fn default_popover_placement() -> String {
    "bottom".into()
}

impl PopoverNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || !matches!(
                self.placement.as_str(),
                "top"
                    | "bottom"
                    | "left"
                    | "right"
                    | "top_start"
                    | "top_end"
                    | "bottom_start"
                    | "bottom_end"
            )
            || self
                .width
                .is_some_and(|width| !width.is_finite() || width <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "popover requires an ID, supported placement, and positive finite width"
                    .into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        self.trigger.validate()?;
        for child in &self.content {
            child.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabsNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub active: usize,
    pub action: Option<String>,
}

impl TabsNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.items.iter().any(|item| item.trim().is_empty())
            || (!self.items.is_empty() && self.active >= self.items.len())
        {
            return Err(UiIrError::InvalidPatch {
                message: "tabs have an invalid active index or empty label".into(),
            });
        }
        if self.action.is_some() && self.id.as_deref().is_none_or(str::is_empty) {
            return Err(UiIrError::InvalidPatch {
                message: "interactive tabs require a stable id".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepperNode {
    pub id: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub disabled_steps: Vec<usize>,
    pub action: Option<String>,
}

impl StepperNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() || self.steps.is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "stepper requires an id and at least one step".into(),
            });
        }
        if self.active >= self.steps.len()
            || self.steps.iter().any(|step| step.trim().is_empty())
            || self
                .disabled_steps
                .iter()
                .any(|index| *index >= self.steps.len())
        {
            return Err(UiIrError::InvalidPatch {
                message: "stepper has invalid active, label, or disabled step".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccordionItemNode {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub children: Vec<UiNode>,
    #[serde(default)]
    pub disabled: bool,
    pub trailing: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccordionNode {
    pub id: String,
    #[serde(default)]
    pub items: Vec<AccordionItemNode>,
    #[serde(default)]
    pub expanded: Vec<String>,
    #[serde(default)]
    pub multiple: bool,
    pub action: Option<String>,
}

impl AccordionNode {
    fn validate_self(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "accordion id is empty".into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for item in &self.items {
            if item.id.trim().is_empty() || item.title.trim().is_empty() || !ids.insert(&item.id) {
                return Err(UiIrError::InvalidPatch {
                    message: "accordion item IDs and titles must be unique and non-empty".into(),
                });
            }
        }
        if !self.multiple && self.expanded.len() > 1 {
            return Err(UiIrError::InvalidPatch {
                message: "single accordion may only expand one item".into(),
            });
        }
        if self.expanded.iter().any(|id| !ids.contains(id)) {
            return Err(UiIrError::InvalidPatch {
                message: "accordion expanded item does not exist".into(),
            });
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), UiIrError> {
        self.validate_self()?;
        for item in &self.items {
            for child in &item.children {
                child.validate()?;
            }
        }
        Ok(())
    }
}

/// Reorderable application-owned rows, for frequency/evaluation-point editors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListEditorNode {
    pub id: String,
    pub label: Option<String>,
    #[serde(default)]
    pub rows: Vec<ListEditorRow>,
    pub add_action: Option<String>,
    pub remove_action: Option<String>,
    pub reorder_action: Option<String>,
    pub add_label: Option<String>,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListEditorRow {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub value: Value,
    pub validation: Option<ValidationState>,
    #[serde(default)]
    pub disabled: bool,
}

impl ListEditorNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "list editor id is empty".into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for row in &self.rows {
            if row.id.trim().is_empty() || row.label.trim().is_empty() || !ids.insert(&row.id) {
                return Err(UiIrError::InvalidPatch {
                    message: "list editor rows need unique non-empty IDs and labels".into(),
                });
            }
        }
        Ok(())
    }
}

/// Presentation-neutral validation shown by native form controls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationState {
    pub severity: String,
    pub message: String,
}

/// Common declarative form presentation. Values remain Python-owned; the
/// optional default is metadata for reset/migration UIs, not host state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormControlProps {
    pub help: Option<String>,
    pub default_value: Option<Value>,
    #[serde(default = "default_visible")]
    pub visible: bool,
    pub width: Option<f32>,
}

fn default_visible() -> bool {
    true
}

impl FormControlProps {
    fn validate(&self) -> Result<(), UiIrError> {
        if self
            .width
            .is_some_and(|width| !width.is_finite() || width <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "form control width must be positive and finite".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextInputNode {
    pub id: String,
    #[serde(default)]
    pub value: String,
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub action: Option<String>,
    pub commit_action: Option<String>,
    pub selection_action: Option<String>,
    #[serde(default)]
    pub password: bool,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub required: bool,
    pub validation: Option<ValidationState>,
    #[serde(flatten)]
    pub presentation: FormControlProps,
}

impl TextInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        self.presentation.validate()?;
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form node id is empty".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NumberInputNode {
    pub id: String,
    /// A string is accepted for invalid intermediate editor text, while JSON
    /// numbers provide the normal committed representation.
    pub value: Value,
    pub label: Option<String>,
    pub unit: Option<String>,
    #[serde(rename = "min")]
    pub minimum: Option<f64>,
    #[serde(rename = "max")]
    pub maximum: Option<f64>,
    pub step: Option<f64>,
    pub precision: Option<u8>,
    pub action: Option<String>,
    pub commit_action: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub required: bool,
    pub validation: Option<ValidationState>,
    #[serde(flatten)]
    pub presentation: FormControlProps,
}

impl NumberInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        self.presentation.validate()?;
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form node id is empty".into(),
            });
        }
        if let (Some(minimum), Some(maximum)) = (self.minimum, self.maximum)
            && minimum > maximum
        {
            return Err(UiIrError::InvalidPatch {
                message: "number input minimum exceeds maximum".into(),
            });
        }
        if self
            .step
            .is_some_and(|step| !step.is_finite() || step <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "number input step must be positive and finite".into(),
            });
        }
        Ok(())
    }
}

/// A continuous numeric control. `action` is emitted while dragging and
/// `commit_action` is emitted once when the pointer is released.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SliderNode {
    pub id: String,
    pub value: f32,
    pub label: Option<String>,
    #[serde(rename = "min")]
    pub minimum: f32,
    #[serde(rename = "max")]
    pub maximum: f32,
    pub step: Option<f32>,
    pub action: Option<String>,
    pub commit_action: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub show_value: bool,
    #[serde(flatten)]
    pub presentation: FormControlProps,
}

/// Shared declaration for native audio controls. Pointer-rate interaction
/// stays in Rust; `action` emits previews and `commit_action` emits releases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioControlNode {
    pub id: String,
    pub value: f64,
    #[serde(rename = "min", default)]
    pub minimum: f64,
    #[serde(rename = "max", default = "default_audio_maximum")]
    pub maximum: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default = "default_audio_control_size")]
    pub size: String,
    #[serde(default = "default_audio_scale")]
    pub scale: String,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub muted: bool,
    pub peak: Option<f64>,
    #[serde(default)]
    pub with_ticks: bool,
    pub action: Option<String>,
    pub commit_action: Option<String>,
    pub mute_action: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub aria_label: Option<String>,
}

fn default_audio_maximum() -> f64 {
    1.0
}

fn default_audio_control_size() -> String {
    "md".into()
}

fn default_audio_scale() -> String {
    "linear".into()
}

impl AudioControlNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || !self.value.is_finite()
            || !self.minimum.is_finite()
            || !self.maximum.is_finite()
            || self.maximum <= self.minimum
            || self.value < self.minimum
            || self.value > self.maximum
            || self.peak.is_some_and(|value| !value.is_finite())
            || self
                .width
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
            || self
                .height
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: format!("audio control {:?} has invalid bounds or value", self.id),
            });
        }
        if !matches!(self.size.as_str(), "xs" | "sm" | "md" | "lg")
            || !matches!(self.scale.as_str(), "linear" | "logarithmic")
            || self.action.as_deref().is_some_and(str::is_empty)
            || self.commit_action.as_deref().is_some_and(str::is_empty)
            || self.mute_action.as_deref().is_some_and(str::is_empty)
        {
            return Err(UiIrError::InvalidPatch {
                message: format!("audio control {:?} has invalid options", self.id),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMeterNode {
    pub id: String,
    #[serde(default)]
    pub levels: Vec<f64>,
    #[serde(default)]
    pub peaks: Vec<f64>,
    #[serde(default)]
    pub channel_names: Vec<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Optional host-owned binary stream; embedded values remain a first-frame fallback.
    pub stream_id: Option<String>,
}

impl AudioMeterNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || (self.levels.is_empty() && self.stream_id.is_none())
            || self.stream_id.as_deref().is_some_and(str::is_empty)
            || self.levels.iter().any(|value| !value.is_finite())
            || self.peaks.iter().any(|value| !value.is_finite())
            || (!self.peaks.is_empty() && self.peaks.len() != self.levels.len())
            || (!self.channel_names.is_empty()
                && !self.levels.is_empty()
                && self.channel_names.len() != self.levels.len())
            || self.channel_names.len() > crate::audio_stream::MAX_METER_CHANNELS
            || self
                .width
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
            || self
                .height
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: format!("audio meter {:?} has invalid channels", self.id),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioSpectrumNode {
    pub id: String,
    #[serde(default)]
    pub magnitudes: Vec<f32>,
    #[serde(default)]
    pub previous: Vec<f32>,
    #[serde(default = "default_spectrum_minimum")]
    pub minimum_frequency: f32,
    #[serde(default = "default_spectrum_maximum")]
    pub maximum_frequency: f32,
    #[serde(default = "default_spectrum_smoothing")]
    pub smoothing: f32,
    pub height: Option<f32>,
    pub bar_gap: Option<f32>,
    /// Optional host-owned binary stream; embedded values remain a first-frame fallback.
    pub stream_id: Option<String>,
}

fn default_spectrum_minimum() -> f32 {
    20.0
}
fn default_spectrum_maximum() -> f32 {
    20_000.0
}
fn default_spectrum_smoothing() -> f32 {
    0.8
}

impl AudioSpectrumNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || (self.magnitudes.is_empty() && self.stream_id.is_none())
            || self.stream_id.as_deref().is_some_and(str::is_empty)
            || self.magnitudes.iter().any(|value| !value.is_finite())
            || self.previous.iter().any(|value| !value.is_finite())
            || (!self.previous.is_empty() && self.previous.len() != self.magnitudes.len())
            || !self.minimum_frequency.is_finite()
            || !self.maximum_frequency.is_finite()
            || self.minimum_frequency <= 0.0
            || self.maximum_frequency <= self.minimum_frequency
            || !self.smoothing.is_finite()
            || !(0.0..=1.0).contains(&self.smoothing)
            || self
                .height
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
            || self
                .bar_gap
                .is_some_and(|value| !value.is_finite() || value < 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: format!("audio spectrum {:?} has invalid data", self.id),
            });
        }
        Ok(())
    }
}

impl SliderNode {
    fn validate(&self) -> Result<(), UiIrError> {
        self.presentation.validate()?;
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "slider id is empty".into(),
            });
        }
        if !self.value.is_finite() || !self.minimum.is_finite() || !self.maximum.is_finite() {
            return Err(UiIrError::InvalidPatch {
                message: "slider values must be finite".into(),
            });
        }
        if self.minimum > self.maximum {
            return Err(UiIrError::InvalidPatch {
                message: "slider minimum exceeds maximum".into(),
            });
        }
        if self
            .step
            .is_some_and(|step| !step.is_finite() || step <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "slider step must be positive and finite".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectOption {
    pub value: Value,
    pub label: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectNode {
    pub id: String,
    pub value: Value,
    #[serde(default)]
    pub options: Vec<SelectOption>,
    pub label: Option<String>,
    pub action: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(flatten)]
    pub presentation: FormControlProps,
}

/// Native RGB/HSL color editor. The value is a CSS-style 6/8 digit hex
/// string, while user interaction remains in the host's `ColorPickerView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorPickerNode {
    pub id: String,
    pub value: String,
    pub label: Option<String>,
    pub action: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(flatten)]
    pub presentation: FormControlProps,
}

impl ColorPickerNode {
    fn validate(&self) -> Result<(), UiIrError> {
        self.presentation.validate()?;
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form node id is empty".into(),
            });
        }
        let value = self.value.strip_prefix('#').unwrap_or(&self.value);
        if !matches!(value.len(), 6 | 8) || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(UiIrError::InvalidPatch {
                message: "color picker value must be #RRGGBB or #RRGGBBAA".into(),
            });
        }
        Ok(())
    }
}

/// A file-system path editor. The application remains authoritative for
/// domain validation; `must_exist` provides a useful native preflight for the
/// common open-file/open-directory cases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathInputNode {
    pub id: String,
    #[serde(default)]
    pub value: String,
    pub label: Option<String>,
    pub placeholder: Option<String>,
    #[serde(default = "default_path_input_mode")]
    pub mode: String,
    #[serde(default)]
    pub filters: Vec<PathFilter>,
    #[serde(default)]
    pub recent_values: Vec<String>,
    #[serde(default)]
    pub must_exist: bool,
    pub action: Option<String>,
    pub commit_action: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub required: bool,
    pub validation: Option<ValidationState>,
    #[serde(flatten)]
    pub presentation: FormControlProps,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathFilter {
    pub label: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

fn default_path_input_mode() -> String {
    "open_file".into()
}

impl PathInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        self.presentation.validate()?;
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form node id is empty".into(),
            });
        }
        if !matches!(self.mode.as_str(), "open_file" | "directory" | "save_file") {
            return Err(UiIrError::InvalidPatch {
                message: format!("path input mode {:?} is unsupported", self.mode),
            });
        }
        if self.filters.iter().any(|filter| {
            filter.label.trim().is_empty()
                || filter
                    .extensions
                    .iter()
                    .any(|extension| extension.trim().is_empty())
        }) {
            return Err(UiIrError::InvalidPatch {
                message: "path input filters need non-empty labels and extensions".into(),
            });
        }
        Ok(())
    }
}

impl SelectNode {
    fn validate(&self) -> Result<(), UiIrError> {
        self.presentation.validate()?;
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form node id is empty".into(),
            });
        }
        if self.options.is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "select needs at least one option".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BooleanInputNode {
    pub id: String,
    pub value: bool,
    #[serde(default)]
    pub indeterminate: bool,
    pub label: String,
    pub action: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(flatten)]
    pub presentation: FormControlProps,
}

impl BooleanInputNode {
    fn validate(&self) -> Result<(), UiIrError> {
        self.presentation.validate()?;
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "form node id is empty".into(),
            });
        }
        if self.indeterminate && self.label.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "indeterminate checkbox needs a label".into(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableNode {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub headers: Vec<String>,
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
    #[serde(default)]
    pub columns: Vec<TableColumn>,
    #[serde(default)]
    pub typed_rows: Vec<TableRow>,
    pub selected_row: Option<String>,
    pub selection_action: Option<String>,
    pub row_action: Option<String>,
    /// Application action notified when a stable table column is resized.
    pub resize_action: Option<String>,
    /// Application action invoked when a sortable column header is activated.
    pub sort_action: Option<String>,
    pub sort_column: Option<String>,
    #[serde(default = "default_sort_direction")]
    pub sort_direction: String,
    #[serde(default)]
    pub row_offset: usize,
    /// Application-controlled virtual window size. The renderer caps omitted
    /// values to a conservative default rather than rebuilding unbounded rows.
    pub row_limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableColumn {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub sortable: bool,
    pub width: Option<f32>,
    #[serde(default)]
    pub pinned: bool,
}

/// Table metadata bound to a revisioned dataset or dataset view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableV2Node {
    pub id: String,
    pub data: Value,
    pub columns: Vec<TableV2Column>,
    #[serde(default)]
    pub selection_mode: String,
    pub virtualize: TableVirtualize,
    #[serde(default)]
    pub selection_action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableV2Column {
    pub id: String,
    pub field: String,
    #[serde(default)]
    pub sortable: bool,
    #[serde(default)]
    pub min_width: Option<f32>,
    #[serde(default)]
    pub template: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableVirtualize {
    pub row_height: f32,
    pub overscan: usize,
}

impl TableV2Node {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || self.columns.is_empty()
            || !matches!(self.selection_mode.as_str(), "none" | "single" | "multiple")
            || !self.virtualize.row_height.is_finite()
            || self.virtualize.row_height <= 0.0
        {
            return Err(UiIrError::InvalidPatch {
                message:
                    "resource table requires ID, columns, selection mode, and positive row height"
                        .into(),
            });
        }
        let mut ids = std::collections::HashSet::new();
        for column in &self.columns {
            if column.id.trim().is_empty()
                || column.field.trim().is_empty()
                || !ids.insert(&column.id)
                || column
                    .min_width
                    .is_some_and(|width| !width.is_finite() || width <= 0.0)
            {
                return Err(UiIrError::InvalidPatch {
                    message:
                        "resource table columns require unique IDs, fields, and positive widths"
                            .into(),
                });
            }
        }
        if self.selection_action.as_deref().is_some_and(str::is_empty) {
            return Err(UiIrError::InvalidPatch {
                message: "resource table selection action cannot be empty".into(),
            });
        }
        if self.selection_mode != "none" {
            let source = match self.data.get("kind").and_then(Value::as_str) {
                Some("dataset") => &self.data,
                Some("dataset_view") => {
                    self.data
                        .get("dataset")
                        .ok_or_else(|| UiIrError::InvalidPatch {
                            message: "dataset view requires dataset descriptor".into(),
                        })?
                }
                _ => {
                    return Err(UiIrError::InvalidPatch {
                        message: "resource table selection requires a keyed dataset".into(),
                    });
                }
            };
            if source
                .get("key")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                return Err(UiIrError::InvalidPatch {
                    message: "resource table selection requires a stable dataset key".into(),
                });
            }
        }
        if self.data.get("kind").and_then(Value::as_str) == Some("array_data") {
            return Err(UiIrError::InvalidPatch {
                message: "resource tables require Dataset or DatasetView; ArrayData is not tabular"
                    .into(),
            });
        }
        validate_resource_source(&self.data)?;
        validate_dataset_view_operations(&self.data, true, true)?;
        validate_dataset_view_projection(
            &self.data,
            self.columns.iter().map(|column| column.field.as_str()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableRow {
    pub id: String,
    #[serde(default)]
    pub cells: Vec<Value>,
}

fn default_sort_direction() -> String {
    "ascending".into()
}

impl TableNode {
    fn validate(&self) -> Result<(), UiIrError> {
        let mut column_ids = std::collections::HashSet::new();
        for column in &self.columns {
            if column.id.trim().is_empty()
                || column.label.trim().is_empty()
                || !column_ids.insert(&column.id)
                || column
                    .width
                    .is_some_and(|width| !width.is_finite() || width <= 0.0)
            {
                return Err(UiIrError::InvalidPatch {
                    message: "table columns require unique IDs, labels, and positive finite widths"
                        .into(),
                });
            }
        }
        if !matches!(self.sort_direction.as_str(), "ascending" | "descending") {
            return Err(UiIrError::InvalidPatch {
                message: "table sort direction must be ascending or descending".into(),
            });
        }
        if (self.sort_action.is_some()
            || self.resize_action.is_some()
            || self.selection_action.is_some()
            || self.row_action.is_some())
            && self.id.as_deref().is_none_or(str::is_empty)
        {
            return Err(UiIrError::InvalidPatch {
                message: "interactive table requires a stable table id".into(),
            });
        }
        if self
            .sort_column
            .as_ref()
            .is_some_and(|id| !column_ids.contains(id))
        {
            return Err(UiIrError::InvalidPatch {
                message: "table sort column does not exist".into(),
            });
        }
        Ok(())
    }
}

/// Declarative chart metadata bound to a Dataset, `DatasetView`, or `ArrayData`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PxChartV2Node {
    pub chart: String,
    pub id: String,
    pub data: Value,
    pub lod: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub selection_action: Option<String>,
    #[serde(default)]
    pub viewport_action: Option<String>,
    #[serde(default)]
    pub accessibility_description: Option<String>,
    #[serde(default)]
    pub legend_position: Option<String>,
    #[serde(default)]
    pub annotations: Vec<ChartAnnotationNode>,
    #[serde(default)]
    pub tiling_method: Option<String>,
    #[serde(default)]
    pub padding: Option<f64>,
    #[serde(default)]
    pub color_scale: Option<String>,
    #[serde(default)]
    pub point_radius: Option<f32>,
    #[serde(default)]
    pub x_log: Option<bool>,
    #[serde(default)]
    pub y_log: Option<bool>,
    #[serde(default)]
    pub x_label: Option<String>,
    #[serde(default)]
    pub y_label: Option<String>,
    #[serde(default)]
    pub y2_label: Option<String>,
    #[serde(default)]
    pub z_label: Option<String>,
    #[serde(default)]
    pub x_range: Option<[f64; 2]>,
    #[serde(default)]
    pub y_range: Option<[f64; 2]>,
    #[serde(default)]
    pub y2_range: Option<[f64; 2]>,
    #[serde(default)]
    pub z_range: Option<[f64; 2]>,
    #[serde(default)]
    pub stroke_width: Option<f32>,
    #[serde(default)]
    pub opacity: Option<f32>,
    #[serde(default)]
    pub bar_gap: Option<f32>,
    #[serde(default)]
    pub border_radius: Option<f32>,
    #[serde(default)]
    pub box_color: Option<String>,
    #[serde(default)]
    pub median_color: Option<String>,
    #[serde(default)]
    pub whisker_color: Option<String>,
    #[serde(default)]
    pub outlier_color: Option<String>,
    #[serde(default)]
    pub box_opacity: Option<f32>,
    #[serde(default)]
    pub box_width: Option<f32>,
    #[serde(default)]
    pub outlier_radius: Option<f32>,
    #[serde(default)]
    pub bins: Option<usize>,
    #[serde(default)]
    pub wireframe: Option<bool>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub fill: Option<bool>,
    #[serde(default)]
    pub min_width: Option<f32>,
    #[serde(default)]
    pub min_height: Option<f32>,
    #[serde(default)]
    pub aspect_ratio: Option<f32>,
    #[serde(default)]
    pub thresholds: Option<Vec<f64>>,
    #[serde(default)]
    pub levels: Option<Vec<f64>>,
    #[serde(default)]
    pub hole: Option<f64>,
    #[serde(default)]
    pub colors: Option<Vec<String>>,
    #[serde(default)]
    pub hover: Option<bool>,
    #[serde(default)]
    pub renderer_2d: Option<String>,
    #[serde(default)]
    pub vello_backend: Option<String>,
    #[serde(default)]
    pub graph_ratio: Option<f32>,
    #[serde(default)]
    pub hidden_series: Option<Vec<usize>>,
    #[serde(default)]
    pub legend_action: Option<String>,
    #[serde(default)]
    pub fill_color: Option<String>,
    #[serde(default)]
    pub primary_color: Option<String>,
    #[serde(default)]
    pub stroke_color: Option<String>,
    #[serde(default)]
    pub pad_angle: Option<f64>,
    #[serde(default)]
    pub corner_radius: Option<f64>,
    #[serde(default)]
    pub sort: Option<bool>,
    #[serde(default)]
    pub curve: Option<String>,
    #[serde(default)]
    pub dash_style: Option<String>,
    #[serde(default)]
    pub show_points: Option<bool>,
    #[serde(default)]
    pub contour_upsample_factor: Option<usize>,
    #[serde(default)]
    pub smooth_strokes: Option<bool>,
    #[serde(default)]
    pub smoothing_iterations: Option<usize>,
    #[serde(default)]
    pub smoothing_max_deviation_px: Option<f32>,
}

impl PxChartV2Node {
    /// Validate every chart kind. Each check below delegates to a focused
    /// per-chart-kind helper; the call order is the error-precedence
    /// contract, so helpers must stay in this sequence.
    pub fn validate(&self) -> Result<(), UiIrError> {
        self.validate_chart_identity()?;
        self.validate_chart_actions()?;
        let source = self.chart_data_source()?;
        self.validate_grid_source(source)?;
        self.validate_role_binding(source)?;
        self.validate_legend_position()?;
        self.validate_treemap_layout()?;
        self.validate_legend_annotation_support()?;
        self.validate_color_scale()?;
        self.validate_scatter_point_radius()?;
        self.validate_line_legend_interaction()?;
        self.validate_graph_ratio()?;
        self.validate_sizing()?;
        self.validate_axis_ranges()?;
        self.validate_line_y2()?;
        self.validate_axis_support()?;
        self.validate_surface_axes()?;
        self.validate_style_ranges()?;
        self.validate_bar_layout()?;
        self.validate_box_plot()?;
        self.validate_style_support()?;
        self.validate_area_fill()?;
        self.validate_primary_series_color()?;
        self.validate_isoline_stroke()?;
        self.validate_pie_presentation()?;
        self.validate_treemap_hover()?;
        self.validate_renderer_config()?;
        self.validate_line_style()?;
        self.validate_contour_sampling()?;
        self.validate_annotations()?;
        self.validate_action_labels()?;
        self.validate_selection_dataset(source)?;
        validate_resource_source(source)?;
        validate_dataset_view_operations(
            source,
            true,
            matches!(self.chart.as_str(), "scatter" | "line"),
        )?;
        self.validate_dataset_view_sort(source)?;
        validate_dataset_view_projection(
            source,
            self.data
                .get("roles")
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(|roles| roles.values())
                .filter_map(Value::as_str),
        )
    }

    fn validate_chart_identity(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty()
            || !matches!(
                self.chart.as_str(),
                "scatter"
                    | "line"
                    | "area"
                    | "box_plot"
                    | "heatmap"
                    | "contour"
                    | "isoline"
                    | "surface"
                    | "pie"
                    | "donut"
                    | "bar"
                    | "treemap"
            )
            || !matches!(self.lod.as_str(), "auto" | "off" | "aggressive")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart requires ID, supported chart kind, and LOD policy".into(),
            });
        }
        Ok(())
    }

    fn validate_chart_actions(&self) -> Result<(), UiIrError> {
        if (self.viewport_action.is_some()
            && !matches!(self.chart.as_str(), "scatter" | "line" | "surface" | "bar"))
            || (self.selection_action.is_some()
                && !matches!(self.chart.as_str(), "treemap" | "scatter" | "line"))
        {
            return Err(UiIrError::InvalidPatch {
                message:
                    "resource chart selection and viewport actions are unavailable in this host"
                        .into(),
            });
        }
        Ok(())
    }

    fn chart_data_source(&self) -> Result<&Value, UiIrError> {
        self.data
            .get("source")
            .ok_or_else(|| UiIrError::InvalidPatch {
                message: "resource chart requires data binding source".into(),
            })
    }

    fn validate_grid_source(&self, source: &Value) -> Result<(), UiIrError> {
        if matches!(
            self.chart.as_str(),
            "heatmap" | "contour" | "isoline" | "surface"
        ) && source.get("kind").and_then(Value::as_str) != Some("array_data")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource grid charts require ArrayData".into(),
            });
        }
        Ok(())
    }

    fn validate_role_binding(&self, source: &Value) -> Result<(), UiIrError> {
        if source.get("kind").and_then(Value::as_str) != Some("array_data")
            && !matches!(
                self.chart.as_str(),
                "heatmap" | "contour" | "isoline" | "surface"
            )
        {
            let roles = self
                .data
                .get("roles")
                .and_then(Value::as_object)
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "resource chart requires data-binding roles".into(),
                })?;
            let has_role = |name: &str| {
                roles
                    .get(name)
                    .and_then(Value::as_str)
                    .is_some_and(|field| !field.trim().is_empty())
            };
            if (has_role("series") || has_role("color"))
                && !matches!(self.chart.as_str(), "scatter" | "line" | "bar")
            {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart kind does not support series or color roles".into(),
                });
            }
            if has_role("dash") && self.chart != "line" {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart dash role is only supported by line charts".into(),
                });
            }
            if has_role("y0") && self.chart != "area" {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart y0 role is only supported by area charts".into(),
                });
            }
            if has_role("y2") && self.chart != "line" {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart y2 role is only supported by line charts".into(),
                });
            }
            if self.chart == "treemap" {
                self.validate_treemap_roles(source, &has_role)?;
            } else if matches!(self.chart.as_str(), "bar" | "pie" | "donut") {
                Self::validate_categorical_roles(&has_role)?;
            } else {
                Self::validate_cartesian_roles(&has_role)?;
            }
        }
        Ok(())
    }

    fn validate_treemap_roles(
        &self,
        source: &Value,
        has_role: &dyn Fn(&str) -> bool,
    ) -> Result<(), UiIrError> {
        if !has_role("row_id") || !has_role("parent") || !has_role("size") {
            return Err(UiIrError::InvalidPatch {
                message: "treemap resource chart requires row_id, parent, and size fields".into(),
            });
        }
        if source.get("kind").and_then(Value::as_str) != Some("dataset") {
            return Err(UiIrError::InvalidPatch {
                message: "treemap resource chart currently requires Dataset".into(),
            });
        }
        Ok(())
    }

    fn validate_categorical_roles(has_role: &dyn Fn(&str) -> bool) -> Result<(), UiIrError> {
        if !(has_role("label") || has_role("x")) || !has_role("y") {
            return Err(UiIrError::InvalidPatch {
                message: "categorical resource chart requires label (or x) and y fields".into(),
            });
        }
        Ok(())
    }

    fn validate_cartesian_roles(has_role: &dyn Fn(&str) -> bool) -> Result<(), UiIrError> {
        if !has_role("x") || !has_role("y") {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart requires x and y fields".into(),
            });
        }
        Ok(())
    }

    fn validate_legend_position(&self) -> Result<(), UiIrError> {
        if self.legend_position.as_deref().is_some_and(|position| {
            !matches!(position, "right" | "left" | "top" | "bottom" | "hidden")
        }) {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid legend position".into(),
            });
        }
        Ok(())
    }

    fn validate_treemap_layout(&self) -> Result<(), UiIrError> {
        if self.tiling_method.as_deref().is_some_and(|method| {
            !matches!(
                method,
                "squarify" | "binary" | "slice" | "dice" | "slice_dice"
            )
        }) || self
            .padding
            .is_some_and(|padding| !padding.is_finite() || padding < 0.0)
            || ((self.tiling_method.is_some() || self.padding.is_some()) && self.chart != "treemap")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid treemap configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_legend_annotation_support(&self) -> Result<(), UiIrError> {
        if (self.legend_position.is_some() || !self.annotations.is_empty())
            && !matches!(self.chart.as_str(), "scatter" | "line" | "bar")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart kind does not support legends or annotations".into(),
            });
        }
        Ok(())
    }

    fn validate_color_scale(&self) -> Result<(), UiIrError> {
        if let Some(scale) = self.color_scale.as_deref() {
            let supported = matches!(
                scale,
                "viridis" | "plasma" | "inferno" | "magma" | "heat" | "coolwarm" | "greys"
            );
            let supported_chart = matches!(self.chart.as_str(), "heatmap" | "contour" | "surface");
            let supported_surface = self.chart != "surface"
                || matches!(scale, "viridis" | "plasma" | "inferno" | "coolwarm");
            if !supported || !supported_chart || !supported_surface {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart has unsupported color scale".into(),
                });
            }
        }
        Ok(())
    }

    fn validate_scatter_point_radius(&self) -> Result<(), UiIrError> {
        if self
            .point_radius
            .is_some_and(|radius| !radius.is_finite() || radius <= 0.0)
            || (self.point_radius.is_some() && self.chart != "scatter")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart invalid scatter point radius".into(),
            });
        }
        Ok(())
    }

    fn validate_line_legend_interaction(&self) -> Result<(), UiIrError> {
        if self.hidden_series.as_ref().is_some_and(|indices| {
            let mut unique = std::collections::HashSet::new();
            indices.iter().any(|index| !unique.insert(*index))
        }) || ((self.hidden_series.is_some() || self.legend_action.is_some())
            && self.chart != "line")
            || self.legend_action.as_deref().is_some_and(str::is_empty)
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid line legend interaction configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_graph_ratio(&self) -> Result<(), UiIrError> {
        if self
            .graph_ratio
            .is_some_and(|ratio| !ratio.is_finite() || ratio <= 0.0)
            || (self.graph_ratio.is_some()
                && !matches!(self.chart.as_str(), "scatter" | "line" | "bar"))
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid graph ratio".into(),
            });
        }
        Ok(())
    }

    fn validate_sizing(&self) -> Result<(), UiIrError> {
        let valid_dimension = |value: f32| value.is_finite() && value > 0.0;
        if self.width.is_some() != self.height.is_some()
            || self.min_width.is_some() != self.min_height.is_some()
            || self.width.is_some_and(|value| !valid_dimension(value))
            || self.height.is_some_and(|value| !valid_dimension(value))
            || self.min_width.is_some_and(|value| !valid_dimension(value))
            || self.min_height.is_some_and(|value| !valid_dimension(value))
            || (self.fill.unwrap_or(false) && self.width.is_some())
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart sizing must use paired positive dimensions and cannot combine fixed size with fill".into(),
            });
        }
        Ok(())
    }

    fn validate_axis_ranges(&self) -> Result<(), UiIrError> {
        let valid_range =
            |range: [f64; 2]| range[0].is_finite() && range[1].is_finite() && range[0] < range[1];
        if self.x_range.is_some_and(|range| !valid_range(range))
            || self.y_range.is_some_and(|range| !valid_range(range))
            || self.y2_range.is_some_and(|range| !valid_range(range))
            || (self.x_log.unwrap_or(false) && self.x_range.is_some_and(|range| range[0] <= 0.0))
            || (self.y_log.unwrap_or(false) && self.y_range.is_some_and(|range| range[0] <= 0.0))
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart axis ranges must be finite, increasing, and positive for log axes"
                    .into(),
            });
        }
        Ok(())
    }

    fn validate_line_y2(&self) -> Result<(), UiIrError> {
        if (self.y2_label.is_some() || self.y2_range.is_some()) && self.chart != "line" {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart y2 presentation requires line chart".into(),
            });
        }
        Ok(())
    }

    fn validate_axis_support(&self) -> Result<(), UiIrError> {
        if (self.x_log.is_some() || self.x_label.is_some() || self.x_range.is_some())
            && !matches!(
                self.chart.as_str(),
                "scatter" | "line" | "area" | "surface" | "heatmap" | "contour" | "isoline"
            )
            || (self.y_log.is_some() || self.y_range.is_some())
                && !matches!(
                    self.chart.as_str(),
                    "scatter"
                        | "line"
                        | "area"
                        | "bar"
                        | "surface"
                        | "heatmap"
                        | "contour"
                        | "isoline"
                )
            || (self.x_label.is_some() || self.y_label.is_some())
                && !matches!(self.chart.as_str(), "line" | "surface")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart kind does not support requested axis configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_surface_axes(&self) -> Result<(), UiIrError> {
        if self.z_range.is_some_and(|range| {
            !range[0].is_finite() || !range[1].is_finite() || range[0] >= range[1]
        }) || ((self.z_label.is_some() || self.z_range.is_some() || self.wireframe.is_some())
            && self.chart != "surface")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid surface axis configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_style_ranges(&self) -> Result<(), UiIrError> {
        if self
            .stroke_width
            .is_some_and(|width| !width.is_finite() || width <= 0.0)
            || self
                .opacity
                .is_some_and(|opacity| !opacity.is_finite() || !(0.0..=1.0).contains(&opacity))
            || self
                .aspect_ratio
                .is_some_and(|ratio| !ratio.is_finite() || ratio <= 0.0)
            || self
                .hole
                .is_some_and(|hole| !hole.is_finite() || !(0.0..1.0).contains(&hole))
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid style configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_bar_layout(&self) -> Result<(), UiIrError> {
        if self
            .bar_gap
            .is_some_and(|gap| !gap.is_finite() || gap < 0.0)
            || self
                .border_radius
                .is_some_and(|radius| !radius.is_finite() || radius < 0.0)
            || ((self.bar_gap.is_some() || self.border_radius.is_some()) && self.chart != "bar")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid bar layout configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_box_plot(&self) -> Result<(), UiIrError> {
        let invalid_box_color = [
            self.box_color.as_deref(),
            self.median_color.as_deref(),
            self.whisker_color.as_deref(),
            self.outlier_color.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|color| {
            let digits = color.strip_prefix('#').unwrap_or(color);
            digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        let has_box_configuration = self.box_color.is_some()
            || self.median_color.is_some()
            || self.whisker_color.is_some()
            || self.outlier_color.is_some()
            || self.box_opacity.is_some()
            || self.box_width.is_some()
            || self.outlier_radius.is_some()
            || self.bins.is_some();
        if invalid_box_color
            || self
                .box_opacity
                .is_some_and(|opacity| !opacity.is_finite() || !(0.0..=1.0).contains(&opacity))
            || self
                .box_width
                .is_some_and(|width| !width.is_finite() || width <= 0.0)
            || self
                .outlier_radius
                .is_some_and(|radius| !radius.is_finite() || radius <= 0.0)
            || self.bins == Some(0)
            || (has_box_configuration && self.chart != "box_plot")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid box plot configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_style_support(&self) -> Result<(), UiIrError> {
        if self.stroke_width.is_some()
            && !matches!(self.chart.as_str(), "line" | "isoline" | "box_plot")
            || self.opacity.is_some()
                && !matches!(
                    self.chart.as_str(),
                    "scatter" | "line" | "area" | "bar" | "heatmap" | "contour" | "isoline"
                )
            || self.thresholds.is_some() && self.chart != "contour"
            || self.levels.is_some() && self.chart != "isoline"
            || self.hole.is_some() && !matches!(self.chart.as_str(), "pie" | "donut")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart kind does not support requested style configuration"
                    .into(),
            });
        }
        Ok(())
    }

    fn validate_area_fill(&self) -> Result<(), UiIrError> {
        if self
            .fill_color
            .as_deref()
            .is_some_and(|color| !valid_chart_hex(color))
            || (self.fill_color.is_some() && self.chart != "area")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid area fill color".into(),
            });
        }
        Ok(())
    }

    fn validate_primary_series_color(&self) -> Result<(), UiIrError> {
        if self
            .primary_color
            .as_deref()
            .is_some_and(|color| !valid_chart_hex(color))
            || (self.primary_color.is_some()
                && !matches!(self.chart.as_str(), "scatter" | "line" | "bar"))
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid primary series color".into(),
            });
        }
        Ok(())
    }

    fn validate_isoline_stroke(&self) -> Result<(), UiIrError> {
        if self
            .stroke_color
            .as_deref()
            .is_some_and(|color| !valid_chart_hex(color))
            || (self.stroke_color.is_some() && self.chart != "isoline")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid isoline stroke color".into(),
            });
        }
        Ok(())
    }

    fn validate_pie_presentation(&self) -> Result<(), UiIrError> {
        let has_pie_configuration =
            self.pad_angle.is_some() || self.corner_radius.is_some() || self.sort.is_some();
        if self.colors.as_ref().is_some_and(|colors| {
            colors.is_empty() || colors.iter().any(|color| !valid_chart_hex(color))
        }) || (self.colors.is_some()
            && !matches!(self.chart.as_str(), "pie" | "donut" | "treemap"))
            || self
                .pad_angle
                .is_some_and(|angle| !angle.is_finite() || angle < 0.0)
            || self
                .corner_radius
                .is_some_and(|radius| !radius.is_finite() || radius < 0.0)
            || (has_pie_configuration && !matches!(self.chart.as_str(), "pie" | "donut"))
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid pie presentation configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_treemap_hover(&self) -> Result<(), UiIrError> {
        if self.hover.is_some() && self.chart != "treemap" {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart hover configuration requires treemap".into(),
            });
        }
        Ok(())
    }

    fn validate_renderer_config(&self) -> Result<(), UiIrError> {
        if self
            .renderer_2d
            .as_deref()
            .is_some_and(|renderer| !matches!(renderer, "vello" | "legacy"))
            || self
                .vello_backend
                .as_deref()
                .is_some_and(|backend| !matches!(backend, "auto" | "wgpu" | "cpu"))
            || ((self.renderer_2d.is_some() || self.vello_backend.is_some())
                && self.chart == "surface")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid 2D renderer configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_line_style(&self) -> Result<(), UiIrError> {
        if self.curve.as_deref().is_some_and(|curve| {
            !matches!(
                curve,
                "linear"
                    | "step"
                    | "step_before"
                    | "step_after"
                    | "basis"
                    | "cardinal"
                    | "catmull_rom"
                    | "monotone_x"
                    | "natural"
            )
        }) || self
            .dash_style
            .as_deref()
            .is_some_and(|dash| !matches!(dash, "solid" | "dashed" | "dotted" | "dash_dot"))
            || (self.curve.is_some() && !matches!(self.chart.as_str(), "line" | "area"))
            || ((self.dash_style.is_some() || self.show_points.is_some()) && self.chart != "line")
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart invalid line style configuration".into(),
            });
        }
        Ok(())
    }

    fn validate_contour_sampling(&self) -> Result<(), UiIrError> {
        if self
            .contour_upsample_factor
            .is_some_and(|factor| !(1..=8).contains(&factor))
            || (self.contour_upsample_factor.is_some()
                && !matches!(self.chart.as_str(), "contour" | "isoline"))
            || ((self.smooth_strokes.is_some()
                || self.smoothing_iterations.is_some()
                || self.smoothing_max_deviation_px.is_some())
                && self.chart != "isoline")
            || self
                .smoothing_iterations
                .is_some_and(|iterations| iterations > 4)
            || self
                .smoothing_max_deviation_px
                .is_some_and(|deviation| !deviation.is_finite() || deviation < 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart has invalid contour or isoline sampling configuration"
                    .into(),
            });
        }
        let finite_increasing = |values: &[f64]| {
            !values.is_empty()
                && values.iter().all(|value| value.is_finite())
                && values.windows(2).all(|pair| pair[0] < pair[1])
        };
        if self
            .thresholds
            .as_deref()
            .is_some_and(|values| !finite_increasing(values))
            || self
                .levels
                .as_deref()
                .is_some_and(|values| !finite_increasing(values))
        {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart thresholds and levels must be finite and increasing"
                    .into(),
            });
        }
        Ok(())
    }

    fn validate_annotations(&self) -> Result<(), UiIrError> {
        for annotation in &self.annotations {
            let target_valid = match annotation.target.as_str() {
                "point" => annotation.x.is_some() && annotation.y.is_some(),
                "x_value" => annotation.x.is_some(),
                "y_value" => annotation.y.is_some(),
                "category" => annotation
                    .category
                    .as_deref()
                    .is_some_and(|value| !value.is_empty()),
                _ => false,
            };
            if annotation.id.trim().is_empty()
                || annotation.label.trim().is_empty()
                || !target_valid
                || annotation.x.is_some_and(|value| !value.is_finite())
                || annotation.y.is_some_and(|value| !value.is_finite())
            {
                return Err(UiIrError::InvalidPatch {
                    message: format!("resource chart {:?} has invalid annotation", self.id),
                });
            }
        }
        Ok(())
    }

    fn validate_action_labels(&self) -> Result<(), UiIrError> {
        if self.selection_action.as_deref().is_some_and(str::is_empty) {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart selection action cannot be empty".into(),
            });
        }
        if self.viewport_action.as_deref().is_some_and(str::is_empty) {
            return Err(UiIrError::InvalidPatch {
                message: "resource chart viewport action cannot be empty".into(),
            });
        }
        Ok(())
    }

    fn validate_selection_dataset(&self, source: &Value) -> Result<(), UiIrError> {
        if self.selection_action.is_some() {
            let dataset = match source.get("kind").and_then(Value::as_str) {
                Some("dataset") => source,
                Some("dataset_view") => {
                    source
                        .get("dataset")
                        .ok_or_else(|| UiIrError::InvalidPatch {
                            message: "dataset view requires dataset descriptor".into(),
                        })?
                }
                _ => {
                    return Err(UiIrError::InvalidPatch {
                        message: "resource chart selection requires a keyed dataset".into(),
                    });
                }
            };
            if dataset
                .get("key")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart selection requires a stable dataset key".into(),
                });
            }
            {
                let key = dataset
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let row_id = self
                    .data
                    .get("roles")
                    .and_then(Value::as_object)
                    .and_then(|roles| roles.get("row_id"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if key != row_id {
                    return Err(UiIrError::InvalidPatch {
                        message: format!(
                            "{} selection requires row_id to match dataset key",
                            self.chart
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    fn validate_dataset_view_sort(&self, source: &Value) -> Result<(), UiIrError> {
        if let Some(sort_field) = source
            .get("operations")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|operation| operation.get("op").and_then(Value::as_str) == Some("sort"))
            .and_then(|operation| operation.get("field"))
            .and_then(Value::as_str)
        {
            if source
                .get("operations")
                .and_then(Value::as_array)
                .is_some_and(|operations| {
                    operations.iter().any(|operation| {
                        operation.get("op").and_then(Value::as_str) == Some("range")
                    })
                })
            {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart DatasetView sort plus range is unavailable".into(),
                });
            }
            let roles = self.data.get("roles").and_then(Value::as_object);
            if roles.is_none_or(|roles| {
                roles.get("x").and_then(Value::as_str) != Some(sort_field)
                    && roles.get("y").and_then(Value::as_str) != Some(sort_field)
            }) {
                return Err(UiIrError::InvalidPatch {
                    message: "resource chart DatasetView sort must match x or y role".into(),
                });
            }
        }
        Ok(())
    }
}

/// Shared `#rrggbb` gate for the per-chart-kind style validators below.
fn valid_chart_hex(color: &str) -> bool {
    let digits = color.strip_prefix('#').unwrap_or(color);
    digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_resource_source(value: &Value) -> Result<(), UiIrError> {
    let source = match value.get("kind").and_then(Value::as_str) {
        Some("dataset" | "array_data") => value,
        Some("dataset_view") => value
            .get("dataset")
            .ok_or_else(|| UiIrError::InvalidPatch {
                message: "dataset view requires dataset descriptor".into(),
            })?,
        _ => {
            return Err(UiIrError::InvalidPatch {
                message: "resource binding requires dataset, dataset view, or array descriptor"
                    .into(),
            });
        }
    };
    if source.get("values").is_some()
        || source
            .get("id")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        || source
            .get("generation")
            .and_then(Value::as_u64)
            .is_none_or(|generation| generation == 0)
    {
        return Err(UiIrError::InvalidPatch {
            message:
                "resource descriptors require stable ID/generation and cannot contain inline values"
                    .into(),
        });
    }
    Ok(())
}

/// Validate the `DatasetView` subset this generic host can execute today.
/// Declarations are kept as a serializable AST, but unsupported operations
/// must fail validation rather than silently rendering the unfiltered source.
fn validate_dataset_filter_expression(
    value: &Value,
    fields: &mut Vec<String>,
) -> Result<(), UiIrError> {
    let invalid = |message: &str| UiIrError::InvalidPatch {
        message: message.to_owned(),
    };
    if value.is_null() || value.is_boolean() || value.is_number() || value.is_string() {
        return Ok(());
    }
    let operation = value
        .get("op")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("dataset view filter expression requires op"))?;
    let arguments = value
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("dataset view filter expression requires args"))?;
    match operation {
        "field" => {
            let field = (arguments.len() == 1)
                .then(|| arguments[0].as_str())
                .flatten()
                .filter(|field| !field.is_empty())
                .ok_or_else(|| invalid("dataset view field filter requires one non-empty field"))?;
            if !fields.iter().any(|candidate| candidate == field) {
                fields.push(field.to_owned());
            }
        }
        "eq" | "ne" | "lt" | "le" | "gt" | "ge" | "and" | "or" => {
            if arguments.len() != 2 {
                return Err(invalid(
                    "dataset view binary filter requires exactly two arguments",
                ));
            }
            validate_dataset_filter_expression(&arguments[0], fields)?;
            validate_dataset_filter_expression(&arguments[1], fields)?;
        }
        "not" | "is_null" => {
            if arguments.len() != 1 {
                return Err(invalid(
                    "dataset view unary filter requires exactly one argument",
                ));
            }
            validate_dataset_filter_expression(&arguments[0], fields)?;
        }
        "in" => {
            if arguments.len() != 2 {
                return Err(invalid(
                    "dataset view membership filter requires exactly two arguments",
                ));
            }
            validate_dataset_filter_expression(&arguments[0], fields)?;
            let values = arguments[1]
                .as_array()
                .filter(|values| !values.is_empty())
                .ok_or_else(|| {
                    invalid("dataset view membership filter requires a non-empty literal array")
                })?;
            if values.iter().any(|value| {
                !(value.is_null() || value.is_boolean() || value.is_number() || value.is_string())
            }) {
                return Err(invalid(
                    "dataset view membership values must be scalar literals",
                ));
            }
        }
        unsupported => {
            return Err(UiIrError::InvalidPatch {
                message: format!(
                    "dataset view filter operation {unsupported:?} is unavailable for this host"
                ),
            });
        }
    }
    Ok(())
}

fn validate_dataset_view_operations(
    value: &Value,
    supports_range: bool,
    supports_sort: bool,
) -> Result<(), UiIrError> {
    if value.get("kind").and_then(Value::as_str) != Some("dataset_view") {
        return Ok(());
    }
    let operations = value
        .get("operations")
        .and_then(Value::as_array)
        .ok_or_else(|| UiIrError::InvalidPatch {
            message: "dataset view requires an operations array".into(),
        })?;
    if operations
        .iter()
        .filter(|operation| operation.get("op").and_then(Value::as_str) == Some("filter"))
        .count()
        > 1
    {
        return Err(UiIrError::InvalidPatch {
            message: "this host supports at most one DatasetView filter".into(),
        });
    }
    if operations
        .iter()
        .filter(|operation| operation.get("op").and_then(Value::as_str) == Some("range"))
        .count()
        > 1
    {
        return Err(UiIrError::InvalidPatch {
            message: "this host supports at most one DatasetView range".into(),
        });
    }
    if operations
        .iter()
        .filter(|operation| operation.get("op").and_then(Value::as_str) == Some("select"))
        .count()
        > 1
    {
        return Err(UiIrError::InvalidPatch {
            message: "this host supports at most one DatasetView projection".into(),
        });
    }
    if operations
        .iter()
        .filter(|operation| operation.get("op").and_then(Value::as_str) == Some("sort"))
        .count()
        > 1
    {
        return Err(UiIrError::InvalidPatch {
            message: "this host supports at most one DatasetView sort".into(),
        });
    }
    let mut saw_range = false;
    let mut projected_fields: Option<std::collections::HashSet<&str>> = None;
    for operation in operations {
        let kind =
            operation
                .get("op")
                .and_then(Value::as_str)
                .ok_or_else(|| UiIrError::InvalidPatch {
                    message: "dataset view operation requires op".into(),
                })?;
        match kind {
            "filter" => {
                let expression =
                    operation
                        .get("expression")
                        .ok_or_else(|| UiIrError::InvalidPatch {
                            message: "dataset view filter requires expression".into(),
                        })?;
                let mut filter_fields = Vec::new();
                validate_dataset_filter_expression(expression, &mut filter_fields)?;
                if projected_fields.as_ref().is_some_and(|projected| {
                    filter_fields
                        .iter()
                        .any(|field| !projected.contains(field.as_str()))
                }) {
                    return Err(UiIrError::InvalidPatch {
                        message: "dataset view filter field unavailable after projection".into(),
                    });
                }
            }
            "select" => {
                let fields = operation
                    .get("fields")
                    .and_then(Value::as_array)
                    .ok_or_else(|| UiIrError::InvalidPatch {
                        message: "dataset view select requires a fields array".into(),
                    })?;
                let mut unique = std::collections::HashSet::new();
                if fields.is_empty()
                    || fields.iter().any(|field| {
                        field
                            .as_str()
                            .is_none_or(|field| field.is_empty() || !unique.insert(field))
                    })
                {
                    return Err(UiIrError::InvalidPatch {
                        message: "dataset view select requires unique non-empty fields".into(),
                    });
                }
                projected_fields = Some(unique);
            }
            "sort" if supports_sort => {
                if saw_range {
                    return Err(UiIrError::InvalidPatch {
                        message: "dataset view sort must precede range".into(),
                    });
                }
                if operation
                    .get("field")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                    || operation
                        .get("descending")
                        .is_some_and(|descending| !descending.is_boolean())
                {
                    return Err(UiIrError::InvalidPatch {
                        message: "dataset view sort requires field and boolean descending".into(),
                    });
                }
                let field = operation
                    .get("field")
                    .and_then(Value::as_str)
                    .expect("validated above");
                if projected_fields
                    .as_ref()
                    .is_some_and(|fields| !fields.contains(field))
                {
                    return Err(UiIrError::InvalidPatch {
                        message: "dataset view sort field unavailable after projection".into(),
                    });
                }
            }
            "range" if supports_range => {
                saw_range = true;
                let start = operation.get("start").and_then(Value::as_u64);
                let stop = operation.get("stop").and_then(Value::as_u64);
                if start.zip(stop).is_none_or(|(start, stop)| start > stop) {
                    return Err(UiIrError::InvalidPatch {
                        message: "dataset view range requires ordered integer start/stop".into(),
                    });
                }
            }
            unsupported => {
                return Err(UiIrError::InvalidPatch {
                    message: format!(
                        "DatasetView operation {unsupported:?} is unavailable for this host consumer"
                    ),
                });
            }
        }
    }
    Ok(())
}

fn validate_dataset_view_projection<'a>(
    value: &Value,
    required_fields: impl IntoIterator<Item = &'a str>,
) -> Result<(), UiIrError> {
    if value.get("kind").and_then(Value::as_str) != Some("dataset_view") {
        return Ok(());
    }
    let Some(fields) = value
        .get("operations")
        .and_then(Value::as_array)
        .and_then(|operations| {
            operations.iter().find_map(|operation| {
                (operation.get("op").and_then(Value::as_str) == Some("select"))
                    .then(|| operation.get("fields").and_then(Value::as_array))
                    .flatten()
            })
        })
    else {
        return Ok(());
    };
    let projected = fields
        .iter()
        .filter_map(Value::as_str)
        .collect::<std::collections::HashSet<_>>();
    if let Some(field) = required_fields
        .into_iter()
        .find(|field| !projected.contains(field))
    {
        return Err(UiIrError::InvalidPatch {
            message: format!("dataset view projection does not contain required field {field:?}"),
        });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartAnnotationNode {
    pub id: String,
    pub label: String,
    pub target: String,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub category: Option<String>,
    pub color: Option<String>,
    pub series_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene3dNode {
    pub id: String,
    pub spec: Value,
    #[serde(default)]
    pub selection_action: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

/// A `Scene2D` surface embedded in a Python UI tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene2DWidgetNode {
    /// Stable UI identity used by scene patch operations.
    pub id: String,
    /// Validated drawing scene.
    pub scene: Scene2DScene,
    /// Optional requested width in logical UI units.
    #[serde(default)]
    pub width: Option<f32>,
    /// Optional requested height in logical UI units.
    #[serde(default)]
    pub height: Option<f32>,
}

impl Scene2DWidgetNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "scene2d requires a stable id".into(),
            });
        }
        if self
            .width
            .is_some_and(|value| !value.is_finite() || value <= 0.0)
            || self
                .height
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
        {
            return Err(UiIrError::InvalidPatch {
                message: "scene2d width and height must be positive and finite".into(),
            });
        }
        self.scene
            .validate()
            .map_err(|error| UiIrError::InvalidPatch {
                message: error.to_string(),
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshPlotNode {
    pub id: String,
    pub spec: Value,
    #[serde(default)]
    pub selection_action: Option<String>,
    #[serde(default)]
    pub export_action: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

impl MeshPlotNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "mesh_plot requires a stable id".into(),
            });
        }
        if self.selection_action.as_deref().is_some_and(str::is_empty) {
            return Err(UiIrError::InvalidPatch {
                message: "mesh_plot selection action is empty".into(),
            });
        }
        if self.export_action.as_deref().is_some_and(str::is_empty) {
            return Err(UiIrError::InvalidPatch {
                message: "mesh_plot export action is empty".into(),
            });
        }
        crate::meshplot::MeshPlotSpec::validate_value(&self.spec)
            .map_err(|message| UiIrError::InvalidPatch { message })?;
        Ok(())
    }
}

impl Scene3dNode {
    fn validate(&self) -> Result<(), UiIrError> {
        if self.id.trim().is_empty() {
            return Err(UiIrError::InvalidPatch {
                message: "scene3d requires a stable id".into(),
            });
        }
        if self.selection_action.as_deref().is_some_and(str::is_empty) {
            return Err(UiIrError::InvalidPatch {
                message: "scene3d selection action is empty".into(),
            });
        }
        Ok(())
    }
}

fn default_python_app_ir_schema_version() -> u32 {
    PYTHON_APP_IR_SCHEMA_VERSION
}

fn default_sidebar_title() -> String {
    "Python UI".to_string()
}

fn default_tone() -> String {
    "primary".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene2d::Scene2DPatch;

    fn app_with_content(content: Value) -> PythonAppIr {
        serde_json::from_value(serde_json::json!({
            "title": "Contract test",
            "sections": [{"id": "main", "label": "Main", "content": content}]
        }))
        .expect("valid test fixture shape")
    }

    fn assert_invalid_content(content: Value) {
        assert!(matches!(
            app_with_content(content).validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn duplicate_component_ids_are_rejected() {
        assert_invalid_content(serde_json::json!({
            "kind": "vstack",
            "id": "root",
            "children": [
                {"kind": "text", "id": "dup", "text": "a"},
                {"kind": "text", "id": "dup", "text": "b"}
            ]
        }));
    }

    #[test]
    fn duplicate_component_ids_inside_nested_containers_are_rejected() {
        // Covers non-`children` container slots (dialog footer, popover trigger,
        // tooltip child, accordion item children, app_shell slots, field child).
        assert_invalid_content(serde_json::json!({
            "kind": "app_shell",
            "id": "shell",
            "header": {"kind": "text", "id": "shared", "text": "top"},
            "content": {
                "kind": "popover",
                "id": "pop",
                "trigger": {"kind": "button", "id": "trig", "label": "Open"},
                "content": [
                    {
                        "kind": "tooltip",
                        "id": "tip",
                        "content": "Info",
                        "child": {"kind": "text", "id": "shared", "text": "dup"}
                    }
                ]
            }
        }));
    }

    /// B5 equivalence lock for `with_node_mut`'s reachable contract: the
    /// first-match walk patches exactly the first node with the id, a
    /// hand-crafted duplicate (bypassing validate) is not an error, and a
    /// missing id is the ONLY error path. The old "matched more than once"
    /// branch was unreachable (the walk stops at the first match, so the
    /// callback outcome is always Some when found) — these pins prove the
    /// dead-branch removal changes no reachable behavior.
    #[test]
    fn with_node_mut_targets_first_match_and_errors_only_when_absent() {
        let mut tree = serde_json::json!({
            "sections": [{
                "id": "main",
                "content": {"kind": "vstack", "id": "root", "children": [
                    {"kind": "text", "id": "dup", "text": "a"},
                    {"kind": "text", "id": "dup", "text": "b"}
                ]}
            }]
        });
        let mut hits = 0;
        with_node_mut(&mut tree, "dup", |node| {
            hits += 1;
            node["text"] = serde_json::json!("patched");
            Ok(())
        })
        .expect("first match must be patched");
        assert_eq!(hits, 1, "the callback must run exactly once");
        assert_eq!(
            tree["sections"][0]["content"]["children"][0]["text"],
            "patched"
        );
        assert_eq!(tree["sections"][0]["content"]["children"][1]["text"], "b");

        let err = with_node_mut(&mut tree, "absent", |_| Ok(())).unwrap_err();
        assert!(matches!(err, UiIrError::UnknownNodeId { .. }));
    }

    #[test]
    fn deep_and_wide_trees_hit_structural_caps() {
        // 300-deep programmatic nesting must error, not overflow.
        let mut node = UiNode::Divider(SimpleNode::default());
        for _ in 0..300 {
            node = UiNode::Vstack(StackNode {
                children: vec![node],
                ..StackNode::default()
            });
        }
        let error = node.validate().unwrap_err();
        assert!(
            matches!(&error, UiIrError::InvalidPatch { message } if message.contains("exceeds maximum")),
            "{error:?}"
        );
        drop(node);

        // Node-count cap: flat but huge.
        let wide = UiNode::Vstack(StackNode {
            children: vec![UiNode::Divider(SimpleNode::default()); MAX_UI_NODES + 1],
            ..StackNode::default()
        });
        assert!(matches!(
            wide.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        // The budget resets after a failed validation.
        UiNode::Divider(SimpleNode::default())
            .validate()
            .expect("budget reset after error");
    }

    #[test]
    fn document_node_cap_applies_across_all_sections() {
        let make_section = |id: &str, child_count: usize| UiSection {
            id: id.into(),
            label: id.into(),
            content: UiNode::Vstack(StackNode {
                children: vec![UiNode::Divider(SimpleNode::default()); child_count],
                ..StackNode::default()
            }),
        };

        // Two sections of 5,000 nodes each (1 Vstack + 4,999 Dividers) hit
        // exactly MAX_UI_NODES across the document and must validate.
        let at_limit = PythonAppIr {
            schema_version: PYTHON_APP_IR_SCHEMA_VERSION,
            title: "At limit".into(),
            width: None,
            height: None,
            sidebar_title: "Sections".into(),
            sidebar_subtitle: String::new(),
            chrome: None,
            miniapp: None,
            serial_reducer: false,
            tick_interval: None,
            close_guard: false,
            sections: vec![make_section("s1", 4_999), make_section("s2", 4_999)],
        };
        at_limit
            .validate()
            .expect("10,000 total nodes across two sections must validate");

        // Adding one more node pushes the document total to 10,001 even though
        // each individual section stays well below MAX_UI_NODES.
        let over_limit = PythonAppIr {
            sections: vec![make_section("s1", 4_999), make_section("s2", 5_000)],
            ..at_limit.clone()
        };
        let error = over_limit.validate().unwrap_err();
        assert!(
            matches!(&error, UiIrError::InvalidPatch { message } if message.contains("exceeds maximum")),
            "{error:?}"
        );

        // Subsequent validation starts with a fresh document budget.
        at_limit
            .validate()
            .expect("document budget resets after validation failure");
    }

    #[test]
    fn layout_primitives_validate_children_and_constraints() {
        let app = app_with_content(serde_json::json!({
            "kind": "vstack",
            "children": [
                {"kind": "grid", "columns": 2, "gap": 8.0, "children": [
                    {"kind": "text", "text": "a"},
                    {"kind": "text", "text": "b"},
                ]},
                {"kind": "center", "max_width": 280.0, "children": [
                    {"kind": "text", "text": "centered"},
                ]},
                {"kind": "aspect_ratio", "ratio": 1.7777, "children": [
                    {"kind": "text", "text": "16:9"},
                ]},
                {"kind": "resizable", "handle": "corner", "width": 320.0,
                 "children": [{"kind": "text", "text": "panel"}]},
                {"kind": "visually_hidden", "focusable": true, "children": [
                    {"kind": "text", "text": "skip"},
                ]},
            ]
        }));
        app.validate().expect("layout primitives validate");

        assert_invalid_content(serde_json::json!({"kind": "grid", "columns": 0}));
        assert_invalid_content(serde_json::json!({"kind": "grid", "columns": 2, "rows": 0}));
        assert_invalid_content(serde_json::json!({"kind": "aspect_ratio", "ratio": 0.0}));
        assert_invalid_content(serde_json::json!({"kind": "resizable", "handle": "diagonal"}));
        assert_invalid_content(serde_json::json!({
            "kind": "grid",
            "columns": 2,
            "children": [{"kind": "grid", "columns": 0}],
        }));
    }

    #[test]
    fn scene2d_patch_commits_in_revision_order_and_app_transactions_are_atomic() {
        let mut app = app_with_content(serde_json::json!({
            "kind": "scene2d",
            "id": "board",
            "scene": {
                "version": 1,
                "revision": 1,
                "view_box": {"x": 0.0, "y": 0.0, "width": 32.0, "height": 32.0},
                "nodes": [],
                "input": {"pointer": true, "continuous": false, "capture": true, "keyboard": true}
            }
        }));
        app.validate().expect("initial Scene2D app validates");

        let scene_patch: Scene2DPatch = serde_json::from_value(serde_json::json!({
            "base_revision": 1,
            "revision": 2,
            "upsert": [{
                "id": "tile-1",
                "hit_id": "cell-1",
                "kind": {
                    "type": "rect",
                    "rect": {"x": 0.0, "y": 0.0, "width": 32.0, "height": 32.0},
                    "fill": {"type": "solid", "color": {"r": 0.2, "g": 0.3, "b": 0.4, "a": 1.0}}
                }
            }]
        }))
        .expect("decode Scene2D delta");
        app.apply_patch_ops(&[crate::session::PatchOp::Scene2DPatch {
            id: "board".into(),
            patch: scene_patch,
        }])
        .expect("apply Scene2D delta in the app transaction");
        let UiNode::Scene2D(node) = app.sections[0].content.clone() else {
            panic!("expected Scene2D app node");
        };
        assert_eq!(node.scene.revision, 2);
        assert_eq!(node.scene.nodes[0].id, "tile-1");

        let committed = app.clone();
        let invalid_scene_patch: Scene2DPatch = serde_json::from_value(serde_json::json!({
            "base_revision": 2,
            "revision": 3,
            "upsert": []
        }))
        .expect("decode next Scene2D delta");
        let error = app.apply_patch_ops(&[
            crate::session::PatchOp::Scene2DPatch {
                id: "board".into(),
                patch: invalid_scene_patch,
            },
            crate::session::PatchOp::Set {
                id: "board".into(),
                property: "width".into(),
                value: Value::from(-1.0),
            },
        ]);
        assert!(error.is_err());
        assert_eq!(
            app, committed,
            "a failed mixed transaction leaves IR unchanged"
        );
    }

    #[test]
    fn mesh_plot_export_action_is_typed_and_non_empty() {
        let mut node = MeshPlotNode {
            id: "plot".into(),
            spec: serde_json::json!({
                "schema_version": 1,
                "id": "plot",
                "geometry": {
                    "positions": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                    "triangles": [[0, 1, 2]]
                }
            }),
            selection_action: None,
            export_action: Some("mesh-exported".into()),
            width: None,
            height: None,
        };
        node.validate().unwrap();
        node.export_action = Some(String::new());
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn resource_surface_and_treemap_sizing_is_strict() {
        let mut value = serde_json::json!({
            "chart": "surface",
            "id": "terrain",
            "data": {
                "source": {
                    "kind": "array_data",
                    "id": "terrain-values",
                    "generation": 1,
                    "dtype": "f32",
                    "shape": [2, 2]
                },
                "roles": {}
            },
            "lod": "auto",
            "fill": true,
            "min_width": 320.0,
            "min_height": 240.0,
            "aspect_ratio": 1.5
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        value["fill"] = Value::Null;
        value["width"] = serde_json::json!(640.0);
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        value["height"] = serde_json::json!(360.0);
        value["chart"] = serde_json::json!("scatter");
        value["data"] = serde_json::json!({
            "source": {"kind": "dataset", "id": "points", "generation": 1},
            "roles": {"x": "frequency", "y": "level"}
        });
        let node: PxChartV2Node = serde_json::from_value(value).unwrap();
        node.validate().unwrap();
    }

    #[test]
    fn dataset_view_validation_rejects_operations_the_host_cannot_execute() {
        let filtered = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [{
                "op": "filter",
                "expression": {"op": "field", "args": ["enabled"]}
            }]
        });
        validate_dataset_view_operations(&filtered, false, false).unwrap();
        let composed = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [{
                "op": "filter",
                "expression": {
                    "op": "and",
                    "args": [
                        {"op": "in", "args": [
                            {"op": "field", "args": ["channel"]}, ["L", "R"]
                        ]},
                        {"op": "gt", "args": [
                            {"op": "field", "args": ["spl"]}, 0.0
                        ]}
                    ]
                }
            }]
        });
        validate_dataset_view_operations(&composed, false, false).unwrap();
        let mut malformed = composed.clone();
        malformed["operations"][0]["expression"]["args"] = serde_json::json!([]);
        assert!(matches!(
            validate_dataset_view_operations(&malformed, false, false),
            Err(UiIrError::InvalidPatch { .. })
        ));
        let mut repeated_filter = filtered.clone();
        repeated_filter["operations"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "op": "filter",
                "expression": {"op": "field", "args": ["enabled"]}
            }));
        assert!(matches!(
            validate_dataset_view_operations(&repeated_filter, false, false),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let ranged = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [{"op": "range", "start": 1, "stop": 3}]
        });
        validate_dataset_view_operations(&ranged, true, false).unwrap();
        assert!(matches!(
            validate_dataset_view_operations(&ranged, false, false),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let projected = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [{"op": "select", "fields": ["frequency", "spl"]}]
        });
        validate_dataset_view_operations(&projected, true, false).unwrap();
        validate_dataset_view_projection(&projected, ["frequency", "spl"]).unwrap();
        assert!(matches!(
            validate_dataset_view_projection(&projected, ["channel"]),
            Err(UiIrError::InvalidPatch { .. })
        ));
        let mut invalid_projection = projected.clone();
        invalid_projection["operations"][0]["fields"] = serde_json::json!(["spl", "spl"]);
        assert!(matches!(
            validate_dataset_view_operations(&invalid_projection, true, false),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let sorted = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [{"op": "sort", "field": "frequency"}]
        });
        validate_dataset_view_operations(&sorted, true, true).unwrap();
        assert!(matches!(
            validate_dataset_view_operations(&sorted, true, false),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn resource_table_selection_requires_a_keyed_dataset_and_nonempty_action() {
        let mut value = serde_json::json!({
            "id": "events",
            "data": {"kind": "dataset", "id": "events", "generation": 1},
            "columns": [{"id": "frequency", "field": "frequency"}],
            "selection_mode": "single",
            "virtualize": {"row_height": 28.0, "overscan": 8},
            "selection_action": "selected"
        });
        let node: TableV2Node = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        value["data"]["key"] = serde_json::json!("event_id");
        let node: TableV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        value["selection_action"] = serde_json::json!("");
        let node: TableV2Node = serde_json::from_value(value).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn resource_chart_interactions_are_rejected_until_the_host_can_emit_them() {
        let array_chart: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "scatter",
            "id": "grid",
            "data": {
                "source": {"kind": "array_data", "id": "grid", "generation": 1},
                "roles": {"x": "x", "y": "y"}
            },
            "lod": "auto"
        }))
        .unwrap();
        array_chart.validate().unwrap();

        let surface: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "surface",
            "id": "surface",
            "data": {"source": {"kind": "array_data", "id": "grid", "generation": 1}},
            "lod": "auto",
            "viewport_action": "camera-changed"
        }))
        .unwrap();
        surface.validate().unwrap();

        for lod in ["auto", "off", "aggressive"] {
            let value = serde_json::json!({
                "chart": "heatmap",
                "id": "grid",
                "data": {"source": {"kind": "array_data", "id": "grid", "generation": 1}},
                "lod": lod,
            });
            let node: PxChartV2Node = serde_json::from_value(value).unwrap();
            assert!(node.validate().is_ok(), "LOD {lod} should validate");
        }
        let table_grid: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "heatmap",
            "id": "grid",
            "data": {"source": {"kind": "dataset", "id": "events", "generation": 1}},
            "lod": "auto",
        }))
        .unwrap();
        assert!(matches!(
            table_grid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut value = serde_json::json!({
            "chart": "scatter",
            "id": "points",
            "data": {
                "source": {"kind": "dataset", "id": "events", "generation": 1},
                "roles": {"x": "frequency", "y": "spl"}
            },
            "lod": "auto",
            "selection_action": "selected"
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        value["data"]["source"]["key"] = serde_json::json!("event_id");
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        value["data"]["roles"]["row_id"] = serde_json::json!("event_id");
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        value["selection_action"] = serde_json::json!("");
        let node: PxChartV2Node = serde_json::from_value(value).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn categorical_resource_charts_require_label_and_value_roles() {
        let valid: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "bar",
            "id": "levels",
            "data": {
                "source": {"kind": "dataset", "id": "levels", "generation": 1},
                "roles": {"label": "band", "y": "level"}
            },
            "lod": "auto",
            "legend_position": "hidden",
            "annotations": [{
                "id": "mid", "label": "Mid band", "target": "category",
                "x": null, "y": null, "category": "Mid", "color": "#ff0000",
                "series_index": null
            }]
        }))
        .unwrap();
        valid.validate().unwrap();

        let missing_label: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "bar",
            "id": "levels",
            "data": {
                "source": {"kind": "dataset", "id": "levels", "generation": 1},
                "roles": {"y": "level"}
            },
            "lod": "auto"
        }))
        .unwrap();
        assert!(matches!(
            missing_label.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let unsupported: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "pie",
            "id": "levels",
            "data": {
                "source": {"kind": "dataset", "id": "levels", "generation": 1},
                "roles": {"label": "band", "y": "level"}
            },
            "lod": "auto",
            "legend_position": "right"
        }))
        .unwrap();
        assert!(matches!(
            unsupported.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn treemap_resource_chart_accepts_keyed_selection_and_rejects_bad_roles() {
        let value = serde_json::json!({
            "chart": "treemap",
            "id": "bands",
            "data": {
                "source": {
                    "kind": "dataset", "id": "bands", "generation": 1, "key": "id"
                },
                "roles": {"row_id": "id", "parent": "parent", "size": "value"}
            },
            "lod": "auto",
            "selection_action": "band-selected",
            "tiling_method": "binary",
            "padding": 2.0,
            "colors": ["#112233", "#abcdef"],
            "hover": false,
            "renderer_2d": "vello",
            "vello_backend": "cpu"
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut bad_color = value.clone();
        bad_color["colors"] = serde_json::json!(["red"]);
        let node: PxChartV2Node = serde_json::from_value(bad_color).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut bad_key = value.clone();
        bad_key["data"]["source"]["key"] = serde_json::json!("other");
        let node: PxChartV2Node = serde_json::from_value(bad_key).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut bad_method = value;
        bad_method["tiling_method"] = serde_json::json!("spiral");
        let node: PxChartV2Node = serde_json::from_value(bad_method).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn cartesian_resource_chart_accepts_viewport_events_only() {
        let value = serde_json::json!({
            "chart": "scatter",
            "id": "points",
            "data": {
                "source": {"kind": "dataset", "id": "points", "generation": 1},
                "roles": {"x": "frequency", "y": "spl"}
            },
            "lod": "auto",
            "viewport_action": "viewport-changed"
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        // Bar charts interact in category index space; the host slices the
        // visible categories from the retained x domain.
        let mut bar = value.clone();
        bar["chart"] = serde_json::json!("bar");
        let node: PxChartV2Node = serde_json::from_value(bar).unwrap();
        node.validate().unwrap();

        let mut unsupported = value;
        unsupported["chart"] = serde_json::json!("pie");
        let node: PxChartV2Node = serde_json::from_value(unsupported).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn line_resource_chart_accepts_secondary_axis_series() {
        let value = serde_json::json!({
            "chart": "line",
            "id": "dual-axis",
            "data": {
                "source": {"kind": "dataset", "id": "dual-axis", "generation": 1},
                "roles": {
                    "x": "frequency",
                    "y": "level",
                    "y2": "phase",
                    "series": "channel",
                    "color": "channel",
                    "dash": "channel"
                }
            },
            "lod": "auto",
            "y2_label": "Phase (degrees)",
            "y2_range": [-180.0, 180.0],
            "renderer_2d": "legacy",
            "vello_backend": "cpu",
            "graph_ratio": 0.75,
            "hidden_series": [1],
            "legend_action": "series-toggled"
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut invalid = value;
        invalid["chart"] = serde_json::json!("scatter");
        let node: PxChartV2Node = serde_json::from_value(invalid).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_contour_and_isoline_sampling_configuration() {
        let value = serde_json::json!({
            "chart": "isoline",
            "id": "levels",
            "data": {
                "source": {"kind": "array_data", "id": "grid", "generation": 1},
                "roles": {}
            },
            "lod": "auto",
            "contour_upsample_factor": 4,
            "smooth_strokes": true,
            "smoothing_iterations": 3,
            "smoothing_max_deviation_px": 1.25
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut invalid_factor = value.clone();
        invalid_factor["contour_upsample_factor"] = serde_json::json!(9);
        let node: PxChartV2Node = serde_json::from_value(invalid_factor).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("contour");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_bar_layout_configuration() {
        let value = serde_json::json!({
            "chart": "bar",
            "id": "bars",
            "data": {
                "source": {"kind": "dataset", "id": "bar-data", "generation": 1},
                "roles": {"x": "category", "y": "value"}
            },
            "lod": "auto",
            "bar_gap": 7.5,
            "border_radius": 4.0
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut negative = value.clone();
        negative["bar_gap"] = serde_json::json!(-1.0);
        let node: PxChartV2Node = serde_json::from_value(negative).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("line");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_box_plot_presentation_configuration() {
        let value = serde_json::json!({
            "chart": "box_plot",
            "id": "distribution",
            "data": {
                "source": {"kind": "dataset", "id": "box-data", "generation": 1},
                "roles": {"x": "x", "y": "y"}
            },
            "lod": "auto",
            "box_color": "#abcdef",
            "median_color": "#112233",
            "whisker_color": "#445566",
            "outlier_color": "#778899",
            "box_opacity": 0.75,
            "box_width": 24.0,
            "outlier_radius": 3.5,
            "bins": 8
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut invalid_color = value.clone();
        invalid_color["median_color"] = serde_json::json!("red");
        let node: PxChartV2Node = serde_json::from_value(invalid_color).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut invalid_bins = value.clone();
        invalid_bins["bins"] = serde_json::json!(0);
        let node: PxChartV2Node = serde_json::from_value(invalid_bins).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("line");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_surface_axis_and_wireframe_configuration() {
        let value = serde_json::json!({
            "chart": "surface",
            "id": "terrain",
            "data": {
                "source": {
                    "kind": "array_data",
                    "id": "surface-grid",
                    "generation": 1,
                    "shape": [3, 4],
                    "dtype": "f32"
                },
                "roles": {}
            },
            "lod": "auto",
            "wireframe": true,
            "x_log": true,
            "y_log": true,
            "z_range": [0.1, 12.0],
            "x_label": "Longitude",
            "y_label": "Latitude",
            "z_label": "Elevation"
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut invalid_range = value.clone();
        invalid_range["z_range"] = serde_json::json!([2.0, 1.0]);
        let node: PxChartV2Node = serde_json::from_value(invalid_range).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("line");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_pie_presentation_configuration() {
        let value = serde_json::json!({
            "chart": "pie",
            "id": "share",
            "data": {
                "source": {"kind": "dataset", "id": "pie-data", "generation": 1},
                "roles": {"label": "label", "y": "value"}
            },
            "lod": "auto",
            "colors": ["#112233", "#445566"],
            "pad_angle": 0.02,
            "corner_radius": 3.0,
            "sort": false
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut invalid_colors = value.clone();
        invalid_colors["colors"] = serde_json::json!([]);
        let node: PxChartV2Node = serde_json::from_value(invalid_colors).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("bar");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_area_presentation_configuration() {
        let value = serde_json::json!({
            "chart": "area",
            "id": "filled",
            "data": {
                "source": {"kind": "dataset", "id": "area-data", "generation": 1},
                "roles": {"x": "x", "y": "y"}
            },
            "lod": "auto",
            "fill_color": "#336699",
            "curve": "natural",
            "x_log": true,
            "y_log": true
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut invalid_color = value.clone();
        invalid_color["fill_color"] = serde_json::json!("blue");
        let node: PxChartV2Node = serde_json::from_value(invalid_color).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("scatter");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_primary_series_color_configuration() {
        let value = serde_json::json!({
            "chart": "scatter",
            "id": "points",
            "data": {
                "source": {"kind": "dataset", "id": "points", "generation": 1},
                "roles": {"x": "x", "y": "y", "color": "group"}
            },
            "lod": "auto",
            "primary_color": "#abcdef"
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("area");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_dense_grid_axes_and_isoline_color() {
        let value = serde_json::json!({
            "chart": "isoline",
            "id": "levels",
            "data": {
                "source": {
                    "kind": "array_data",
                    "id": "grid",
                    "generation": 1,
                    "shape": [3, 4],
                    "dtype": "f32"
                },
                "roles": {}
            },
            "lod": "auto",
            "x_log": true,
            "y_log": true,
            "x_range": [1.0, 4.0],
            "y_range": [1.0, 3.0],
            "stroke_color": "#123456"
        });
        let node: PxChartV2Node = serde_json::from_value(value.clone()).unwrap();
        node.validate().unwrap();

        let mut wrong_kind = value;
        wrong_kind["chart"] = serde_json::json!("heatmap");
        let node: PxChartV2Node = serde_json::from_value(wrong_kind).unwrap();
        assert!(matches!(
            node.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn app_window_size_is_optional_but_rejects_invalid_explicit_values() {
        let mut app = app_with_content(serde_json::json!({
            "kind": "text",
            "id": "body",
            "text": "Ready"
        }));
        assert_eq!(app.width, None);
        assert_eq!(app.height, None);
        app.validate().unwrap();

        app.width = Some(-1.0);
        assert!(matches!(
            app.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_native_color_picker_hex_contract() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "color_picker", "id": "accent", "value": "#ff00ffaa"
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "color_picker", "id": "accent", "value": "not-a-color"
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_native_thinking_orb_contract() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "thinking_orb",
                "id": "working-orb",
                "state": "working",
                "size": 192.0,
                "points_per_sphere": 512.0,
                "speed": 0.25,
                "dot_scale": 4.0,
                "dot_color": "#60a5fa"
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        for (property, value) in [
            ("state", serde_json::json!("unknown")),
            ("size", serde_json::json!(-1.0)),
            ("points_per_sphere", serde_json::json!(0.0)),
            ("speed", serde_json::json!(-0.5)),
            ("dot_scale", serde_json::json!(0.0)),
            ("dot_color", serde_json::json!("blue")),
        ] {
            let mut content = serde_json::json!({
                "kind": "thinking_orb",
                "id": "working-orb",
                "state": "working"
            });
            content[property] = value;
            assert_invalid_content(content);
        }
    }

    #[test]
    fn validates_accordion_items_and_expansion() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "accordion", "id": "advanced", "expanded": ["solver"],
                "items": [{"id": "solver", "title": "Solver", "children": [
                    {"kind": "text", "text": "Tolerance"}
                ]}]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "accordion", "id": "advanced", "expanded": ["missing"],
                "items": [{"id": "solver", "title": "Solver"}]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_table_sorting_contract() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "table", "id": "runs", "sort_action": "sort_runs",
                "sort_column": "frequency", "sort_direction": "descending",
                "columns": [{"id": "frequency", "label": "Frequency", "sortable": true, "width": 120.0}]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "table", "id": "runs", "sort_column": "missing",
                "sort_direction": "sideways", "columns": [{"id": "frequency", "label": "Frequency"}]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let invalid_resize: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "table", "resize_action": "resize_column",
                "columns": [{"id": "frequency", "label": "Frequency"}]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid_resize.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn interactive_actions_require_stable_node_ids() {
        let invalid_button: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "button", "label": "Run", "action": "run"
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid_button.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let invalid_tabs: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "tabs", "items": ["Configuration"], "action": "set_tab"
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid_tabs.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_list_editor_row_ids() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "list_editor", "id": "frequencies",
                "rows": [{"id": "f-100", "label": "100 Hz", "value": 100.0}]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "list_editor", "id": "frequencies",
                "rows": [{"id": "same", "label": "100 Hz"}, {"id": "same", "label": "200 Hz"}]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_form_summary_references() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "form", "id": "simulation", "errors": [
                    {"control_id": "frequency", "message": "Enter a frequency"}
                ],
                "children": [{"kind": "number_input", "id": "frequency", "value": 100.0}]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "form", "id": "simulation", "errors": [{"control_id": "", "message": "Missing"}]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_stepper_navigation_state() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "stepper", "id": "workflow", "steps": ["Model", "Run"], "active": 0
            }}]
        }))
        .unwrap();
        app.validate().unwrap();
        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "stepper", "id": "workflow", "steps": ["Model"], "active": 1
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn parses_minimal_app_ir() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{
                "id": "overview",
                "label": "Overview",
                "content": {
                    "kind": "vstack",
                    "children": [{"kind": "heading", "text": "Hello", "level": 1}]
                }
            }]
        }))
        .expect("app ir");

        assert_eq!(app.schema_version, PYTHON_APP_IR_SCHEMA_VERSION);
        assert_eq!(app.title, "Demo");
        app.validate().expect("valid app");
    }

    #[test]
    fn validates_app_ir_schema_version() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "schema_version": 999,
            "title": "Demo",
            "sections": [{
                "id": "overview",
                "label": "Overview",
                "content": {"kind": "text", "text": "Hello"}
            }]
        }))
        .expect("app ir");

        assert!(matches!(
            app.validate(),
            Err(UiIrError::UnsupportedSchemaVersion {
                schema: "python_app_ir",
                version: 999,
                supported: PYTHON_APP_IR_SCHEMA_VERSION,
            })
        ));
    }

    #[test]
    fn rejects_removed_v1_chart_protocol_at_deserialization() {
        let error = serde_json::from_value::<PythonAppIr>(serde_json::json!({
            "title": "legacy",
            "sections": [{
                "id": "chart",
                "label": "Chart",
                "content": {
                    "kind": "chart",
                    "chart": "line",
                    "id": "legacy-chart",
                    "x": [1.0],
                    "y": [2.0]
                }
            }]
        }))
        .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("unknown variant `chart`"));
        assert!(message.contains("px_chart_v2"));
    }

    #[test]
    fn validates_empty_sections_and_ids() {
        let empty: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": []
        }))
        .unwrap();
        assert!(matches!(empty.validate(), Err(UiIrError::EmptySections)));

        let missing_id: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "", "label": "Bad", "content": {"kind": "text", "text": "x"}}]
        }))
        .unwrap();
        assert!(matches!(
            missing_id.validate(),
            Err(UiIrError::EmptySectionId { .. })
        ));
    }

    #[test]
    fn validates_nested_cards_and_stacks() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{
                "id": "s",
                "label": "S",
                "content": {
                    "kind": "card",
                    "children": [{
                        "kind": "vstack",
                        "children": [{"kind": "hstack", "children": [{"kind": "text", "text": "x"}]}]
                    }]
                }
            }]
        }))
        .unwrap();
        app.validate().unwrap();
    }

    #[test]
    fn validates_path_input_modes_and_filters() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "path_input", "id": "model", "mode": "open_file",
                "filters": [{"label": "Models", "extensions": ["mlg", "json"]}],
                "value": "speaker.mlg", "must_exist": true
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid_mode: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "path_input", "id": "model", "mode": "remote_url"
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid_mode.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_native_breadcrumb_and_alert_contracts() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "vstack", "children": [
                    {"kind": "breadcrumbs", "id": "location", "separator": "chevron",
                     "action": "navigate", "items": [
                        {"id": "home", "label": "Home"}, {"id": "run", "label": "Run"}
                     ]},
                    {"kind": "alert", "id": "saved", "message": "Saved", "variant": "success",
                     "closeable": true, "action": "dismiss"},
                    {"kind": "toast", "id": "queued", "message": "Queued", "duration_secs": 3.0}
                    ,{"kind": "tooltip", "id": "help-tip", "content": "Explain this",
                      "placement": "bottom", "child": {"kind": "button", "id": "help", "label": "Help"}},
                    {"kind": "empty_state", "title": "No runs", "action": {
                        "kind": "button", "id": "create", "label": "Create"
                    }}
                ]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "alert", "id": "saved", "message": "Saved", "action": "dismiss"
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let invalid_duration: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "toast", "id": "queued", "message": "Queued", "duration_secs": 0.0
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid_duration.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let invalid_tooltip: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "tooltip", "id": "help-tip", "content": "Explain", "placement": "diagonal",
                "child": {"kind": "text", "text": "Help"}
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid_tooltip.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));

        let invalid_empty: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "empty_state", "title": ""
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid_empty.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_native_dialog_slots_and_size() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "dialog", "id": "details", "title": "Details", "size": "lg",
                "content": [{"kind": "text", "text": "Ready"}],
                "footer": [{"kind": "button", "id": "close", "label": "Close", "action": "close"}],
                "close_action": "dismiss"
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "dialog", "id": "details", "size": "giant"
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_native_context_menu_and_popover_slots() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "vstack", "children": [
                    {"kind": "context_menu", "id": "actions", "position": [12.0, 24.0],
                     "items": [{"id": "run", "label": "Run"}, {"separator": true}],
                     "action": "select_action", "close_action": "close_actions"},
                    {"kind": "popover", "id": "details", "placement": "bottom_end", "width": 220.0,
                     "trigger": {"kind": "button", "id": "more", "label": "More"},
                     "content": [{"kind": "text", "text": "Details"}]}
                ]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "context_menu", "id": "actions", "items": [
                    {"id": "run", "label": "Run", "checked": true}
                ]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_native_menu_and_menu_bar_state() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "vstack", "children": [
                    {"kind": "menu", "id": "actions", "focused_index": 0,
                     "items": [{"id": "run", "label": "Run"}]},
                    {"kind": "menu_bar", "id": "app-menu", "active_menu": "file",
                     "items": [{"id": "file", "label": "File", "items": [{"id": "quit", "label": "Quit"}]}]}
                ]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "menu_bar", "id": "app-menu", "active_menu": "unknown",
                "items": [{"id": "file", "label": "File"}]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_shell_and_navigation_nodes() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "app_shell", "id": "shell", "sidebar_side": "right",
                "header": {"kind": "top_nav", "id": "nav", "brand": "Demo",
                    "items": [{"id": "home", "label": "Home", "active": true}]},
                "content": {"kind": "text", "text": "Body"},
                "footer": {"kind": "mobile_nav", "id": "tabs", "selected": "home",
                    "items": [{"id": "home", "label": "Home", "icon": "H"}]}
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "mobile_nav", "id": "tabs", "selected": "unknown",
                "items": [{"id": "home", "label": "Home"}]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_date_range_input_bounds() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "date_range_input", "id": "stay",
                "start": "2026-10-01", "end": "2026-10-07", "clearable": true
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        for content in [
            serde_json::json!({"kind": "date_range_input", "id": "stay", "start": "10/01/2026"}),
            serde_json::json!({"kind": "date_range_input", "id": "stay",
                "start": "2026-10-07", "end": "2026-10-01"}),
        ] {
            let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
                "title": "Demo",
                "sections": [{"id": "main", "label": "Main", "content": content}]
            }))
            .unwrap();
            assert!(matches!(
                invalid.validate(),
                Err(UiIrError::InvalidPatch { .. })
            ));
        }
    }

    #[test]
    fn validates_time_and_datetime_values() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [
                {"id": "a", "label": "A", "content": {
                    "kind": "time_input", "id": "standup", "value": "09:30"
                }},
                {"id": "b", "label": "B", "content": {
                    "kind": "date_time_input", "id": "launch",
                    "date": "2026-10-07", "time": "09:30"
                }},
            ]
        }))
        .unwrap();
        app.validate().unwrap();

        for content in [
            serde_json::json!({"kind": "time_input", "id": "standup", "value": "9:30"}),
            serde_json::json!({"kind": "time_input", "id": "standup", "value": "24:00"}),
            serde_json::json!({"kind": "date_time_input", "id": "launch", "date": "10/07/2026"}),
            serde_json::json!({"kind": "date_time_input", "id": "launch", "time": "nope"}),
        ] {
            let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
                "title": "Demo",
                "sections": [{"id": "main", "label": "Main", "content": content}]
            }))
            .unwrap();
            assert!(matches!(
                invalid.validate(),
                Err(UiIrError::InvalidPatch { .. })
            ));
        }
    }

    #[test]
    fn validates_chat_markdown_and_blockquote_content() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [
                {"id": "a", "label": "A", "content": {
                    "kind": "chat", "id": "thread",
                    "messages": [
                        {"author": "Ada", "body": "Hi", "role": "user"},
                        {"author": "Bot", "body": "Hello", "role": "assistant"},
                    ]
                }},
                {"id": "b", "label": "B", "content": {
                    "kind": "markdown", "source": "# Title"
                }},
                {"id": "c", "label": "C", "content": {
                    "kind": "blockquote", "quote": "Ship it.", "cite": "Captain"
                }},
            ]
        }))
        .unwrap();
        app.validate().unwrap();

        for content in [
            serde_json::json!({"kind": "chat", "id": "thread",
                "messages": [{"author": "Ada", "body": "Hi", "role": "owner"}]}),
            serde_json::json!({"kind": "chat", "id": "thread",
                "messages": [{"author": "Ada", "body": "  ", "role": "user"}]}),
            serde_json::json!({"kind": "markdown", "source": "   "}),
            serde_json::json!({"kind": "blockquote", "quote": ""}),
        ] {
            let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
                "title": "Demo",
                "sections": [{"id": "main", "label": "Main", "content": content}]
            }))
            .unwrap();
            assert!(matches!(
                invalid.validate(),
                Err(UiIrError::InvalidPatch { .. })
            ));
        }
    }

    #[test]
    fn validates_overlay_preview_nodes() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [
                {"id": "a", "label": "A", "content": {
                    "kind": "lightbox", "src": "assets/painting.png",
                    "caption": "Gallery preview"
                }},
                {"id": "b", "label": "B", "content": {
                    "kind": "hover_card", "title": "Ada",
                    "placement": "right", "size": "lg"
                }},
                {"id": "c", "label": "C", "content": {
                    "kind": "layer",
                    "children": [{"kind": "text", "text": "Hi"}]
                }},
            ]
        }))
        .unwrap();
        app.validate().unwrap();

        for content in [
            serde_json::json!({"kind": "lightbox", "src": "   "}),
            serde_json::json!({"kind": "hover_card", "title": ""}),
            serde_json::json!({"kind": "hover_card", "title": "Ada", "placement": "center"}),
            serde_json::json!({"kind": "hover_card", "title": "Ada", "size": "xl"}),
        ] {
            let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
                "title": "Demo",
                "sections": [{"id": "main", "label": "Main", "content": content}]
            }))
            .unwrap();
            assert!(matches!(
                invalid.validate(),
                Err(UiIrError::InvalidPatch { .. })
            ));
        }
    }

    #[test]
    fn validates_content_rotation_and_detail_nodes() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [
                {"id": "a", "label": "A", "content": {
                    "kind": "carousel", "index": 1,
                    "slides": [
                        {"title": "Fast", "body": "Starts fast."},
                        {"title": "Portable", "body": "Runs anywhere."},
                    ]
                }},
                {"id": "b", "label": "B", "content": {
                    "kind": "selectable_card", "title": "Pro",
                    "description": "For teams.", "selected": true,
                }},
                {"id": "c", "label": "C", "content": {
                    "kind": "citation", "text": "Move slowly.",
                    "source": "Handbook", "variant": "block",
                }},
                {"id": "d", "label": "D", "content": {
                    "kind": "timestamp", "text": "Edited 2 hours ago"
                }},
                {"id": "e", "label": "E", "content": {
                    "kind": "metadata_list",
                    "entries": [{"label": "Author", "value": "Ada"}]
                }},
            ]
        }))
        .unwrap();
        app.validate().unwrap();

        for content in [
            serde_json::json!({"kind": "carousel",
                "slides": [{"title": "  ", "body": "Empty title"}]}),
            serde_json::json!({"kind": "selectable_card", "title": ""}),
            serde_json::json!({"kind": "citation", "text": "  "}),
            serde_json::json!({"kind": "citation",
                "text": "Move slowly.", "variant": "sideways"}),
            serde_json::json!({"kind": "timestamp", "text": ""}),
            serde_json::json!({"kind": "metadata_list",
                "entries": [{"label": "", "value": "Ada"}]}),
        ] {
            let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
                "title": "Demo",
                "sections": [{"id": "main", "label": "Main", "content": content}]
            }))
            .unwrap();
            assert!(matches!(
                invalid.validate(),
                Err(UiIrError::InvalidPatch { .. })
            ));
        }
    }

    #[test]
    fn validates_calendar_pagination_and_list_nodes() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "vstack", "children": [
                    {"kind": "calendar", "id": "departure", "year": 2026, "month": 10,
                     "selected": "2026-10-07", "select_action": "pick-day"},
                    {"kind": "pagination", "id": "results", "page": 5, "total_pages": 12,
                     "change_action": "turn-page"},
                    {"kind": "list", "id": "servers", "selected": "a", "select_action": "pick-row",
                     "items": [
                        {"id": "a", "label": "Alpha", "description": "Primary"},
                        {"id": "b", "label": "Beta", "disabled": true},
                    ]},
                ]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        for content in [
            serde_json::json!({"kind": "calendar", "year": 2026, "month": 13}),
            serde_json::json!({"kind": "calendar", "year": 2026, "month": 10,
                "selected": "Oct 7"}),
            serde_json::json!({"kind": "pagination", "page": 0, "total_pages": 4}),
            serde_json::json!({"kind": "pagination", "page": 5, "total_pages": 4}),
            serde_json::json!({"kind": "list", "items": []}),
            serde_json::json!({"kind": "list", "items": [{"id": "", "label": "No id"}]}),
        ] {
            let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
                "title": "Demo",
                "sections": [{"id": "main", "label": "Main", "content": content}]
            }))
            .unwrap();
            assert!(matches!(
                invalid.validate(),
                Err(UiIrError::InvalidPatch { .. })
            ));
        }
    }

    #[test]
    fn validates_native_confirmation_dialog_actions() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "confirm_dialog", "id": "delete", "title": "Delete?",
                "message": "This cannot be undone.", "variant": "destructive",
                "confirm_action": "delete", "cancel_action": "keep"
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "confirm_dialog", "id": "delete", "message": "", "variant": "unknown"
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_slider_ranges_and_steps() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "slider", "id": "gain", "value": 0.5,
                "min": 0.0, "max": 1.0, "step": 0.1,
                "action": "preview", "commit_action": "commit"
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "slider", "id": "gain", "value": 0.5,
                "min": 1.0, "max": 0.0, "step": 0.0
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn patches_update_transactionally_and_reject_unknown_ids() {
        let mut app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Demo",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "vstack", "id": "root", "children": [
                    {"kind": "metric", "id": "metric", "label": "Count", "value": "0"}
                ]
            }}]
        }))
        .unwrap();
        app.apply_patch_ops(&[crate::session::PatchOp::Set {
            id: "metric".into(),
            property: "value".into(),
            value: serde_json::json!("1"),
        }])
        .unwrap();
        assert_eq!(
            serde_json::to_value(&app).unwrap()["sections"][0]["content"]["children"][0]["value"],
            "1"
        );

        let before = app.clone();
        let error = app
            .apply_patch_ops(&[
                crate::session::PatchOp::Set {
                    id: "metric".into(),
                    property: "value".into(),
                    value: serde_json::json!("2"),
                },
                crate::session::PatchOp::Set {
                    id: "missing".into(),
                    property: "value".into(),
                    value: serde_json::json!("x"),
                },
            ])
            .unwrap_err();
        assert!(matches!(error, UiIrError::UnknownNodeId { .. }));
        assert_eq!(app, before);
    }

    #[test]
    fn mesh_plot_selection_camera_and_viewport_patches_are_transactional() {
        let mut app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Mesh",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "mesh_plot", "id": "plot", "spec": {
                    "schema_version": 1, "id": "plot",
                    "geometry": {
                        "id": "mesh",
                        "positions": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                        "triangles": [[0, 1, 2]]
                    },
                    "field": {"values": [0.0, 0.5, 1.0], "association": "vertex"},
                    "mode": "scalar_fill"
                }
            }}]
        }))
        .unwrap();
        app.validate().unwrap();
        app.apply_patch_ops(&[
            crate::session::PatchOp::SetMeshPlotSelection {
                plot_id: "plot".into(),
                generation: 1,
                selection: serde_json::json!({"cell_index": 0}),
            },
            crate::session::PatchOp::SetMeshPlotCamera {
                plot_id: "plot".into(),
                generation: 1,
                camera: serde_json::json!({"azimuth": 0.5}),
            },
            crate::session::PatchOp::SetMeshPlotViewport {
                plot_id: "plot".into(),
                generation: 1,
                viewport: serde_json::json!({"x": [0.0, 1.0], "y": [0.0, 1.0]}),
            },
            crate::session::PatchOp::SetMeshPlotProp {
                plot_id: "plot".into(),
                generation: 1,
                property: "axes".into(),
                value: serde_json::json!({
                    "horizontal_label": "distance",
                    "vertical_label": "height",
                    "unit": "m",
                    "x_range": [0.0, 2.0],
                    "y_range": [-1.0, 3.0],
                    "show_grid": false
                }),
            },
            crate::session::PatchOp::SetMeshPlotProp {
                plot_id: "plot".into(),
                generation: 1,
                property: "missing_value_policy".into(),
                value: serde_json::json!("mask_nan"),
            },
        ])
        .unwrap();
        let value = serde_json::to_value(&app).unwrap();
        assert_eq!(
            value["sections"][0]["content"]["spec"]["selection"]["cell_index"],
            0
        );
        assert_eq!(
            value["sections"][0]["content"]["spec"]["camera"]["azimuth"],
            0.5
        );
        assert_eq!(value["sections"][0]["content"]["spec"]["axes"]["unit"], "m");
        assert_eq!(
            value["sections"][0]["content"]["spec"]["axes"]["show_grid"],
            false
        );
        assert_eq!(
            value["sections"][0]["content"]["spec"]["missing_value_policy"],
            "mask_nan"
        );
        app.apply_patch_ops(&[
            crate::session::PatchOp::ClearMeshPlotSelection {
                plot_id: "plot".into(),
                generation: 2,
            },
            crate::session::PatchOp::ResetMeshPlotCamera {
                plot_id: "plot".into(),
                generation: 2,
            },
            crate::session::PatchOp::ResetMeshPlotViewport {
                plot_id: "plot".into(),
                generation: 2,
            },
        ])
        .unwrap();
        let value = serde_json::to_value(&app).unwrap();
        assert!(value["sections"][0]["content"]["spec"]["selection"].is_null());
        assert!(value["sections"][0]["content"]["spec"]["camera"].is_null());
        assert!(value["sections"][0]["content"]["spec"]["viewport"].is_null());
    }

    #[test]
    fn mesh_plot_revolve_property_patch_is_transactional() {
        let mut app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Revolve",
            "sections": [{"id": "main", "label": "Main", "content": {
                "kind": "mesh_plot", "id": "plot", "spec": {
                    "schema_version": 1, "id": "plot",
                    "geometry": {
                        "id": "mesh",
                        "positions": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                        "triangles": [[0, 1, 2]]
                    },
                    "view": "axisymmetric_revolve",
                    "mode": "mesh"
                }
            }}]
        }))
        .unwrap();
        app.validate().unwrap();
        app.apply_patch_ops(&[crate::session::PatchOp::SetMeshPlotProp {
            plot_id: "plot".into(),
            generation: 1,
            property: "revolve".into(),
            value: serde_json::json!({
                "radial": "y",
                "axial": "z",
                "start_angle": 0.25,
                "sweep_angle": 1.5,
                "segments": 32,
                "end_caps": true
            }),
        }])
        .unwrap();

        let value = serde_json::to_value(&app).unwrap();
        assert_eq!(
            value["sections"][0]["content"]["spec"]["revolve"]["segments"],
            32
        );
        assert_eq!(
            value["sections"][0]["content"]["spec"]["revolve"]["end_caps"],
            true
        );
    }

    #[test]
    fn validates_native_audio_controls_meters_and_spectrum() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Audio",
            "sections": [{"id": "audio", "label": "Audio", "content": {
                "kind": "vstack",
                "children": [
                    {"kind": "audio_potentiometer", "id": "gain", "value": 0.5, "min": 0.0, "max": 1.0, "label": "Gain", "action": "preview", "commit_action": "commit"},
                    {"kind": "audio_vertical_slider", "id": "frequency", "value": 1000.0, "min": 20.0, "max": 20000.0, "scale": "logarithmic", "with_ticks": true},
                    {"kind": "audio_volume_knob", "id": "volume", "value": 0.7, "muted": true},
                    {"kind": "audio_horizontal_meter", "id": "hm", "levels": [-12.0, -6.0], "peaks": [-3.0, -1.0], "channel_names": ["L", "R"]},
                    {"kind": "audio_level_meter", "id": "lm", "levels": [-12.0, -6.0], "peaks": [-3.0, -1.0], "channel_names": ["L", "R"]},
                    {"kind": "audio_spectrum", "id": "spectrum", "magnitudes": [-80.0, -40.0], "previous": [-90.0, -50.0], "minimum_frequency": 20.0, "maximum_frequency": 20000.0}
                ]
            }}]
        }))
        .unwrap();
        app.validate().unwrap();

        let invalid: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Audio",
            "sections": [{"id": "audio", "label": "Audio", "content": {
                "kind": "audio_level_meter", "id": "meter", "levels": [-12.0, -6.0], "peaks": [-3.0]
            }}]
        }))
        .unwrap();
        assert!(matches!(
            invalid.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    fn validates_miniapp_defaults_dimensions_theme_and_language() {
        let mut app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Mini app",
            "miniapp": {
                "title": "Native shell",
                "width": 960.0,
                "height": 640.0,
                "app_name": "contract-test"
            },
            "sections": [{
                "id": "main",
                "label": "Main",
                "content": {"kind": "text", "text": "Ready"}
            }]
        }))
        .unwrap();
        let miniapp = app.miniapp.as_ref().unwrap();
        assert!(miniapp.scrollable);
        assert_eq!(miniapp.initial_theme, "dark");
        assert_eq!(miniapp.initial_language, "english");
        app.validate().unwrap();

        app.miniapp.as_mut().unwrap().width = 0.0;
        assert!(matches!(
            app.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
        app.miniapp.as_mut().unwrap().width = 960.0;
        app.miniapp.as_mut().unwrap().initial_theme = "sepia".into();
        assert!(matches!(
            app.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
        app.miniapp.as_mut().unwrap().initial_theme = "carbon_gray_100".into();
        app.miniapp.as_mut().unwrap().initial_language = "klingon".into();
        assert!(matches!(
            app.validate(),
            Err(UiIrError::InvalidPatch { .. })
        ));
    }

    #[test]
    #[allow(
        clippy::assert_is_empty,
        reason = "lint's bare `[]` does not infer a type here"
    )]
    fn patch_operations_cover_structural_edits_and_rejections() {
        use crate::session::PatchOp;

        let mut tree = serde_json::json!({
            "sections": [{"content": {
                "kind": "vstack", "id": "root", "children": [
                    {"kind": "metric", "id": "first", "label": "First", "value": "1"},
                    {"kind": "card", "id": "nested", "children": [
                        {"kind": "text", "id": "deep", "text": "Deep"}
                    ]}
                ]
            }}]
        });

        apply_patch_op(
            &mut tree,
            &PatchOp::Replace {
                id: "first".into(),
                node: serde_json::json!({"kind": "badge", "id": "first", "text": "New"}),
            },
        )
        .unwrap();
        apply_patch_op(
            &mut tree,
            &PatchOp::Insert {
                parent_id: "root".into(),
                index: 1,
                node: serde_json::json!({"kind": "text", "id": "middle", "text": "Middle"}),
            },
        )
        .unwrap();
        apply_patch_op(
            &mut tree,
            &PatchOp::Reorder {
                parent_id: "root".into(),
                child_ids: vec!["nested".into(), "middle".into(), "first".into()],
            },
        )
        .unwrap();
        apply_patch_op(&mut tree, &PatchOp::Remove { id: "deep".into() }).unwrap();
        let children = tree["sections"][0]["content"]["children"]
            .as_array()
            .unwrap();
        assert_eq!(node_id(&children[0]), Some("nested"));
        assert_eq!(node_id(&children[1]), Some("middle"));
        assert_eq!(node_id(&children[2]), Some("first"));
        assert!(
            tree["sections"][0]["content"]["children"][0]["children"]
                .as_array()
                .unwrap()
                .is_empty()
        );

        let rejected = [
            PatchOp::Set {
                id: "first".into(),
                property: "missing".into(),
                value: Value::Null,
            },
            PatchOp::Replace {
                id: "first".into(),
                node: serde_json::json!({"id": "first"}),
            },
            PatchOp::Insert {
                parent_id: "root".into(),
                index: 99,
                node: serde_json::json!({"kind": "text", "text": "late"}),
            },
            PatchOp::Insert {
                parent_id: "first".into(),
                index: 0,
                node: serde_json::json!({"kind": "text", "text": "child"}),
            },
            PatchOp::Reorder {
                parent_id: "root".into(),
                child_ids: vec!["first".into()],
            },
            PatchOp::Reorder {
                parent_id: "root".into(),
                child_ids: vec!["nested".into(), "middle".into(), "unknown".into()],
            },
            PatchOp::Remove {
                id: "unknown".into(),
            },
        ];
        for operation in rejected {
            assert!(apply_patch_op(&mut tree.clone(), &operation).is_err());
        }

        assert!(
            apply_patch_op(
                &mut tree.clone(),
                &PatchOp::Insert {
                    parent_id: "root".into(),
                    index: 0,
                    node: serde_json::json!({"id": "missing-kind"}),
                }
            )
            .is_err()
        );
    }

    #[test]
    fn nested_form_targets_cover_every_retained_container_and_control() {
        let fixtures = [
            (
                serde_json::json!({"kind": "vstack", "children": [{"kind": "text_input", "id": "target"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "card", "children": [{"kind": "number_input", "id": "target", "value": 1.0}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "form", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "accordion", "id": "a", "items": [{"id": "target", "title": "T"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "tooltip", "id": "tip", "content": "Tip", "child": {"kind": "slider", "id": "target", "value": 1.0, "min": 0.0, "max": 2.0}}),
                "target",
            ),
            (
                serde_json::json!({"kind": "empty_state", "title": "Empty", "action": {"kind": "select", "id": "target", "value": "a", "options": [{"value": "a", "label": "A"}]}}),
                "target",
            ),
            (
                serde_json::json!({"kind": "dialog", "id": "d", "content": [{"kind": "path_input", "id": "target"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "popover", "id": "p", "trigger": {"kind": "checkbox", "id": "target", "value": false, "label": "T"}}),
                "target",
            ),
            (
                serde_json::json!({"kind": "menu_bar", "id": "m", "items": [{"id": "target", "label": "File"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "toggle", "id": "target", "value": true, "label": "T"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "list_editor", "id": "target"}),
                "target",
            ),
        ];
        for (fixture, target) in fixtures {
            let node: UiNode = serde_json::from_value(fixture).unwrap();
            assert!(child_contains_id(&node, target));
        }
        let unrelated: UiNode = serde_json::from_value(serde_json::json!({
            "kind": "text", "text": "no id"
        }))
        .unwrap();
        assert!(!child_contains_id(&unrelated, "target"));
    }

    #[test]
    fn rejects_invalid_component_and_form_contracts() {
        let invalid = [
            serde_json::json!({"kind": "button", "label": ""}),
            serde_json::json!({"kind": "breadcrumbs", "id": "", "items": []}),
            serde_json::json!({"kind": "breadcrumbs", "id": "b", "separator": "pipe", "items": [{"id": "a", "label": "A"}]}),
            serde_json::json!({"kind": "breadcrumbs", "id": "b", "items": [{"id": "a", "label": "A"}, {"id": "a", "label": "Again"}]}),
            serde_json::json!({"kind": "alert", "id": "", "message": ""}),
            serde_json::json!({"kind": "alert", "id": "a", "message": "A", "variant": "loud"}),
            serde_json::json!({"kind": "toast", "id": "t", "message": "T", "closeable": false, "action": "close"}),
            serde_json::json!({"kind": "tooltip", "id": "", "content": "", "child": {"kind": "text", "text": "x"}}),
            serde_json::json!({"kind": "dialog", "id": ""}),
            serde_json::json!({"kind": "menu_bar", "id": "", "items": []}),
            serde_json::json!({"kind": "menu_bar", "id": "m", "items": [{"id": "a", "label": "A"}, {"id": "a", "label": "Again"}]}),
            serde_json::json!({"kind": "menu_bar", "id": "m", "items": [{"id": "a", "label": "A", "items": [{"id": "x", "label": "X"}, {"id": "x", "label": "Again"}]}]}),
            serde_json::json!({"kind": "context_menu", "id": "", "items": []}),
            serde_json::json!({"kind": "context_menu", "id": "m", "items": [{"id": "x", "label": "X"}], "focused_index": 1}),
            serde_json::json!({"kind": "popover", "id": "", "placement": "diagonal", "trigger": {"kind": "text", "text": "x"}}),
            serde_json::json!({"kind": "tabs", "items": [""], "active": 0}),
            serde_json::json!({"kind": "stepper", "id": "", "steps": []}),
            serde_json::json!({"kind": "accordion", "id": ""}),
            serde_json::json!({"kind": "accordion", "id": "a", "multiple": false, "expanded": ["x", "y"], "items": [{"id": "x", "title": "X"}, {"id": "y", "title": "Y"}]}),
            serde_json::json!({"kind": "list_editor", "id": ""}),
            serde_json::json!({"kind": "text_input", "id": "", "width": -1.0}),
            serde_json::json!({"kind": "number_input", "id": "n", "value": 1.0, "min": 2.0, "max": 1.0}),
            serde_json::json!({"kind": "number_input", "id": "n", "value": 1.0, "step": 0.0}),
            serde_json::json!({"kind": "select", "id": "s", "value": "a", "options": []}),
            serde_json::json!({"kind": "checkbox", "id": "c", "value": false, "indeterminate": true, "label": ""}),
            serde_json::json!({"kind": "path_input", "id": "p", "filters": [{"label": "", "extensions": [""]}]}),
            serde_json::json!({"kind": "slider", "id": "", "value": 0.0, "min": 0.0, "max": 1.0}),
            serde_json::json!({"kind": "slider", "id": "s", "value": 0.0, "min": 0.0, "max": 1.0, "step": 0.0}),
            serde_json::json!({"kind": "audio_potentiometer", "id": "a", "value": 0.5, "min": 0.0, "max": 1.0, "size": "huge"}),
            serde_json::json!({"kind": "audio_spectrum", "id": "s", "magnitudes": [1.0], "minimum_frequency": 100.0, "maximum_frequency": 20.0}),
            serde_json::json!({"kind": "scene3d", "id": "", "spec": {}}),
            serde_json::json!({"kind": "scene3d", "id": "scene", "spec": {}, "selection_action": ""}),
        ];
        for content in invalid {
            assert_invalid_content(content);
        }
    }

    #[test]
    fn new_input_and_feedback_nodes_validate_ids_and_value_contracts() {
        let app = app_with_content(serde_json::json!({
            "kind": "vstack",
            "children": [
                {"kind": "file_input", "id": "resume", "file_name": "cv.pdf",
                 "accept": ".pdf", "action": "upload"},
                {"kind": "tokenizer", "id": "tags", "tokens": ["rust"],
                 "placeholder": "Add tag", "action": "retokenize"},
                {"kind": "field", "id": "name-field", "label": "Name",
                 "required": true, "help": "Your name",
                 "child": {"kind": "text", "text": "Ada"}},
                {"kind": "field_status", "id": "name-status",
                 "message": "Looks good", "variant": "success"},
                {"kind": "skeleton", "id": "loading", "variant": "rectangular",
                 "size": "md", "width": 240.0, "height": 16.0},
                {"kind": "confirm_dialog", "id": "quit", "message": "Quit?"},
            ]
        }));
        app.validate().expect("new input nodes validate");

        let invalid = [
            serde_json::json!({"kind": "app_shell", "id": ""}),
            serde_json::json!({"kind": "top_nav", "id": "  ", "items": []}),
            serde_json::json!({"kind": "top_nav", "id": "n", "items": [
                {"id": "a", "label": "A"}, {"id": "a", "label": "B"}]}),
            serde_json::json!({"kind": "top_nav", "id": "n", "items": [
                {"id": "", "label": "A"}]}),
            serde_json::json!({"kind": "mobile_nav", "id": "", "items": []}),
            serde_json::json!({"kind": "mobile_nav", "id": "tabs", "items": []}),
            serde_json::json!({"kind": "mobile_nav", "id": "tabs", "items": [
                {"id": "a", "label": "A"}, {"id": "a", "label": "B"}]}),
            serde_json::json!({"kind": "date_range_input", "id": ""}),
            serde_json::json!({"kind": "time_input", "id": ""}),
            serde_json::json!({"kind": "time_input", "id": "t", "value": "ab:cd"}),
            serde_json::json!({"kind": "date_time_input", "id": ""}),
            serde_json::json!({"kind": "date_time_input", "id": "d", "date": "20ab-01-01"}),
            serde_json::json!({"kind": "chat", "id": ""}),
            serde_json::json!({"kind": "file_input", "id": "  "}),
            serde_json::json!({"kind": "tokenizer", "id": ""}),
            serde_json::json!({"kind": "field", "id": "f",
                "child": {"kind": "grid", "columns": 0}}),
            serde_json::json!({"kind": "field_status", "message": "  "}),
            serde_json::json!({"kind": "field_status", "message": "m", "variant": "bogus"}),
            serde_json::json!({"kind": "skeleton", "variant": "oval"}),
            serde_json::json!({"kind": "skeleton", "size": "xl"}),
            serde_json::json!({"kind": "skeleton", "width": -4.0}),
        ];
        for content in invalid {
            assert_invalid_content(content);
        }
    }

    #[test]
    fn new_layout_nodes_apply_documented_serde_defaults() {
        let grid: UiNode = serde_json::from_value(serde_json::json!({
            "kind": "grid", "children": [{"kind": "text", "text": "a"}]
        }))
        .unwrap();
        let UiNode::Grid(grid) = grid else {
            panic!("expected grid node");
        };
        assert_eq!(grid.columns, 2);

        let ratio: UiNode = serde_json::from_value(serde_json::json!({
            "kind": "aspect_ratio", "children": [{"kind": "text", "text": "a"}]
        }))
        .unwrap();
        let UiNode::AspectRatio(ratio) = ratio else {
            panic!("expected aspect ratio node");
        };
        assert!((ratio.ratio - 16.0 / 9.0).abs() < f32::EPSILON);

        let resizable: UiNode = serde_json::from_value(serde_json::json!({
            "kind": "resizable", "children": [{"kind": "text", "text": "a"}]
        }))
        .unwrap();
        let UiNode::Resizable(resizable) = resizable else {
            panic!("expected resizable node");
        };
        assert_eq!(resizable.handle, "corner");
    }

    #[test]
    fn child_contains_id_traverses_new_layout_and_component_nodes() {
        let fixtures = [
            (
                serde_json::json!({"kind": "grid",
                    "children": [{"kind": "time_input", "id": "target"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "center",
                    "children": [{"kind": "time_input", "id": "target"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "aspect_ratio",
                    "children": [{"kind": "time_input", "id": "target"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "resizable",
                    "children": [{"kind": "time_input", "id": "target"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "visually_hidden",
                    "children": [{"kind": "time_input", "id": "target"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "app_shell", "id": "shell",
                    "content": {"kind": "time_input", "id": "target"}}),
                "target",
            ),
            (
                serde_json::json!({"kind": "top_nav", "id": "nav",
                    "items": [{"id": "target", "label": "T"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "mobile_nav", "id": "tabs",
                    "items": [{"id": "target", "label": "T"}]}),
                "target",
            ),
            (
                serde_json::json!({"kind": "date_range_input", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "time_input", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "date_time_input", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "chat", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "file_input", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "tokenizer", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "field", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "field",
                    "child": {"kind": "time_input", "id": "target"}}),
                "target",
            ),
            (
                serde_json::json!({"kind": "field_status", "id": "target", "message": "m"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "skeleton", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "lightbox", "id": "target", "src": "x.png"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "hover_card", "id": "target", "title": "T"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "layer", "id": "target"}),
                "target",
            ),
            (
                serde_json::json!({"kind": "layer",
                    "children": [{"kind": "time_input", "id": "target"}]}),
                "target",
            ),
        ];
        for (fixture, target) in fixtures {
            let node: UiNode = serde_json::from_value(fixture).unwrap();
            assert!(child_contains_id(&node, target));
        }
        let shell: UiNode = serde_json::from_value(serde_json::json!({
            "kind": "app_shell", "id": "shell",
            "content": {"kind": "time_input", "id": "other"}
        }))
        .unwrap();
        assert!(!child_contains_id(&shell, "target"));
    }

    #[test]
    fn scene2d_replace_commits_and_patch_ops_reject_wrong_targets() {
        use crate::scene2d::Scene2DScene;

        let scene = |revision: u32| {
            serde_json::json!({
                "version": 1,
                "revision": revision,
                "view_box": {"x": 0.0, "y": 0.0, "width": 32.0, "height": 32.0},
                "nodes": [],
                "input": {"pointer": true, "continuous": false, "capture": true, "keyboard": true}
            })
        };
        let mut app = app_with_content(serde_json::json!({
            "kind": "scene2d",
            "id": "board",
            "scene": scene(1),
        }));
        app.validate().expect("initial Scene2D app validates");

        let next: Scene2DScene =
            serde_json::from_value(scene(2)).expect("decode replacement scene");
        app.apply_patch_ops(&[crate::session::PatchOp::Scene2DReplace {
            id: "board".into(),
            scene: next,
        }])
        .expect("scene replacement commits");
        let UiNode::Scene2D(node) = app.sections[0].content.clone() else {
            panic!("expected Scene2D app node");
        };
        assert_eq!(node.scene.revision, 2);

        let mut leaf =
            app_with_content(serde_json::json!({"kind": "text", "id": "leaf", "text": "x"}));
        let delta: crate::scene2d::Scene2DPatch = serde_json::from_value(serde_json::json!({
            "base_revision": 1,
            "revision": 2,
            "upsert": []
        }))
        .expect("decode Scene2D delta");
        assert!(
            leaf.apply_patch_ops(&[crate::session::PatchOp::Scene2DPatch {
                id: "leaf".into(),
                patch: delta,
            }])
            .is_err()
        );
        let replacement: Scene2DScene =
            serde_json::from_value(scene(2)).expect("decode replacement scene");
        assert!(
            leaf.apply_patch_ops(&[crate::session::PatchOp::Scene2DReplace {
                id: "leaf".into(),
                scene: replacement,
            }])
            .is_err()
        );
        assert!(
            leaf.apply_patch_ops(&[crate::session::PatchOp::Reorder {
                parent_id: "leaf".into(),
                child_ids: Vec::new(),
            }])
            .is_err()
        );
    }

    #[test]
    fn custom_slot_validates_and_patches_transactionally() {
        let mut app = app_with_content(serde_json::json!({
            "kind": "custom_slot",
            "id": "editor-pane-1",
            "slot_kind": "editor-buffer",
            "props": { "buffer": "*scratch*", "read_only": false },
            "height": 320.0
        }));
        app.validate().expect("custom_slot validates");
        app.apply_patch_ops(&[crate::session::PatchOp::Set {
            id: "editor-pane-1".into(),
            property: "height".into(),
            value: serde_json::json!(480.0),
        }])
        .expect("custom_slot patch succeeds");
        let UiNode::CustomSlot(slot) = &app.sections[0].content else {
            panic!("expected CustomSlot node");
        };
        assert_eq!(slot.slot_kind, "editor-buffer");
        assert_eq!(slot.height, Some(480.0));
        assert_eq!(
            slot.props.get("buffer").and_then(Value::as_str),
            Some("*scratch*")
        );
    }

    #[test]
    fn app_chrome_mode_serializes_and_defaults_backward_compatibly() {
        let legacy: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Legacy",
            "sections": [{
                "id": "main",
                "label": "Main",
                "content": {"kind": "text", "text": "hello"}
            }]
        }))
        .expect("legacy schema_version=1 without chrome must deserialize");
        assert_eq!(legacy.chrome, None);
        legacy.validate().expect("legacy app validates");
        let encoded = serde_json::to_value(&legacy).unwrap();
        assert!(
            encoded.get("chrome").is_none(),
            "chrome=None must be omitted during serialization"
        );

        for (raw, expected) in [
            ("auto", AppChromeMode::Auto),
            ("none", AppChromeMode::None),
            ("sidebar", AppChromeMode::Sidebar),
        ] {
            let app: PythonAppIr = serde_json::from_value(serde_json::json!({
                "title": "Chrome",
                "chrome": raw,
                "sections": [{
                    "id": "main",
                    "label": "Main",
                    "content": {"kind": "text", "text": "hello"}
                }]
            }))
            .unwrap();
            assert_eq!(app.chrome, Some(expected));
            app.validate().unwrap();
            let roundtrip: PythonAppIr =
                serde_json::from_value(serde_json::to_value(&app).unwrap()).unwrap();
            assert_eq!(roundtrip.chrome, Some(expected));
        }
    }

    #[test]
    fn incremental_patch_supports_remove_then_insert_and_rejects_duplicate_insert() {
        use crate::session::PatchOp;

        let mut app = app_with_content(serde_json::json!({
            "kind": "vstack",
            "id": "root",
            "children": [
                {"kind": "text", "id": "x", "text": "old"},
                {"kind": "table", "id": "t1", "rows": [["a"]]}
            ]
        }));
        app.validate().unwrap();

        let report = app
            .apply_patch_ops_incremental(&[
                PatchOp::Remove { id: "x".into() },
                PatchOp::Insert {
                    parent_id: "root".into(),
                    index: 0,
                    node: serde_json::json!({"kind": "text", "id": "x", "text": "new"}),
                },
            ])
            .expect("Remove(x) + Insert(x) in same transaction must succeed");
        assert!(report.structural_mutation);
        assert!(report.has_structural_insert);
        assert_eq!(report.removed_ids, vec!["x"]);
        assert!(matches!(
            app.find_node("x"),
            Some(UiNode::Text(node)) if node.text == "new"
        ));

        let committed = app.clone();
        let err = app
            .apply_patch_ops_incremental(&[
                PatchOp::Insert {
                    parent_id: "root".into(),
                    index: 0,
                    node: serde_json::json!({"kind": "text", "id": "y", "text": "first"}),
                },
                PatchOp::Insert {
                    parent_id: "root".into(),
                    index: 1,
                    node: serde_json::json!({"kind": "text", "id": "y", "text": "second"}),
                },
            ])
            .unwrap_err();
        assert!(matches!(err, UiIrError::InvalidPatch { .. }));
        assert_eq!(
            app, committed,
            "failed Insert(y) + Insert(y) must roll back first Insert(y)"
        );
    }

    #[test]
    fn incremental_set_validates_id_uniqueness_and_child_bearing_keys() {
        use crate::session::PatchOp;

        let mut app = app_with_content(serde_json::json!({
            "kind": "vstack",
            "id": "root",
            "children": [
                {"kind": "text", "id": "a", "text": "A"},
                {"kind": "text", "id": "b", "text": "B"},
                {
                    "kind": "tooltip",
                    "id": "tip",
                    "content": "Hover me",
                    "child": {"kind": "text", "id": "tip-child", "text": "C"}
                },
                {
                    "kind": "dialog",
                    "id": "dlg",
                    "content": [{"kind": "table", "id": "nested-table", "rows": [["1"]]}],
                    "footer": [{"kind": "button", "id": "ok-btn", "label": "OK"}]
                }
            ]
        }));
        app.validate().unwrap();

        // Scalar "content" on TooltipNode is NOT child-bearing.
        app.apply_patch_ops_incremental(&[PatchOp::Set {
            id: "tip".into(),
            property: "content".into(),
            value: serde_json::json!("Updated tooltip"),
        }])
        .expect("TooltipNode scalar content Set succeeds");
        assert!(matches!(
            app.find_node("tip"),
            Some(UiNode::Tooltip(node)) if node.content == "Updated tooltip"
        ));

        // Renaming "a" -> "b" collides with existing "b" and rolls back.
        let before_dup_id = app.clone();
        assert!(
            app.apply_patch_ops_incremental(&[PatchOp::Set {
                id: "a".into(),
                property: "id".into(),
                value: serde_json::json!("b"),
            }])
            .is_err()
        );
        assert_eq!(app, before_dup_id);

        // Chained swap: "a" -> "c", then "b" -> "a" succeeds!
        app.apply_patch_ops_incremental(&[
            PatchOp::Set {
                id: "a".into(),
                property: "id".into(),
                value: serde_json::json!("c"),
            },
            PatchOp::Set {
                id: "b".into(),
                property: "id".into(),
                value: serde_json::json!("a"),
            },
        ])
        .expect("chained ID rename must succeed");
        assert!(app.find_node("c").is_some());
        assert!(app.find_node("a").is_some());
        assert!(app.find_node("b").is_none());

        // Child-bearing Set on Dialog.content colliding with Dialog.footer fails & rolls back.
        let before_dlg = app.clone();
        assert!(
            app.apply_patch_ops_incremental(&[PatchOp::Set {
                id: "dlg".into(),
                property: "content".into(),
                value: serde_json::json!([{"kind": "text", "id": "ok-btn", "text": "dup"}]),
            }])
            .is_err()
        );
        assert_eq!(app, before_dlg);

        // Valid child-bearing Set on Dialog.content collects removed descendant Table ID.
        let report = app
            .apply_patch_ops_incremental(&[PatchOp::Set {
                id: "dlg".into(),
                property: "content".into(),
                value: serde_json::json!([{"kind": "text", "id": "dlg-msg", "text": "hello"}]),
            }])
            .expect("valid Dialog.content Set succeeds");
        assert!(
            report
                .touched_table_ids
                .iter()
                .any(|id| id == "nested-table"),
            "removed descendant Table ID must be reported"
        );
        assert!(report.removed_ids.iter().any(|id| id == "nested-table"));
        assert!(app.find_node("nested-table").is_none());
        assert!(app.find_node("dlg-msg").is_some());
    }

    #[test]
    fn incremental_patch_reverse_rollback_and_depth_node_caps() {
        use crate::session::PatchOp;

        let scene = |revision: u32| {
            serde_json::json!({
                "version": 1,
                "revision": revision,
                "view_box": {"x": 0.0, "y": 0.0, "width": 32.0, "height": 32.0},
                "nodes": [],
                "input": {"pointer": true, "continuous": false, "capture": true, "keyboard": true}
            })
        };
        let mut app = app_with_content(serde_json::json!({
            "kind": "vstack",
            "id": "root",
            "children": [
                {"kind": "text", "id": "t1", "text": "one"},
                {"kind": "text", "id": "t2", "text": "two"},
                {"kind": "scene2d", "id": "board", "scene": scene(1)},
                {"kind": "mesh_plot", "id": "plot", "spec": {
                    "schema_version": 1, "id": "plot",
                    "geometry": {
                        "id": "mesh",
                        "positions": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                        "triangles": [[0, 1, 2]]
                    },
                    "mode": "mesh"
                }}
            ]
        }));
        app.validate().unwrap();
        let baseline = app.clone();

        let delta: Scene2DPatch = serde_json::from_value(serde_json::json!({
            "base_revision": 1,
            "revision": 2,
            "upsert": []
        }))
        .unwrap();
        let err = app
            .apply_patch_ops_incremental(&[
                PatchOp::Set {
                    id: "t1".into(),
                    property: "text".into(),
                    value: serde_json::json!("changed"),
                },
                PatchOp::Insert {
                    parent_id: "root".into(),
                    index: 0,
                    node: serde_json::json!({"kind": "text", "id": "inserted", "text": "ins"}),
                },
                PatchOp::Reorder {
                    parent_id: "root".into(),
                    child_ids: vec![
                        "plot".into(),
                        "board".into(),
                        "t2".into(),
                        "t1".into(),
                        "inserted".into(),
                    ],
                },
                PatchOp::Remove { id: "t2".into() },
                PatchOp::Scene2DPatch {
                    id: "board".into(),
                    patch: delta,
                },
                PatchOp::SetMeshPlotProp {
                    plot_id: "plot".into(),
                    generation: 1,
                    property: "wireframe".into(),
                    value: serde_json::json!(true),
                },
                // Final invalid op triggers full reverse-order rollback:
                PatchOp::Set {
                    id: "t1".into(),
                    property: "nonexistent".into(),
                    value: serde_json::json!(true),
                },
            ])
            .unwrap_err();
        assert!(matches!(err, UiIrError::InvalidPatch { .. }));
        assert_eq!(
            app, baseline,
            "reverse-order rollback must restore exact pre-patch IR"
        );

        // Depth cap check relative to target parent depth:
        let mut deep_container = serde_json::json!({"kind": "text", "id": "leaf", "text": "d"});
        for i in (1..=(MAX_UI_NODE_DEPTH - 2)).rev() {
            deep_container = serde_json::json!({
                "kind": "vstack",
                "id": format!("d-{i}"),
                "children": [deep_container]
            });
        }
        let mut deep_app = app_with_content(deep_container);
        deep_app.validate().unwrap();
        let before_deep = deep_app.clone();
        // Inserting a 3-deep subtree under `d-(MAX-2)` pushes leaf to depth MAX+1 > 64.
        let deep_insert = serde_json::json!({
            "kind": "vstack",
            "children": [{
                "kind": "vstack",
                "children": [{"kind": "text", "text": "too-deep"}]
            }]
        });
        assert!(
            deep_app
                .apply_patch_ops_incremental(&[PatchOp::Insert {
                    parent_id: format!("d-{}", MAX_UI_NODE_DEPTH - 2),
                    index: 0,
                    node: deep_insert,
                }])
                .is_err()
        );
        assert_eq!(deep_app, before_deep);

        // Node cap check across incremental Insert:
        let mut near_cap = app_with_content(serde_json::json!({
            "kind": "vstack",
            "id": "cap-root",
            "children": vec![serde_json::json!({"kind": "divider"}); MAX_UI_NODES - 2]
        }));
        near_cap.validate().unwrap();
        let before_cap = near_cap.clone();
        assert!(
            near_cap
                .apply_patch_ops_incremental(&[PatchOp::Insert {
                    parent_id: "cap-root".into(),
                    index: 0,
                    node: serde_json::json!({
                        "kind": "vstack",
                        "children": [{"kind": "divider"}]
                    }),
                }])
                .is_err()
        );
        assert_eq!(near_cap, before_cap);
    }

    #[test]
    fn incremental_set_on_empty_string_table_id_reports_touched_table_ptr() {
        use crate::session::PatchOp;

        let mut app = app_with_content(serde_json::json!({
            "kind": "table",
            "id": "",
            "rows": [["initial"]]
        }));
        app.validate().unwrap();

        let table_ptr = match &app.sections[0].content {
            UiNode::Table(table) => std::ptr::from_ref(table) as usize,
            _ => panic!("expected table"),
        };

        let report = app
            .apply_patch_ops_incremental(&[PatchOp::Set {
                id: "".into(),
                property: "rows".into(),
                value: serde_json::json!([["updated"]]),
            }])
            .unwrap();

        assert!(
            report.touched_table_ptrs.contains(&table_ptr),
            "empty-string table IDs are cached by AnonPtr in PythonIrShowcase and must report touched_table_ptrs on row Set"
        );
    }

    #[test]
    fn stack_node_styling_fields_and_close_guard_preserve_v1_compatibility() {
        let legacy: PythonAppIr = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "title": "Legacy",
            "sections": [{
                "id": "main",
                "label": "Main",
                "content": {
                    "kind": "vstack",
                    "gap": 8.0,
                    "children": [{"kind": "text", "text": "hello"}]
                }
            }]
        }))
        .unwrap();
        legacy.validate().unwrap();
        assert!(!legacy.close_guard);
        let UiNode::Vstack(stack) = &legacy.sections[0].content else {
            panic!("expected vstack");
        };
        assert_eq!(stack.padding, None);
        assert_eq!(stack.background, None);
        assert_eq!(stack.border_color, None);
        assert_eq!(stack.border_width, None);
        assert_eq!(stack.corner_radius, None);
        assert_eq!(stack.flex_grow, None);

        let styled: PythonAppIr = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "title": "Styled",
            "close_guard": true,
            "sections": [{
                "id": "main",
                "label": "Main",
                "content": {
                    "kind": "hstack",
                    "id": "box",
                    "gap": 12.0,
                    "padding": 16.0,
                    "background": "#1e293b",
                    "border_color": "#475569",
                    "border_width": 1.5,
                    "corner_radius": 8.0,
                    "flex_grow": 1.0,
                    "children": []
                }
            }]
        }))
        .unwrap();
        styled.validate().unwrap();
        assert!(styled.close_guard);
        let UiNode::Hstack(styled_stack) = &styled.sections[0].content else {
            panic!("expected hstack");
        };
        assert_eq!(styled_stack.padding, Some(16.0));
        assert_eq!(styled_stack.background.as_deref(), Some("#1e293b"));
        assert_eq!(styled_stack.border_color.as_deref(), Some("#475569"));
        assert_eq!(styled_stack.border_width, Some(1.5));
        assert_eq!(styled_stack.corner_radius, Some(8.0));
        assert_eq!(styled_stack.flex_grow, Some(1.0));

        let invalid = app_with_content(serde_json::json!({
            "kind": "vstack",
            "padding": -4.0,
            "children": []
        }));
        assert!(invalid.validate().is_err());
    }
}
