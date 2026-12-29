#[path = "dev_api.rs"]
mod dev_api;

#[path = "python_table_rows.rs"]
mod python_table_rows;

#[cfg(test)]
#[path = "python_ir_lifecycle_tests.rs"]
mod python_ir_lifecycle_tests;

#[cfg(all(test, feature = "perf-test"))]
#[path = "python_ir_perf_tests.rs"]
mod python_ir_perf_tests;

/// Allocation telemetry mode reported to Python `profiler.*` commands.
///
/// Only reports `"counting_allocator"` when the opt-in `alloc-profiling`
/// feature activates `gpui-profiler/global-allocator`; otherwise reports
/// `"zero"` so production builds do not pay global atomic overhead or
/// misrepresent zero snapshots as measured zero allocations.
const PROFILER_TELEMETRY_MODE: &str = if cfg!(feature = "alloc-profiling") {
    "counting_allocator"
} else {
    "zero"
};

use self::python_table_rows::TableRows;
use super::host_state::PresentationStore;
use super::misc::apply_size;
use super::misc::badge_colors;
use super::misc::color_scale;
use super::misc::tone_color;
use super::types::StackDirection;
use d3rs::gpu3d::{Colormap, Lines3DElement, Lines3DState, Surface3DElement, Surface3DState};
use d3rs::mesh::{
    ContourLevels, CoordinateAxis, MissingValuePolicy, ScalarAssociation, ScalarField,
    TriangleMesh, project_2d,
};
use gpui::prelude::*;
use gpui::*;
use gpui_audio_kit::{
    LevelMeterElement, Potentiometer, SpectrumElement, VerticalSlider, VolumeKnob,
};
use gpui_design::{DesignExt, DesignSystem};
use gpui_px::interaction::{InteractiveChartState, interactive};
use gpui_px::{
    AutoOrFixed, Axes2d, ColorRange, ColorScale, Colorbar, FieldInterpolation, MeshPlotPick,
    MeshPlotState, MeshPlotView, MeshRenderMode, PlotInteractions, Wireframe, area, bar, boxplot,
    contour, donut, heatmap, isoline, line, mesh_plot, pie, scatter, surface3d, treemap,
};
use gpui_python_runtime::audio_stream::{AudioFrameKind, AudioFrameStore};
use gpui_python_runtime::dataset_frames::{
    AggregatedRows, DatasetAggregation, DatasetAggregationOp, DatasetFilter, DatasetFilterValue,
    DatasetFrameStore, XySeriesSampleRequest, dense_array_unsigned, dense_array_values, dense_grid,
    sample_dense_xy,
};
use gpui_python_runtime::gpui_adapter::{Gpui3DCache, GpuiMeshPlotCache};
use gpui_python_runtime::mesh_frames::{
    MeshFrame, MeshFrameKind, MeshFrameOutcome, MeshFrameStore,
};
use gpui_python_runtime::meshplot::{MeshPlotResourceError, MeshPlotSpec};
use gpui_python_runtime::native_mesh_plot::{
    decode_field as decode_mesh_field, decode_geometry as decode_mesh_geometry,
    decode_ids as decode_inline_ids,
};
use gpui_python_runtime::scene2d::SCENE2D_SCHEMA_VERSION;
use gpui_python_runtime::session::{
    HostMessage, JobLogLine, JobRegistry, JobState, JobUpdate, LogSeverity, Patch, PatchOp,
    PythonMessage, SessionState,
};
use gpui_python_runtime::spec_cache::TypedSpecCache;
use gpui_python_runtime::ui_ir::{
    AccordionNode, AlertNode, AppChromeMode, AppShellNode, AspectRatioNode, AudioControlNode,
    AudioMeterNode, AudioSpectrumNode, BadgeNode, BlockquoteNode, BooleanInputNode,
    BreadcrumbsNode, ButtonNode, CalendarNode, CardNode, CarouselNode, CenterNode, ChatNode,
    CitationNode, ColorPickerNode, ConfirmDialogNode, ContextMenuNode, CustomSlotNode,
    DateRangeInputNode, DateTimeInputNode, DialogNode, EmptyStateNode, FieldNode,
    FieldStatusNode, FileInputNode, FormNode, GridNode, HoverCardNode, IncrementalPatchReport,
    LayerNode, LightboxNode, ListEditorNode, ListNode, MarkdownNode, MenuBarNode, MenuItemNode,
    MenuNode, MeshPlotNode, MetadataListNode, MiniAppShellConfig, MobileNavNode, NumberInputNode,
    PaginationNode, PathInputNode, PopoverNode, ProgressNode, PxChartV2Node, PythonAppIr,
    ResizableNode, Scene2DWidgetNode, Scene3dNode, SectionHeaderNode, SelectNode,
    SelectableCardNode, SimpleNode, SkeletonNode, SliderNode, SpinnerNode, StackNode, StepperNode,
    TableNode, TableV2Node, TabsNode, TextInputNode, TextNode, ThinkingOrbNode, TimeInputNode,
    TimestampNode, ToastNode, TokenizerNode, TooltipNode, TopNavNode, UiNode, VisuallyHiddenNode,
};
use gpui_ui_kit::color::Color;
use gpui_ui_kit::data_navigation::{DataNavigationAction, DataNavigationState};
use gpui_ui_kit::theme::{Theme, ThemeExt, ThemeState, ThemeVariant};
use gpui_ui_kit::thinking_orb::{engine as thinking_orb_engine, presets as thinking_orb_presets};
use gpui_ui_kit::{
    Alert, AlertVariant, AppShell, AppShellSidebarSide, Blockquote, BreadcrumbItem,
    BreadcrumbSeparator, Breadcrumbs, Calendar, Carousel, CarouselSlide, Chat, ChatMessage,
    Citation, CitationVariant, ColorPickerView, ConfirmDialog, ConfirmDialogVariant, ContextMenu,
    DateRangeInput, DateTimeInput, Dialog, DialogSize, DragItem, DragList, EmptyState, Field,
    FieldStatus, FieldStatusVariant, FileInput, HoverCard, HoverCardPlacement, HoverCardSize,
    I18nState, Language, Layer, Lightbox, LightboxSize, List, ListItem, Markdown, Menu, MenuBar,
    MenuBarItem, MenuItem, MetadataEntry, MetadataList, MobileNav, MobileNavItem, Pagination,
    Popover, PopoverPlacement, Resizable, ResizableHandle, ResizableTheme, SelectableCard,
    Skeleton, SkeletonSize, SkeletonVariant, Spinner, SpinnerSize, TimeInput,
    Timestamp, Toast, ToastVariant, Tokenizer, TooltipPlacement, TopNav, TopNavItem, WithTooltip,
    accordion::{Accordion, AccordionItem, AccordionMode},
    chat::ChatRole,
    checkbox::Checkbox,
    date_picker::CalendarDate,
    input::Input,
    number_input::NumberInput,
    select::Select,
    slider::Slider,
    time_input::ClockTime,
    toggle::Toggle,
};
use gpui_ui_kit::{AriaProps, AriaRole, AriaState, apply_native_accessibility};
use gpui_ui_kit::{GameSurface, OrbSize, OrbState, Scene2DState, ThinkingOrb};
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

struct ElementIdHasher(std::collections::hash_map::DefaultHasher);

impl fmt::Write for ElementIdHasher {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        s.hash(&mut self.0);
        Ok(())
    }
}

/// Build stable showcase IDs without allocating formatted names every render.
fn stable_element_id(arguments: fmt::Arguments<'_>) -> ElementId {
    let mut hasher = ElementIdHasher(Default::default());
    fmt::write(&mut hasher, arguments).expect("hash writer is infallible");
    ElementId::named_usize("python", hasher.0.finish() as usize)
}

fn select_wire_value(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        value => value.to_string(),
    }
}

fn table_cell_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(value) => value.clone(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        value => value.to_string(),
    }
}

fn write_qa_json_artifact(variable: &str, value: &Value) {
    let Some(destination) = env::var_os(variable).map(PathBuf::from) else {
        return;
    };
    if let Some(parent) = destination.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(
        destination,
        serde_json::to_vec_pretty(value).unwrap_or_else(|_| b"{}\n".to_vec()),
    );
}

fn append_qa_json_line(variable: &str, value: &Value) {
    let Some(destination) = env::var_os(variable).map(PathBuf::from) else {
        return;
    };
    if let Some(parent) = destination.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(destination)
    else {
        return;
    };
    use std::io::Write as _;
    let mut line = serde_json::to_vec(value).unwrap_or_else(|_| b"{}\n".to_vec());
    if line.last() != Some(&b'\n') {
        line.push(b'\n');
    }
    let _ = file.write_all(&line);
}

fn mesh_selection_payload(pick: &MeshPlotPick) -> Value {
    serde_json::json!({
        "plot_id": pick.plot_id,
        "mesh_id": pick.mesh_id,
        "cell_index": pick.cell_index,
        "cell_id": pick.cell_id,
        "nearest_vertex_index": pick.nearest_vertex_index,
        "vertex_id": pick.vertex_id,
        "world_position": pick.world_position,
        "displayed_value": pick.displayed_value,
        "field_id": pick.field_id,
    })
}

fn mesh_selection_event_payload(selection: Option<&MeshPlotPick>) -> Value {
    selection.map_or(Value::Null, mesh_selection_payload)
}

fn cached_meshplot_fallback(
    cache: &GpuiMeshPlotCache,
    requested: &MeshPlotSpec,
) -> Option<MeshPlotSpec> {
    cache
        .get(&requested.id)
        .filter(|previous| *previous != requested)
        .cloned()
}

type NativeMeshPlotOptions = gpui_python_runtime::native_mesh_plot::NativeMeshPlotOptions;

fn finite_json_pair(value: &Value, name: &str) -> Result<[f64; 2], String> {
    let values = value
        .as_array()
        .ok_or_else(|| format!("mesh_plot {name} must be an array of two numbers"))?;
    if values.len() != 2 {
        return Err(format!("mesh_plot {name} must contain exactly two values"));
    }
    let min = values[0]
        .as_f64()
        .ok_or_else(|| format!("mesh_plot {name} values must be numbers"))?;
    let max = values[1]
        .as_f64()
        .ok_or_else(|| format!("mesh_plot {name} values must be numbers"))?;
    if !min.is_finite() || !max.is_finite() || min >= max {
        return Err(format!(
            "mesh_plot {name} values must be finite and increasing"
        ));
    }
    Ok([min, max])
}

fn native_mesh_plot_color_range(value: &Value) -> Result<ColorRange, String> {
    match value {
        Value::String(value) if value == "auto" => Ok(ColorRange::Auto),
        Value::Array(_) => {
            let [min, max] = finite_json_pair(value, "color_range")?;
            Ok(ColorRange::Fixed { min, max })
        }
        Value::Object(value) => {
            let symmetric = value
                .get("symmetric")
                .and_then(Value::as_object)
                .filter(|_| value.len() == 1)
                .ok_or("mesh_plot symmetric color_range must contain a symmetric object")?;
            let center = symmetric
                .get("center")
                .and_then(Value::as_f64)
                .filter(|center| center.is_finite())
                .ok_or("mesh_plot symmetric color_range center must be finite")?;
            let extent = match symmetric.get("extent") {
                Some(Value::String(value)) if value == "auto" => AutoOrFixed::Auto,
                Some(value) => AutoOrFixed::Fixed(
                    value
                        .as_f64()
                        .filter(|extent| extent.is_finite() && *extent > 0.0)
                        .ok_or("mesh_plot symmetric color_range extent must be 'auto' or positive finite")?,
                ),
                None => return Err("mesh_plot symmetric color_range requires extent".into()),
            };
            Ok(ColorRange::Symmetric { center, extent })
        }
        _ => Err("mesh_plot color_range must be 'auto', [min, max], or a symmetric range".into()),
    }
}

#[allow(dead_code)] // Retained temporarily while the resource-builder extraction is completed.
fn native_mesh_plot_contour_levels(value: Option<&Value>) -> Result<ContourLevels, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(ContourLevels::Count(8));
    };
    let object = value
        .as_object()
        .ok_or("mesh_plot contour_levels must be an object")?;
    if let Some(count) = object.get("count") {
        let count = count
            .as_u64()
            .and_then(|count| u32::try_from(count).ok())
            .filter(|count| *count > 0)
            .ok_or("mesh_plot contour_levels.count must be a positive integer")?;
        return Ok(ContourLevels::Count(count));
    }
    let values = object
        .get("values")
        .and_then(Value::as_array)
        .ok_or("mesh_plot contour_levels requires count or values")?;
    let values = values
        .iter()
        .map(|value| {
            value
                .as_f64()
                .filter(|value| value.is_finite())
                .ok_or("mesh_plot contour level must be finite")
        })
        .collect::<Result<Vec<_>, _>>()?;
    if values.len() < 2 || values.windows(2).any(|pair| pair[1] <= pair[0]) {
        return Err("mesh_plot contour_levels.values must contain increasing finite values".into());
    }
    Ok(ContourLevels::Explicit(Arc::from(values)))
}

#[allow(dead_code)] // Retained temporarily while the resource-builder extraction is completed.
fn native_mesh_plot_missing_value_policy(value: &str) -> Result<MissingValuePolicy, String> {
    match value {
        "reject" => Ok(MissingValuePolicy::Reject),
        "mask_nan" => Ok(MissingValuePolicy::MaskNaN),
        value => Err(format!(
            "unsupported mesh_plot missing_value_policy {value:?}"
        )),
    }
}

#[allow(dead_code)] // Retained temporarily while the resource-builder extraction is completed.
fn native_mesh_plot_viewport(value: Option<&Value>) -> Result<Option<[f64; 4]>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let object = value
        .as_object()
        .ok_or("mesh_plot viewport must be an object")?;
    let [x_min, x_max] = finite_json_pair(
        object
            .get("x")
            .ok_or("mesh_plot viewport requires an x range")?,
        "viewport.x",
    )?;
    let [y_min, y_max] = finite_json_pair(
        object
            .get("y")
            .ok_or("mesh_plot viewport requires a y range")?,
        "viewport.y",
    )?;
    Ok(Some([x_min, x_max, y_min, y_max]))
}

#[allow(dead_code)] // Retained temporarily while the resource-builder extraction is completed.
fn native_mesh_plot_selection(
    value: Option<&Value>,
    plot_id: &str,
    mesh_id: &str,
) -> Result<Option<MeshPlotPick>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let object = value
        .as_object()
        .ok_or("mesh_plot selection must be an object or null")?;
    let cell_index = object
        .get("cell_index")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or("mesh_plot selection requires a u32 cell_index")?;
    let world_position = match object.get("world_position") {
        None => [0.0; 3],
        Some(value) => {
            let values = value
                .as_array()
                .ok_or("mesh_plot selection world_position must be an array")?;
            if values.len() != 3 {
                return Err("mesh_plot selection world_position must contain three values".into());
            }
            let values = values
                .iter()
                .map(|value| {
                    value
                        .as_f64()
                        .filter(|value| value.is_finite())
                        .ok_or("mesh_plot selection world_position must be finite")
                })
                .collect::<Result<Vec<_>, _>>()?;
            [values[0], values[1], values[2]]
        }
    };
    let optional_u32 = |name: &str| -> Result<Option<u32>, String> {
        object
            .get(name)
            .filter(|value| !value.is_null())
            .map(|value| {
                value
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or_else(|| format!("mesh_plot selection {name} must be a u32"))
            })
            .transpose()
    };
    let optional_u64 = |name: &str| -> Result<Option<u64>, String> {
        object
            .get(name)
            .filter(|value| !value.is_null())
            .map(|value| {
                value
                    .as_u64()
                    .ok_or_else(|| format!("mesh_plot selection {name} must be a u64"))
            })
            .transpose()
    };
    let displayed_value = object
        .get("displayed_value")
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_f64()
                .filter(|value| value.is_finite())
                .ok_or("mesh_plot selection displayed_value must be finite")
        })
        .transpose()?;
    let field_id = object
        .get("field_id")
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .map(Arc::from)
                .ok_or("mesh_plot selection field_id must be a non-empty string")
        })
        .transpose()?;
    Ok(Some(MeshPlotPick {
        plot_id: Arc::from(plot_id),
        mesh_id: Arc::from(mesh_id),
        cell_index,
        cell_id: optional_u64("cell_id")?,
        nearest_vertex_index: optional_u32("nearest_vertex_index")?,
        vertex_id: optional_u64("vertex_id")?,
        world_position,
        displayed_value,
        field_id,
    }))
}

fn native_mesh_plot_options(
    spec: &MeshPlotSpec,
    mesh_id: &str,
) -> Result<NativeMeshPlotOptions, String> {
    gpui_python_runtime::native_mesh_plot::options(spec, mesh_id)
}

#[cfg(all(test, target_os = "macos", feature = "native-qa"))]
mod native_mesh_plot_tests {
    use super::{
        Patch, PatchOp, PresentationStore, PythonIrShowcase, Scene2DWidgetNode, ThemeState,
        ThemeVariant, UiNode, mesh_plot_resource_handles, mesh_selection_event_payload,
    };
    use gpui::prelude::*;
    use gpui::{
        AnyWindowHandle, AppContext, Context, HeadlessAppContext, InputEvent, InteractiveElement,
        Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement, Platform, Render,
        Styled, Window, div, point, px, size,
    };
    use gpui_macos::metal_renderer::MetalHeadlessRenderer;
    use gpui_px::{MeshPlotPick, MeshPlotState};
    use gpui_python_runtime::mesh_frames::{
        MeshDtype, MeshFrame, MeshFrameKind, MeshFrameOutcome, MeshFrameStore,
    };
    use gpui_python_runtime::meshplot::MeshPlotSpec;
    use gpui_python_runtime::ui_ir::PythonAppIr;
    use serde_json::Value;
    use std::cell::RefCell;
    use std::fs;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::{Arc, Mutex, MutexGuard, atomic::Ordering};
    use std::time::{Duration, Instant};

    // TIS/TSM keyboard-layout initialization can abort macOS test processes
    // when multiple native GPUI platforms are created concurrently. Use the
    // tests only need Metal rendering, so use the deterministic no-op text
    // system and serialize the complete platform/window lifetime.
    static NATIVE_PLATFORM_LOCK: Mutex<()> = Mutex::new(());

    fn native_platform_lock() -> MutexGuard<'static, ()> {
        NATIVE_PLATFORM_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn native_text_system() -> Arc<dyn gpui::PlatformTextSystem> {
        Arc::new(gpui::NoopTextSystem::new())
    }

    fn native_mac_text_system() -> Arc<dyn gpui::PlatformTextSystem> {
        let platform = gpui_macos::MacPlatform::new(true);
        gpui::Platform::text_system(&platform)
    }

    fn games_qa_ir_paths(input: &Path) -> Result<Vec<(String, PathBuf)>, String> {
        let paths = if input.is_dir() {
            vec![
                ("light".to_string(), input.join("light.json")),
                ("dark".to_string(), input.join("dark.json")),
            ]
        } else if let Some(dark_path) = std::env::var_os("GPUI_GAMES_QA_DARK_IR") {
            vec![
                ("light".to_string(), input.to_path_buf()),
                ("dark".to_string(), PathBuf::from(dark_path)),
            ]
        } else {
            let file_name = input
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| {
                    "GPUI_GAMES_QA_IR must name a JSON file or fixture directory".to_string()
                })?;
            let parent = input.parent().unwrap_or_else(|| Path::new("."));
            if file_name.to_ascii_lowercase().contains("dark") {
                vec![
                    ("light".to_string(), parent.join("light.json")),
                    ("dark".to_string(), input.to_path_buf()),
                ]
            } else {
                vec![
                    ("light".to_string(), input.to_path_buf()),
                    ("dark".to_string(), parent.join("dark.json")),
                ]
            }
        };

        for (theme, path) in &paths {
            if !path.is_file() {
                return Err(format!(
                    "missing {theme} games App IR at {}; set GPUI_GAMES_QA_IR to a fixture directory or provide GPUI_GAMES_QA_DARK_IR",
                    path.display()
                ));
            }
        }
        Ok(paths)
    }

    fn scene2d_counts(value: &Value) -> (usize, usize) {
        fn visit(value: &Value, surfaces: &mut usize, nodes: &mut usize) {
            match value {
                Value::Object(object) => {
                    let tag = object
                        .get("kind")
                        .or_else(|| object.get("type"))
                        .and_then(Value::as_str);
                    if tag == Some("scene2d")
                        && let Some(scene_nodes) = object
                            .get("scene")
                            .and_then(|scene| scene.get("nodes"))
                            .and_then(Value::as_array)
                    {
                        *surfaces += 1;
                        *nodes += scene_nodes.len();
                    }
                    for child in object.values() {
                        visit(child, surfaces, nodes);
                    }
                }
                Value::Array(values) => {
                    for child in values {
                        visit(child, surfaces, nodes);
                    }
                }
                _ => {}
            }
        }

        let mut surfaces = 0;
        let mut nodes = 0;
        visit(value, &mut surfaces, &mut nodes);
        (surfaces, nodes)
    }

    fn scene2d_text_count(value: &Value) -> usize {
        fn visit(value: &Value, count: &mut usize) {
            match value {
                Value::Object(object) => {
                    if object.get("type").and_then(Value::as_str) == Some("text") {
                        *count += 1;
                    }
                    for child in object.values() {
                        visit(child, count);
                    }
                }
                Value::Array(values) => {
                    for child in values {
                        visit(child, count);
                    }
                }
                _ => {}
            }
        }

        let mut count = 0;
        visit(value, &mut count);
        count
    }

    fn native_metal_required() -> bool {
        matches!(std::env::var("QA_NATIVE_REQUIRED").as_deref(), Ok("1"))
            || matches!(std::env::var("QA_METAL_REQUIRED").as_deref(), Ok("1"))
    }

    fn native_metal_available() -> bool {
        if MetalHeadlessRenderer::try_new().is_some() {
            true
        } else if native_metal_required() {
            panic!("native Metal QA requires a compatible Metal device")
        } else {
            eprintln!("native Metal QA skipped: no compatible Metal device");
            false
        }
    }

    struct CapturedPipe(Arc<Mutex<Vec<u8>>>);

    impl Write for CapturedPipe {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .map_err(|_| io::Error::other("captured pipe lock poisoned"))?
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct NativePythonScene2DView {
        showcase: PythonIrShowcase,
        node: Scene2DWidgetNode,
    }

    impl Render for NativePythonScene2DView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.showcase.render_scene2d(
                &self.node,
                &gpui_ui_kit::theme::Theme::default(),
                &gpui_design::DesignSystem::neutral(),
            )
        }
    }

    #[::core::prelude::v1::test]
    fn native_metal_python_scene2d_renders_and_routes_semantic_hit_events() {
        let _platform_guard = native_platform_lock();
        if !native_metal_available() {
            return;
        }
        let app_ir: PythonAppIr = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "title": "Scene2D host integration",
            "sections": [{
                "id": "game",
                "label": "Game",
                "content": {
                    "kind": "scene2d",
                    "id": "board",
                    "width": 100.0,
                    "height": 100.0,
                    "scene": {
                        "version": 1,
                        "revision": 1,
                        "view_box": {"x": 0.0, "y": 0.0, "width": 100.0, "height": 100.0},
                        "background": {"type": "solid", "color": {"r": 0.04, "g": 0.07, "b": 0.10, "a": 1.0}},
                        "nodes": [{
                            "id": "target",
                            "hit_id": "target-hit",
                            "kind": {
                                "type": "rect",
                                "rect": {"x": 0.0, "y": 0.0, "width": 50.0, "height": 100.0},
                                "fill": {"type": "solid", "color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0}},
                                "stroke": null
                            }
                        }],
                        "input": {"pointer": true, "continuous": false, "capture": true, "keyboard": true}
                    }
                }
            }]
        }))
        .expect("deserialize Python Scene2D App IR");
        app_ir.validate().expect("validate Python Scene2D App IR");
        let UiNode::Scene2D(node) = app_ir.sections[0].content.clone() else {
            panic!("deserialized app should contain a native Scene2D node");
        };
        let mut changed_target = node.scene.nodes[0].clone();

        let captured = Arc::new(Mutex::new(Vec::new()));
        let event_sink = super::super::python::test_event_sink(CapturedPipe(captured.clone()));
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.scene2d_event_sink = Some(event_sink.clone());
        let text_system = native_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let window = cx
            .open_window(size(px(80.0), px(100.0)), move |_window, app| {
                app.new(|_cx| NativePythonScene2DView { showcase, node })
            })
            .expect("open native Python Scene2D host window");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw deserialized Python Scene2D through the runtime host");

        let screenshot = cx
            .capture_screenshot(any_window)
            .expect("capture actual native Scene2D framebuffer");
        let scale_factor = cx
            .update_window(any_window, |_, window, _| window.scale_factor())
            .expect("read native Scene2D device scale");
        if let Ok(path) = std::env::var("SCENE2D_HOST_SCREENSHOT_PATH") {
            let path = PathBuf::from(path);
            let initial_path = path.with_file_name(format!(
                "{}-initial.ppm",
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("scene2d-host")
            ));
            let (width, height) = screenshot.dimensions();
            let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
            for pixel in screenshot.pixels() {
                ppm.extend_from_slice(&pixel.0[..3]);
            }
            fs::write(&initial_path, ppm).expect("save initial Scene2D host framebuffer");
        }
        let red_bounds: Option<(u32, u32, u32, u32)> = screenshot
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel.0[0] > 200 && pixel.0[1] < 40 && pixel.0[2] < 40)
            .map(|(x, y, _)| (x, y))
            .fold(None, |bounds, (x, y)| {
                Some(match bounds {
                    Some((min_x, min_y, max_x, max_y)) => {
                        (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
                    }
                    None => (x, y, x, y),
                })
            });
        eprintln!(
            "responsive Scene2D initial framebuffer is {}x{} at scale {}, red bounds {:?}",
            screenshot.width(),
            screenshot.height(),
            scale_factor,
            red_bounds
        );
        let red_pixel = screenshot
            .get_pixel(
                (25.0 * scale_factor).round() as u32,
                (50.0 * scale_factor).round() as u32,
            )
            .0;
        let board_background_pixel = screenshot
            .get_pixel(
                (60.0 * scale_factor).round() as u32,
                (50.0 * scale_factor).round() as u32,
            )
            .0;
        assert!(
            red_pixel[0] > 200 && red_pixel[1] < 40 && red_pixel[2] < 40,
            "responsive Scene2D red node should paint the left-center pixel, got {red_pixel:?}"
        );
        assert!(
            board_background_pixel[2] > board_background_pixel[0]
                && board_background_pixel[2] < 150,
            "narrow layout should preserve the aspect fit and paint the board background, got {board_background_pixel:?}"
        );

        let gpui_python_runtime::scene2d::Scene2DNodeKind::Rect { rect, fill, .. } =
            &mut changed_target.kind
        else {
            panic!("Scene2D fixture should remain a rectangle");
        };
        rect.width = 25.0;
        *fill = Some(gpui_python_runtime::scene2d::Scene2DBrush::Solid {
            color: gpui_python_runtime::scene2d::Scene2DColor {
                r: 0.0,
                g: 0.2,
                b: 1.0,
                a: 1.0,
            },
        });
        let mut patched_ir = app_ir.clone();
        patched_ir
            .apply_patch_ops(&[gpui_python_runtime::session::PatchOp::Scene2DPatch {
                id: "board".into(),
                patch: gpui_python_runtime::scene2d::Scene2DPatch {
                    base_revision: 1,
                    revision: 2,
                    upsert: vec![changed_target],
                    remove: Vec::new(),
                    view_box: None,
                    grid: None,
                    input: None,
                    semantic: None,
                    background: None,
                },
            }])
            .expect("apply a revisioned Scene2D Python patch");
        let UiNode::Scene2D(patched_node) = patched_ir.sections[0].content.clone() else {
            panic!("patched App IR should retain its Scene2D node");
        };
        window
            .update(&mut cx, |view, _window, cx| {
                view.node = patched_node;
                cx.notify();
            })
            .expect("publish the patched Python Scene2D snapshot");
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw the newer Python Scene2D snapshot");
        let patched_screenshot = cx
            .capture_screenshot(any_window)
            .expect("capture patched native Scene2D framebuffer");
        let patched_blue_pixel = patched_screenshot
            .get_pixel(
                (10.0 * scale_factor).round() as u32,
                (50.0 * scale_factor).round() as u32,
            )
            .0;
        let patched_background_pixel = patched_screenshot
            .get_pixel(
                (30.0 * scale_factor).round() as u32,
                (50.0 * scale_factor).round() as u32,
            )
            .0;
        assert!(
            patched_blue_pixel[2] > 200 && patched_blue_pixel[0] < 40,
            "revision 2 should repaint the retained target node blue, got {patched_blue_pixel:?}"
        );
        assert!(
            patched_background_pixel[2] > patched_background_pixel[0],
            "revision 2 should expose the background where the target node shrank, got {patched_background_pixel:?}"
        );
        if let Ok(path) = std::env::var("SCENE2D_HOST_SCREENSHOT_PATH") {
            let (width, height) = patched_screenshot.dimensions();
            let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
            for pixel in patched_screenshot.pixels() {
                ppm.extend_from_slice(&pixel.0[..3]);
            }
            std::fs::write(path, ppm).expect("save patched Scene2D host framebuffer");
        }

        let position = point(px(10.0), px(50.0));
        cx.update_window(any_window, |_, window, app| {
            window.dispatch_event(
                MouseDownEvent {
                    position,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                app,
            );
            window.dispatch_event(
                MouseUpEvent {
                    position,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                }
                .to_platform_input(),
                app,
            );
        })
        .expect("dispatch Scene2D semantic hit click after patch");
        cx.run_until_parked();

        let deadline = Instant::now() + Duration::from_secs(2);
        let line = loop {
            let bytes = captured.lock().expect("captured pipe lock").clone();
            if let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
                break String::from_utf8(bytes[..end].to_vec()).expect("captured JSON is UTF-8");
            }
            assert!(
                Instant::now() < deadline,
                "Scene2D event was not delivered to the host writer"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        let message: serde_json::Value = serde_json::from_str(&line).expect("captured host event");
        assert_eq!(message["type"], "event");
        assert_eq!(message["event"], "scene2d.event");
        assert_eq!(message["node_id"], "board");
        assert_eq!(message["payload"]["event"]["type"], "pointer");
        assert_eq!(message["payload"]["event"]["hit_id"], "target-hit");

        cx.update_window(any_window, |_, window, _| window.remove_window())
            .expect("close native Python Scene2D host window");
        cx.run_until_parked();
        event_sink.close();
    }

    #[::core::prelude::v1::test]
    fn native_metal_game_matrix_renders_full_python_showcase() {
        let _platform_guard = native_platform_lock();
        let input = match std::env::var_os("GPUI_GAMES_QA_IR") {
            Some(input) => PathBuf::from(input),
            None if native_metal_required() => {
                panic!(
                    "QA_NATIVE_REQUIRED=1 requires GPUI_GAMES_QA_IR to point to qa/games/fixtures"
                )
            }
            None => {
                eprintln!("native games matrix skipped: set GPUI_GAMES_QA_IR to qa/games/fixtures");
                return;
            }
        };
        if !native_metal_available() {
            return;
        }
        let sources = games_qa_ir_paths(&input).expect("resolve light and dark games App IR");
        let output_dir = std::env::var_os("GPUI_GAMES_QA_DIR").map_or_else(
            || std::env::temp_dir().join("gpui-games-native-qa"),
            PathBuf::from,
        );
        fs::create_dir_all(&output_dir).expect("create games screenshot directory");

        let sizes = [
            ("portrait-small", 390.0, 844.0),
            ("landscape-small", 844.0, 390.0),
            ("portrait-large", 900.0, 1280.0),
            ("landscape-large", 1280.0, 900.0),
        ];
        let expected_games = ["zip", "queens", "sudoku", "tetris"];
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        let mut case_manifest =
            Vec::with_capacity(sources.len() * expected_games.len() * sizes.len());

        let first_ir: PythonAppIr =
            serde_json::from_slice(&fs::read(&sources[0].1).expect("read light games App IR"))
                .expect("deserialize light games App IR");
        first_ir.validate().expect("validate light games App IR");
        showcase.current_section = first_ir
            .sections
            .first()
            .expect("games App IR has sections")
            .id
            .clone();
        let first_app_value = serde_json::to_value(&first_ir).expect("serialize app IR");
        showcase.commit_app(first_ir, Some(first_app_value));
        let text_system = native_mac_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let initial_size = size(px(390.0), px(844.0));
        let window = cx
            .open_window(initial_size, move |_window, app| app.new(|_cx| showcase))
            .expect("open full Python showcase QA window");
        let any_window: AnyWindowHandle = window.into();

        for (theme_name, source_path) in &sources {
            let expected_theme = if theme_name == "light" {
                ThemeVariant::Light
            } else {
                ThemeVariant::Dark
            };
            let source_ir: PythonAppIr =
                serde_json::from_slice(&fs::read(source_path).expect("read games App IR"))
                    .unwrap_or_else(|error| {
                        panic!(
                            "deserialize {} games App IR: {error}",
                            source_path.display()
                        )
                    });
            source_ir.validate().unwrap_or_else(|error| {
                panic!("validate {} games App IR: {error}", source_path.display())
            });
            for game in expected_games {
                assert!(
                    source_ir.sections.iter().any(|section| section.id == game),
                    "{} App IR is missing the {game} game section",
                    source_path.display()
                );
                let serialized = serde_json::to_value(&source_ir).expect("serialize games IR");
                let section = source_ir
                    .sections
                    .iter()
                    .find(|section| section.id == game)
                    .expect("checked game section");
                let section_value =
                    serde_json::to_value(&section.content).expect("serialize game section content");
                let (surface_count, scene_node_count) = scene2d_counts(&section_value);
                assert!(
                    surface_count > 0,
                    "{game} section should render at least one Scene2D surface"
                );
                let text_node_count = scene2d_text_count(&section_value);
                if game == "sudoku" {
                    assert!(
                        text_node_count > 0,
                        "Sudoku should include native text nodes"
                    );
                }

                for (size_name, width, height) in sizes {
                    let mut case_ir = source_ir.clone();
                    let miniapp = case_ir
                        .miniapp
                        .as_mut()
                        .expect("games App IR declares the showcase shell");
                    miniapp.width = width;
                    miniapp.height = height;
                    miniapp.initial_theme = theme_name.clone();
                    let case_app_value =
                        serde_json::to_value(&case_ir).expect("serialize matrix app IR");
                    let selected_section = game.to_string();
                    window
                        .update(&mut cx, |view, _window, cx| {
                            if view
                                .observed_miniapp_theme
                                .is_some_and(|observed| observed != expected_theme)
                            {
                                view.scene2d_states.clear();
                                view.scene2d_errors.clear();
                            }
                            view.commit_app(case_ir, Some(case_app_value));
                            view.current_section = selected_section.clone();
                            view.presentation.set_section(Some(selected_section));
                            view.content_scroll.set_offset(point(px(0.0), px(0.0)));
                            view.applied_miniapp_shell = None;
                            cx.notify();
                        })
                        .expect("apply games matrix case");
                    cx.simulate_window_resize(any_window, size(px(width), px(height)));
                    let viewport = cx
                        .update_window(any_window, |_, window, _| window.viewport_size())
                        .expect("read resized games matrix viewport");
                    assert_eq!(
                        (viewport.width.as_f32(), viewport.height.as_f32()),
                        (width, height),
                        "headless platform resize must update GPUI's logical viewport before capture"
                    );

                    let cold_draw_started = Instant::now();
                    cx.update_window(any_window, |_, window, app| {
                        let _ = window.draw(app);
                    })
                    .expect("draw full Python game section");
                    let cold_draw_ms = cold_draw_started.elapsed().as_secs_f64() * 1000.0;

                    let scene_bounds = cx
                        .debug_bounds(any_window, &format!("python-scene2d-{game}-board"))
                        .expect("read laid out Scene2D bounds")
                        .unwrap_or_else(|| {
                            panic!("{game} Scene2D container must receive nonzero layout bounds")
                        });
                    assert!(
                        scene_bounds.size.width > px(0.0) && scene_bounds.size.height > px(0.0),
                        "{game} Scene2D container must receive nonzero layout bounds: {scene_bounds:?}"
                    );
                    assert!(
                        scene_bounds.origin.x >= px(0.0)
                            && scene_bounds.origin.y >= px(0.0)
                            && scene_bounds.origin.x + scene_bounds.size.width <= viewport.width
                            && scene_bounds.origin.y + scene_bounds.size.height <= viewport.height,
                        "{game} main Scene2D board must be fully inside the logical viewport: bounds={scene_bounds:?}, viewport={viewport:?}"
                    );
                    let scene_bounds_manifest = serde_json::json!({
                        "x": scene_bounds.origin.x.as_f32(),
                        "y": scene_bounds.origin.y.as_f32(),
                        "width": scene_bounds.size.width.as_f32(),
                        "height": scene_bounds.size.height.as_f32(),
                    });

                    let mut warm_draw_samples_ms = Vec::with_capacity(60);
                    for _ in 0..60 {
                        let started = Instant::now();
                        cx.update_window(any_window, |_, window, app| {
                            let _ = window.draw(app);
                        })
                        .expect("draw warm Python game frame");
                        warm_draw_samples_ms.push(started.elapsed().as_secs_f64() * 1000.0);
                    }
                    warm_draw_samples_ms.sort_by(f64::total_cmp);
                    let warm_p50_ms = warm_draw_samples_ms[warm_draw_samples_ms.len() / 2];
                    let warm_p95_index = ((warm_draw_samples_ms.len() as f64 * 0.95).ceil()
                        as usize)
                        .saturating_sub(1);
                    let warm_p95_ms = warm_draw_samples_ms[warm_p95_index];

                    let forced_draw_started = Instant::now();
                    cx.update_window(any_window, |_, window, app| {
                        let _ = window.draw(app);
                    })
                    .expect("force one measured Python game draw");
                    let forced_draw_ms = forced_draw_started.elapsed().as_secs_f64() * 1000.0;

                    let capture_started = Instant::now();
                    let screenshot = cx
                        .capture_screenshot(any_window)
                        .expect("capture full Python game section framebuffer");
                    let capture_ms = capture_started.elapsed().as_secs_f64() * 1000.0;

                    let screenshot_name = format!(
                        "{theme_name}-{game}-{size_name}-{}x{}.png",
                        width as u32, height as u32
                    );
                    let screenshot_path = output_dir.join(&screenshot_name);
                    screenshot.save(&screenshot_path).unwrap_or_else(|error| {
                        panic!("save {}: {error}", screenshot_path.display())
                    });

                    let (retained_surfaces, retained_scene_nodes, scale_factor) = window
                        .update(&mut cx, |view, window, _| {
                            let retained_nodes = view
                                .scene2d_states
                                .values()
                                .map(|state| state.scene().nodes.len())
                                .sum::<usize>();
                            (
                                view.scene2d_states.len(),
                                retained_nodes,
                                window.scale_factor(),
                            )
                        })
                        .expect("read retained Scene2D QA metrics");
                    let expected_width = (width * scale_factor).round() as u32;
                    let expected_height = (height * scale_factor).round() as u32;
                    assert_eq!(
                        screenshot.width(),
                        expected_width,
                        "saved {screenshot_name} before reporting physical framebuffer dimensions"
                    );
                    assert_eq!(
                        screenshot.height(),
                        expected_height,
                        "saved {screenshot_name} before reporting physical framebuffer dimensions"
                    );
                    let nonuniform_pixels = screenshot
                        .pixels()
                        .filter(|pixel| {
                            let [red, green, blue, _] = pixel.0;
                            red != green || green != blue
                        })
                        .count();
                    let distinct_colors = screenshot
                        .pixels()
                        .map(|pixel| pixel.0)
                        .collect::<std::collections::HashSet<_>>()
                        .len();
                    let minimum_scene_pixels =
                        ((screenshot.width() as usize * screenshot.height() as usize) / 1000)
                            .max(20);
                    assert!(
                        distinct_colors > 24 && nonuniform_pixels > minimum_scene_pixels,
                        "{theme_name}/{game}/{size_name} should paint native board/text detail; got {distinct_colors} colors and {nonuniform_pixels} chromatic pixels"
                    );
                    case_manifest.push(serde_json::json!({
                        "theme": theme_name,
                        "game": game,
                        "size": size_name,
                        "width": width as u32,
                        "height": height as u32,
                        "framebuffer_width": screenshot.width(),
                        "framebuffer_height": screenshot.height(),
                        "scale_factor": scale_factor,
                        "cold_draw_cpu_ms": cold_draw_ms,
                        "warm_draw_cpu_p50_ms": warm_p50_ms,
                        "warm_draw_cpu_p95_ms": warm_p95_ms,
                        "forced_draw_cpu_ms": forced_draw_ms,
                        "screenshot_capture_gpu_sync_ms": capture_ms,
                        "input_to_present_measured": false,
                        "declared_scene_surfaces": surface_count,
                        "declared_scene_nodes": scene_node_count,
                        "declared_text_nodes": text_node_count,
                        "retained_scene_surfaces": retained_surfaces,
                        "retained_scene_nodes": retained_scene_nodes,
                        "scene2d_container_bounds_logical": scene_bounds_manifest,
                        "nonuniform_pixels": nonuniform_pixels,
                        "distinct_colors": distinct_colors,
                        "text_system": "macos_coretext",
                        "screenshot": screenshot_name,
                        "source": source_path.display().to_string(),
                    }));

                    // The JSON form is built once to ensure this matrix keeps
                    // exercising the same validated host-facing app snapshot.
                    assert_eq!(serialized["schema_version"], 1);
                }
            }
        }

        let manifest = serde_json::json!({
            "schema_version": 1,
            "renderer": "macos_metal_headless",
            "text_system": "macos_coretext",
            "cases": case_manifest,
        });
        fs::write(
            output_dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).expect("serialize games QA manifest"),
        )
        .expect("write games QA manifest");
    }

    struct NativeResourceMeshPlotView {
        spec: MeshPlotSpec,
        frames: Rc<RefCell<MeshFrameStore>>,
        state: Rc<RefCell<MeshPlotState>>,
        last_valid_spec: Option<MeshPlotSpec>,
        selection: Rc<RefCell<Option<MeshPlotPick>>>,
        payload: Rc<RefCell<Value>>,
        nested: bool,
    }

    impl Render for NativeResourceMeshPlotView {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> impl gpui::IntoElement {
            let selection = self.selection.clone();
            let payload = self.payload.clone();
            let callback: Rc<dyn Fn(Option<MeshPlotPick>)> = Rc::new(move |pick| {
                *payload.borrow_mut() = mesh_selection_event_payload(pick.as_ref());
                *selection.borrow_mut() = pick;
            });
            // Match the showcase host's last-valid-frame policy: a
            // resource decode/build failure must keep the prior native
            // plot rather than replacing it with an error card.
            let current =
                gpui_python_runtime::native_mesh_plot::prepare(&self.spec, &self.frames.borrow())
                    .and_then(|prepared| {
                        PythonIrShowcase::build_native_mesh_plot(
                            &self.spec,
                            &prepared,
                            Some(self.state.clone()),
                            Some(callback.clone()),
                            None,
                        )
                    });
            let (plot, state) = match current {
                Ok((plot, state)) => {
                    self.last_valid_spec = Some(self.spec.clone());
                    (plot, state)
                }
                Err(error) => {
                    let previous = self
                        .last_valid_spec
                        .as_ref()
                        .expect("invalid patch requires an earlier valid native MeshPlot")
                        .clone();
                    let prepared = gpui_python_runtime::native_mesh_plot::prepare(
                        &previous,
                        &self.frames.borrow(),
                    )
                    .unwrap_or_else(|fallback_error| {
                        panic!(
                            "invalid resource patch ({error}) must retain a buildable last-valid MeshPlot: {fallback_error}"
                        )
                    });
                    PythonIrShowcase::build_native_mesh_plot(
                        &previous,
                        &prepared,
                        Some(self.state.clone()),
                        Some(callback),
                        None,
                    )
                    .unwrap_or_else(|fallback_error| {
                        panic!(
                            "invalid resource patch ({error}) must retain a buildable last-valid MeshPlot: {fallback_error}"
                        )
                    })
                }
            };
            self.state = state;
            let mut view = div()
                .id("python-resource-mesh-plot")
                .w(px(600.0))
                .h(px(400.0));
            if self.nested {
                view = view
                    .flex()
                    .flex_col()
                    .child(div().h(px(40.0)).child("Mesh plot"))
                    .child(div().h(px(40.0)).child("4 vertices · 2 triangles"))
                    .child(div().flex_1().size_full().child(plot));
            } else {
                view = view.child(plot);
            }
            view
        }
    }

    fn frame(
        resource_id: &str,
        kind: MeshFrameKind,
        dtype: MeshDtype,
        shape: &[u32],
        payload: Vec<u8>,
    ) -> MeshFrame {
        let checksum = MeshFrame::checksum(&payload);
        MeshFrame {
            resource_id: resource_id.into(),
            generation: 1,
            sequence: 0,
            chunk_count: 1,
            kind,
            dtype,
            shape: shape.to_vec(),
            payload,
            checksum,
        }
    }

    fn bytes<T: Copy, B: IntoIterator<Item = u8>>(
        values: &[T],
        encode: impl Fn(T) -> B,
    ) -> Vec<u8> {
        values.iter().copied().flat_map(encode).collect()
    }

    fn fixture() -> (MeshPlotSpec, Rc<RefCell<MeshFrameStore>>) {
        fixture_with_store(MeshFrameStore::new())
    }

    fn fixture_with_store(store: MeshFrameStore) -> (MeshPlotSpec, Rc<RefCell<MeshFrameStore>>) {
        let mut store = store;
        store
            .ingest(frame(
                "mesh-positions",
                MeshFrameKind::Geometry,
                MeshDtype::F64LE,
                &[4, 3],
                bytes(
                    &[
                        0.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
                    ],
                    f64::to_le_bytes,
                ),
            ))
            .expect("position frame");
        store
            .ingest(frame(
                "mesh-triangles",
                MeshFrameKind::Geometry,
                MeshDtype::U32LE,
                &[2, 3],
                bytes(&[0_u32, 1, 2, 0, 2, 3], u32::to_le_bytes),
            ))
            .expect("triangle frame");
        store
            .ingest(frame(
                "mesh-vertex-ids",
                MeshFrameKind::Ids,
                MeshDtype::U64LE,
                &[4],
                bytes(&[101_u64, 102, 103, 104], u64::to_le_bytes),
            ))
            .expect("vertex id frame");
        store
            .ingest(frame(
                "mesh-cell-ids",
                MeshFrameKind::Ids,
                MeshDtype::U64LE,
                &[2],
                bytes(&[201_u64, 202], u64::to_le_bytes),
            ))
            .expect("cell id frame");
        store
            .ingest(frame(
                "mesh-pressure",
                MeshFrameKind::Field,
                MeshDtype::F64LE,
                &[4],
                bytes(&[0.0_f64, 0.5, 1.0, 0.25], f64::to_le_bytes),
            ))
            .expect("field frame");
        store
            .ingest(frame(
                "mesh-pressure-valid",
                MeshFrameKind::Mask,
                MeshDtype::BoolBytes,
                &[4],
                vec![1, 1, 1, 1],
            ))
            .expect("mask frame");
        let spec = MeshPlotSpec::from_value(serde_json::json!({
            "schema_version": 1,
            "id": "resource-pressure-plot",
            "geometry": {
                "id": "resource-baffle",
                "positions": {"resource_id": "mesh-positions", "generation": 1, "dtype": "f64le"},
                "triangles": {"resource_id": "mesh-triangles", "generation": 1, "dtype": "u32le"},
                "vertex_ids": {"resource_id": "mesh-vertex-ids", "generation": 1, "dtype": "u64le"},
                "cell_ids": {"resource_id": "mesh-cell-ids", "generation": 1, "dtype": "u64le"}
            },
            "field": {
                "id": "resource-pressure",
                "label": "Sound pressure level",
                "unit": "dB SPL",
                "resource_id": "mesh-pressure",
                "generation": 1,
                "association": "vertex",
                "valid": {"resource_id": "mesh-pressure-valid", "generation": 1, "dtype": "bool_bytes"}
            },
            "view": "planar",
            "mode": "scalar_fill",
            "color_scale": "viridis",
            "wireframe": true,
            "equal_aspect": true,
            "interactions": ["pan", "zoom", "inspect", "select", "reset", "fit"]
        }))
        .expect("resource-backed MeshPlot spec");
        (spec, Rc::new(RefCell::new(store)))
    }

    #[::core::prelude::v1::test]
    fn native_metal_python_resource_plot_renders_and_emits_typed_selection() {
        let _platform_guard = native_platform_lock();
        if !native_metal_available() {
            return;
        }
        let text_system = native_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let (spec, frames) = fixture();
        let state = Rc::new(RefCell::new(MeshPlotState::new(0.0, 1.0, 0.0, 1.0)));
        let selection = Rc::new(RefCell::new(None));
        let payload = Rc::new(RefCell::new(Value::Null));
        let window = cx
            .open_window(size(px(600.0), px(400.0)), {
                let state = state.clone();
                let selection = selection.clone();
                let payload = payload.clone();
                move |_window, app| {
                    app.new(|_cx| NativeResourceMeshPlotView {
                        spec,
                        frames,
                        state,
                        last_valid_spec: None,
                        selection,
                        payload,
                        nested: false,
                    })
                }
            })
            .expect("open native Python MeshPlot window");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw resource-backed Python MeshPlot");

        let position = point(px(300.0), px(200.0));
        cx.update_window(any_window, |_, window, app| {
            window.dispatch_event(
                MouseDownEvent {
                    position,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                app,
            );
            window.dispatch_event(
                MouseUpEvent {
                    position,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                }
                .to_platform_input(),
                app,
            );
        })
        .expect("dispatch Python MeshPlot selection click");
        cx.run_until_parked();

        let picked = selection.borrow().clone().expect("selection callback");
        assert!(matches!(picked.cell_id, Some(201 | 202)));
        assert!(matches!(picked.vertex_id, Some(101..=104)));
        assert_eq!(payload.borrow()["plot_id"], "resource-pressure-plot");
        assert_eq!(payload.borrow()["mesh_id"], "resource-baffle");
        assert!(matches!(
            payload.borrow()["cell_id"].as_u64(),
            Some(201 | 202)
        ));
        assert!(matches!(
            payload.borrow()["vertex_id"].as_u64(),
            Some(101..=104)
        ));

        let screenshot = cx
            .capture_screenshot(any_window)
            .expect("capture Python MeshPlot framebuffer");
        assert_eq!(screenshot.width(), 1200);
        assert_eq!(screenshot.height(), 800);
        let (min_luma, max_luma) = screenshot
            .pixels()
            .map(|pixel| u16::from(pixel.0[0]) + u16::from(pixel.0[1]) + u16::from(pixel.0[2]))
            .fold((u16::MAX, 0), |(min_luma, max_luma), luma| {
                (min_luma.min(luma), max_luma.max(luma))
            });
        assert!(
            max_luma > min_luma,
            "resource-backed MeshPlot framebuffer is blank"
        );
        cx.update_window(any_window, |_, window, _| window.remove_window())
            .expect("close native Python MeshPlot window");
        cx.run_until_parked();
    }

    #[::core::prelude::v1::test]
    fn nested_python_mesh_plot_layout_preserves_pointer_selection() {
        let _platform_guard = native_platform_lock();
        if !native_metal_available() {
            return;
        }
        let text_system = native_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let (spec, frames) = fixture();
        let state = Rc::new(RefCell::new(MeshPlotState::new(0.0, 1.0, 0.0, 1.0)));
        let selection = Rc::new(RefCell::new(None));
        let payload = Rc::new(RefCell::new(Value::Null));
        let window = cx
            .open_window(size(px(600.0), px(400.0)), {
                let state = state.clone();
                let selection = selection.clone();
                let payload = payload.clone();
                move |_window, app| {
                    app.new(|_cx| NativeResourceMeshPlotView {
                        spec,
                        frames,
                        state,
                        last_valid_spec: None,
                        selection,
                        payload,
                        nested: true,
                    })
                }
            })
            .expect("open nested native Python MeshPlot window");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw nested resource-backed Python MeshPlot");

        let position = point(px(300.0), px(200.0));
        cx.update_window(any_window, |_, window, app| {
            window.dispatch_event(
                MouseDownEvent {
                    position,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                app,
            );
            window.dispatch_event(
                MouseUpEvent {
                    position,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                }
                .to_platform_input(),
                app,
            );
        })
        .expect("dispatch nested Python MeshPlot selection click");
        cx.run_until_parked();

        let picked = selection
            .borrow()
            .clone()
            .expect("nested selection callback");
        assert!(matches!(picked.cell_id, Some(201 | 202)));
        assert!(matches!(picked.vertex_id, Some(101..=104)));
        assert_eq!(payload.borrow()["plot_id"], "resource-pressure-plot");
        cx.update_window(any_window, |_, window, _| window.remove_window())
            .expect("close nested native Python MeshPlot window");
        cx.run_until_parked();
    }

    #[test]
    fn native_metal_invalid_resource_patch_keeps_the_last_valid_meshplot_frame() {
        let _platform_guard = native_platform_lock();
        if !native_metal_available() {
            return;
        }
        let text_system = native_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let (spec, frames) = fixture();
        let state = Rc::new(RefCell::new(MeshPlotState::new(0.0, 1.0, 0.0, 1.0)));
        let selection = Rc::new(RefCell::new(None));
        let payload = Rc::new(RefCell::new(Value::Null));
        let initial_spec = spec.clone();
        let window = cx
            .open_window(size(px(600.0), px(400.0)), {
                let state = state.clone();
                let selection = selection.clone();
                let payload = payload.clone();
                move |_window, app| {
                    app.new(|_cx| NativeResourceMeshPlotView {
                        spec: initial_spec,
                        frames,
                        state,
                        last_valid_spec: None,
                        selection,
                        payload,
                        nested: false,
                    })
                }
            })
            .expect("open native resource-backed MeshPlot window");
        let view = cx
            .read_window(&window, |view, _| view)
            .expect("read native resource-backed MeshPlot view");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw valid resource-backed MeshPlot");
        let before = cx
            .capture_screenshot(any_window)
            .expect("capture valid resource-backed MeshPlot frame");

        let mut invalid_field = spec.clone();
        invalid_field.revision = 2;
        invalid_field.field = Some(serde_json::json!({
            "id": "resource-pressure",
            "label": "Sound pressure level",
            "unit": "dB SPL",
            "resource_id": "missing-pressure",
            "generation": 2,
            "association": "vertex",
            "valid": {
                "resource_id": "mesh-pressure-valid",
                "generation": 1,
                "dtype": "bool_bytes"
            }
        }));
        cx.update_entity(&view, |view, cx| {
            view.spec = invalid_field;
            cx.notify();
        });
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("draw invalid field resource-backed patch fallback");
        let invalid_field_frame = cx
            .capture_screenshot(any_window)
            .expect("capture invalid field fallback frame");
        assert_eq!(
            invalid_field_frame.as_raw(),
            before.as_raw(),
            "an invalid field resource patch must preserve the last-valid native frame"
        );

        let mut invalid_mask = spec.clone();
        invalid_mask.revision = 3;
        invalid_mask
            .field
            .as_mut()
            .expect("fixture includes a field")["valid"] = serde_json::json!({
            "resource_id": "missing-mask",
            "generation": 2,
            "dtype": "bool_bytes"
        });
        cx.update_entity(&view, |view, cx| {
            view.spec = invalid_mask;
            cx.notify();
        });
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("draw invalid mask resource-backed patch fallback");
        let invalid_mask_frame = cx
            .capture_screenshot(any_window)
            .expect("capture invalid mask fallback frame");
        assert_eq!(
            invalid_mask_frame.as_raw(),
            before.as_raw(),
            "an invalid mask resource patch must preserve the last-valid native frame"
        );

        let mut invalid = spec.clone();
        invalid.revision = 4;
        invalid.geometry = serde_json::json!({
            "id": "resource-baffle",
            "positions": {"resource_id": "missing-positions", "generation": 2, "dtype": "f64le"},
            "triangles": {"resource_id": "missing-triangles", "generation": 2, "dtype": "u32le"}
        });
        cx.update_entity(&view, |view, cx| {
            view.spec = invalid;
            cx.notify();
        });
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("draw invalid resource-backed patch fallback");
        let after = cx
            .capture_screenshot(any_window)
            .expect("capture fallback resource-backed MeshPlot frame");
        assert_eq!(
            after.as_raw(),
            before.as_raw(),
            "an invalid resource-backed patch must preserve the complete last-valid native frame"
        );
        assert!(
            cx.read_entity(&view, |view, _| Rc::ptr_eq(&view.state, &state)),
            "invalid resource patch must keep the retained MeshPlotState owner"
        );
        drop(view);
        cx.update_window(any_window, |_, window, _| window.remove_window())
            .expect("close native resource-backed MeshPlot window");
        cx.run_until_parked();
    }

    #[test]
    fn native_metal_resource_patch_stream_keeps_the_newest_valid_frame() {
        let _platform_guard = native_platform_lock();
        if !native_metal_available() {
            return;
        }
        let text_system = native_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let (spec, frames) = fixture();
        let state = Rc::new(RefCell::new(MeshPlotState::new(0.0, 1.0, 0.0, 1.0)));
        let selection = Rc::new(RefCell::new(None));
        let payload = Rc::new(RefCell::new(Value::Null));
        let initial_spec = spec.clone();
        let window = cx
            .open_window(size(px(600.0), px(400.0)), {
                let state = state.clone();
                let selection = selection.clone();
                let payload = payload.clone();
                move |_window, app| {
                    app.new(|_cx| NativeResourceMeshPlotView {
                        spec: initial_spec,
                        frames,
                        state,
                        last_valid_spec: None,
                        selection,
                        payload,
                        nested: false,
                    })
                }
            })
            .expect("open native resource patch-stream MeshPlot window");
        let view = cx
            .read_window(&window, |view, _| view)
            .expect("read native resource patch-stream MeshPlot view");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw initial resource-backed MeshPlot");
        let field_revision_before = state.borrow().field_revision;

        let mut replacement_field = frame(
            "mesh-pressure",
            MeshFrameKind::Field,
            MeshDtype::F64LE,
            &[4],
            bytes(&[1.0_f64, 0.0, 1.0, 0.0], f64::to_le_bytes),
        );
        replacement_field.generation = 2;
        cx.update_entity(&view, |view, _cx| {
            view.frames
                .borrow_mut()
                .ingest(replacement_field)
                .expect("ingest newer field resource generation");
            let mut updated = spec.clone();
            updated.revision = 2;
            updated.field.as_mut().expect("fixture includes a field")["generation"] =
                Value::from(2);
            view.spec = updated;
        });
        cx.update_entity(&view, |_view, cx| cx.notify());
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("draw valid resource-backed field patch");
        let updated = cx
            .capture_screenshot(any_window)
            .expect("capture valid resource-backed field patch");
        assert!(
            cx.read_entity(&view, |view, _| Rc::ptr_eq(&view.state, &state)),
            "valid field patch must preserve the retained MeshPlotState owner"
        );
        assert_eq!(
            state.borrow().field_revision,
            field_revision_before + 1,
            "a declarative resource-field replacement must advance only the retained field domain"
        );
        assert_eq!(
            cx.read_entity(&view, |view, _| {
                view.last_valid_spec
                    .as_ref()
                    .and_then(|spec| spec.field.as_ref())
                    .and_then(|field| field.get("generation"))
                    .and_then(Value::as_u64)
            }),
            Some(2),
            "the valid resource patch must become the retained last-valid specification"
        );

        let mut invalid = spec.clone();
        invalid.revision = 3;
        invalid.geometry = serde_json::json!({
            "id": "resource-baffle",
            "positions": {"resource_id": "missing-positions", "generation": 3, "dtype": "f64le"},
            "triangles": {"resource_id": "missing-triangles", "generation": 3, "dtype": "u32le"}
        });
        cx.update_entity(&view, |view, cx| {
            view.spec = invalid;
            cx.notify();
        });
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("draw invalid resource-backed patch after valid update");
        let fallback = cx
            .capture_screenshot(any_window)
            .expect("capture newest-valid resource-backed fallback frame");
        assert_eq!(
            fallback.as_raw(),
            updated.as_raw(),
            "an invalid patch must preserve the newest complete valid native frame"
        );
        assert!(
            cx.read_entity(&view, |view, _| Rc::ptr_eq(&view.state, &state)),
            "invalid patch must preserve the retained MeshPlotState owner"
        );
        drop(view);
        cx.update_window(any_window, |_, window, _| window.remove_window())
            .expect("close native resource patch-stream MeshPlot window");
        cx.run_until_parked();
    }

    #[test]
    fn native_metal_malformed_mesh_frame_recovers_after_corrected_generation() {
        let _platform_guard = native_platform_lock();
        if !native_metal_available() {
            return;
        }
        let text_system = native_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let (spec, frames) = fixture();
        let state = Rc::new(RefCell::new(MeshPlotState::new(0.0, 1.0, 0.0, 1.0)));
        let selection = Rc::new(RefCell::new(None));
        let payload = Rc::new(RefCell::new(Value::Null));
        let initial_spec = spec.clone();
        let window = cx
            .open_window(size(px(600.0), px(400.0)), {
                let state = state.clone();
                let selection = selection.clone();
                let payload = payload.clone();
                move |_window, app| {
                    app.new(|_cx| NativeResourceMeshPlotView {
                        spec: initial_spec,
                        frames,
                        state,
                        last_valid_spec: None,
                        selection,
                        payload,
                        nested: false,
                    })
                }
            })
            .expect("open native malformed-frame recovery MeshPlot window");
        let view = cx
            .read_window(&window, |view, _| view)
            .expect("read native malformed-frame recovery MeshPlot view");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw initial resource-backed MeshPlot");
        let initial_frame = cx
            .capture_screenshot(any_window)
            .expect("capture initial resource-backed MeshPlot frame");
        let initial_field_revision = state.borrow().field_revision;

        let mut malformed = frame(
            "mesh-pressure",
            MeshFrameKind::Field,
            MeshDtype::F64LE,
            &[4],
            bytes(&[1.0_f64, 0.0, 1.0, 0.0], f64::to_le_bytes),
        );
        malformed.generation = 2;
        malformed.payload.pop();
        cx.update_entity(&view, |view, _cx| {
            assert!(
                view.frames.borrow_mut().ingest(malformed).is_err(),
                "a malformed binary MeshFrame must be rejected before it reaches rendering"
            );
        });
        cx.update_entity(&view, |_view, cx| cx.notify());
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("redraw after malformed resource frame");
        let fallback = cx
            .capture_screenshot(any_window)
            .expect("capture last-valid frame after malformed resource frame");
        assert_eq!(
            fallback.as_raw(),
            initial_frame.as_raw(),
            "a malformed binary frame must preserve the rendered last-valid frame"
        );
        assert_eq!(state.borrow().field_revision, initial_field_revision);
        assert_eq!(
            cx.read_entity(&view, |view, _| {
                view.last_valid_spec
                    .as_ref()
                    .and_then(|spec| spec.field.as_ref())
                    .and_then(|field| field.get("generation"))
                    .and_then(Value::as_u64)
            }),
            Some(1),
            "a malformed frame must not become the retained last-valid generation"
        );

        let mut corrected = frame(
            "mesh-pressure",
            MeshFrameKind::Field,
            MeshDtype::F64LE,
            &[4],
            bytes(&[1.0_f64, 0.0, 1.0, 0.0], f64::to_le_bytes),
        );
        corrected.generation = 2;
        cx.update_entity(&view, |view, _cx| {
            view.frames
                .borrow_mut()
                .ingest(corrected)
                .expect("corrected MeshFrame generation");
            let mut updated = spec.clone();
            updated.revision = 2;
            updated.field.as_mut().expect("fixture includes a field")["generation"] =
                Value::from(2);
            view.spec = updated;
        });
        cx.update_entity(&view, |_view, cx| cx.notify());
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("draw corrected resource-backed MeshPlot frame");
        let recovered = cx
            .capture_screenshot(any_window)
            .expect("capture corrected resource-backed MeshPlot frame");
        assert_ne!(
            recovered.as_raw(),
            initial_frame.as_raw(),
            "a corrected generation must replace the last-valid rendered field"
        );
        assert_eq!(state.borrow().field_revision, initial_field_revision + 1);
        assert_eq!(
            cx.read_entity(&view, |view, _| {
                view.last_valid_spec
                    .as_ref()
                    .and_then(|spec| spec.field.as_ref())
                    .and_then(|field| field.get("generation"))
                    .and_then(Value::as_u64)
            }),
            Some(2),
            "the corrected frame must become the retained last-valid generation"
        );

        drop(view);
        cx.update_window(any_window, |_, window, _| window.remove_window())
            .expect("close native malformed-frame recovery MeshPlot window");
        cx.run_until_parked();
    }

    #[test]
    fn native_metal_surface_resource_geometry_patch_replaces_only_the_retained_geometry_scene() {
        let _platform_guard = native_platform_lock();
        if !native_metal_available() {
            return;
        }
        let text_system = native_text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });
        let (mut spec, frames) = fixture();
        spec.view = "surface3d".into();
        let state = Rc::new(RefCell::new(MeshPlotState::new(0.0, 1.0, 0.0, 1.0)));
        let selection = Rc::new(RefCell::new(None));
        let payload = Rc::new(RefCell::new(Value::Null));
        let initial_spec = spec.clone();
        let window = cx
            .open_window(size(px(600.0), px(400.0)), {
                let state = state.clone();
                let selection = selection.clone();
                let payload = payload.clone();
                move |_window, app| {
                    app.new(|_cx| NativeResourceMeshPlotView {
                        spec: initial_spec,
                        frames,
                        state,
                        last_valid_spec: None,
                        selection,
                        payload,
                        nested: false,
                    })
                }
            })
            .expect("open native Surface3d resource MeshPlot window");
        let view = cx
            .read_window(&window, |view, _| view)
            .expect("read native Surface3d resource MeshPlot view");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("draw initial resource-backed Surface3d MeshPlot");
        let initial_frame = cx
            .capture_screenshot(any_window)
            .expect("capture initial resource-backed Surface3d frame");
        let initial_stats = state
            .borrow()
            .retained_3d_stats()
            .expect("initial Surface3d frame creates a retained scene");
        let initial_field_revision = state.borrow().field_revision;

        // Decoding the same resource-backed spec creates fresh immutable Arc
        // buffers. It must still retain the existing scene and GPU upload.
        cx.update_entity(&view, |_view, cx| cx.notify());
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("redraw unchanged resource-backed Surface3d MeshPlot");
        assert_eq!(
            state.borrow().retained_3d_stats(),
            Some(initial_stats),
            "an unchanged resource re-decode must keep the retained 3D scene and upload"
        );

        let mut replacement_positions = frame(
            "mesh-positions",
            MeshFrameKind::Geometry,
            MeshDtype::F64LE,
            &[4, 3],
            bytes(
                &[
                    0.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.5, 0.0, 1.0, 0.0,
                ],
                f64::to_le_bytes,
            ),
        );
        replacement_positions.generation = 2;
        cx.update_entity(&view, |view, _cx| {
            view.frames
                .borrow_mut()
                .ingest(replacement_positions)
                .expect("ingest newer geometry resource generation");
            let mut updated = spec.clone();
            updated.revision = 2;
            updated.geometry["positions"]["generation"] = Value::from(2);
            view.spec = updated;
        });
        cx.update_entity(&view, |_view, cx| cx.notify());
        cx.update_window(any_window, |_, window, app| {
            window.draw(app).clear(app);
        })
        .expect("draw resource-backed Surface3d geometry patch");
        let patched_frame = cx
            .capture_screenshot(any_window)
            .expect("capture resource-backed Surface3d geometry patch");
        let patched_stats = state
            .borrow()
            .retained_3d_stats()
            .expect("geometry patch recreates a retained Surface3d scene");
        assert_ne!(
            patched_stats.scene_identity, initial_stats.scene_identity,
            "a changed geometry resource must replace the retained 3D scene"
        );
        assert_eq!(
            patched_stats.geometry_revision,
            initial_stats.geometry_revision + 1,
            "a changed geometry resource must advance the geometry domain once"
        );
        assert_eq!(
            state.borrow().field_revision,
            initial_field_revision,
            "a geometry-only resource patch must not advance the field domain"
        );
        assert_ne!(
            patched_frame.as_raw(),
            initial_frame.as_raw(),
            "the changed Surface3d geometry must affect the rendered native frame"
        );
        assert_eq!(
            cx.read_entity(&view, |view, _| {
                view.last_valid_spec
                    .as_ref()
                    .and_then(|spec| spec.geometry["positions"]["generation"].as_u64())
            }),
            Some(2),
            "the geometry patch must become the retained last-valid specification"
        );
        drop(view);
        cx.update_window(any_window, |_, window, _| window.remove_window())
            .expect("close native Surface3d resource MeshPlot window");
        cx.run_until_parked();
    }

    #[test]
    fn native_host_resource_ownership_keeps_active_plot_resources_until_release() {
        let (spec, frames) = fixture_with_store(MeshFrameStore::with_budget(204));
        let handles = mesh_plot_resource_handles(&spec).expect("fixture resource handles");
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = Rc::try_unwrap(frames)
            .expect("fixture frame store has one owner")
            .into_inner();

        showcase
            .sync_mesh_plot_resource_refs_for_spec(&spec)
            .expect("retain all resources referenced by the active plot");
        let stats = showcase.mesh_frames.stats();
        assert_eq!(stats.referenced_resources, handles.len());
        assert_eq!(stats.references, handles.len());

        for (resource_id, generation) in &handles {
            assert!(
                !showcase.mesh_frames.release(resource_id, *generation),
                "an active native plot must prevent explicit resource drop"
            );
        }

        assert!(
            showcase
                .mesh_frames
                .ingest(frame(
                    "budget-pressure",
                    MeshFrameKind::Field,
                    MeshDtype::U64LE,
                    &[1],
                    vec![0; 8],
                ))
                .is_err(),
            "a full store must reject new resources when every active plot resource is retained"
        );
        assert_eq!(
            showcase.mesh_frames.stats().referenced_resources,
            handles.len(),
            "budget pressure must not evict an active plot resource"
        );

        showcase
            .sync_mesh_plot_resource_refs(std::collections::HashMap::new())
            .expect("release resources when the plot is removed");
        let stats = showcase.mesh_frames.stats();
        assert_eq!(stats.referenced_resources, 0);
        assert_eq!(stats.references, 0);
        for (resource_id, generation) in handles {
            assert!(
                showcase.mesh_frames.release(&resource_id, generation),
                "released plot ownership must allow resource cleanup"
            );
        }
    }

    #[test]
    fn native_host_session_reset_releases_plot_state_and_allows_new_generations() {
        let (spec, frames) = fixture();
        let handles = mesh_plot_resource_handles(&spec).expect("fixture resource handles");
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = Rc::try_unwrap(frames)
            .expect("fixture frame store has one owner")
            .into_inner();
        showcase
            .sync_mesh_plot_resource_refs_for_spec(&spec)
            .expect("retain resources for the active plot");
        showcase
            .mesh_plots
            .upsert(spec)
            .expect("cache the active plot specification");
        showcase
            .session_state
            .apply_patch_revision(&Patch {
                revision: 4,
                request_id: Some("old-session".into()),
                ops: vec![PatchOp::ReplaceMeshField {
                    plot_id: "resource-pressure-plot".into(),
                    generation: 8,
                    field: serde_json::json!({"values": [1.0]}),
                }],
            })
            .expect("seed the old session revision history");
        showcase.mesh_plot_states.insert(
            "resource-pressure-plot".into(),
            Rc::new(RefCell::new(MeshPlotState::new(0.0, 1.0, 0.0, 1.0))),
        );
        showcase
            .mesh_plot_errors
            .insert("resource-pressure-plot".into(), "stale frame".into());

        showcase.reset_mesh_plot_runtime_state();

        assert!(showcase.mesh_plot_resource_refs.is_empty());
        assert!(showcase.mesh_plot_states.is_empty());
        assert!(showcase.mesh_plot_errors.is_empty());
        assert_eq!(showcase.mesh_plots.len(), 0);
        assert_eq!(showcase.mesh_frames.stats().resources, 0);
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        assert_eq!(showcase.session_state.revision(), 0);
        assert_eq!(
            showcase
                .session_state
                .mesh_generation("resource-pressure-plot"),
            None
        );
        for (resource_id, generation) in handles {
            assert!(showcase.mesh_frames.get(&resource_id, generation).is_none());
        }

        let fresh = frame(
            "mesh-positions",
            MeshFrameKind::Geometry,
            MeshDtype::F64LE,
            &[1, 3],
            bytes(&[0.0_f64, 0.0, 0.0], f64::to_le_bytes),
        );
        assert!(matches!(
            showcase.mesh_frames.ingest(fresh),
            Ok(MeshFrameOutcome::Assembled(_))
        ));
    }

    #[test]
    fn native_host_shutdown_releases_runtime_ownership_idempotently() {
        let (spec, frames) = fixture();
        let handles = mesh_plot_resource_handles(&spec).expect("fixture resource handles");
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = Rc::try_unwrap(frames)
            .expect("fixture frame store has one owner")
            .into_inner();
        showcase
            .sync_mesh_plot_resource_refs_for_spec(&spec)
            .expect("retain resources for the active plot");
        showcase
            .mesh_plots
            .upsert(spec)
            .expect("cache the active plot specification");

        let cancellation = Arc::new(std::sync::atomic::AtomicBool::new(false));
        showcase
            .profiler_subscriptions
            .insert("shutdown-test".into(), cancellation.clone());
        assert_eq!(
            showcase.mesh_frames.stats().referenced_resources,
            handles.len()
        );
        assert_eq!(showcase.mesh_plots.len(), 1);

        showcase.shutdown_runtime_state();

        assert!(cancellation.load(Ordering::Acquire));
        assert!(showcase.profiler_subscriptions.is_empty());
        assert!(showcase.mesh_plot_resource_refs.is_empty());
        assert_eq!(showcase.mesh_plots.len(), 0);
        assert!(showcase.mesh_plot_states.is_empty());
        assert!(showcase.mesh_plot_errors.is_empty());
        assert_eq!(showcase.mesh_frames.stats().resources, 0);
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        for (resource_id, generation) in &handles {
            assert!(showcase.mesh_frames.get(resource_id, *generation).is_none());
        }

        // Drop calls the same cleanup after this explicit shutdown; a second
        // direct call also proves that cleanup does not depend on live refs.
        showcase.shutdown_runtime_state();
        assert!(showcase.mesh_plot_resource_refs.is_empty());
        assert_eq!(showcase.mesh_plots.len(), 0);
        assert!(showcase.mesh_plot_states.is_empty());
        assert!(showcase.mesh_plot_errors.is_empty());
        assert_eq!(showcase.mesh_frames.stats().resources, 0);
        assert_eq!(showcase.mesh_frames.stats().references, 0);
    }

    #[test]
    fn native_mesh_patch_errors_are_localized_to_the_active_plot() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        let patch = gpui_python_runtime::session::Patch {
            revision: 2,
            request_id: Some("invalid-field".into()),
            ops: vec![gpui_python_runtime::session::PatchOp::ReplaceMeshField {
                plot_id: "plot".into(),
                generation: 2,
                field: Value::Null,
            }],
        };

        showcase.record_mesh_patch_error(&patch, "invalid mesh field");

        assert_eq!(showcase.load_error, None);
        assert_eq!(
            showcase.mesh_plot_errors.get("plot").map(String::as_str),
            Some("invalid mesh field")
        );
    }
}

fn validate_mesh_plot_spec_resources(
    spec: &MeshPlotSpec,
    store: &MeshFrameStore,
    patch_id: Option<&str>,
) -> Result<(), MeshPlotResourceError> {
    let refs = spec
        .resource_refs()
        .map_err(|message| MeshPlotResourceError::InvalidReference {
            plot_id: spec.id.clone(),
            role: "mesh_plot".into(),
            message,
            patch_id: patch_id.map(str::to_owned),
        })?;
    for resource in refs {
        if store
            .get(&resource.resource_id, resource.generation)
            .is_none()
        {
            return Err(MeshPlotResourceError::Unavailable {
                plot_id: spec.id.clone(),
                role: resource.role,
                resource_id: resource.resource_id,
                generation: resource.generation,
                patch_id: patch_id.map(str::to_owned),
            });
        }
    }
    let invalid = |message: String| MeshPlotResourceError::InvalidReference {
        plot_id: spec.id.clone(),
        role: "mesh_plot".into(),
        message,
        patch_id: patch_id.map(str::to_owned),
    };
    let (positions, triangles) =
        decode_mesh_geometry(&spec.geometry, store, None).map_err(invalid)?;
    if matches!(
        spec.view.as_str(),
        "axisymmetric_section" | "axisymmetric_revolve"
    ) && positions.iter().any(|position| position[0] < -1.0e-12)
    {
        return Err(invalid(
            "axisymmetric mesh radial coordinates must be non-negative".into(),
        ));
    }
    let mesh_id = spec
        .geometry
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("mesh");
    let vertex_ids = decode_inline_ids(&spec.geometry, "vertex_ids", positions.len(), store, None)
        .map_err(invalid)?;
    let cell_ids = decode_inline_ids(&spec.geometry, "cell_ids", triangles.len(), store, None)
        .map_err(invalid)?;
    let mesh = TriangleMesh {
        id: Arc::from(mesh_id),
        positions,
        triangles,
        vertex_ids,
        cell_ids,
    };
    mesh.validate()
        .map_err(|error| invalid(error.to_string()))?;
    if let Some(field) = spec.field.as_ref() {
        let (values, valid) = decode_mesh_field(field, store, None).map_err(invalid)?;
        let association = match field.get("association").and_then(Value::as_str) {
            Some("cell") => ScalarAssociation::Cell,
            _ => ScalarAssociation::Vertex,
        };
        let scalar = ScalarField {
            id: Arc::from(field.get("id").and_then(Value::as_str).unwrap_or("field")),
            label: Arc::from(
                field
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("Field"),
            ),
            unit: field.get("unit").and_then(Value::as_str).map(Arc::from),
            values,
            association,
            valid,
        };
        scalar
            .validate(&mesh)
            .map_err(|error| invalid(error.to_string()))?;
        let color_range = native_mesh_plot_color_range(&spec.color_range).map_err(invalid)?;
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for (index, value) in scalar.values.iter().enumerate() {
            if scalar
                .valid
                .as_ref()
                .is_some_and(|valid| valid.get(index) != Some(&true))
            {
                continue;
            }
            min = min.min(*value);
            max = max.max(*value);
        }
        if min.is_finite() && max.is_finite() {
            color_range
                .resolve(min, max)
                .map_err(|error| invalid(error.to_string()))?;
        }
    }
    native_mesh_plot_options(spec, mesh_id).map_err(invalid)?;
    Ok(())
}

fn validate_touched_mesh_plot_resources_in_ir(
    app: &PythonAppIr,
    touched_ids: &[String],
    store: &MeshFrameStore,
    patch_id: Option<&str>,
) -> Result<(), MeshPlotResourceError> {
    if touched_ids.is_empty() {
        return Ok(());
    }
    let mut stack: Vec<&UiNode> = app.sections.iter().map(|s| &s.content).collect();
    while let Some(node) = stack.pop() {
        if let UiNode::MeshPlot(plot) = node
            && touched_ids.iter().any(|id| id == &plot.id)
        {
            let spec = MeshPlotSpec::from_value(plot.spec.clone()).map_err(|message| {
                MeshPlotResourceError::InvalidReference {
                    plot_id: plot.id.clone(),
                    role: "mesh_plot".into(),
                    message,
                    patch_id: patch_id.map(str::to_owned),
                }
            })?;
            validate_mesh_plot_spec_resources(&spec, store, patch_id)?;
        }
        node.push_children(&mut stack);
    }
    Ok(())
}

fn mesh_plot_resource_handles(spec: &MeshPlotSpec) -> Result<Vec<(String, u64)>, String> {
    let mut handles = spec
        .resource_refs()?
        .into_iter()
        .map(|resource| (resource.resource_id, resource.generation))
        .collect::<Vec<_>>();
    // A plot can use one resource for more than one role (for example, a
    // shared validity mask). One native plot is still one cache owner.
    handles.sort_unstable();
    handles.dedup();
    Ok(handles)
}

fn collect_mesh_plot_resource_refs_in_ir(
    app: &PythonAppIr,
    refs: &mut HashMap<String, Vec<(String, u64)>>,
) -> Result<(), String> {
    let mut stack: Vec<&UiNode> = app.sections.iter().map(|s| &s.content).collect();
    while let Some(node) = stack.pop() {
        if let UiNode::MeshPlot(plot) = node {
            let spec = MeshPlotSpec::from_value(plot.spec.clone())?;
            if refs
                .insert(spec.id.clone(), mesh_plot_resource_handles(&spec)?)
                .is_some()
            {
                return Err(format!("duplicate mesh_plot id {:?}", spec.id));
            }
        }
        node.push_children(&mut stack);
    }
    Ok(())
}

#[cfg(test)]
mod runtime_resource_release_tests {
    use super::{PresentationStore, PythonIrShowcase};
    use gpui_python_runtime::audio_stream::{AudioFrame, AudioFrameKind};
    use gpui_python_runtime::mesh_frames::{MeshDtype, MeshFrame, MeshFrameKind};
    use gpui_python_runtime::meshplot::MeshPlotSpec;
    use gpui_python_runtime::session::{Patch, PatchOp};
    use gpui_python_runtime::ui_ir::{PythonAppIr, UiNode};
    use std::{cell::RefCell, collections::HashMap, rc::Rc};

    fn audio_frame(resource_id: &str) -> AudioFrame {
        AudioFrame {
            resource_id: resource_id.into(),
            generation: 1,
            sequence: 1,
            frame_kind: AudioFrameKind::Meter,
            byte_length: 4,
            shape: vec![1, 1],
            dtype: "f32".into(),
            byte_order: "little".into(),
            finite_policy: "drop_frame".into(),
            coalesce: "latest".into(),
            sample_rate: 48_000.0,
            attack_ms: None,
            release_ms: None,
            minimum_frequency: None,
            maximum_frequency: None,
            payload: 0.0_f32.to_le_bytes().to_vec(),
        }
    }

    fn mesh_frame(resource_id: &str) -> MeshFrame {
        let payload = 0.0_f64.to_le_bytes().to_vec();
        let checksum = MeshFrame::checksum(&payload);
        MeshFrame {
            resource_id: resource_id.into(),
            generation: 1,
            sequence: 0,
            chunk_count: 1,
            kind: MeshFrameKind::Field,
            dtype: MeshDtype::F64LE,
            shape: vec![1],
            payload,
            checksum,
        }
    }

    fn app_with_resource_mesh(field_resource_id: &str, field_generation: u64) -> PythonAppIr {
        serde_json::from_value(serde_json::json!({
            "title": "MeshPlot patch transaction",
            "sections": [{
                "id": "main",
                "label": "Main",
                "content": {
                    "kind": "mesh_plot",
                    "id": "resource-node",
                    "spec": {
                        "schema_version": 1,
                        "id": "resource-plot",
                        "geometry": {
                            "id": "resource-mesh",
                            "positions": {"resource_id": "positions", "generation": 1, "dtype": "f64le"},
                            "triangles": {"resource_id": "triangles", "generation": 1, "dtype": "u32le"}
                        },
                        "field": {
                            "id": "pressure",
                            "label": "Pressure",
                            "unit": "Pa",
                            "resource_id": field_resource_id,
                            "generation": field_generation,
                            "association": "vertex",
                            "valid": {"resource_id": "valid", "generation": 1, "dtype": "bool_bytes"}
                        },
                        "view": "planar",
                        "mode": "scalar_fill",
                        "color_scale": "viridis",
                        "equal_aspect": true
                    }
                }
            }]
        }))
        .expect("valid resource-backed MeshPlot app")
    }

    fn resource_mesh_store() -> gpui_python_runtime::mesh_frames::MeshFrameStore {
        use gpui_python_runtime::mesh_frames::MeshFrameStore;

        let mut store = MeshFrameStore::new();
        let add = |store: &mut MeshFrameStore,
                   resource_id: &str,
                   kind: MeshFrameKind,
                   dtype: MeshDtype,
                   shape: Vec<u32>,
                   payload: Vec<u8>| {
            let checksum = MeshFrame::checksum(&payload);
            store
                .ingest(MeshFrame {
                    resource_id: resource_id.into(),
                    generation: 1,
                    sequence: 0,
                    chunk_count: 1,
                    kind,
                    dtype,
                    shape,
                    payload,
                    checksum,
                })
                .expect("valid resource frame");
        };
        add(
            &mut store,
            "positions",
            MeshFrameKind::Geometry,
            MeshDtype::F64LE,
            vec![3, 3],
            [0.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
                .into_iter()
                .flat_map(f64::to_le_bytes)
                .collect(),
        );
        add(
            &mut store,
            "triangles",
            MeshFrameKind::Geometry,
            MeshDtype::U32LE,
            vec![1, 3],
            [0_u32, 1, 2]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        );
        add(
            &mut store,
            "pressure",
            MeshFrameKind::Field,
            MeshDtype::F64LE,
            vec![3],
            [0.0_f64, 0.5, 1.0]
                .into_iter()
                .flat_map(f64::to_le_bytes)
                .collect(),
        );
        add(
            &mut store,
            "valid",
            MeshFrameKind::Mask,
            MeshDtype::BoolBytes,
            vec![3],
            vec![1, 1, 1],
        );
        store
    }

    #[test]
    fn shared_drop_resource_releases_audio_without_mesh_error() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase
            .audio_frames
            .ingest(audio_frame("audio-only"))
            .expect("valid audio frame");

        showcase.release_runtime_resource("audio-only", 1);

        assert!(showcase.audio_frames.get("audio-only").is_none());
        assert!(showcase.mesh_frames.get("audio-only", 1).is_none());
        assert_eq!(showcase.load_error, None);
    }

    #[test]
    fn shared_drop_resource_releases_mesh_and_reports_unknown_handles() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase
            .mesh_frames
            .ingest(mesh_frame("mesh-only"))
            .expect("valid mesh frame");

        showcase.release_runtime_resource("mesh-only", 1);
        assert!(showcase.mesh_frames.get("mesh-only", 1).is_none());
        assert_eq!(showcase.load_error, None);

        showcase.release_runtime_resource("missing", 1);
        assert_eq!(
            showcase.load_error.as_deref(),
            Some("mesh resource \"missing\" generation 1 was not retained")
        );
    }

    #[test]
    fn shared_mesh_generation_has_one_reference_per_active_plot() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase
            .mesh_frames
            .ingest(mesh_frame("shared"))
            .expect("valid mesh frame");

        let mut one = HashMap::new();
        one.insert("plot-a".into(), vec![("shared".into(), 1)]);
        showcase
            .sync_mesh_plot_resource_refs(one.clone())
            .expect("retain first plot owner");
        assert_eq!(showcase.mesh_frames.stats().references, 1);

        let mut both = one;
        both.insert("plot-b".into(), vec![("shared".into(), 1)]);
        showcase
            .sync_mesh_plot_resource_refs(both)
            .expect("retain second plot owner");
        assert_eq!(showcase.mesh_frames.stats().references, 2);
        assert!(
            !showcase.mesh_frames.release("shared", 1),
            "an explicitly dropped generation remains owned by plot-b"
        );
        showcase.release_runtime_resource("shared", 1);
        assert_eq!(
            showcase.mesh_plot_errors.get("plot-a").map(String::as_str),
            Some("mesh resource \"shared\" generation 1 is still owned by an active plot")
        );

        let mut plot_b = HashMap::new();
        plot_b.insert("plot-b".into(), vec![("shared".into(), 1)]);
        showcase
            .sync_mesh_plot_resource_refs(plot_b)
            .expect("release plot-a owner");
        assert_eq!(showcase.mesh_frames.stats().references, 1);

        showcase
            .sync_mesh_plot_resource_refs(HashMap::new())
            .expect("release plot-b owner");
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        assert!(showcase.mesh_frames.release("shared", 1));
    }

    #[test]
    fn array_backed_mesh_plot_retains_dataset_generation() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        let payload = vec![1_u8, 2, 3, 4];
        showcase
            .dataset_frames
            .ingest(gpui_python_runtime::dataset_frames::DatasetFrame {
                resource_id: "array-resource".into(),
                generation: 1,
                sequence: 0,
                chunk_count: 1,
                byte_length: payload.len(),
                schema_fingerprint: "array-schema".into(),
                checksum: gpui_python_runtime::dataset_frames::DatasetFrame::checksum(&payload),
                payload,
            })
            .unwrap();
        let mut refs = HashMap::new();
        refs.insert("array-plot".into(), vec![("array-resource".into(), 1)]);
        showcase
            .sync_mesh_plot_resource_refs(refs)
            .expect("retain ArrayData-backed mesh resource");
        assert_eq!(showcase.dataset_frames.stats().references, 1);
        assert!(!showcase.dataset_frames.release("array-resource", 1));
        showcase
            .sync_mesh_plot_resource_refs(HashMap::new())
            .expect("release ArrayData-backed mesh resource");
        assert_eq!(showcase.dataset_frames.stats().references, 0);
        assert!(showcase.dataset_frames.release("array-resource", 1));
    }

    #[test]
    fn unknown_mesh_generation_does_not_contaminate_other_generation_owner() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase
            .mesh_frames
            .ingest(mesh_frame("shared"))
            .expect("valid mesh frame");

        let mut refs = HashMap::new();
        refs.insert("plot-a".into(), vec![("shared".into(), 1)]);
        showcase
            .sync_mesh_plot_resource_refs(refs)
            .expect("retain generation one for plot-a");

        showcase.release_runtime_resource("shared", 2);

        assert!(showcase.mesh_plot_errors.is_empty());
        assert_eq!(
            showcase.load_error.as_deref(),
            Some("mesh resource \"shared\" generation 2 was not retained")
        );
    }

    #[test]
    fn native_patch_transaction_keeps_newest_valid_resources_and_rejects_late_updates() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = resource_mesh_store();
        showcase.commit_app(app_with_resource_mesh("pressure", 1), None);

        let mut initial_refs = HashMap::new();
        initial_refs.insert(
            "resource-plot".to_string(),
            vec![
                ("positions".to_string(), 1),
                ("triangles".to_string(), 1),
                ("pressure".to_string(), 1),
                ("valid".to_string(), 1),
            ],
        );
        showcase
            .sync_mesh_plot_resource_refs(initial_refs)
            .expect("retain initial app resources");
        showcase.mesh_plot_states.insert(
            "resource-plot".into(),
            Rc::new(RefCell::new(gpui_px::MeshPlotState::new(
                0.0, 1.0, 0.0, 1.0,
            ))),
        );
        assert_eq!(showcase.mesh_frames.stats().references, 4);

        let mut replacement = mesh_frame("pressure");
        replacement.generation = 2;
        replacement.shape = vec![3];
        replacement.payload = [1.0_f64, 1.5, 2.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        replacement.checksum = MeshFrame::checksum(&replacement.payload);
        showcase
            .mesh_frames
            .ingest(replacement)
            .expect("ingest newer field generation");

        showcase.apply_patch_message(Patch {
            revision: 1,
            request_id: Some("field-update".into()),
            ops: vec![
                PatchOp::ReplaceMeshField {
                    plot_id: "resource-node".into(),
                    generation: 2,
                    field: serde_json::json!({
                        "id": "pressure",
                        "label": "Pressure",
                        "unit": "Pa",
                        "resource_id": "pressure",
                        "generation": 2,
                        "association": "vertex",
                        "valid": {"resource_id": "valid", "generation": 1, "dtype": "bool_bytes"}
                    }),
                },
                PatchOp::ClearMeshPlotSelection {
                    plot_id: "resource-node".into(),
                    generation: 2,
                },
            ],
        });

        assert_eq!(showcase.session_state.revision(), 1);
        assert_eq!(
            showcase.session_state.mesh_generation("resource-node"),
            Some(2)
        );
        let UiNode::MeshPlot(committed_node) =
            &showcase.app.as_ref().expect("committed app").sections[0].content
        else {
            panic!("expected MeshPlot node");
        };
        assert_eq!(committed_node.spec["field"]["generation"], 2);
        assert_eq!(showcase.mesh_frames.stats().references, 4);
        assert!(showcase.mesh_plot_states.contains_key("resource-plot"));
        assert_eq!(
            showcase
                .mesh_plot_resource_refs
                .get("resource-plot")
                .expect("plot ownership")
                .iter()
                .filter(|(resource_id, generation)| {
                    resource_id == "pressure" && *generation == 2
                })
                .count(),
            1
        );

        let committed_app = showcase.app.clone().expect("committed app snapshot");
        showcase.apply_patch_message(Patch {
            revision: 2,
            request_id: Some("missing-field".into()),
            ops: vec![PatchOp::ReplaceMeshField {
                plot_id: "resource-node".into(),
                generation: 3,
                field: serde_json::json!({
                    "id": "pressure",
                    "label": "Pressure",
                    "unit": "Pa",
                    "resource_id": "missing-pressure",
                    "generation": 3,
                    "association": "vertex"
                }),
            }],
        });
        assert_eq!(showcase.session_state.revision(), 1);
        assert_eq!(
            showcase.session_state.mesh_generation("resource-node"),
            Some(2)
        );
        assert_eq!(showcase.app, Some(committed_app.clone()));
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-node")
                .is_some_and(|message| message.contains("missing-pressure")
                    && message.contains("missing-field"))
        );
        assert!(showcase.mesh_plot_errors.contains_key("resource-plot"));

        showcase.apply_patch_message(Patch {
            revision: 1,
            request_id: Some("late-field".into()),
            ops: vec![PatchOp::ReplaceMeshField {
                plot_id: "resource-node".into(),
                generation: 1,
                field: serde_json::json!({
                    "id": "pressure",
                    "label": "Pressure",
                    "unit": "Pa",
                    "resource_id": "pressure",
                    "generation": 1,
                    "association": "vertex",
                    "valid": {"resource_id": "valid", "generation": 1, "dtype": "bool_bytes"}
                }),
            }],
        });
        assert_eq!(showcase.session_state.revision(), 1);
        assert_eq!(showcase.app, Some(committed_app));
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-node")
                .is_some_and(|message| message.contains("stale") || message.contains("revision"))
        );
    }

    #[test]
    fn malformed_inline_mesh_patch_preserves_last_valid_commit_and_recovers() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = resource_mesh_store();
        let initial = app_with_resource_mesh("pressure", 1);
        showcase.commit_app(initial.clone(), None);

        let mut refs = HashMap::new();
        refs.insert(
            "resource-plot".to_string(),
            vec![
                ("positions".to_string(), 1),
                ("triangles".to_string(), 1),
                ("pressure".to_string(), 1),
                ("valid".to_string(), 1),
            ],
        );
        showcase
            .sync_mesh_plot_resource_refs(refs)
            .expect("retain initial app resources");
        let committed = showcase.app.clone().expect("initial app");

        showcase.apply_patch_message(Patch {
            revision: 1,
            request_id: Some("malformed-inline-field".into()),
            ops: vec![PatchOp::ReplaceMeshField {
                plot_id: "resource-node".into(),
                generation: 2,
                field: serde_json::json!({
                    "id": "pressure",
                    "label": "Pressure",
                    "association": "vertex",
                    "values": [1.0, "not-a-number", 2.0]
                }),
            }],
        });

        assert_eq!(showcase.app, Some(committed.clone()));
        assert_eq!(showcase.session_state.revision(), 0);
        assert_eq!(
            showcase.session_state.mesh_generation("resource-node"),
            None
        );
        assert_eq!(showcase.mesh_frames.stats().references, 4);
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-node")
                .is_some_and(|message| message.contains("mesh_plot field values must be finite"))
        );

        // The rejected revision must not poison the stream: a later valid
        // patch at the same revision can commit and clear the localized error.
        showcase.apply_patch_message(Patch {
            revision: 1,
            request_id: Some("recovered-field".into()),
            ops: vec![PatchOp::ReplaceMeshField {
                plot_id: "resource-node".into(),
                generation: 2,
                field: serde_json::json!({
                    "id": "pressure",
                    "label": "Recovered pressure",
                    "unit": "Pa",
                    "resource_id": "pressure",
                    "generation": 1,
                    "association": "vertex",
                    "valid": {"resource_id": "valid", "generation": 1, "dtype": "bool_bytes"}
                }),
            }],
        });

        assert_eq!(showcase.session_state.revision(), 1);
        assert_eq!(
            showcase.session_state.mesh_generation("resource-node"),
            Some(2)
        );
        assert_eq!(showcase.mesh_frames.stats().references, 4);
        assert!(showcase.mesh_plot_errors.is_empty());
        let UiNode::MeshPlot(node) =
            &showcase.app.as_ref().expect("recovered app").sections[0].content
        else {
            panic!("expected MeshPlot node");
        };
        assert_eq!(node.spec["field"]["label"], "Recovered pressure");
    }

    #[test]
    fn native_snapshot_transaction_replaces_owners_and_preserves_last_valid_state() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = resource_mesh_store();

        let initial = app_with_resource_mesh("pressure", 1);
        showcase
            .mesh_plots
            .upsert(
                MeshPlotSpec::from_value(serde_json::json!({
                    "schema_version": 1,
                    "id": "resource-plot",
                    "geometry": {
                        "id": "resource-mesh",
                        "positions": {"resource_id": "positions", "generation": 1, "dtype": "f64le"},
                        "triangles": {"resource_id": "triangles", "generation": 1, "dtype": "u32le"}
                    },
                    "field": {
                        "id": "pressure",
                        "resource_id": "pressure",
                        "generation": 1,
                        "association": "vertex",
                        "valid": {"resource_id": "valid", "generation": 1, "dtype": "bool_bytes"}
                    },
                    "view": "planar",
                    "mode": "scalar_fill",
                    "color_scale": "viridis",
                    "equal_aspect": true
                }))
                .expect("valid cached MeshPlot spec"),
            )
            .expect("valid cached MeshPlot spec");
        showcase.apply_snapshot_message(initial.clone());
        assert_eq!(showcase.app, Some(initial));
        assert_eq!(showcase.mesh_frames.stats().references, 4);

        let mut replacement = mesh_frame("pressure");
        replacement.generation = 2;
        replacement.shape = vec![3];
        replacement.payload = [1.0_f64, 1.5, 2.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        replacement.checksum = MeshFrame::checksum(&replacement.payload);
        showcase
            .mesh_frames
            .ingest(replacement)
            .expect("ingest newer field generation");
        let updated = app_with_resource_mesh("pressure", 2);
        showcase.apply_snapshot_message(updated.clone());
        assert_eq!(showcase.app, Some(updated));
        assert_eq!(showcase.mesh_frames.stats().references, 4);
        assert_eq!(
            showcase
                .mesh_plot_resource_refs
                .get("resource-plot")
                .expect("retained snapshot resources")
                .iter()
                .filter(|(resource_id, generation)| {
                    resource_id == "pressure" && *generation == 2
                })
                .count(),
            1
        );
        assert!(
            showcase.mesh_plots.get("resource-plot").is_some(),
            "a same-id snapshot must retain the last-valid fallback cache"
        );

        let mut invalid = showcase.app.clone().expect("updated snapshot");
        let UiNode::MeshPlot(node) = &mut invalid.sections[0].content else {
            panic!("expected MeshPlot snapshot");
        };
        node.id.clear();
        let committed = showcase.app.clone();
        showcase.apply_snapshot_message(invalid);
        assert_eq!(showcase.app, committed);
        assert_eq!(showcase.mesh_frames.stats().references, 4);
        assert!(
            showcase
                .load_error
                .as_deref()
                .is_some_and(|message| message.contains("stable id"))
        );

        let missing = app_with_resource_mesh("missing-pressure", 3);
        showcase.apply_snapshot_message(missing.clone());
        assert_eq!(showcase.app, Some(missing));
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        assert_eq!(showcase.load_error, None);
        assert!(
            showcase.mesh_plots.get("resource-plot").is_some(),
            "a snapshot that arrives before its frames must preserve the cached fallback"
        );
    }

    #[test]
    fn native_host_recovery_matrix_preserves_state_and_releases_plot_resources() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = resource_mesh_store();

        let initial = app_with_resource_mesh("pressure", 1);
        let UiNode::MeshPlot(node) = &initial.sections[0].content else {
            panic!("expected MeshPlot node");
        };
        showcase
            .mesh_plots
            .upsert(MeshPlotSpec::from_value(node.spec.clone()).expect("valid cached spec"))
            .expect("cache initial fallback spec");
        showcase.apply_snapshot_message(initial.clone());
        assert_eq!(showcase.app, Some(initial));
        assert_eq!(showcase.mesh_frames.stats().references, 4);

        let mut generation_two = mesh_frame("pressure");
        generation_two.generation = 2;
        generation_two.shape = vec![3];
        generation_two.payload = [1.0_f64, 1.5, 2.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        generation_two.checksum = MeshFrame::checksum(&generation_two.payload);
        showcase
            .mesh_frames
            .ingest(generation_two)
            .expect("ingest valid replacement field");
        showcase.apply_patch_message(Patch {
            revision: 1,
            request_id: Some("matrix-field-update".into()),
            ops: vec![PatchOp::ReplaceMeshField {
                plot_id: "resource-node".into(),
                generation: 2,
                field: serde_json::json!({
                    "id": "pressure",
                    "label": "Pressure",
                    "unit": "Pa",
                    "resource_id": "pressure",
                    "generation": 2,
                    "association": "vertex",
                    "valid": {"resource_id": "valid", "generation": 1, "dtype": "bool_bytes"}
                }),
            }],
        });
        let committed = showcase.app.clone().expect("committed field replacement");
        assert_eq!(showcase.session_state.revision(), 1);
        assert_eq!(showcase.mesh_frames.stats().references, 4);
        assert_eq!(showcase.app, Some(committed.clone()));

        // A snapshot is allowed to arrive before its next binary generation.
        // The old owners are released, but the cached generation remains
        // available as the last-valid fallback while the stream recovers.
        let pending = app_with_resource_mesh("pressure", 3);
        showcase.apply_snapshot_message(pending.clone());
        assert_eq!(showcase.app, Some(pending.clone()));
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        assert!(showcase.mesh_plots.get("resource-plot").is_some());

        let mut malformed = mesh_frame("pressure");
        malformed.generation = 3;
        malformed.payload.pop();
        showcase.apply_mesh_frame_message(malformed).unwrap_err();
        assert!(showcase.mesh_frames.get("pressure", 3).is_none());
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-plot")
                .is_some_and(
                    |message| message.contains("pressure") && message.contains("generation 3")
                )
        );

        let mut corrected = mesh_frame("pressure");
        corrected.generation = 3;
        corrected.shape = vec![3];
        corrected.payload = [2.0_f64, 2.5, 3.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        corrected.checksum = MeshFrame::checksum(&corrected.payload);
        assert_eq!(showcase.apply_mesh_frame_message(corrected), Ok(true));
        assert!(showcase.mesh_plot_errors.is_empty());
        assert!(showcase.mesh_frames.get("pressure", 3).is_some());

        // A late frame from the superseded generation must be ignored after
        // recovery. It must not replace the corrected payload, clear or
        // reintroduce the plot-local diagnostic, or disturb active ownership.
        let recovered_payload = showcase
            .mesh_frames
            .get("pressure", 3)
            .expect("corrected generation is retained")
            .payload
            .clone();
        let recovered_stats = showcase.mesh_frames.stats();
        let mut stale = mesh_frame("pressure");
        stale.generation = 2;
        stale.shape = vec![3];
        stale.payload = [9.0_f64, 9.5, 10.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        stale.checksum = MeshFrame::checksum(&stale.payload);
        assert_eq!(showcase.apply_mesh_frame_message(stale), Ok(false));
        assert_eq!(
            showcase
                .mesh_frames
                .get("pressure", 3)
                .expect("stale frame must not evict the recovered generation")
                .payload,
            recovered_payload
        );
        assert!(showcase.mesh_plot_errors.is_empty());
        assert_eq!(showcase.load_error, None);
        assert_eq!(showcase.mesh_frames.stats(), recovered_stats);

        let UiNode::MeshPlot(node) = &pending.sections[0].content else {
            panic!("expected pending MeshPlot node");
        };
        showcase
            .sync_mesh_plot_resource_refs_for_spec(
                &MeshPlotSpec::from_value(node.spec.clone()).expect("corrected spec"),
            )
            .expect("retain corrected snapshot resources");
        assert_eq!(showcase.mesh_frames.stats().references, 4);

        let committed_pending = showcase.app.clone().expect("pending snapshot");
        showcase.apply_patch_message(Patch {
            revision: 2,
            request_id: Some("matrix-missing-field".into()),
            ops: vec![PatchOp::ReplaceMeshField {
                plot_id: "resource-node".into(),
                generation: 4,
                field: serde_json::json!({
                    "id": "pressure",
                    "label": "Pressure",
                    "unit": "Pa",
                    "resource_id": "missing-pressure",
                    "generation": 4,
                    "association": "vertex"
                }),
            }],
        });
        assert_eq!(showcase.app, Some(committed_pending));
        assert_eq!(showcase.session_state.revision(), 1);
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-node")
                .is_some_and(|message| message.contains("missing-pressure"))
        );

        // Explicit release remains rejected while the corrected plot owns the
        // generation, then all ownership disappears with plot removal.
        showcase.release_runtime_resource("pressure", 3);
        assert!(showcase.mesh_plot_errors.contains_key("resource-plot"));
        let replacement_app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Recovered",
            "sections": [{
                "id": "main",
                "label": "Main",
                "content": {"kind": "text", "id": "done", "text": "recovered"}
            }]
        }))
        .expect("valid replacement app");
        showcase.apply_snapshot_message(replacement_app);
        assert!(showcase.mesh_plot_resource_refs.is_empty());
        assert!(showcase.mesh_plot_states.is_empty());
        assert!(showcase.mesh_plot_errors.is_empty());
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        assert_eq!(showcase.load_error, None);
        assert_eq!(
            showcase.session_state.mesh_generation("resource-node"),
            None,
            "removing a plot must release its generation history"
        );
    }

    #[test]
    fn native_pre_frame_errors_are_localized_to_the_declared_snapshot_plot() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = gpui_python_runtime::mesh_frames::MeshFrameStore::new();
        showcase.apply_snapshot_message(app_with_resource_mesh("pressure", 2));

        let mut invalid = mesh_frame("pressure");
        invalid.generation = 2;
        invalid.payload.pop();
        showcase.apply_mesh_frame_message(invalid).unwrap_err();

        assert_eq!(showcase.load_error, None);
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-plot")
                .is_some_and(
                    |message| message.contains("pressure") && message.contains("generation 2")
                )
        );

        let mut corrected = mesh_frame("pressure");
        corrected.generation = 2;
        corrected.shape = vec![3];
        corrected.payload = [1.0_f64, 1.5, 2.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        corrected.checksum = MeshFrame::checksum(&corrected.payload);
        assert_eq!(showcase.apply_mesh_frame_message(corrected), Ok(true));

        assert!(showcase.mesh_plot_errors.is_empty());
        assert_eq!(showcase.load_error, None);
    }

    #[test]
    fn native_mesh_frame_decode_errors_are_localized_to_the_retained_plot() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = gpui_python_runtime::mesh_frames::MeshFrameStore::new();
        // The malformed frame is rejected before it can be retained. Keep
        // the declared owner in the routing index so this test exercises the
        // resource-id-plus-generation match independently of frame storage.
        showcase
            .mesh_plot_resource_refs
            .insert("resource-plot".into(), vec![("pressure".into(), 2)]);
        showcase.last_mesh_patch_id = Some("field-update".into());

        let mut invalid = mesh_frame("pressure");
        invalid.generation = 2;
        invalid.payload.pop();
        showcase.apply_mesh_frame_message(invalid).unwrap_err();

        assert!(showcase.mesh_frames.get("pressure", 2).is_none());
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-plot")
                .is_some_and(|message| message.contains("pressure")
                    && message.contains("generation 2")
                    && message.contains("field-update"))
        );
        assert_eq!(showcase.load_error, None);

        let mut corrected = mesh_frame("pressure");
        corrected.generation = 2;
        corrected.shape = vec![3];
        corrected.payload = [1.0_f64, 1.5, 2.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        corrected.checksum = MeshFrame::checksum(&corrected.payload);
        assert_eq!(showcase.apply_mesh_frame_message(corrected), Ok(true));
        assert!(showcase.mesh_frames.get("pressure", 2).is_some());
        assert!(!showcase.mesh_plot_errors.contains_key("resource-plot"));
        assert_eq!(showcase.load_error, None);
    }

    #[test]
    fn evicted_resource_patch_preserves_the_newest_valid_committed_state() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.mesh_frames = resource_mesh_store();
        let initial = app_with_resource_mesh("pressure", 1);
        let UiNode::MeshPlot(node) = &initial.sections[0].content else {
            panic!("expected MeshPlot node");
        };
        showcase
            .mesh_plots
            .upsert(MeshPlotSpec::from_value(node.spec.clone()).expect("valid cached spec"))
            .expect("cache initial spec");
        showcase.apply_snapshot_message(initial.clone());
        assert_eq!(showcase.mesh_frames.stats().references, 4);

        // A plot removal releases ownership before the resource is evicted.
        // The cached specification remains available as the last-valid state,
        // but a later patch must not commit a handle that no longer exists.
        showcase
            .sync_mesh_plot_resource_refs(HashMap::new())
            .expect("release removed plot ownership");
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        assert!(showcase.mesh_frames.release("pressure", 1));
        assert!(showcase.mesh_frames.get("pressure", 1).is_none());

        let committed = showcase.app.clone();
        showcase.apply_patch_message(Patch {
            revision: 1,
            request_id: Some("evicted-field".into()),
            ops: vec![PatchOp::ReplaceMeshField {
                plot_id: "resource-node".into(),
                generation: 1,
                field: serde_json::json!({
                    "id": "pressure",
                    "label": "Pressure",
                    "unit": "Pa",
                    "resource_id": "pressure",
                    "generation": 1,
                    "association": "vertex",
                    "valid": {"resource_id": "valid", "generation": 1, "dtype": "bool_bytes"}
                }),
            }],
        });

        assert_eq!(showcase.session_state.revision(), 0);
        assert_eq!(showcase.app, committed);
        assert!(
            showcase
                .mesh_plot_errors
                .get("resource-node")
                .is_some_and(|message| {
                    message.contains("pressure") && message.contains("evicted-field")
                })
        );
    }

    #[test]
    fn close_guard_intercepts_window_close_for_unsaved_non_job_state() {
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Guarded App",
            "close_guard": true,
            "sections": [{
                "id": "main",
                "label": "Main",
                "content": {"kind": "text", "text": "Dirty"}
            }]
        }))
        .unwrap();
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::in_memory());
        showcase.apply_snapshot_message(app);
        assert!(showcase.close_guard);
        assert!(!showcase.jobs.has_active_jobs());

        // Intercepted when close_guard is enabled without active jobs.
        assert!(!showcase.evaluate_window_close());
        assert!(showcase.close_guard_pending);
        assert!(showcase.pending_confirmation.is_none());

        // Python cancels close: clears pending state and stays open.
        let (cancel_res, quit) = showcase
            .apply_close_guard_action("cancel_close", &serde_json::json!({}))
            .unwrap();
        assert_eq!(cancel_res["cancelled"], serde_json::json!(true));
        assert!(!quit);
        assert!(!showcase.close_guard_pending);
        assert!(!showcase.close_approved);

        // Second attempt intercepts again; Python confirms close.
        assert!(!showcase.evaluate_window_close());
        let (confirm_res, quit) = showcase
            .apply_close_guard_action("confirm_close", &serde_json::json!({}))
            .unwrap();
        assert_eq!(confirm_res["confirmed"], serde_json::json!(true));
        assert!(quit);
        assert!(showcase.evaluate_window_close());

        // Toggling close_guard off dynamically allows direct closure.
        showcase.close_approved = false;
        let (set_res, quit) = showcase
            .apply_close_guard_action("set_close_guard", &serde_json::json!({"enabled": false}))
            .unwrap();
        assert_eq!(set_res["close_guard"], serde_json::json!(false));
        assert!(!quit);
        assert!(showcase.evaluate_window_close());
    }
}

#[cfg(test)]
mod mesh_resource_decode_tests {
    use super::*;
    use gpui_python_runtime::mesh_frames::MeshDtype;

    fn retain(
        store: &mut MeshFrameStore,
        resource_id: &str,
        kind: MeshFrameKind,
        dtype: MeshDtype,
        shape: Vec<u32>,
        payload: Vec<u8>,
    ) {
        let checksum = MeshFrame::checksum(&payload);
        let outcome = store
            .ingest(MeshFrame {
                resource_id: resource_id.into(),
                generation: 1,
                sequence: 0,
                chunk_count: 1,
                kind,
                dtype,
                shape,
                payload,
                checksum,
            })
            .expect("valid mesh resource frame");
        assert!(matches!(outcome, MeshFrameOutcome::Assembled(_)));
    }

    fn retain_array(store: &mut DatasetFrameStore, resource_id: &str, payload: Vec<u8>) {
        use gpui_python_runtime::dataset_frames::DatasetFrame;

        let frame = DatasetFrame {
            resource_id: resource_id.into(),
            generation: 1,
            sequence: 0,
            chunk_count: 1,
            byte_length: payload.len(),
            schema_fingerprint: format!("{resource_id}-schema"),
            checksum: DatasetFrame::checksum(&payload),
            payload,
        };
        assert!(store.ingest(frame).expect("valid ArrayData frame"));
    }

    #[::core::prelude::v1::test]
    fn scene3d_resolves_arraydata_lines_meshes_and_nested_scenes() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        retain_array(
            &mut showcase.dataset_frames,
            "line-points",
            [0.0_f32, 0.0, 0.0, 1.0, 0.5, 0.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        retain_array(
            &mut showcase.dataset_frames,
            "vertices",
            [0.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
                .into_iter()
                .flat_map(f64::to_le_bytes)
                .collect(),
        );
        retain_array(
            &mut showcase.dataset_frames,
            "indices",
            [0_u32, 1, 2]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        );
        retain_array(
            &mut showcase.dataset_frames,
            "scalar",
            [0.0_f32, 0.5, 1.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );

        let lines = serde_json::json!({
            "schema_version": 1,
            "kind": "lines",
            "id": "path",
            "strips": [{
                "id": "trace",
                "points": {"kind": "array_data", "id": "line-points", "generation": 1, "shape": [2, 3], "dtype": "f32"},
                "color": [1.0, 1.0, 1.0, 1.0],
                "width": 1.5
            }],
            "segments": [],
            "background": null,
            "camera": null,
            "interactions": [],
            "size": null
        });
        let mesh = serde_json::json!({
            "schema_version": 1,
            "kind": "mesh",
            "id": "triangle",
            "vertices": {"kind": "array_data", "id": "vertices", "generation": 1, "shape": [3, 3], "dtype": "f64"},
            "indices": {"kind": "array_data", "id": "indices", "generation": 1, "shape": [1, 3], "dtype": "u32"},
            "material": {"color": [1.0, 1.0, 1.0, 1.0], "opacity": 1.0},
            "scalar_field": {
                "values": {"kind": "array_data", "id": "scalar", "generation": 1, "shape": [3], "dtype": "f32"},
                "association": "vertex",
                "colormap": "viridis",
                "range": null,
                "label": "value"
            }
        });

        let resolved_lines = showcase
            .resolve_lines_resource_spec(&lines)
            .expect("resolve line points");
        let line_spec: gpui_python_runtime::LinesSpec =
            serde_json::from_value(resolved_lines).expect("parse resolved lines");
        line_spec.validate().expect("validate resolved lines");

        let resolved_mesh = showcase
            .resolve_mesh_resource_spec(&mesh)
            .expect("resolve mesh buffers");
        let mesh_spec: gpui_python_runtime::MeshSpec =
            serde_json::from_value(resolved_mesh).expect("parse resolved mesh");
        mesh_spec.validate().expect("validate resolved mesh");

        let scene = serde_json::json!({
            "schema_version": 1,
            "id": "combined",
            "camera": {
                "kind": "orbit",
                "distance": 3.0,
                "azimuth_deg": 0.0,
                "elevation_deg": 0.0,
                "target": [0.0, 0.0, 0.0],
                "fov_y_deg": 45.0,
                "near": 0.1,
                "far": 100.0
            },
            "children": [lines, mesh],
            "interactions": [],
            "background": null,
            "size": null
        });
        let resolved_scene = showcase
            .resolve_scene_resources(&scene)
            .expect("resolve nested scene resources");
        let scene_spec: gpui_python_runtime::SceneSpec =
            serde_json::from_value(resolved_scene).expect("parse resolved scene");
        scene_spec.validate().expect("validate resolved scene");

        let mut stale = mesh.clone();
        stale["vertices"]["generation"] = Value::from(2);
        let error = showcase
            .resolve_mesh_resource_spec(&stale)
            .expect_err("stale resource generation must fail");
        assert!(error.contains("awaiting completed mesh.vertices ArrayData generation"));
    }

    #[::core::prelude::v1::test]
    fn static_export_consumes_contour_and_isoline_sampling_controls() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        retain_array(
            &mut showcase.dataset_frames,
            "sampling-grid",
            [0.0_f32, 0.2, 0.8, 0.1, 0.5, 1.0, 0.0, 0.4, 0.9]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        let source = serde_json::json!({
            "kind": "array_data",
            "id": "sampling-grid",
            "generation": 1,
            "shape": [3, 3],
            "dtype": "f32"
        });
        let base: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "isoline",
            "id": "base-isoline",
            "data": {"source": source.clone(), "roles": {}},
            "lod": "auto",
            "levels": [0.25, 0.75]
        }))
        .unwrap();
        let configured: PxChartV2Node = serde_json::from_value(serde_json::json!({
            "chart": "isoline",
            "id": "configured-isoline",
            "data": {"source": source, "roles": {}},
            "lod": "auto",
            "levels": [0.25, 0.75],
            "contour_upsample_factor": 3,
            "smooth_strokes": true,
            "smoothing_iterations": 2,
            "smoothing_max_deviation_px": 1.0
        }))
        .unwrap();
        base.validate().unwrap();
        configured.validate().unwrap();
        let options = gpui_px::StaticSvgOptions::new(400.0, 300.0);
        let base_svg = showcase
            .resource_chart_svg(&base, options, &Theme::default())
            .expect("base isoline SVG");
        let (configured_svg, summary) = showcase
            .resource_chart_export_result(&configured, options, &Theme::default())
            .expect("configured isoline SVG and native summary");
        assert!(configured_svg.starts_with("<svg"));
        assert_ne!(base_svg, configured_svg);
        assert_eq!(summary["chart_type"], "isoline");
        assert_eq!(summary["datum_count"], 9);
        assert_eq!(summary["value_range"], serde_json::json!([0.0, 1.0]));
        assert!(summary["accessible_value_text"].is_string());
        assert_eq!(
            showcase
                .resource_chart_accessibility_summary(&configured, &Theme::default())
                .expect("metadata-only native summary"),
            summary
        );
    }

    #[::core::prelude::v1::test]
    fn native_line_metadata_preserves_legend_annotation_and_secondary_axis_state() {
        let chart = line(&[0.0, 1.0], &[1.0, 2.0])
            .label("primary")
            .add_series_y2_with_x(
                &[0.0, 1.0],
                &[10.0, 20.0],
                Some("phase"),
                0xff_00_00,
                2.0,
                1.0,
            )
            .hidden_series(&[1])
            .annotation(
                gpui_px::ChartAnnotation::point("peak", "Peak", 1.0, 2.0)
                    .color(0x00_ff_00)
                    .series_index(0),
            );
        let (svg, results) = chart
            .resource_static_result(None)
            .expect("metadata-only line result");
        assert!(svg.is_none());
        let legend = results.legend.expect("line legend summary");
        assert_eq!(legend["item_count"], 2);
        assert_eq!(legend["items"][1]["label"], "phase");
        assert_eq!(legend["items"][1]["hidden"], true);
        assert_eq!(legend["items"][1]["uses_secondary_axis"], true);
        let annotations = results.annotations.expect("line annotation summary");
        assert_eq!(annotations["annotation_count"], 1);
        assert_eq!(annotations["annotations"][0]["target"]["kind"], "point");
        assert_eq!(annotations["annotations"][0]["color"], 0x00_ff_00);
    }

    #[::core::prelude::v1::test]
    fn surface_camera_result_preserves_and_resets_retained_orbit_state() {
        let mut state = Surface3DState::new(3.5, 60.0, 25.0);
        state.controls.distance = 8.0;
        state.controls.azimuth = 0.25;
        state.controls.elevation = -0.1;
        state.update_camera();
        let current = px_surface_camera_json("terrain", &state);
        assert_eq!(current["chart_id"], "terrain");
        assert_eq!(current["camera"]["distance"], 8.0);
        assert_eq!(
            current["camera"]["target"],
            serde_json::json!([0.0, 0.0, 0.0])
        );

        state.controls.reset();
        state.update_camera();
        let reset = px_surface_camera_json("terrain", &state);
        assert_ne!(reset["camera"], current["camera"]);
        assert_eq!(reset["camera"]["distance"], 3.5);
        assert_eq!(
            reset["camera"]["target"],
            serde_json::json!([0.0, 0.0, 0.0])
        );
    }

    #[::core::prelude::v1::test]
    fn generic_host_consumes_and_exports_arraydata_mesh_resources() {
        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        retain_array(
            &mut showcase.dataset_frames,
            "positions",
            [0.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
                .into_iter()
                .flat_map(f64::to_le_bytes)
                .collect(),
        );
        retain_array(
            &mut showcase.dataset_frames,
            "triangles",
            [0_u32, 1, 2]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        );
        retain_array(
            &mut showcase.dataset_frames,
            "vertex-ids",
            [101_u64, 102, 103]
                .into_iter()
                .flat_map(u64::to_le_bytes)
                .collect(),
        );
        retain_array(
            &mut showcase.dataset_frames,
            "field",
            [1.0_f32, 2.0, 3.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        retain_array(&mut showcase.dataset_frames, "valid", vec![1, 0, 1]);

        let spec = MeshPlotSpec::from_value(serde_json::json!({
            "schema_version": 1,
            "id": "arraydata-host-mesh",
            "revision": 1,
            "geometry": {
                "id": "triangle",
                "positions": {
                    "kind": "array_data",
                    "resource_id": "positions",
                    "generation": 1,
                    "shape": [3, 3],
                    "dtype": "f64"
                },
                "triangles": {
                    "kind": "array_data",
                    "resource_id": "triangles",
                    "generation": 1,
                    "shape": [1, 3],
                    "dtype": "u32"
                },
                "vertex_ids": {
                    "kind": "array_data",
                    "resource_id": "vertex-ids",
                    "generation": 1,
                    "shape": [3],
                    "dtype": "u64"
                }
            },
            "field": {
                "id": "pressure",
                "label": "Pressure",
                "kind": "array_data",
                "resource_id": "field",
                "generation": 1,
                "shape": [3],
                "dtype": "f32",
                "association": "vertex",
                "valid": {
                    "kind": "array_data",
                    "resource_id": "valid",
                    "generation": 1,
                    "shape": [3],
                    "dtype": "bool"
                }
            },
            "mode": "scalar_fill"
        }))
        .expect("valid ArrayData mesh specification");

        showcase
            .sync_mesh_plot_resource_refs_for_spec(&spec)
            .expect("generic host accepts ArrayData-backed mesh resources");
        assert_eq!(showcase.mesh_frames.stats().references, 0);
        assert_eq!(showcase.mesh_plot_resource_refs.len(), 1);

        let prepared = gpui_python_runtime::native_mesh_plot::prepare_with_array_data(
            &spec,
            &showcase.mesh_frames,
            &showcase.dataset_frames,
        )
        .expect("generic host prepares ArrayData-backed mesh");
        let (_element, _state) = gpui_python_runtime::native_mesh_plot::build_prepared(
            &spec, &prepared, None, None, None,
        )
        .expect("generic host builds native mesh element");
        let svg = gpui_python_runtime::native_mesh_plot::export_prepared_svg(
            &spec, &prepared, 320.0, 240.0,
        )
        .expect("generic host exports ArrayData-backed mesh");
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("gpui-px-mesh-plot"));

        let mut stale = spec.clone();
        stale.geometry["positions"]["generation"] = Value::from(2);
        let error = gpui_python_runtime::native_mesh_plot::prepare_with_array_data(
            &stale,
            &showcase.mesh_frames,
            &showcase.dataset_frames,
        )
        .err()
        .expect("stale ArrayData generations must fail explicitly");
        assert!(error.contains("geometry.positions ArrayData generation is not available"));
    }

    #[::core::prelude::v1::test]
    fn decodes_resource_backed_ids_and_both_mask_encodings() {
        let mut store = MeshFrameStore::new();
        retain(
            &mut store,
            "vertex_ids",
            MeshFrameKind::Ids,
            MeshDtype::U64LE,
            vec![3],
            [10_u64, 20, 30]
                .into_iter()
                .flat_map(u64::to_le_bytes)
                .collect(),
        );
        retain(
            &mut store,
            "cell_ids",
            MeshFrameKind::Ids,
            MeshDtype::U64LE,
            vec![1],
            99_u64.to_le_bytes().to_vec(),
        );
        retain(
            &mut store,
            "packed_mask",
            MeshFrameKind::Mask,
            MeshDtype::BoolPacked,
            vec![3],
            vec![0b0000_0101],
        );
        retain(
            &mut store,
            "byte_mask",
            MeshFrameKind::Mask,
            MeshDtype::BoolBytes,
            vec![3],
            vec![1, 0, 1],
        );

        let geometry = serde_json::json!({
            "vertex_ids": {"resource_id": "vertex_ids", "generation": 1},
            "cell_ids": {"resource_id": "cell_ids", "generation": 1}
        });
        assert_eq!(
            decode_inline_ids(&geometry, "vertex_ids", 3, &store, None)
                .unwrap()
                .unwrap(),
            Arc::from([10, 20, 30])
        );
        assert_eq!(
            decode_inline_ids(&geometry, "cell_ids", 1, &store, None)
                .unwrap()
                .unwrap(),
            Arc::from([99])
        );

        for resource_id in ["packed_mask", "byte_mask"] {
            let field = serde_json::json!({
                "values": [1.0, 2.0, 3.0],
                "valid": {"resource_id": resource_id, "generation": 1}
            });
            assert_eq!(
                decode_mesh_field(&field, &store, None).unwrap().1,
                Some(Arc::from([true, false, true]))
            );
        }
    }

    #[::core::prelude::v1::test]
    fn rejects_missing_and_mismatched_mesh_resources() {
        let store = MeshFrameStore::new();
        let missing = serde_json::json!({
            "vertex_ids": {"resource_id": "stale", "generation": 2}
        });
        let error = decode_inline_ids(&missing, "vertex_ids", 1, &store, None).unwrap_err();
        assert!(error.contains("missing geometry.vertex_ids resource"));

        let mut store = MeshFrameStore::new();
        retain(
            &mut store,
            "bad_ids",
            MeshFrameKind::Mask,
            MeshDtype::U64LE,
            vec![1],
            7_u64.to_le_bytes().to_vec(),
        );
        let wrong_kind = serde_json::json!({
            "vertex_ids": {"resource_id": "bad_ids", "generation": 1}
        });
        let error = decode_inline_ids(&wrong_kind, "vertex_ids", 1, &store, None).unwrap_err();
        assert!(error.contains("expected Ids"));

        retain(
            &mut store,
            "bad_mask",
            MeshFrameKind::Mask,
            MeshDtype::BoolBytes,
            vec![1, 3],
            vec![1, 0, 1],
        );
        let field = serde_json::json!({
            "values": [1.0, 2.0, 3.0],
            "valid": {"resource_id": "bad_mask", "generation": 1}
        });
        let error = decode_mesh_field(&field, &store, None).unwrap_err();
        assert!(error.contains("field.valid resource shape must be [value_count]"));
    }

    #[::core::prelude::v1::test]
    fn resource_backed_nan_is_masked_by_the_native_missing_value_policy() {
        let mut store = MeshFrameStore::new();
        retain(
            &mut store,
            "field-values",
            MeshFrameKind::Field,
            MeshDtype::F64LE,
            vec![3],
            [0.0_f64, f64::NAN, 2.0]
                .into_iter()
                .flat_map(f64::to_le_bytes)
                .collect(),
        );
        let field = serde_json::json!({
            "resource_id": "field-values",
            "generation": 1
        });
        let (values, valid) = decode_mesh_field(&field, &store, None).unwrap();
        assert!(values[1].is_nan());
        assert!(valid.is_none());

        let masked = ScalarField {
            id: "pressure".into(),
            label: "Pressure".into(),
            unit: None,
            values,
            association: ScalarAssociation::Vertex,
            valid,
        }
        .mask_nan()
        .unwrap();
        assert_eq!(masked.valid.as_deref(), Some(&[true, false, true][..]));
    }

    #[::core::prelude::v1::test]
    fn resource_backed_infinity_is_rejected_even_when_nan_masking_is_requested() {
        let mut store = MeshFrameStore::new();
        retain(
            &mut store,
            "field-values",
            MeshFrameKind::Field,
            MeshDtype::F64LE,
            vec![3],
            [0.0_f64, f64::INFINITY, 2.0]
                .into_iter()
                .flat_map(f64::to_le_bytes)
                .collect(),
        );
        let field = serde_json::json!({
            "resource_id": "field-values",
            "generation": 1
        });
        let error = decode_mesh_field(&field, &store, None).unwrap_err();
        assert!(error.contains("field resource contains non-finite value"));
    }

    #[::core::prelude::v1::test]
    fn invalid_new_spec_selects_the_cached_last_valid_spec_without_recursion() {
        let previous = MeshPlotSpec::from_value(serde_json::json!({
            "schema_version": 1,
            "id": "last-valid",
            "revision": 1,
            "geometry": {
                "id": "mesh",
                "positions": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                "triangles": [[0, 1, 2]]
            }
        }))
        .unwrap();
        let mut cache = GpuiMeshPlotCache::new();
        cache.upsert(previous.clone()).unwrap();

        let mut invalid_newer = previous.clone();
        invalid_newer.revision = 2;
        invalid_newer.geometry = serde_json::json!({
            "id": "mesh",
            "positions": {"resource_id": "missing", "generation": 9},
            "triangles": {"resource_id": "missing-indices", "generation": 9}
        });
        assert_eq!(
            cached_meshplot_fallback(&cache, &invalid_newer),
            Some(previous.clone())
        );
        assert!(cached_meshplot_fallback(&cache, &previous).is_none());
    }
}

fn command_domain(arguments: &Value, name: &str) -> Result<(f64, f64), String> {
    let values = arguments
        .get(name)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{name} must be a two-value array"))?;
    let [min, max] = values.as_slice() else {
        return Err(format!("{name} must be a two-value array"));
    };
    let min = min
        .as_f64()
        .ok_or_else(|| format!("{name} minimum must be finite"))?;
    let max = max
        .as_f64()
        .ok_or_else(|| format!("{name} maximum must be finite"))?;
    if !min.is_finite() || !max.is_finite() || min >= max {
        return Err(format!("{name} must be finite and increasing"));
    }
    Ok((min, max))
}

fn command_numbers(arguments: &Value, name: &str) -> Result<Vec<f64>, String> {
    arguments
        .get(name)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{name} must be an array"))?
        .iter()
        .map(|value| {
            let value = value
                .as_f64()
                .ok_or_else(|| format!("{name} values must be finite"))?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(format!("{name} values must be finite"))
            }
        })
        .collect()
}

#[derive(Clone, Deserialize)]
struct D3HierarchySpec {
    name: String,
    value: f64,
    #[serde(default)]
    children: Vec<D3HierarchySpec>,
}

#[derive(Clone)]
struct D3HierarchyDatum {
    name: String,
    value: f64,
}

fn d3_hierarchy_node(
    spec: D3HierarchySpec,
) -> std::rc::Rc<std::cell::RefCell<d3rs::hierarchy::HierarchyNode<D3HierarchyDatum>>> {
    let node = d3rs::hierarchy::HierarchyNode::new(D3HierarchyDatum {
        name: spec.name,
        value: spec.value,
    });
    if !spec.children.is_empty() {
        let children = spec.children.into_iter().map(d3_hierarchy_node).collect();
        node.borrow_mut().set_children(&node, children);
    }
    node
}

fn d3_algorithm_command(arguments: &Value) -> Result<Value, String> {
    let operation = arguments
        .get("operation")
        .and_then(Value::as_str)
        .ok_or_else(|| "D3 algorithm command requires operation".to_string())?;
    let number = |name: &str| {
        arguments
            .get(name)
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("D3 algorithm field {name} must be finite"))
    };
    let unsigned = |name: &str| {
        arguments
            .get(name)
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("D3 algorithm field {name} must be unsigned"))
    };
    let string = |name: &str| {
        arguments
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("D3 algorithm field {name} must be a string"))
    };
    let fixed_array = |name: &str, length: usize| -> Result<Vec<f64>, String> {
        let values = command_numbers(arguments, name)?;
        if values.len() != length {
            return Err(format!(
                "D3 algorithm field {name} must contain {length} values"
            ));
        }
        Ok(values)
    };
    let points = |name: &str| -> Result<Vec<(f64, f64)>, String> {
        arguments
            .get(name)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("D3 algorithm field {name} must be a point array"))?
            .iter()
            .map(|point| {
                let point = point
                    .as_array()
                    .filter(|point| point.len() == 2)
                    .ok_or_else(|| {
                        format!("D3 algorithm field {name} points must contain two values")
                    })?;
                let x = point[0]
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| {
                        format!("D3 algorithm field {name} x coordinates must be finite")
                    })?;
                let y = point[1]
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| {
                        format!("D3 algorithm field {name} y coordinates must be finite")
                    })?;
                Ok((x, y))
            })
            .collect()
    };
    let strings = |name: &str| -> Result<Vec<String>, String> {
        arguments
            .get(name)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("D3 algorithm field {name} must be a string array"))?
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("D3 algorithm field {name} values must be strings"))
            })
            .collect()
    };
    let samples = || {
        arguments
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .min(100_000) as usize
    };
    let seed = arguments.get("seed").and_then(Value::as_u64).unwrap_or(1);

    let value = match operation {
        "color_interpolate" => {
            let start = unsigned("start")?;
            let end = unsigned("end")?;
            let color = d3rs::color::D3Color::from_hex(start as u32).interpolate(
                &d3rs::color::D3Color::from_hex(end as u32),
                number("t")? as f32,
            );
            serde_json::json!({
                "hex": color.to_hex(),
                "hex_alpha": color.to_hex_alpha(),
                "rgba": [color.r, color.g, color.b, color.a],
            })
        }
        "color_convert" => {
            let space = string("space")?;
            let components = command_numbers(arguments, "components")?;
            let color = match (space, components.as_slice()) {
                ("hex", [hex]) if *hex >= 0.0 && *hex <= f64::from(u32::MAX) => {
                    d3rs::color::D3Color::from_hex(*hex as u32)
                }
                ("hsl", [h, s, l]) => {
                    d3rs::color::D3Color::from_hsl(*h as f32, *s as f32, *l as f32)
                }
                ("lab", [l, a, b]) => d3rs::color::D3Color::from_lab(*l, *a, *b),
                ("hcl", [h, c, l]) => d3rs::color::D3Color::from_hcl(*h, *c, *l),
                _ => {
                    return Err(
                        "color_convert expects hex[1], hsl[3], lab[3], or hcl[3] components"
                            .to_string(),
                    );
                }
            };
            let lab = color.to_lab();
            let hcl = color.to_hcl();
            serde_json::json!({
                "hex": color.to_hex(),
                "hex_alpha": color.to_hex_alpha(),
                "rgba": [color.r, color.g, color.b, color.a],
                "lab": [lab.l, lab.a, lab.b],
                "hcl": [hcl.h, hcl.c, hcl.l],
            })
        }
        "format" => {
            let specifier = string("specifier")?;
            serde_json::json!(
                command_numbers(arguments, "values")?
                    .into_iter()
                    .map(|value| d3rs::format::format_value(specifier, value))
                    .collect::<Vec<_>>()
            )
        }
        "format_prefix" => {
            let formatter = d3rs::format::format_prefix(string("specifier")?, number("value")?);
            serde_json::json!(
                command_numbers(arguments, "values")?
                    .into_iter()
                    .map(formatter)
                    .collect::<Vec<_>>()
            )
        }
        "time_interval" => serde_json::json!(
            command_numbers(arguments, "values")?
                .into_iter()
                .map(|span| {
                    let interval = d3rs::time::TimeInterval::for_span(span.round() as i64);
                    serde_json::json!({
                        "interval": format!("{interval:?}").to_lowercase(),
                        "format": interval.format_pattern(),
                    })
                })
                .collect::<Vec<_>>()
        ),
        "time_scale" => {
            use d3rs::scale::Scale;
            let domain = fixed_array("domain", 2)?;
            let range = fixed_array("range", 2)?;
            let mut scale = d3rs::time::TimeScale::new()
                .domain(domain[0].round() as i64, domain[1].round() as i64)
                .range(range[0], range[1])
                .clamp(
                    arguments
                        .get("clamp")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                );
            if arguments
                .get("nice")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                scale = scale.nice(
                    arguments
                        .get("tick_count")
                        .and_then(Value::as_u64)
                        .map(|v| v as usize),
                );
            }
            let scaled = command_numbers(arguments, "values")?
                .into_iter()
                .map(|value| scale.scale(value.round() as i64))
                .collect::<Vec<_>>();
            let ticks = scale.time_ticks(
                arguments
                    .get("tick_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .max(1) as usize,
            );
            serde_json::json!({
                "values": scaled,
                "ticks": ticks,
                "interval": format!("{:?}", scale.interval()).to_lowercase(),
            })
        }
        "csv_parse" => serde_json::to_value(
            d3rs::fetch::parse_csv(string("input")?).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?,
        "dsv_parse" => {
            let input = string("input")?;
            let delimiter = string("delimiter")?;
            let mut chars = delimiter.chars();
            let delimiter = chars
                .next()
                .filter(|_| chars.next().is_none())
                .ok_or_else(|| "dsv_parse delimiter must be one character".to_string())?;
            serde_json::to_value(
                d3rs::fetch::parse_dsv(input, delimiter).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?
        }
        "dsv_format" => {
            let rows: Vec<d3rs::fetch::DsvRow> = serde_json::from_value(
                arguments
                    .get("rows")
                    .cloned()
                    .ok_or_else(|| "dsv_format requires rows".to_string())?,
            )
            .map_err(|error| format!("invalid dsv_format rows: {error}"))?;
            let columns = arguments
                .get("columns")
                .and_then(Value::as_array)
                .ok_or_else(|| "dsv_format columns must be an array".to_string())?
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .ok_or_else(|| "dsv_format columns must be strings".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let delimiter = string("delimiter")?;
            match delimiter {
                "," => serde_json::json!(d3rs::fetch::format_csv(&rows, &columns)),
                "\t" => serde_json::json!(d3rs::fetch::format_tsv(&rows, &columns)),
                _ => return Err("dsv_format delimiter must be comma or tab".to_string()),
            }
        }
        "interpolate_number" => {
            let interpolate = d3rs::interpolate::interpolate(number("start")?, number("end")?);
            serde_json::json!(
                command_numbers(arguments, "values")?
                    .into_iter()
                    .map(interpolate)
                    .collect::<Vec<_>>()
            )
        }
        "interpolate_array" => {
            let interpolate = d3rs::interpolate::interpolate_number_array(
                command_numbers(arguments, "start_values")?,
                command_numbers(arguments, "end_values")?,
            );
            serde_json::json!(
                command_numbers(arguments, "values")?
                    .into_iter()
                    .map(interpolate)
                    .collect::<Vec<_>>()
            )
        }
        "interpolate_string" | "interpolate_transform_css" => {
            let start = string("start")?;
            let end = string("end")?;
            let values = command_numbers(arguments, "values")?;
            if operation == "interpolate_string" {
                let interpolate = d3rs::interpolate::interpolate_string(start, end);
                serde_json::json!(values.into_iter().map(interpolate).collect::<Vec<_>>())
            } else {
                let interpolate = d3rs::interpolate::interpolate_transform_css(start, end);
                serde_json::json!(values.into_iter().map(interpolate).collect::<Vec<_>>())
            }
        }
        "interpolate_transform_svg" => {
            let start = fixed_array("start_values", 6)?;
            let end = fixed_array("end_values", 6)?;
            let interpolate = d3rs::interpolate::interpolate_transform_svg(
                start
                    .try_into()
                    .expect("validated six-element start transform"),
                end.try_into().expect("validated six-element end transform"),
            );
            serde_json::json!(
                command_numbers(arguments, "values")?
                    .into_iter()
                    .map(interpolate)
                    .collect::<Vec<_>>()
            )
        }
        "interpolate_zoom" => {
            use d3rs::interpolate::zoom::{ZoomView, interpolate_zoom, zoom_duration};
            let start = fixed_array("start_values", 3)?;
            let end = fixed_array("end_values", 3)?;
            let start = ZoomView::new(start[0], start[1], start[2]);
            let end = ZoomView::new(end[0], end[1], end[2]);
            let interpolate = interpolate_zoom(start, end);
            let values = command_numbers(arguments, "values")?
                .into_iter()
                .map(|value| {
                    let view = interpolate(value);
                    [view.cx, view.cy, view.size]
                })
                .collect::<Vec<_>>();
            serde_json::json!({"values": values, "duration": zoom_duration(start, end)})
        }
        "ease" => {
            let kind = arguments
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("linear");
            let ease = |t: f64| -> Result<f64, String> {
                Ok(match kind {
                    "linear" => d3rs::ease::ease_linear(t),
                    "quad_in" => d3rs::ease::ease_quad_in(t),
                    "quad_out" => d3rs::ease::ease_quad_out(t),
                    "quad_in_out" => d3rs::ease::ease_quad_in_out(t),
                    "cubic_in" => d3rs::ease::ease_cubic_in(t),
                    "cubic_out" => d3rs::ease::ease_cubic_out(t),
                    "cubic_in_out" => d3rs::ease::ease_cubic_in_out(t),
                    "sin_in" => d3rs::ease::ease_sin_in(t),
                    "sin_out" => d3rs::ease::ease_sin_out(t),
                    "sin_in_out" => d3rs::ease::ease_sin_in_out(t),
                    "exp_in" => d3rs::ease::ease_exp_in(t),
                    "exp_out" => d3rs::ease::ease_exp_out(t),
                    "exp_in_out" => d3rs::ease::ease_exp_in_out(t),
                    "circle_in" => d3rs::ease::ease_circle_in(t),
                    "circle_out" => d3rs::ease::ease_circle_out(t),
                    "circle_in_out" => d3rs::ease::ease_circle_in_out(t),
                    "elastic_in" => d3rs::ease::ease_elastic_in(t),
                    "elastic_out" => d3rs::ease::ease_elastic_out(t),
                    "elastic_in_out" => d3rs::ease::ease_elastic_in_out(t),
                    "back_in" => d3rs::ease::ease_back_in(t),
                    "back_out" => d3rs::ease::ease_back_out(t),
                    "back_in_out" => d3rs::ease::ease_back_in_out(t),
                    "bounce_in" => d3rs::ease::ease_bounce_in(t),
                    "bounce_out" => d3rs::ease::ease_bounce_out(t),
                    "bounce_in_out" => d3rs::ease::ease_bounce_in_out(t),
                    _ => return Err(format!("unsupported D3 ease kind: {kind}")),
                })
            };
            serde_json::json!(
                command_numbers(arguments, "values")?
                    .into_iter()
                    .map(ease)
                    .collect::<Result<Vec<_>, _>>()?
            )
        }
        "selection_join" => {
            let keys = |name: &str| {
                arguments
                    .get(name)
                    .and_then(Value::as_array)
                    .ok_or_else(|| format!("selection_join {name} must be an array"))?
                    .iter()
                    .map(|value| {
                        value
                            .as_str()
                            .map(str::to_string)
                            .ok_or_else(|| format!("selection_join {name} values must be strings"))
                    })
                    .collect::<Result<Vec<_>, _>>()
            };
            let old_keys = keys("old_keys")?;
            let new_keys = keys("new_keys")?;
            let join = d3rs::selection::keyed_data_join(
                &old_keys,
                &new_keys,
                |key, _| key.clone(),
                |key, _| key.clone(),
            )
            .map_err(|error| format!("selection join failed: {error:?}"))?;
            serde_json::json!({
                "enter": join.enter().iter().map(|item| serde_json::json!({"key": item.key, "new_index": item.new_index})).collect::<Vec<_>>(),
                "update": join.update().iter().map(|item| serde_json::json!({"key": item.key, "old_index": item.old_index, "new_index": item.new_index})).collect::<Vec<_>>(),
                "exit": join.exit().iter().map(|item| serde_json::json!({"key": item.key, "old_index": item.old_index})).collect::<Vec<_>>(),
                "has_structural_changes": join.has_structural_changes(),
            })
        }
        "brush_gesture" => {
            let points = arguments
                .get("points")
                .and_then(Value::as_array)
                .ok_or_else(|| "brush_gesture points must be an array".to_string())?;
            if points.len() < 2 {
                return Err("brush_gesture requires at least two points".to_string());
            }
            let point = |value: &Value| -> Result<(f64, f64), String> {
                let values = value
                    .as_array()
                    .ok_or_else(|| "brush_gesture point must be a two-value array".to_string())?;
                if values.len() != 2 {
                    return Err("brush_gesture point must be a two-value array".to_string());
                }
                let x = values[0]
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| "brush_gesture x must be finite".to_string())?;
                let y = values[1]
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| "brush_gesture y must be finite".to_string())?;
                Ok((x, y))
            };
            let mut brush = d3rs::brush::BrushState::new();
            let start = point(&points[0])?;
            brush.start(start.0, start.1);
            for value in &points[1..] {
                let current = point(value)?;
                brush.update(current.0, current.1);
            }
            let selection = brush
                .end()
                .ok_or_else(|| "brush_gesture did not produce a selection".to_string())?;
            serde_json::json!({
                "selection": [selection.x0, selection.y0, selection.x1, selection.y1],
                "width": selection.width(),
                "height": selection.height(),
                "trivial": selection.is_trivial(arguments.get("min_size").and_then(Value::as_f64).unwrap_or(0.0)),
            })
        }
        "drag_gesture" => {
            let points = arguments
                .get("points")
                .and_then(Value::as_array)
                .ok_or_else(|| "drag_gesture points must be an array".to_string())?;
            if points.len() < 2 {
                return Err("drag_gesture requires at least two points".to_string());
            }
            let point = |value: &Value| -> Result<(f64, f64), String> {
                let values = value
                    .as_array()
                    .filter(|values| values.len() == 2)
                    .ok_or_else(|| "drag_gesture point must be a two-value array".to_string())?;
                Ok((
                    values[0]
                        .as_f64()
                        .filter(|value| value.is_finite())
                        .ok_or_else(|| "drag_gesture x must be finite".to_string())?,
                    values[1]
                        .as_f64()
                        .filter(|value| value.is_finite())
                        .ok_or_else(|| "drag_gesture y must be finite".to_string())?,
                ))
            };
            let pointer_id = arguments
                .get("pointer_id")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let config = d3rs::drag::DragConfig::default()
                .with_click_distance(
                    arguments
                        .get("click_distance")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                )
                .map_err(|error| format!("{error:?}"))?;
            let mut state =
                d3rs::drag::DragState::with_config(config).map_err(|error| format!("{error:?}"))?;
            let serialize = |update: d3rs::drag::DragUpdate| {
                serde_json::json!({
                    "phase": format!("{:?}", update.phase).to_lowercase(),
                    "current": [update.current.x, update.current.y],
                    "delta": [update.delta.dx, update.delta.dy],
                    "total_delta": [update.total_delta.dx, update.total_delta.dy],
                    "distance": update.distance,
                    "exceeds_click_distance": update.exceeds_click_distance,
                })
            };
            let start = point(&points[0])?;
            let mut updates = vec![serialize(
                state
                    .start(pointer_id, start.0, start.1)
                    .map_err(|error| format!("{error:?}"))?,
            )];
            for value in &points[1..points.len() - 1] {
                let current = point(value)?;
                updates.push(serialize(
                    state
                        .drag(pointer_id, current.0, current.1)
                        .map_err(|error| format!("{error:?}"))?,
                ));
            }
            let end = point(points.last().expect("validated points"))?;
            updates.push(serialize(
                state
                    .end(pointer_id, end.0, end.1)
                    .map_err(|error| format!("{error:?}"))?,
            ));
            serde_json::json!(updates)
        }
        "transition_sample" => {
            let ease: d3rs::transition::EaseFn = match arguments
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("linear")
            {
                "linear" => d3rs::ease::ease_linear,
                "quad_in" => d3rs::ease::ease_quad_in,
                "quad_out" => d3rs::ease::ease_quad_out,
                "quad_in_out" => d3rs::ease::ease_quad_in_out,
                "cubic_in" => d3rs::ease::ease_cubic_in,
                "cubic_out" => d3rs::ease::ease_cubic_out,
                "cubic_in_out" => d3rs::ease::ease_cubic_in_out,
                "sin_in" => d3rs::ease::ease_sin_in,
                "sin_out" => d3rs::ease::ease_sin_out,
                "sin_in_out" => d3rs::ease::ease_sin_in_out,
                "exp_in" => d3rs::ease::ease_exp_in,
                "exp_out" => d3rs::ease::ease_exp_out,
                "exp_in_out" => d3rs::ease::ease_exp_in_out,
                "circle_in" => d3rs::ease::ease_circle_in,
                "circle_out" => d3rs::ease::ease_circle_out,
                "circle_in_out" => d3rs::ease::ease_circle_in_out,
                "elastic_in" => d3rs::ease::ease_elastic_in,
                "elastic_out" => d3rs::ease::ease_elastic_out,
                "elastic_in_out" => d3rs::ease::ease_elastic_in_out,
                "back_in" => d3rs::ease::ease_back_in,
                "back_out" => d3rs::ease::ease_back_out,
                "back_in_out" => d3rs::ease::ease_back_in_out,
                "bounce_in" => d3rs::ease::ease_bounce_in,
                "bounce_out" => d3rs::ease::ease_bounce_out,
                "bounce_in_out" => d3rs::ease::ease_bounce_in_out,
                kind => return Err(format!("unsupported D3 transition ease kind: {kind}")),
            };
            let mut transition = d3rs::transition::Transition::new()
                .from_to(number("start")?, number("end")?)
                .duration(number("duration_ms")?)
                .delay(
                    arguments
                        .get("delay_ms")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                )
                .ease(ease);
            serde_json::json!(
                command_numbers(arguments, "delta_ms")?
                    .into_iter()
                    .map(|delta| transition.tick(delta))
                    .collect::<Vec<_>>()
            )
        }
        "contour" => {
            let width = unsigned("width")? as usize;
            let height = unsigned("height")? as usize;
            let values = command_numbers(arguments, "values")?;
            if values.len() != width.saturating_mul(height) {
                return Err("contour values must match width times height".to_string());
            }
            let contour = d3rs::contour::contour(&values, width, height, number("threshold")?);
            serde_json::json!({
                "value": contour.value,
                "rings": contour.coordinates.into_iter().map(|ring| {
                    ring.points.into_iter().map(|point| [point.x, point.y]).collect::<Vec<_>>()
                }).collect::<Vec<_>>(),
            })
        }
        "lod_m4" => {
            let x = command_numbers(arguments, "x")?;
            let y = command_numbers(arguments, "y")?;
            if x.len() != y.len() {
                return Err("lod_m4 x and y must have equal lengths".to_string());
            }
            serde_json::json!(d3rs::lod::m4_indices(
                &x,
                &y,
                number("x0")?,
                number("x1")?,
                unsigned("columns")? as usize,
            ))
        }
        "geo" => {
            let coordinates = points("coordinates")?;
            let contains = arguments
                .get("contains")
                .map(|_| {
                    points("contains").and_then(|points| {
                        let point = points
                            .first()
                            .copied()
                            .ok_or_else(|| "geo contains requires one point".to_string())?;
                        Ok(d3rs::geo::geo_contains(&coordinates, point.0, point.1))
                    })
                })
                .transpose()?;
            serde_json::json!({
                "area": d3rs::geo::geo_area(&coordinates),
                "length": d3rs::geo::geo_length(&coordinates),
                "bounds": d3rs::geo::geo_bounds(&coordinates),
                "centroid": d3rs::geo::geo_centroid(&coordinates),
                "contains": contains,
            })
        }
        "quadtree" => {
            let input = points("points")?;
            let mut tree = d3rs::quadtree::QuadTree::new();
            for (index, point) in input.iter().copied().enumerate() {
                tree.try_add(point.0, point.1, index)
                    .map_err(|error| error.to_string())?;
            }
            let matches = arguments
                .get("find")
                .map(|_| {
                    points("find").and_then(|points| {
                        let point = points
                            .first()
                            .copied()
                            .ok_or_else(|| "quadtree find requires one point".to_string())?;
                        let radius = arguments
                            .get("radius")
                            .and_then(Value::as_f64)
                            .unwrap_or(f64::INFINITY);
                        Ok(tree
                            .find_all(point.0, point.1, radius)
                            .into_iter()
                            .copied()
                            .collect::<Vec<_>>())
                    })
                })
                .transpose()?;
            serde_json::json!({"size": tree.size(), "data": tree.data(), "matches": matches})
        }
        "hierarchy_treemap" => {
            let spec: D3HierarchySpec = serde_json::from_value(
                arguments
                    .get("root")
                    .cloned()
                    .ok_or_else(|| "hierarchy_treemap requires root".to_string())?,
            )
            .map_err(|error| format!("invalid hierarchy root: {error}"))?;
            let root = d3_hierarchy_node(spec);
            d3rs::hierarchy::HierarchyNode::try_sum(root.clone(), |datum| datum.value)
                .map_err(|error| error.to_string())?;
            let size = fixed_array("size", 2)?;
            let rects = d3rs::hierarchy::TreemapLayout::new()
                .size((size[0], size[1]))
                .padding(
                    arguments
                        .get("padding")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                )
                .try_layout(root)
                .map_err(|error| error.to_string())?;
            serde_json::json!(
                rects
                    .into_iter()
                    .map(|rect| {
                        let node = rect.node.borrow();
                        serde_json::json!({
                            "name": node.data.name,
                            "x0": rect.x0, "y0": rect.y0, "x1": rect.x1, "y1": rect.y1,
                            "depth": rect.depth, "value": rect.value,
                        })
                    })
                    .collect::<Vec<_>>()
            )
        }
        "force" => {
            let nodes = points("points")?
                .into_iter()
                .enumerate()
                .map(|(index, (x, y))| d3rs::force::SimulationNode::try_new(index, x, y))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string())?;
            let center = fixed_array("center", 2)?;
            let many_body = d3rs::force::ForceManyBody::try_new()
                .and_then(|force| {
                    force.try_strength(
                        arguments
                            .get("strength")
                            .and_then(Value::as_f64)
                            .unwrap_or(-30.0),
                    )
                })
                .map_err(|error| error.to_string())?;
            let center_force = d3rs::force::ForceCenter::try_new(center[0], center[1])
                .map_err(|error| error.to_string())?;
            let mut simulation = d3rs::force::Simulation::try_new(nodes.clone())
                .map_err(|error| error.to_string())?
                .force(Box::new(many_body))
                .force(Box::new(center_force));
            for _ in 0..arguments
                .get("ticks")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .min(10_000)
            {
                simulation.try_tick().map_err(|error| error.to_string())?;
            }
            serde_json::json!({
                "alpha": simulation.alpha,
                "nodes": nodes.into_iter().map(|node| {
                    let node = node.borrow();
                    serde_json::json!({"index": node.index, "x": node.x, "y": node.y, "vx": node.vx, "vy": node.vy})
                }).collect::<Vec<_>>(),
            })
        }
        "chord" => {
            let matrix = arguments
                .get("matrix")
                .and_then(Value::as_array)
                .ok_or_else(|| "chord matrix must be an array".to_string())?
                .iter()
                .map(|row| {
                    row.as_array()
                        .ok_or_else(|| "chord matrix rows must be arrays".to_string())?
                        .iter()
                        .map(|value| {
                            value
                                .as_f64()
                                .filter(|value| value.is_finite())
                                .ok_or_else(|| "chord matrix values must be finite".to_string())
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Result<Vec<_>, _>>()?;
            let result = d3rs::chord::ChordLayout::new()
                .pad_angle(
                    arguments
                        .get("pad_angle")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                )
                .try_compute(&matrix)
                .map_err(|error| error.to_string())?;
            let subgroup = |subgroup: &d3rs::chord::ChordSubgroup| {
                serde_json::json!({
                    "index": subgroup.index,
                    "start_angle": subgroup.start_angle,
                    "end_angle": subgroup.end_angle,
                    "value": subgroup.value,
                })
            };
            serde_json::json!({
                "groups": result.groups.into_iter().map(|group| serde_json::json!({
                    "index": group.index,
                    "start_angle": group.start_angle,
                    "end_angle": group.end_angle,
                    "value": group.value,
                })).collect::<Vec<_>>(),
                "chords": result.chords.into_iter().map(|chord| serde_json::json!({
                    "source": subgroup(&chord.source),
                    "target": subgroup(&chord.target),
                })).collect::<Vec<_>>(),
            })
        }
        "sankey" => {
            let links = arguments
                .get("links")
                .and_then(Value::as_array)
                .ok_or_else(|| "sankey links must be an array".to_string())?
                .iter()
                .map(|link| {
                    Ok(d3rs::sankey::SankeyLinkInput {
                        source: link
                            .get("source")
                            .and_then(Value::as_str)
                            .ok_or_else(|| "sankey link source must be a string".to_string())?
                            .to_string(),
                        target: link
                            .get("target")
                            .and_then(Value::as_str)
                            .ok_or_else(|| "sankey link target must be a string".to_string())?
                            .to_string(),
                        value: link
                            .get("value")
                            .and_then(Value::as_f64)
                            .filter(|value| value.is_finite())
                            .ok_or_else(|| "sankey link value must be finite".to_string())?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let result = d3rs::sankey::SankeyLayout::new()
                .width(
                    arguments
                        .get("width")
                        .and_then(Value::as_f64)
                        .unwrap_or(960.0),
                )
                .height(
                    arguments
                        .get("height")
                        .and_then(Value::as_f64)
                        .unwrap_or(500.0),
                )
                .node_width(
                    arguments
                        .get("node_width")
                        .and_then(Value::as_f64)
                        .unwrap_or(24.0),
                )
                .node_padding(
                    arguments
                        .get("node_padding")
                        .and_then(Value::as_f64)
                        .unwrap_or(8.0),
                )
                .iterations(
                    arguments
                        .get("iterations")
                        .and_then(Value::as_u64)
                        .unwrap_or(6) as usize,
                )
                .try_compute(&strings("nodes")?, &links)
                .map_err(|error| error.to_string())?;
            serde_json::json!({
                "nodes": result.nodes.into_iter().map(|node| serde_json::json!({
                    "id": node.id, "index": node.index, "x0": node.x0, "x1": node.x1,
                    "y0": node.y0, "y1": node.y1, "value": node.value,
                    "depth": node.depth, "height": node.height, "layer": node.layer,
                })).collect::<Vec<_>>(),
                "links": result.links.into_iter().map(|link| serde_json::json!({
                    "source": link.source, "target": link.target, "value": link.value,
                    "y0": link.y0, "y1": link.y1, "width": link.width, "path": link.path,
                })).collect::<Vec<_>>(),
            })
        }
        "polygon" => {
            let polygon = points("points")?;
            let contains = arguments
                .get("contains")
                .map(|_| {
                    points("contains").and_then(|points| {
                        points
                            .first()
                            .copied()
                            .ok_or_else(|| "polygon contains requires one point".to_string())
                    })
                })
                .transpose()?
                .map(|point| d3rs::polygon::polygon_contains(&polygon, point));
            serde_json::json!({
                "area": d3rs::polygon::polygon_area(&polygon),
                "signed_area": d3rs::polygon::polygon_area_signed(&polygon),
                "centroid": d3rs::polygon::polygon_centroid(&polygon),
                "length": d3rs::polygon::polygon_length(&polygon),
                "hull": d3rs::polygon::polygon_hull(&polygon),
                "contains": contains,
            })
        }
        "delaunay" => {
            let triangulation = d3rs::delaunay::Delaunay::try_new(&points("points")?)
                .map_err(|error| error.to_string())?;
            let nearest = arguments
                .get("find")
                .map(|_| {
                    points("find").and_then(|points| {
                        let point = points
                            .first()
                            .copied()
                            .ok_or_else(|| "delaunay find requires one point".to_string())?;
                        triangulation
                            .try_find(point.0, point.1, None)
                            .map_err(|error| error.to_string())
                    })
                })
                .transpose()?;
            serde_json::json!({
                "triangles": triangulation.triangles().collect::<Vec<_>>(),
                "edges": triangulation.edges().collect::<Vec<_>>(),
                "hull": triangulation.hull(),
                "hull_polygon": triangulation.hull_polygon(),
                "path": triangulation.render_to_path(),
                "nearest": nearest,
            })
        }
        "hexbin" => {
            let radius = arguments
                .get("radius")
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            let hexbin = d3rs::hexbin::Hexbin::<(f64, f64)>::with_accessors(
                |point| point.0,
                |point| point.1,
            )
            .radius(radius);
            let bins = hexbin
                .try_bin(points("points")?)
                .map_err(|error| error.to_string())?;
            serde_json::json!({
                "bins": bins.into_iter().map(|bin| serde_json::json!({"x": bin.x, "y": bin.y, "count": bin.len(), "points": bin.points})).collect::<Vec<_>>(),
                "hexagon": hexbin.try_hexagon().map_err(|error| error.to_string())?,
            })
        }
        "tiles" => {
            let translate = fixed_array("translate", 2)?;
            let tiles = d3rs::tile::tiles_for_viewport(
                number("width")?,
                number("height")?,
                number("scale")?,
                [translate[0], translate[1]],
            )
            .map_err(|error| error.to_string())?;
            serde_json::json!({
                "zoom": tiles.zoom,
                "tile_screen_size": tiles.tile_screen_size,
                "origin": tiles.origin,
                "tiles": tiles.tiles.into_iter().map(|tile| [tile.x, tile.y, i64::from(tile.z)]).collect::<Vec<_>>(),
            })
        }
        "random_uniform" => {
            let distribution =
                d3rs::random::RandomUniform::with_seed(number("min")?, number("max")?, seed);
            serde_json::json!(
                (0..samples())
                    .map(|_| distribution.sample())
                    .collect::<Vec<_>>()
            )
        }
        "random" => {
            let kind = string("kind")?;
            let count = samples();
            match kind {
                "uniform" => {
                    let distribution = d3rs::random::RandomUniform::with_seed(
                        number("min")?,
                        number("max")?,
                        seed,
                    );
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                "normal" => {
                    let distribution = d3rs::random::RandomNormal::with_seed(
                        number("mean")?,
                        number("deviation")?,
                        seed,
                    );
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                "log_normal" => {
                    let distribution = d3rs::random::RandomLogNormal::with_seed(
                        number("mean")?,
                        number("deviation")?,
                        seed,
                    );
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                "exponential" => {
                    let distribution =
                        d3rs::random::RandomExponential::with_seed(number("lambda")?, seed);
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                "bernoulli" => {
                    let distribution =
                        d3rs::random::RandomBernoulli::with_seed(number("probability")?, seed);
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                "poisson" => {
                    let distribution =
                        d3rs::random::RandomPoisson::with_seed(number("lambda")?, seed);
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                "irwin_hall" => {
                    let distribution = d3rs::random::RandomIrwinHall::with_seed(
                        unsigned("summands")? as usize,
                        seed,
                    );
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                "bates" => {
                    let summands = unsigned("summands")? as usize;
                    if summands == 0 {
                        return Err("random bates requires at least one summand".to_string());
                    }
                    let distribution = d3rs::random::RandomBates::with_seed(summands, seed);
                    serde_json::json!(
                        (0..count)
                            .map(|_| distribution.sample())
                            .collect::<Vec<_>>()
                    )
                }
                _ => return Err(format!("unsupported D3 random kind: {kind}")),
            }
        }
        "shuffle" => {
            let values = arguments
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(|| "shuffle values must be an array".to_string())?;
            serde_json::json!(d3rs::random::shuffle(
                &d3rs::random::LcgRng::new(seed),
                values
            ))
        }
        _ => return Err(format!("unsupported D3 algorithm operation: {operation}")),
    };
    Ok(serde_json::json!({"ok": true, "operation": operation, "value": value}))
}

fn d3_module_catalog() -> Value {
    let groups: &[(&[&str], &str, &str, &str)] = &[
        (
            &[
                "array",
                "scale",
                "color",
                "format",
                "time",
                "fetch",
                "interpolate",
                "ease",
                "random",
                "brush",
                "chord",
                "contour",
                "delaunay",
                "drag",
                "force",
                "geo",
                "hexbin",
                "hierarchy",
                "lod",
                "polygon",
                "quadtree",
                "sankey",
                "selection",
                "tile",
                "transition",
            ],
            "direct_command",
            "gpui_toolkit.d3.AlgorithmRequest",
            "executable renderer-independent native Rust command",
        ),
        (
            &["axis", "grid", "legend", "text", "text_layout", "shape"],
            "chart_spec",
            "gpui_toolkit.charts",
            "host-native retained chart geometry specification",
        ),
        (
            &["zoom"],
            "host_interaction",
            "gpui_toolkit.d3.ZoomRequest",
            "native zoom state plus retained GPUI chart interaction",
        ),
        (
            &["dispatch"],
            "host_interaction",
            "gpui_toolkit.events",
            "typed host event dispatch and action correlation",
        ),
        (
            &["timer"],
            "host_interaction",
            "gpui_toolkit.app.AppContext",
            "host-owned task and frame scheduling lifecycle",
        ),
        (
            &["surface", "gpu2d", "gpu3d", "sphere_gallery"],
            "scene_spec",
            "gpui_toolkit.scene3d",
            "feature-gated native GPU scene specification",
        ),
        (
            &["feature_parity"],
            "direct_command",
            "gpui_toolkit.d3.request_reports",
            "native parity and benchmark report command",
        ),
        (
            &["examples"],
            "non_consumer",
            "",
            "Rust showcase fixtures; consumer behavior is exposed by chart and scene specifications",
        ),
        (
            &["prelude"],
            "non_consumer",
            "",
            "Rust-only convenience re-exports with no distinct capability",
        ),
    ];
    let modules = groups
        .iter()
        .flat_map(|(modules, bridge, python_path, evidence)| {
            modules.iter().map(move |module| {
                serde_json::json!({
                    "module": module,
                    "bridge": bridge,
                    "python_path": python_path,
                    "evidence": evidence,
                })
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({"ok": true, "modules": modules})
}

#[cfg(test)]
mod d3_algorithm_command_tests {
    use super::{d3_algorithm_command, d3_module_catalog};
    use serde_json::{Value, json};

    fn assert_succeeds(arguments: Value) -> Value {
        let result = d3_algorithm_command(&arguments).expect("native D3 algorithm should succeed");
        assert_eq!(result["ok"], true);
        result["value"].clone()
    }

    #[::core::prelude::v1::test]
    fn covers_color_format_time_fetch_and_interpolation_operations() {
        let requests = [
            json!({"operation": "color_interpolate", "start": 0xff0000_u64, "end": 0x0000ff_u64, "t": 0.5}),
            json!({"operation": "color_convert", "space": "lab", "components": [50.0, 10.0, -5.0]}),
            json!({"operation": "format", "specifier": ".2f", "values": [1.25]}),
            json!({"operation": "format_prefix", "specifier": ".1", "value": 1000.0, "values": [1000.0]}),
            json!({"operation": "time_interval", "values": [1.0, 3600.0, 86400.0]}),
            json!({"operation": "time_scale", "domain": [0.0, 86400.0], "range": [0.0, 100.0], "values": [0.0, 43200.0, 86400.0], "tick_count": 4}),
            json!({"operation": "csv_parse", "input": "name,value\na,1"}),
            json!({"operation": "dsv_parse", "delimiter": "\t", "input": "name\tvalue\na\t1"}),
            json!({"operation": "dsv_format", "delimiter": ",", "columns": ["name", "value"], "rows": [{"name": "a", "value": "1"}]}),
            json!({"operation": "interpolate_number", "start": 0.0, "end": 10.0, "values": [0.5]}),
            json!({"operation": "interpolate_array", "start_values": [0.0, 10.0], "end_values": [10.0, 20.0], "values": [0.5]}),
            json!({"operation": "interpolate_string", "start": "0px", "end": "10px", "values": [0.5]}),
            json!({"operation": "interpolate_transform_css", "start": "translate(0px, 0px)", "end": "translate(10px, 20px)", "values": [0.5]}),
            json!({"operation": "interpolate_transform_svg", "start_values": [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], "end_values": [1.0, 0.0, 0.0, 1.0, 10.0, 20.0], "values": [0.5]}),
            json!({"operation": "interpolate_zoom", "start_values": [0.0, 0.0, 100.0], "end_values": [50.0, 50.0, 10.0], "values": [0.0, 0.5, 1.0]}),
            json!({"operation": "selection_join", "old_keys": ["a", "b"], "new_keys": ["b", "c"]}),
            json!({"operation": "brush_gesture", "points": [[10.0, 20.0], [30.0, 40.0]], "min_size": 5.0}),
            json!({"operation": "drag_gesture", "points": [[0.0, 0.0], [3.0, 4.0], [6.0, 8.0]], "click_distance": 4.0}),
            json!({"operation": "transition_sample", "start": 0.0, "end": 10.0, "duration_ms": 100.0, "delay_ms": 25.0, "delta_ms": [25.0, 25.0, 50.0], "kind": "cubic_in_out"}),
            json!({"operation": "polygon", "points": [[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]], "contains": [[0.5, 0.5]]}),
            json!({"operation": "delaunay", "points": [[0.0, 0.0], [2.0, 0.0], [0.0, 2.0], [2.0, 2.0]], "find": [[1.8, 1.9]]}),
            json!({"operation": "hexbin", "points": [[0.0, 0.0], [1.0, 1.0], [20.0, 20.0]], "radius": 10.0}),
            json!({"operation": "tiles", "width": 800.0, "height": 600.0, "scale": 256.0, "translate": [400.0, 300.0]}),
            json!({"operation": "chord", "matrix": [[0.0, 2.0], [1.0, 0.0]], "pad_angle": 0.02}),
            json!({"operation": "sankey", "nodes": ["a", "b", "c"], "links": [{"source": "a", "target": "b", "value": 2.0}, {"source": "b", "target": "c", "value": 1.0}], "width": 640.0, "height": 400.0}),
            json!({"operation": "force", "points": [[0.0, 0.0], [10.0, 0.0], [5.0, 8.0]], "center": [0.0, 0.0], "strength": -10.0, "ticks": 4}),
            json!({"operation": "hierarchy_treemap", "root": {"name": "root", "value": 0.0, "children": [{"name": "a", "value": 2.0}, {"name": "b", "value": 3.0}]}, "size": [640.0, 480.0], "padding": 2.0}),
            json!({"operation": "geo", "coordinates": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]], "contains": [[5.0, 2.0]]}),
            json!({"operation": "quadtree", "points": [[0.0, 0.0], [5.0, 5.0], [10.0, 10.0]], "find": [[6.0, 6.0]], "radius": 3.0}),
            json!({"operation": "contour", "values": [0.0, 1.0, 1.0, 0.0], "width": 2, "height": 2, "threshold": 0.5}),
            json!({"operation": "lod_m4", "x": [0.0, 1.0, 2.0, 3.0], "y": [0.0, 2.0, 1.0, 3.0], "x0": 0.0, "x1": 3.0, "columns": 2}),
        ];
        for request in requests {
            assert_succeeds(request);
        }
    }

    #[::core::prelude::v1::test]
    fn covers_every_easing_and_seeded_random_variant() {
        let easing = [
            "linear",
            "quad_in",
            "quad_out",
            "quad_in_out",
            "cubic_in",
            "cubic_out",
            "cubic_in_out",
            "sin_in",
            "sin_out",
            "sin_in_out",
            "exp_in",
            "exp_out",
            "exp_in_out",
            "circle_in",
            "circle_out",
            "circle_in_out",
            "elastic_in",
            "elastic_out",
            "elastic_in_out",
            "back_in",
            "back_out",
            "back_in_out",
            "bounce_in",
            "bounce_out",
            "bounce_in_out",
        ];
        for kind in easing {
            assert_succeeds(json!({"operation": "ease", "kind": kind, "values": [0.0, 0.5, 1.0]}));
        }

        let distributions = [
            json!({"kind": "uniform", "min": 0.0, "max": 1.0}),
            json!({"kind": "normal", "mean": 0.0, "deviation": 1.0}),
            json!({"kind": "log_normal", "mean": 0.0, "deviation": 1.0}),
            json!({"kind": "exponential", "lambda": 2.0}),
            json!({"kind": "bernoulli", "probability": 0.5}),
            json!({"kind": "poisson", "lambda": 2.0}),
            json!({"kind": "irwin_hall", "summands": 4}),
            json!({"kind": "bates", "summands": 4}),
        ];
        for distribution in distributions {
            let mut request = distribution.as_object().expect("object").clone();
            request.insert("operation".into(), json!("random"));
            request.insert("seed".into(), json!(7));
            request.insert("count".into(), json!(4));
            assert_eq!(
                assert_succeeds(Value::Object(request))
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
        }
        assert_succeeds(
            json!({"operation": "random_uniform", "min": 0.0, "max": 1.0, "seed": 7, "count": 2}),
        );
        assert_succeeds(json!({"operation": "shuffle", "values": [1, 2, 3, 4], "seed": 7}));
    }

    #[::core::prelude::v1::test]
    fn rejects_unknown_variants_instead_of_silently_falling_back() {
        d3_algorithm_command(&json!({"operation": "ease", "kind": "mystery", "values": [0.5]}))
            .unwrap_err();
        d3_algorithm_command(&json!({"operation": "random", "kind": "mystery", "count": 1}))
            .unwrap_err();
        d3_algorithm_command(&json!({"operation": "dsv_parse", "delimiter": "::", "input": "a"}))
            .unwrap_err();
    }

    #[::core::prelude::v1::test]
    fn module_catalog_dispositions_match_every_public_d3_module() {
        let catalog = d3_module_catalog();
        let mut actual = catalog["modules"]
            .as_array()
            .expect("module catalog array")
            .iter()
            .map(|entry| entry["module"].as_str().unwrap())
            .collect::<Vec<_>>();
        actual.sort_unstable();
        let mut expected = vec![
            "array",
            "axis",
            "brush",
            "chord",
            "color",
            "contour",
            "delaunay",
            "dispatch",
            "drag",
            "ease",
            "examples",
            "feature_parity",
            "fetch",
            "force",
            "format",
            "geo",
            "gpu2d",
            "gpu3d",
            "grid",
            "hexbin",
            "hierarchy",
            "interpolate",
            "legend",
            "lod",
            "polygon",
            "prelude",
            "quadtree",
            "random",
            "sankey",
            "scale",
            "selection",
            "shape",
            "sphere_gallery",
            "surface",
            "text",
            "text_layout",
            "tile",
            "time",
            "timer",
            "transition",
            "zoom",
        ];
        expected.sort_unstable();
        assert_eq!(actual, expected);
        assert!(catalog["modules"].as_array().unwrap().iter().all(|entry| {
            entry["bridge"] == "non_consumer"
                || entry["python_path"]
                    .as_str()
                    .is_some_and(|path| !path.is_empty())
        }));
    }
}

struct FixedTextMeasure(f64);

impl gpui_pretext::TextMeasure for FixedTextMeasure {
    fn measure_width(&self, text: &str) -> f64 {
        text.chars().count() as f64 * self.0
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum BuilderSizingSpec {
    Fixed {
        initial: f32,
    },
    Fractional {
        initial: f32,
        min: f32,
        max: Option<f32>,
    },
    Flex {
        min: f32,
        weight: f32,
    },
    Text {
        text: String,
        line_height: f32,
        min: f32,
    },
}

#[derive(Debug, Deserialize)]
struct BuilderDisplayTierSpec {
    name: String,
    min_size: f32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BuilderAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum BuilderLayoutSpec {
    Slot {
        id: String,
        sizing: BuilderSizingSpec,
        #[serde(default = "builder_default_priority")]
        priority: f32,
        #[serde(default)]
        collapsible: bool,
        #[serde(default)]
        display_tiers: Vec<BuilderDisplayTierSpec>,
        collapse_label: Option<String>,
    },
    Container {
        id: String,
        axis: BuilderAxis,
        sizing: BuilderSizingSpec,
        #[serde(default)]
        children: Vec<BuilderLayoutSpec>,
        auto_axis: Option<f32>,
        #[serde(default)]
        divider_size: f32,
    },
}

#[derive(Debug, Deserialize)]
struct BuilderRatioPreference {
    id: String,
    axis: String,
    ratio: f32,
}

#[derive(Debug, Deserialize)]
struct BuilderCollapsePreference {
    id: String,
    collapsed: bool,
}

#[derive(Debug, Deserialize)]
struct BuilderAccessibilitySpec {
    id: String,
    role: Option<String>,
    label: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BuilderViewportSpec {
    label: String,
    width: f32,
    height: f32,
}

fn builder_default_priority() -> f32 {
    1.0
}

fn builder_axis(value: BuilderAxis) -> gpui_builder::Axis {
    match value {
        BuilderAxis::Horizontal => gpui_builder::Axis::Horizontal,
        BuilderAxis::Vertical => gpui_builder::Axis::Vertical,
    }
}

fn builder_sizing<'a>(
    spec: &'a BuilderSizingSpec,
    measure: &'a FixedTextMeasure,
) -> gpui_builder::Sizing<'a> {
    match spec {
        BuilderSizingSpec::Fixed { initial } => gpui_builder::Sizing::Fixed(*initial),
        BuilderSizingSpec::Fractional { initial, min, max } => gpui_builder::Sizing::Fractional {
            initial: *initial,
            min: *min,
            max: max.unwrap_or(f32::INFINITY),
        },
        BuilderSizingSpec::Flex { min, weight } => gpui_builder::Sizing::Flex {
            min: *min,
            weight: *weight,
        },
        BuilderSizingSpec::Text {
            text,
            line_height,
            min,
        } => gpui_builder::Sizing::Text {
            text,
            measure,
            line_height: *line_height,
            min: *min,
        },
    }
}

fn with_builder_node<R>(
    spec: &BuilderLayoutSpec,
    measure: &FixedTextMeasure,
    callback: Box<dyn for<'a> FnOnce(gpui_builder::LayoutNode<'a>) -> R + '_>,
) -> R {
    match spec {
        BuilderLayoutSpec::Slot {
            id,
            sizing,
            priority,
            collapsible,
            display_tiers,
            collapse_label,
        } => {
            let tiers = display_tiers
                .iter()
                .map(|tier| gpui_builder::DisplayTier {
                    name: tier.name.as_str(),
                    min_size: tier.min_size,
                })
                .collect::<Vec<_>>();
            callback(gpui_builder::LayoutNode::Slot(gpui_builder::SlotNode {
                id,
                sizing: builder_sizing(sizing, measure),
                priority: *priority,
                collapsible: *collapsible,
                display_tiers: &tiers,
                collapse_label: collapse_label.as_deref(),
            }))
        }
        BuilderLayoutSpec::Container {
            id,
            axis,
            sizing,
            children,
            auto_axis,
            divider_size,
        } => {
            let axis = builder_axis(*axis);
            with_builder_nodes(
                children,
                measure,
                Box::new(|children| {
                    callback(gpui_builder::LayoutNode::Container(
                        gpui_builder::ContainerNode {
                            id,
                            axis,
                            auto_axis: *auto_axis,
                            sizing: builder_sizing(sizing, measure),
                            children,
                            divider_size: *divider_size,
                        },
                    ))
                }),
            )
        }
    }
}

/// Continuation receiving the built layout nodes for one builder section.
type LayoutBuildCallback<'a, R> =
    Box<dyn for<'x> FnOnce(&'x [gpui_builder::LayoutNode<'x>]) -> R + 'a>;

fn with_builder_nodes<R>(
    specs: &[BuilderLayoutSpec],
    measure: &FixedTextMeasure,
    callback: LayoutBuildCallback<'_, R>,
) -> R {
    fn next<R>(
        remaining: &[BuilderLayoutSpec],
        measure: &FixedTextMeasure,
        built: Vec<gpui_builder::LayoutNode<'_>>,
        callback: LayoutBuildCallback<'_, R>,
    ) -> R {
        match remaining.split_first() {
            None => callback(&built),
            Some((head, tail)) => with_builder_node(
                head,
                measure,
                Box::new(|node| {
                    let mut built = built;
                    built.push(node);
                    next(tail, measure, built, callback)
                }),
            ),
        }
    }

    next(specs, measure, Vec::with_capacity(specs.len()), callback)
}

fn builder_solved_node(node: &gpui_builder::SolvedNode<'_>) -> Value {
    serde_json::json!({
        "id": node.id,
        "width": node.width,
        "height": node.height,
        "visible": node.visible,
        "active_tier": node.active_tier,
        "collapse_label": node.collapse_label,
        "resolved_axis": node.resolved_axis.map(|axis| match axis {
            gpui_builder::Axis::Horizontal => "horizontal",
            gpui_builder::Axis::Vertical => "vertical",
        }),
        "children": node.children.iter().map(builder_solved_node).collect::<Vec<_>>(),
    })
}

fn builder_issue_kind(kind: &gpui_builder::LayoutIssueKind) -> &'static str {
    use gpui_builder::LayoutIssueKind;
    match kind {
        LayoutIssueKind::EmptyId => "empty_id",
        LayoutIssueKind::DuplicateId { .. } => "duplicate_id",
        LayoutIssueKind::InvalidSizing => "invalid_sizing",
        LayoutIssueKind::InvalidAutoAxis => "invalid_auto_axis",
        LayoutIssueKind::InvalidDividerSize => "invalid_divider_size",
        LayoutIssueKind::InvalidPriority => "invalid_priority",
        LayoutIssueKind::PriorityOutOfRange => "priority_out_of_range",
        LayoutIssueKind::MissingCollapseLabel => "missing_collapse_label",
        LayoutIssueKind::EmptyCollapseLabel => "empty_collapse_label",
        LayoutIssueKind::InvalidDisplayTier => "invalid_display_tier",
        LayoutIssueKind::DuplicateDisplayTierName { .. } => "duplicate_display_tier_name",
        LayoutIssueKind::DuplicateDisplayTierThreshold { .. } => "duplicate_display_tier_threshold",
        LayoutIssueKind::DisplayTiersNotDescending => "display_tiers_not_descending",
        LayoutIssueKind::EmptyContainer => "empty_container",
    }
}

fn builder_accessibility_role(
    role: Option<&str>,
) -> Result<Option<gpui_builder::AccessibilityRole>, String> {
    match role {
        None => Ok(None),
        Some("none") => Ok(Some(gpui_builder::AccessibilityRole::None)),
        Some("group") => Ok(Some(gpui_builder::AccessibilityRole::Group)),
        Some("region") => Ok(Some(gpui_builder::AccessibilityRole::Region)),
        Some("tab") => Ok(Some(gpui_builder::AccessibilityRole::Tab)),
        Some(value) => Err(format!("unsupported builder accessibility role: {value}")),
    }
}

fn builder_accessibility_node(node: &gpui_builder::AccessibilityNode) -> Value {
    serde_json::json!({
        "id": node.id,
        "role": match node.role {
            gpui_builder::AccessibilityRole::None => "none",
            gpui_builder::AccessibilityRole::Group => "group",
            gpui_builder::AccessibilityRole::Region => "region",
            gpui_builder::AccessibilityRole::Tab => "tab",
        },
        "label": node.label,
        "description": node.description,
        "visible": node.visible,
        "collapsed": node.collapsed,
        "active_tier": node.active_tier,
        "children": node.children.iter().map(builder_accessibility_node).collect::<Vec<_>>(),
    })
}

fn builder_solved_ref(node: gpui_builder::SolvedNodeRef<'_, '_>) -> Value {
    serde_json::json!({
        "id": node.id(),
        "width": node.width(),
        "height": node.height(),
        "visible": node.visible(),
        "active_tier": node.active_tier(),
        "collapse_label": node.collapse_label(),
        "resolved_axis": node.resolved_axis().map(|axis| match axis {
            gpui_builder::Axis::Horizontal => "horizontal",
            gpui_builder::Axis::Vertical => "vertical",
        }),
        "children": node.children().map(builder_solved_ref).collect::<Vec<_>>(),
    })
}

fn builder_chassis_row(value: &Value) -> Result<gpui_builder::RowSpec, String> {
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "builder chassis row requires kind".to_string())?;
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "builder chassis row requires id".to_string())?
        .to_string();
    let label = || {
        value
            .get("label")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("builder chassis row {id} requires label"))
            .map(str::to_string)
    };
    match kind {
        "knob_row" => {
            let knobs = value
                .get("knobs")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("builder knob row {id} requires knobs"))?
                .iter()
                .map(|knob| {
                    let knob_id = knob
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| format!("builder knob row {id} has a knob without id"))?;
                    let param_idx = knob
                        .get("param_idx")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| format!("builder knob {knob_id} requires param_idx"))?
                        as usize;
                    let label = knob
                        .get("label")
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("builder knob {knob_id} requires label"))?;
                    let size = match knob.get("size").and_then(Value::as_str).unwrap_or("md") {
                        "xs" => gpui_builder::KnobSize::Xs,
                        "sm" => gpui_builder::KnobSize::Sm,
                        "md" => gpui_builder::KnobSize::Md,
                        other => {
                            return Err(format!("unsupported builder knob size: {other}"));
                        }
                    };
                    Ok(gpui_builder::KnobSlot {
                        id: knob_id.to_string(),
                        param_idx,
                        label: label.to_string(),
                        size,
                        bipolar: knob
                            .get("bipolar")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(gpui_builder::RowSpec::KnobRow { id, knobs })
        }
        "band_toggle" => {
            let label = label()?;
            Ok(gpui_builder::RowSpec::BandToggle {
                id,
                label,
                has_toggle: value
                    .get("has_toggle")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            })
        }
        "readout_tile" => {
            let label = label()?;
            Ok(gpui_builder::RowSpec::ReadoutTile { id, label })
        }
        "toggle_group" => {
            let label = label()?;
            Ok(gpui_builder::RowSpec::ToggleGroup { id, label })
        }
        other => Err(format!("unsupported builder chassis row: {other}")),
    }
}

fn resource_treemap_node(
    rows: &[gpui_python_runtime::dataset_frames::TreemapResourceRow],
) -> Result<gpui_px::TreemapNode, String> {
    use gpui_python_runtime::dataset_frames::TreemapResourceRow;

    fn build(
        id: &str,
        rows: &HashMap<&str, &TreemapResourceRow>,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
    ) -> Result<gpui_px::TreemapNode, String> {
        if !visiting.insert(id.to_owned()) {
            return Err(format!("treemap hierarchy contains a cycle at {id:?}"));
        }
        let row = rows
            .get(id)
            .ok_or_else(|| format!("treemap node {id:?} does not exist"))?;
        let mut node = gpui_px::TreemapNode::new(row.id.clone(), row.value);
        for child in rows
            .values()
            .filter(|child| child.parent.as_deref() == Some(id))
        {
            node = node.add_child(build(&child.id, rows, visiting, visited)?);
        }
        visiting.remove(id);
        visited.insert(id.to_owned());
        Ok(node)
    }

    if rows.is_empty() {
        return Err("treemap resource has no rows".into());
    }
    let mut by_id = HashMap::with_capacity(rows.len());
    for row in rows {
        if by_id.insert(row.id.as_str(), row).is_some() {
            return Err(format!("treemap resource has duplicate id {:?}", row.id));
        }
    }
    for row in rows {
        if let Some(parent) = row.parent.as_deref()
            && !by_id.contains_key(parent)
        {
            return Err(format!(
                "treemap node {:?} references missing parent {parent:?}",
                row.id
            ));
        }
    }
    let roots = rows
        .iter()
        .filter(|row| row.parent.is_none())
        .collect::<Vec<_>>();
    if roots.is_empty() {
        return Err("treemap hierarchy has no root".into());
    }
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    let mut built_roots = Vec::with_capacity(roots.len());
    for root in roots {
        built_roots.push(build(&root.id, &by_id, &mut visiting, &mut visited)?);
    }
    if visited.len() != rows.len() {
        return Err("treemap hierarchy contains unreachable nodes".into());
    }
    if built_roots.len() == 1 {
        Ok(built_roots.pop().expect("one root"))
    } else {
        Ok(gpui_px::TreemapNode::with_children("root", built_roots))
    }
}

fn path_event_payload(
    path: &Path,
    mode: &str,
    filters: &[gpui_python_runtime::ui_ir::PathFilter],
    must_exist: bool,
    source: &str,
) -> Value {
    let mut error = None;
    if must_exist && mode != "save_file" && !path.exists() {
        error = Some("path does not exist".to_string());
    } else if mode == "open_file" && !path.is_file() {
        error = Some("path is not a file".to_string());
    } else if mode == "directory" && !path.is_dir() {
        error = Some("path is not a directory".to_string());
    } else if mode == "open_file" && !filters.is_empty() {
        let extension = path.extension().and_then(|extension| extension.to_str());
        let matches_filter = extension.is_some_and(|extension| {
            filters.iter().any(|filter| {
                filter.extensions.iter().any(|allowed| {
                    allowed
                        .trim_start_matches('.')
                        .eq_ignore_ascii_case(extension)
                })
            })
        });
        if !matches_filter {
            error = Some("selected file does not match the declared file filters".to_string());
        }
    }

    serde_json::json!({
        "value": path.to_string_lossy(),
        "source": source,
        "valid": error.is_none(),
        "error": error,
    })
}

trait InteractiveOrbitState {
    fn begin_orbit(&mut self, position: Point<Pixels>);
    fn begin_pan(&mut self, position: Point<Pixels>);
    fn move_camera(&mut self, position: Point<Pixels>, orbit: bool, pan: bool) -> bool;
    fn end_orbit(&mut self);
    fn zoom_camera(&mut self, delta: f32);
    fn reset_camera(&mut self);
}

macro_rules! impl_interactive_orbit_state {
    ($type:ty) => {
        impl InteractiveOrbitState for $type {
            fn begin_orbit(&mut self, position: Point<Pixels>) {
                self.dragging = true;
                self.last_mouse = Some(position);
            }
            fn begin_pan(&mut self, position: Point<Pixels>) {
                self.panning = true;
                self.last_mouse = Some(position);
            }
            fn move_camera(&mut self, position: Point<Pixels>, orbit: bool, pan: bool) -> bool {
                let Some(previous) = self.last_mouse else {
                    return false;
                };
                let dx = (position.x - previous.x).as_f32();
                let dy = (position.y - previous.y).as_f32();
                if self.dragging && orbit {
                    self.controls.rotate(dx, dy);
                } else if self.panning && pan {
                    let camera = self.camera.clone();
                    self.controls.pan(dx, dy, &camera);
                } else {
                    return false;
                }
                self.update_camera();
                self.last_mouse = Some(position);
                true
            }
            fn end_orbit(&mut self) {
                self.dragging = false;
                self.panning = false;
                self.last_mouse = None;
            }
            fn zoom_camera(&mut self, delta: f32) {
                self.controls.zoom(delta);
                self.update_camera();
            }
            fn reset_camera(&mut self) {
                self.controls.reset();
                self.update_camera();
            }
        }
    };
}

impl_interactive_orbit_state!(Lines3DState);
impl_interactive_orbit_state!(Surface3DState);

fn interactive_3d_view<S: InteractiveOrbitState + 'static>(
    id: &str,
    element: impl IntoElement,
    state: Rc<RefCell<S>>,
    interactions: &[gpui_python_runtime::InteractionMode],
    theme: &Theme,
    ds: &DesignSystem,
) -> AnyElement {
    use gpui_python_runtime::InteractionMode;
    let orbit = interactions.is_empty() || interactions.contains(&InteractionMode::Orbit);
    let pan = interactions.is_empty() || interactions.contains(&InteractionMode::Pan);
    let zoom = interactions.is_empty() || interactions.contains(&InteractionMode::Zoom);
    let reset = interactions.is_empty() || interactions.contains(&InteractionMode::Reset);
    let left_state = state.clone();
    let middle_state = state.clone();
    let move_state = state.clone();
    let up_state = state.clone();
    let wheel_state = state.clone();
    let reset_state = state.clone();
    let mut viewport = div()
        .id(stable_element_id(format_args!(
            "python-scene-controls-{id}"
        )))
        .size_full()
        .relative()
        .cursor_pointer()
        .child(element)
        .on_mouse_down(MouseButton::Left, move |event, _window, _cx| {
            if orbit {
                left_state.borrow_mut().begin_orbit(event.position);
            }
        })
        .on_mouse_down(MouseButton::Middle, move |event, _window, _cx| {
            if pan {
                middle_state.borrow_mut().begin_pan(event.position);
            }
        })
        .on_mouse_move(move |event, window, _cx| {
            if move_state
                .borrow_mut()
                .move_camera(event.position, orbit, pan)
            {
                window.refresh();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_event, _window, _cx| {
            up_state.borrow_mut().end_orbit();
        })
        .on_scroll_wheel(move |event, window, _cx| {
            if zoom {
                wheel_state
                    .borrow_mut()
                    .zoom_camera(event.delta.pixel_delta(window.line_height()).y.as_f32() * 0.01);
                window.refresh();
            }
        });
    if reset {
        viewport = viewport.child(
            div()
                .id(stable_element_id(format_args!("python-scene-reset-{id}")))
                .absolute()
                .right(px(ds.spacing.grid_unit))
                .top(px(ds.spacing.grid_unit))
                .px(px(ds.spacing.grid_unit))
                .py(px(ds.spacing.grid_unit / 2.0))
                .rounded(px(ds.corners.sm))
                .bg(theme.surface_hover)
                .text_color(theme.text_primary)
                .text_size(px(ds.typography.small_size))
                .cursor_pointer()
                .child("Reset / fit")
                .on_click(move |_, window, _| {
                    reset_state.borrow_mut().reset_camera();
                    window.refresh();
                }),
        );
    }
    viewport.into_any_element()
}

fn scalar_colorbar(
    label: Option<&str>,
    range: (f64, f64),
    theme: &Theme,
    ds: &DesignSystem,
) -> AnyElement {
    let colors = [0x440154, 0x3b528b, 0x21918c, 0x5ec962, 0xfde725];
    div()
        .w(px(64.0))
        .flex()
        .flex_col()
        .gap(px(ds.spacing.grid_unit / 2.0))
        .text_size(px(ds.typography.small_size))
        .text_color(theme.text_muted)
        .child(label.unwrap_or("Scalar").to_string())
        .child(
            div().h(px(120.0)).flex().flex_col().children(
                colors
                    .into_iter()
                    .rev()
                    .map(|color| div().flex_1().bg(rgb(color))),
            ),
        )
        .child(format!("{:.4}", range.1))
        .child(format!("{:.4}", range.0))
        .into_any_element()
}

#[cfg(test)]
mod dataset_view_tests {
    use super::supported_dataset_view;

    #[::core::prelude::v1::test]
    fn dataset_view_parser_consumes_projection_and_table_sort() {
        let source = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [
                {"op": "select", "fields": ["frequency", "spl"]},
                {"op": "sort", "field": "frequency", "descending": true},
                {"op": "range", "start": 0, "stop": 50}
            ]
        });
        let view = supported_dataset_view(&source, true).expect("supported table view");
        assert_eq!(view.projected_fields, Some(vec!["frequency", "spl"]));
        assert_eq!(view.sort_field, Some("frequency"));
        assert!(view.sort_descending);
        assert_eq!(view.row_range, Some((0, 50)));
        view.require_projected_fields(["spl"])
            .expect("spl is projected");
        view.require_projected_fields(["channel"]).unwrap_err();

        supported_dataset_view(&source, false).unwrap_err();
        let invalid_order = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [
                {"op": "range", "start": 0, "stop": 50},
                {"op": "sort", "field": "frequency"}
            ]
        });
        supported_dataset_view(&invalid_order, true).unwrap_err();

        let aggregate = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [
                {"op": "filter", "expression": {"op": "field", "args": ["enabled"]}},
                {"op": "group_by", "fields": ["channel"]},
                {"op": "aggregate", "aggregations": {
                    "mean_spl": "mean:spl", "rows": "count:*"
                }},
                {"op": "sort", "field": "mean_spl", "descending": true}
            ]
        });
        let view = supported_dataset_view(&aggregate, true).expect("supported aggregate view");
        assert_eq!(view.group_fields, vec!["channel"]);
        assert_eq!(view.aggregations.len(), 2);
        assert_eq!(
            view.derived_fields,
            Some(vec!["channel".into(), "mean_spl".into(), "rows".into()])
        );
        view.require_projected_fields(["channel", "mean_spl"])
            .expect("aggregated fields are projected");
        view.require_projected_fields(["spl"]).unwrap_err();

        let filtered = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [{"op": "filter", "expression": {
                "op": "and",
                "args": [
                    {"op": "in", "args": [
                        {"op": "field", "args": ["channel"]}, ["L", "R"]
                    ]},
                    {"op": "gt", "args": [
                        {"op": "field", "args": ["spl"]}, 1.0
                    ]}
                ]
            }}]
        });
        let view = supported_dataset_view(&filtered, true).expect("typed filter AST");
        assert!(view.filter.is_some());
        assert!(view.truthy_filter_field.is_none());

        let group_only = serde_json::json!({
            "kind": "dataset_view",
            "dataset": {"kind": "dataset", "id": "events", "generation": 1},
            "operations": [{"op": "group_by", "fields": ["channel"]}]
        });
        supported_dataset_view(&group_only, true).unwrap_err();
    }
}

#[cfg(test)]
mod scene_selection_tests {
    use super::scene_selection_object_id;

    #[::core::prelude::v1::test]
    fn single_mesh_scene_uses_its_stable_geometry_id() {
        let spec = serde_json::json!({
            "id": "speaker-scene",
            "children": [{"id": "baffle"}]
        });
        assert_eq!(scene_selection_object_id("speaker-scene", &spec), "baffle");
    }

    #[::core::prelude::v1::test]
    fn compound_scene_does_not_guess_a_child() {
        let spec = serde_json::json!({
            "id": "speaker-scene",
            "children": [{"id": "baffle"}, {"id": "woofer"}]
        });
        assert_eq!(
            scene_selection_object_id("speaker-scene", &spec),
            "speaker-scene"
        );
    }
}

#[cfg(test)]
mod mesh_selection_tests {
    use super::{mesh_selection_event_payload, mesh_selection_payload};
    use gpui_px::MeshPlotPick;

    #[::core::prelude::v1::test]
    fn selection_payload_preserves_pick_identity_and_value() {
        let pick = MeshPlotPick {
            plot_id: "plot".into(),
            mesh_id: "mesh".into(),
            cell_index: 7,
            cell_id: Some(42),
            nearest_vertex_index: Some(3),
            vertex_id: Some(99),
            world_position: [0.25, 0.5, 1.0],
            displayed_value: Some(91.2),
            field_id: Some("pressure".into()),
        };
        let payload = mesh_selection_payload(&pick);
        assert_eq!(payload["plot_id"], "plot");
        assert_eq!(payload["mesh_id"], "mesh");
        assert_eq!(payload["cell_index"], 7);
        assert_eq!(payload["cell_id"], 42);
        assert_eq!(payload["nearest_vertex_index"], 3);
        assert_eq!(payload["vertex_id"], 99);
        assert_eq!(
            payload["world_position"],
            serde_json::json!([0.25, 0.5, 1.0])
        );
        assert_eq!(payload["displayed_value"], 91.2);
        assert_eq!(payload["field_id"], "pressure");
    }

    #[::core::prelude::v1::test]
    fn cleared_selection_uses_a_null_payload() {
        assert_eq!(mesh_selection_event_payload(None), serde_json::Value::Null);
    }
}

#[cfg(test)]
mod builder_adapter_tests {
    use super::{BuilderLayoutSpec, FixedTextMeasure, builder_chassis_row, with_builder_node};

    #[::core::prelude::v1::test]
    fn recursive_owned_tree_is_solved_and_inspected_without_leaks() {
        let spec: BuilderLayoutSpec = serde_json::from_value(serde_json::json!({
            "kind": "container",
            "id": "root",
            "axis": "horizontal",
            "sizing": {"kind": "flex", "min": 0.0, "weight": 1.0},
            "children": [
                {
                    "kind": "slot",
                    "id": "sidebar",
                    "sizing": {"kind": "fixed", "initial": 120.0},
                    "collapsible": false
                },
                {
                    "kind": "container",
                    "id": "content",
                    "axis": "vertical",
                    "sizing": {"kind": "flex", "min": 0.0, "weight": 1.0},
                    "children": [{
                        "kind": "slot",
                        "id": "copy",
                        "sizing": {
                            "kind": "text",
                            "text": "two words",
                            "line_height": 20.0,
                            "min": 0.0
                        },
                        "display_tiers": [{"name": "full", "min_size": 20.0}]
                    }]
                }
            ]
        }))
        .unwrap();
        let measure = FixedTextMeasure(8.0);
        let result = with_builder_node(
            &spec,
            &measure,
            Box::new(|root| {
                let validation = gpui_builder::validate_layout(&root);
                let declaration = gpui_builder::inspect_layout(&root);
                let solved = gpui_builder::solve(
                    &root,
                    500.0,
                    300.0,
                    &gpui_builder::LayoutPreferences::default(),
                );
                let debug = solved.debug_report_with_source(&root);
                (
                    validation.is_clean(),
                    declaration.nodes().len(),
                    solved.find("sidebar").map(|node| node.width),
                    solved
                        .find("copy")
                        .and_then(|node| node.active_tier)
                        .map(str::to_string),
                    debug.tree().to_string(),
                )
            }),
        );
        assert!(result.0);
        assert_eq!(result.1, 4);
        assert_eq!(result.2, Some(120.0));
        assert_eq!(result.3.as_deref(), Some("full"));
        assert!(result.4.contains("copy"));
    }

    #[::core::prelude::v1::test]
    fn snapshot_and_retained_solvers_agree_across_viewports() {
        let spec: BuilderLayoutSpec = serde_json::from_value(serde_json::json!({
            "kind": "container",
            "id": "root",
            "axis": "horizontal",
            "sizing": {"kind": "flex", "min": 0.0, "weight": 1.0},
            "children": [{
                "kind": "slot",
                "id": "body",
                "sizing": {"kind": "flex", "min": 40.0, "weight": 1.0}
            }]
        }))
        .unwrap();
        let measure = FixedTextMeasure(8.0);
        let widths = with_builder_node(
            &spec,
            &measure,
            Box::new(|root| {
                let viewports = [
                    gpui_builder::LayoutViewport::new("wide", 800.0, 600.0),
                    gpui_builder::LayoutViewport::new("narrow", 320.0, 480.0),
                ];
                let preferences = gpui_builder::LayoutPreferences::default();
                let matrix = gpui_builder::solve_snapshot_matrix(&root, &viewports, &preferences);
                let expected = matrix
                    .snapshots
                    .iter()
                    .map(|snapshot| snapshot.root.width)
                    .collect::<Vec<_>>();
                let mut solver = gpui_builder::RetainedLayoutSolver::with_capacity(2);
                let retained = viewports
                    .iter()
                    .map(|viewport| {
                        solver
                            .solve(&root, viewport.width, viewport.height, &preferences)
                            .root()
                            .width()
                    })
                    .collect::<Vec<_>>();
                (expected, retained, matrix.to_markdown_table())
            }),
        );
        assert_eq!(widths.0, widths.1);
        assert_eq!(widths.0, vec![800.0, 320.0]);
        assert!(widths.2.contains("wide"));
    }

    #[::core::prelude::v1::test]
    fn full_chassis_rows_decode_to_native_specs() {
        let row = builder_chassis_row(&serde_json::json!({
            "kind": "knob_row",
            "id": "controls",
            "knobs": [{
                "id": "gain",
                "param_idx": 2,
                "label": "Gain",
                "size": "sm",
                "bipolar": true
            }]
        }))
        .unwrap();
        let gpui_builder::RowSpec::KnobRow { id, knobs } = row else {
            panic!("expected knob row")
        };
        assert_eq!(id, "controls");
        assert_eq!(knobs[0].id, "gain");
        assert_eq!(knobs[0].param_idx, 2);
        assert_eq!(knobs[0].size, gpui_builder::KnobSize::Sm);
        assert!(knobs[0].bipolar);
    }
}

fn px_accessibility_json(summary: &gpui_px::ChartAccessibilitySummary) -> Value {
    serde_json::json!({
        "chart_type": summary.chart_type,
        "title": summary.title,
        "series_count": summary.series_count,
        "datum_count": summary.datum_count,
        "x_range": summary.x_range,
        "y_range": summary.y_range,
        "value_range": summary.value_range,
        "x_scale": summary.x_scale.map(|scale| format!("{scale:?}").to_lowercase()),
        "y_scale": summary.y_scale.map(|scale| format!("{scale:?}").to_lowercase()),
        "series_labels": summary.series_labels,
        "description": summary.description,
        "accessible_label": summary.accessible_label(),
        "accessible_value_text": summary.accessible_value_text(),
    })
}

fn px_legend_json(summary: &gpui_px::ChartLegendSummary) -> Value {
    serde_json::json!({
        "chart_type": summary.chart_type,
        "visible": summary.visible,
        "position": format!("{:?}", summary.position).to_lowercase(),
        "position_explicit": summary.position_explicit,
        "item_count": summary.item_count(),
        "items": summary.items.iter().map(|item| serde_json::json!({
            "series_index": item.series_index,
            "label": item.label,
            "color": item.color,
            "marker": item.marker.as_str(),
            "hidden": item.hidden,
            "uses_secondary_axis": item.uses_secondary_axis,
        })).collect::<Vec<_>>(),
        "description": summary.description,
    })
}

fn px_annotation_target_json(target: &gpui_px::ChartAnnotationTarget) -> Value {
    match target {
        gpui_px::ChartAnnotationTarget::Point { x, y } => {
            serde_json::json!({"kind": "point", "x": x, "y": y})
        }
        gpui_px::ChartAnnotationTarget::XValue { x } => {
            serde_json::json!({"kind": "x_value", "x": x})
        }
        gpui_px::ChartAnnotationTarget::YValue { y } => {
            serde_json::json!({"kind": "y_value", "y": y})
        }
        gpui_px::ChartAnnotationTarget::Category { category } => {
            serde_json::json!({"kind": "category", "category": category})
        }
    }
}

fn px_annotation_json(summary: &gpui_px::ChartAnnotationSummary) -> Value {
    serde_json::json!({
        "chart_type": summary.chart_type,
        "annotation_count": summary.annotation_count(),
        "annotations": summary.annotations.iter().map(|annotation| serde_json::json!({
            "id": annotation.id,
            "label": annotation.label,
            "target": px_annotation_target_json(&annotation.target),
            "color": annotation.color,
            "series_index": annotation.series_index,
        })).collect::<Vec<_>>(),
        "description": summary.description,
    })
}

fn px_surface_camera_json(chart_id: &str, state: &Surface3DState) -> Value {
    serde_json::json!({
        "ok": true,
        "chart_id": chart_id,
        "camera": {
            "distance": state.controls.distance,
            "azimuth": state.controls.azimuth,
            "elevation": state.controls.elevation,
            "target": state.controls.target.to_array(),
        },
    })
}

fn audio_accessibility_json(summary: &gpui_audio_kit::AudioAccessibilitySummary) -> Value {
    serde_json::json!({
        "control_type": summary.control_type,
        "label": summary.label,
        "role": format!("{:?}", summary.role).to_lowercase(),
        "value_now": summary.value_now,
        "value_min": summary.value_min,
        "value_max": summary.value_max,
        "value_text": summary.value_text,
        "unit": summary.unit,
        "normalized": summary.normalized,
        "scale": summary.scale.map(|scale| format!("{scale:?}").to_lowercase()),
        "selected": summary.selected,
        "disabled": summary.disabled,
        "muted": summary.muted,
        "peak_value": summary.peak_value,
        "description": summary.description,
    })
}

fn px_curve(value: &str) -> gpui_px::CurveType {
    match value {
        "step" => gpui_px::CurveType::Step,
        "step_before" => gpui_px::CurveType::StepBefore,
        "step_after" => gpui_px::CurveType::StepAfter,
        "basis" => gpui_px::CurveType::Basis,
        "cardinal" => gpui_px::CurveType::Cardinal,
        "catmull_rom" => gpui_px::CurveType::CatmullRom,
        "monotone_x" => gpui_px::CurveType::MonotoneX,
        "natural" => gpui_px::CurveType::Natural,
        _ => gpui_px::CurveType::Linear,
    }
}

fn px_area_curve(value: &str) -> d3rs::shape::Curve {
    match value {
        "step" => d3rs::shape::Curve::Step,
        "step_before" => d3rs::shape::Curve::StepBefore,
        "step_after" => d3rs::shape::Curve::StepAfter,
        "basis" => d3rs::shape::Curve::Basis,
        "cardinal" => d3rs::shape::Curve::Cardinal { tension: 0.0 },
        "catmull_rom" => d3rs::shape::Curve::CatmullRom { alpha: 0.5 },
        "monotone_x" => d3rs::shape::Curve::MonotoneX,
        "natural" => d3rs::shape::Curve::Natural,
        _ => d3rs::shape::Curve::Linear,
    }
}

fn px_hex_color(value: &str, fallback: u32) -> u32 {
    value
        .trim()
        .strip_prefix('#')
        .and_then(|value| u32::from_str_radix(value, 16).ok())
        .unwrap_or(fallback)
}

/// Relative-luminance weights (Rec. 709) for the shell background check.
const PX_LUMINANCE_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Golden-angle hue step, spreading series hues evenly without a table.
const PX_SERIES_HUE_STEP: f32 = 0.618_034;
/// Minimum series saturation so rotated hues stay vivid on any shell.
const PX_SERIES_MIN_SATURATION: f32 = 0.55;
/// Series lightness per shell brightness, picked for contrast: light enough
/// to read on dark shells, dark enough to read on light shells.
const PX_SERIES_LIGHT_ON_DARK: f32 = 0.62;
const PX_SERIES_LIGHT_ON_LIGHT: f32 = 0.45;

/// Whether the shell theme needs light-on-dark chart defaults.
fn px_theme_is_dark(theme: &Theme) -> bool {
    let bg = theme.background;
    PX_LUMINANCE_WEIGHTS[0] * bg.r + PX_LUMINANCE_WEIGHTS[1] * bg.g + PX_LUMINANCE_WEIGHTS[2] * bg.b
        < 0.5
}

fn px_rgb_to_hsl(color: Rgba) -> (f32, f32, f32) {
    let (red, green, blue) = (color.r, color.g, color.b);
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let light = f32::midpoint(max, min);
    if (max - min).abs() < f32::EPSILON {
        return (0.0, 0.0, light);
    }
    let delta = max - min;
    let sat = if light > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let hue = if (max - red).abs() < f32::EPSILON {
        (green - blue) / delta + if green < blue { 6.0 } else { 0.0 }
    } else if (max - green).abs() < f32::EPSILON {
        (blue - red) / delta + 2.0
    } else {
        (red - green) / delta + 4.0
    } / 6.0;
    (hue, sat, light)
}

fn px_hsl_to_u32(hue: f32, sat: f32, light: f32) -> u32 {
    let chroma = (1.0 - (2.0 * light - 1.0).abs()) * sat;
    let sector = hue.rem_euclid(1.0) * 6.0;
    let x = chroma * (1.0 - ((sector % 2.0) - 1.0).abs());
    let (red, green, blue) = match sector as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let mix = light - chroma / 2.0;
    let channel = |value: f32| ((value + mix).clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(red) << 16) | (channel(green) << 8) | channel(blue)
}

/// Theme-derived categorical palette, used whenever the user did not
/// specify series colors. Hues rotate from the accent by the golden angle
/// so every shell variant gets distinct series; lightness is picked for
/// contrast against the shell background.
fn px_theme_series_palette(theme: &Theme) -> [u32; 10] {
    let (hue, sat, _) = px_rgb_to_hsl(theme.accent);
    let sat = sat.max(PX_SERIES_MIN_SATURATION);
    let light = if px_theme_is_dark(theme) {
        PX_SERIES_LIGHT_ON_DARK
    } else {
        PX_SERIES_LIGHT_ON_LIGHT
    };
    std::array::from_fn(|index| px_hsl_to_u32(hue + index as f32 * PX_SERIES_HUE_STEP, sat, light))
}

fn px_resource_series_color(value: Option<&str>, index: usize, theme: &Theme) -> u32 {
    let fallback = px_theme_series_palette(theme)[index % 10];
    px_hex_color(value.unwrap_or(""), fallback)
}

fn px_rgba_to_u32(color: Rgba) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
}

#[cfg(test)]
fn px_u32_to_rgba(color: u32) -> Rgba {
    Rgba {
        r: ((color >> 16) & 0xff) as f32 / 255.0,
        g: ((color >> 8) & 0xff) as f32 / 255.0,
        b: (color & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

#[cfg(test)]
mod px_theme_tests {
    use super::{
        px_bar_theme, px_hsl_to_u32, px_line_theme, px_resource_series_color, px_rgb_to_hsl,
        px_rgba_to_u32, px_scatter_theme, px_theme_is_dark, px_theme_series_palette,
        px_u32_to_rgba,
    };
    use gpui::rgb;
    use gpui_ui_kit::theme::Theme;

    fn channel_sum(color: u32) -> u32 {
        ((color >> 16) & 0xff) + ((color >> 8) & 0xff) + (color & 0xff)
    }

    #[test]
    fn hsl_primaries_encode() {
        assert_eq!(px_hsl_to_u32(0.0, 0.0, 0.0), 0x000000);
        assert_eq!(px_hsl_to_u32(0.0, 0.0, 1.0), 0xffffff);
        assert_eq!(px_hsl_to_u32(0.0, 1.0, 0.5), 0xff0000);
        assert_eq!(px_hsl_to_u32(1.0 / 3.0, 1.0, 0.5), 0x00ff00);
        assert_eq!(px_hsl_to_u32(2.0 / 3.0, 1.0, 0.5), 0x0000ff);
    }

    #[test]
    fn rgba_channels_round_trip_through_u32() {
        let color = rgb(0x60a5fa);
        assert_eq!(px_rgba_to_u32(color), 0x60a5fa);
        let back = px_u32_to_rgba(0x60a5fa);
        assert!((back.r - color.r).abs() < 0.005);
        assert!((back.g - color.g).abs() < 0.005);
        assert!((back.b - color.b).abs() < 0.005);
    }

    #[test]
    fn shell_brightness_selects_readable_branch() {
        assert!(px_theme_is_dark(&Theme::dark()));
        assert!(px_theme_is_dark(&Theme::midnight()));
        assert!(!px_theme_is_dark(&Theme::light()));
        assert!(!px_theme_is_dark(&Theme::carbon_white()));
    }

    #[test]
    fn series_palette_starts_at_accent_and_spreads() {
        for theme in [
            Theme::dark(),
            Theme::light(),
            Theme::midnight(),
            Theme::forest(),
        ] {
            let palette = px_theme_series_palette(&theme);
            let distinct: std::collections::HashSet<u32> = palette.into_iter().collect();
            assert_eq!(distinct.len(), 10, "palette entries must differ");
            let (accent_hue, _, _) = px_rgb_to_hsl(theme.accent);
            let (first_hue, _, _) = px_rgb_to_hsl(px_u32_to_rgba(palette[0]));
            let drift = (first_hue - accent_hue)
                .abs()
                .min(1.0 - (first_hue - accent_hue).abs());
            assert!(drift < 0.05, "first series hue follows the accent");
        }
    }

    #[test]
    fn series_palette_lightness_follows_shell_brightness() {
        let base = Theme::dark();
        let dark_shell = Theme {
            background: rgb(0x101010),
            ..base.clone()
        };
        let light_shell = Theme {
            background: rgb(0xf0f0f0),
            ..base
        };
        assert!(px_theme_is_dark(&dark_shell));
        assert!(!px_theme_is_dark(&light_shell));
        let dark_entry = px_theme_series_palette(&dark_shell)[3];
        let light_entry = px_theme_series_palette(&light_shell)[3];
        assert!(
            channel_sum(dark_entry) > channel_sum(light_entry),
            "dark shells get lighter series colors"
        );
    }

    #[test]
    fn chart_chrome_follows_shell_theme() {
        let theme = Theme::midnight();
        let bar = px_bar_theme(&theme);
        assert_eq!(bar.plot_background, theme.surface);
        assert_eq!(bar.title_color, theme.text_primary);
        let line = px_line_theme(&theme);
        assert_eq!(line.plot_background, theme.surface);
        assert_eq!(line.grid_color.a, theme.border.a * 0.6);
        let scatter = px_scatter_theme(&theme);
        assert_eq!(scatter.plot_background, theme.surface);
        assert_eq!(scatter.axis_label_color, theme.text_secondary);
    }

    #[test]
    fn explicit_series_color_wins_over_palette() {
        let theme = Theme::dark();
        assert_eq!(
            px_resource_series_color(Some("#ff0000"), 0, &theme),
            0xff0000
        );
        assert_eq!(
            px_resource_series_color(None, 0, &theme),
            px_theme_series_palette(&theme)[0]
        );
    }
}

/// Resolve a theme option id to its variant. Returns `None` for unknown ids
/// so callers can decide between a fallback and leaving the theme alone.
fn python_theme_variant(value: &str) -> Option<ThemeVariant> {
    match value.to_ascii_lowercase().as_str() {
        "light" => Some(ThemeVariant::Light),
        "midnight" => Some(ThemeVariant::Midnight),
        "forest" => Some(ThemeVariant::Forest),
        "black_and_white" => Some(ThemeVariant::BlackAndWhite),
        "onyx" => Some(ThemeVariant::Onyx),
        "carbon_white" => Some(ThemeVariant::CarbonWhite),
        "carbon_gray_10" => Some(ThemeVariant::CarbonGray10),
        "carbon_gray_90" => Some(ThemeVariant::CarbonGray90),
        "carbon_gray_100" => Some(ThemeVariant::CarbonGray100),
        "dark" => Some(ThemeVariant::Dark),
        _ => None,
    }
}

/// Chart chrome follows the shell theme; explicit user colors still win
/// because they are applied afterwards at each construction site.
fn px_bar_theme(theme: &Theme) -> gpui_px::BarTheme {
    gpui_px::BarTheme {
        plot_background: theme.surface,
        title_color: theme.text_primary,
        legend_text_color: theme.text_secondary,
        axis_line_color: theme.border,
        axis_label_color: theme.text_secondary,
    }
}

fn px_line_theme(theme: &Theme) -> gpui_px::ChartTheme {
    gpui_px::ChartTheme {
        plot_background: theme.surface,
        grid_color: Rgba {
            a: theme.border.a * 0.6,
            ..theme.border
        },
        axis_line_color: theme.border,
        axis_label_color: theme.text_secondary,
        title_color: theme.text_primary,
        legend_text_color: theme.text_secondary,
    }
}

fn px_scatter_theme(theme: &Theme) -> gpui_px::ScatterTheme {
    gpui_px::ScatterTheme {
        plot_background: theme.surface,
        title_color: theme.text_primary,
        legend_text_color: theme.text_secondary,
        axis_line_color: theme.border,
        axis_label_color: theme.text_secondary,
    }
}

fn px_apply_pie_presentation(
    mut chart: gpui_px::PieChart,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::PieChart {
    if let Some(values) = &node.colors {
        let colors = values
            .iter()
            .map(|color| px_hex_color(color, 0))
            .collect::<Vec<_>>();
        chart = chart.colors(&colors);
    } else {
        chart = chart.colors(&px_theme_series_palette(theme));
    }
    if let Some(angle) = node.pad_angle {
        chart = chart.pad_angle(angle);
    }
    if let Some(radius) = node.corner_radius {
        chart = chart.corner_radius(radius);
    }
    if let Some(sort) = node.sort {
        chart = chart.sort(sort);
    }
    chart
}

trait PxResourceChartSizing: Sized {
    fn apply_resource_sizing(self, node: &PxChartV2Node) -> Self;
}

macro_rules! impl_px_resource_chart_sizing {
    ($($chart:ty),+ $(,)?) => {
        $(
            impl PxResourceChartSizing for $chart {
                fn apply_resource_sizing(mut self, node: &PxChartV2Node) -> Self {
                    if node.fill.unwrap_or(false) {
                        self = self.fill();
                    } else if let (Some(width), Some(height)) = (node.width, node.height) {
                        self = self.size(width, height);
                    }
                    if let (Some(width), Some(height)) = (node.min_width, node.min_height) {
                        self = self.min_size(width, height);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        self = self.aspect_ratio(ratio);
                    }
                    self
                }
            }
        )+
    };
}

impl_px_resource_chart_sizing!(
    gpui_px::ScatterChart,
    gpui_px::LineChart,
    gpui_px::AreaChart,
    gpui_px::BarChart,
    gpui_px::BoxPlotChart,
    gpui_px::PieChart,
    gpui_px::HeatmapChart,
    gpui_px::ContourChart,
    gpui_px::IsolineChart,
    gpui_px::Surface3DChart,
    gpui_px::Treemap,
);

trait PxResourceChartRenderer: Sized {
    fn apply_resource_renderer(self, node: &PxChartV2Node) -> Self;
}

fn px_renderer_2d(value: &str) -> d3rs::render2d::Renderer2D {
    match value {
        "vello" => d3rs::render2d::Renderer2D::Vello,
        _ => d3rs::render2d::Renderer2D::Legacy,
    }
}

fn px_vello_backend(value: &str) -> d3rs::render2d::VelloBackend {
    match value {
        "wgpu" => d3rs::render2d::VelloBackend::Wgpu,
        "cpu" => d3rs::render2d::VelloBackend::Cpu,
        _ => d3rs::render2d::VelloBackend::Auto,
    }
}

macro_rules! impl_px_resource_chart_renderer {
    ($($chart:ty),+ $(,)?) => {
        $(
            impl PxResourceChartRenderer for $chart {
                fn apply_resource_renderer(mut self, node: &PxChartV2Node) -> Self {
                    if let Some(renderer) = node.renderer_2d.as_deref() {
                        self = self.renderer_2d(px_renderer_2d(renderer));
                    }
                    if let Some(backend) = node.vello_backend.as_deref() {
                        self = self.vello_backend(px_vello_backend(backend));
                    }
                    self
                }
            }
        )+
    };
}

impl_px_resource_chart_renderer!(
    gpui_px::LineChart,
    gpui_px::AreaChart,
    gpui_px::BarChart,
    gpui_px::BoxPlotChart,
    gpui_px::PieChart,
    gpui_px::HeatmapChart,
    gpui_px::ContourChart,
    gpui_px::IsolineChart,
    gpui_px::Treemap,
);

impl PxResourceChartRenderer for gpui_px::ScatterChart {
    fn apply_resource_renderer(mut self, node: &PxChartV2Node) -> Self {
        if let Some(renderer) = node.renderer_2d.as_deref() {
            self = self.renderer_2d(px_renderer_2d(renderer));
        }
        if let Some(backend) = node.vello_backend.as_deref() {
            self = self.raster_backend(px_vello_backend(backend));
        }
        self
    }
}

impl PxResourceChartRenderer for gpui_px::Surface3DChart {
    fn apply_resource_renderer(self, _node: &PxChartV2Node) -> Self {
        self
    }
}

struct PxResourceChartResults {
    accessibility: Value,
    legend: Option<Value>,
    annotations: Option<Value>,
}

trait PxResourceChartStaticResult {
    fn resource_static_result(
        &self,
        options: Option<gpui_px::StaticSvgOptions>,
    ) -> Result<(Option<String>, PxResourceChartResults), String>;
}

macro_rules! impl_px_resource_chart_static_result {
    ($($chart:ty),+ $(,)?) => {
        $(
            impl PxResourceChartStaticResult for $chart {
                fn resource_static_result(
                    &self,
                    options: Option<gpui_px::StaticSvgOptions>,
                ) -> Result<(Option<String>, PxResourceChartResults), String> {
                    let results = PxResourceChartResults {
                        accessibility: px_accessibility_json(&self.accessibility_summary()),
                        legend: None,
                        annotations: None,
                    };
                    let svg = options
                        .map(|options| self.to_svg_with_options(options))
                        .transpose()
                        .map_err(|error| error.to_string())?;
                    Ok((svg, results))
                }
            }
        )+
    };
}

impl_px_resource_chart_static_result!(
    gpui_px::AreaChart,
    gpui_px::BoxPlotChart,
    gpui_px::PieChart,
    gpui_px::HeatmapChart,
    gpui_px::ContourChart,
    gpui_px::IsolineChart,
    gpui_px::Surface3DChart,
    gpui_px::Treemap,
);

macro_rules! impl_px_resource_chart_static_result_with_metadata {
    ($($chart:ty),+ $(,)?) => {
        $(
            impl PxResourceChartStaticResult for $chart {
                fn resource_static_result(
                    &self,
                    options: Option<gpui_px::StaticSvgOptions>,
                ) -> Result<(Option<String>, PxResourceChartResults), String> {
                    let results = PxResourceChartResults {
                        accessibility: px_accessibility_json(&self.accessibility_summary()),
                        legend: Some(px_legend_json(&self.legend_summary())),
                        annotations: Some(px_annotation_json(&self.annotation_summary())),
                    };
                    let svg = options
                        .map(|options| self.to_svg_with_options(options))
                        .transpose()
                        .map_err(|error| error.to_string())?;
                    Ok((svg, results))
                }
            }
        )+
    };
}

impl_px_resource_chart_static_result_with_metadata!(
    gpui_px::ScatterChart,
    gpui_px::LineChart,
    gpui_px::BarChart,
);

fn px_apply_treemap_presentation(
    mut chart: gpui_px::Treemap,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::Treemap {
    if let Some(values) = &node.colors {
        let colors = values
            .iter()
            .map(|color| d3rs::color::D3Color::from_hex(px_hex_color(color, 0)))
            .collect::<Vec<_>>();
        chart = chart.color_scheme(d3rs::color::ColorScheme::new(colors));
    } else {
        let colors = px_theme_series_palette(theme)
            .into_iter()
            .map(d3rs::color::D3Color::from_hex)
            .collect::<Vec<_>>();
        chart = chart.color_scheme(d3rs::color::ColorScheme::new(colors));
    }
    if let Some(enabled) = node.hover {
        chart = chart.hover(enabled);
    }
    chart
}

fn px_apply_area_presentation(
    mut chart: gpui_px::AreaChart,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::AreaChart {
    if let Some(color) = node.fill_color.as_deref() {
        chart = chart.color(px_hex_color(color, 0));
    } else {
        chart = chart.color(px_rgba_to_u32(theme.accent));
    }
    if let Some(curve) = node.curve.as_deref() {
        chart = chart.curve(px_area_curve(curve));
    }
    if node.x_log.unwrap_or(false) {
        chart = chart.x_scale(gpui_px::ScaleType::Log);
    }
    if node.y_log.unwrap_or(false) {
        chart = chart.y_scale(gpui_px::ScaleType::Log);
    }
    chart
}

fn px_apply_scatter_primary(
    mut chart: gpui_px::ScatterChart,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::ScatterChart {
    chart = chart.theme(px_scatter_theme(theme));
    if let Some(color) = node.primary_color.as_deref() {
        chart = chart.color(px_hex_color(color, 0));
    }
    if let Some(ratio) = node.graph_ratio {
        chart = chart.graph_ratio(ratio);
    }
    chart
}

fn px_apply_line_primary(
    mut chart: gpui_px::LineChart,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::LineChart {
    chart = chart.theme(px_line_theme(theme));
    if let Some(color) = node.primary_color.as_deref() {
        chart = chart.color(px_hex_color(color, 0));
    }
    if let Some(ratio) = node.graph_ratio {
        chart = chart.graph_ratio(ratio);
    }
    if let Some(indices) = &node.hidden_series {
        chart = chart.hidden_series(indices);
    }
    chart
}

fn px_apply_bar_primary(
    mut chart: gpui_px::BarChart,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::BarChart {
    chart = chart.theme(px_bar_theme(theme));
    if let Some(color) = node.primary_color.as_deref() {
        chart = chart.color(px_hex_color(color, 0));
    }
    if let Some(ratio) = node.graph_ratio {
        chart = chart.graph_ratio(ratio);
    }
    chart
}

macro_rules! px_dense_axes {
    ($chart:expr, $node:expr) => {{
        let mut chart = $chart;
        if $node.x_log.unwrap_or(false) {
            chart = chart.x_scale(gpui_px::ScaleType::Log);
        }
        if $node.y_log.unwrap_or(false) {
            chart = chart.y_scale(gpui_px::ScaleType::Log);
        }
        if let Some([min, max]) = $node.x_range {
            chart = chart.x_range(min, max);
        }
        if let Some([min, max]) = $node.y_range {
            chart = chart.y_range(min, max);
        }
        chart
    }};
}

fn px_apply_isoline_presentation(
    chart: gpui_px::IsolineChart,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::IsolineChart {
    let mut chart = px_dense_axes!(chart, node);
    if let Some(color) = node.stroke_color.as_deref() {
        chart = chart.color(px_hex_color(color, 0));
    } else {
        chart = chart.color(px_rgba_to_u32(theme.accent));
    }
    chart
}

/// Boxplot part defaults follow the shell theme unless the user set an
/// explicit part color: filled box in accent, median line in primary text,
/// whiskers in secondary text, outliers in warning.
fn px_apply_boxplot_presentation(
    mut chart: gpui_px::BoxPlotChart,
    node: &PxChartV2Node,
    theme: &Theme,
) -> gpui_px::BoxPlotChart {
    chart = chart.box_color(px_hex_color(
        node.box_color.as_deref().unwrap_or(""),
        px_rgba_to_u32(theme.accent),
    ));
    chart = chart.median_color(px_hex_color(
        node.median_color.as_deref().unwrap_or(""),
        px_rgba_to_u32(theme.text_primary),
    ));
    chart = chart.whisker_color(px_hex_color(
        node.whisker_color.as_deref().unwrap_or(""),
        px_rgba_to_u32(theme.text_secondary),
    ));
    chart = chart.outlier_color(px_hex_color(
        node.outlier_color.as_deref().unwrap_or(""),
        px_rgba_to_u32(theme.warning),
    ));
    chart
}

fn px_resource_surface_colormap(value: Option<&str>) -> Colormap {
    match value.unwrap_or("viridis") {
        "plasma" => Colormap::Plasma,
        "inferno" => Colormap::Inferno,
        "coolwarm" => Colormap::CoolWarm,
        _ => Colormap::Viridis,
    }
}

fn px_static_svg_options(arguments: &Value) -> Result<gpui_px::StaticSvgOptions, String> {
    let value = arguments.get("options").unwrap_or(arguments);
    let number = |name: &str, default: f32| -> Result<f32, String> {
        match value.get(name) {
            None => Ok(default),
            Some(raw) => raw
                .as_f64()
                .filter(|number| number.is_finite())
                .map(|number| number as f32)
                .ok_or_else(|| format!("px static SVG option {name} must be finite")),
        }
    };
    let width = number("width", 800.0)?;
    let height = number("height", 600.0)?;
    if width <= 0.0 || height <= 0.0 {
        return Err("px static SVG dimensions must be positive".into());
    }
    let mut options = gpui_px::StaticSvgOptions::new(width, height);
    options.margin_left = number("margin_left", options.margin_left)?;
    options.margin_right = number("margin_right", options.margin_right)?;
    options.margin_top = number("margin_top", options.margin_top)?;
    options.margin_bottom = number("margin_bottom", options.margin_bottom)?;
    if [
        options.margin_left,
        options.margin_right,
        options.margin_top,
        options.margin_bottom,
    ]
    .into_iter()
    .any(|margin| margin < 0.0)
        || options.margin_left + options.margin_right >= width
        || options.margin_top + options.margin_bottom >= height
    {
        return Err("px static SVG margins must be non-negative and fit the viewport".into());
    }
    if let Some(background) = value.get("background") {
        options.background = if background.is_null() {
            None
        } else {
            let color = background
                .as_u64()
                .filter(|color| *color <= 0x00ff_ffff)
                .ok_or("px static SVG background must be null or 24-bit RGB")?;
            Some(color as u32)
        };
    }
    if let Some(show_axes) = value.get("show_axes") {
        options.show_axes = show_axes
            .as_bool()
            .ok_or("px static SVG show_axes must be boolean")?;
    }
    Ok(options)
}

#[derive(Debug, Default, Clone, PartialEq)]
struct SupportedDatasetView<'a> {
    truthy_filter_field: Option<&'a str>,
    filter: Option<DatasetFilter>,
    row_range: Option<(usize, usize)>,
    projected_fields: Option<Vec<&'a str>>,
    sort_field: Option<&'a str>,
    sort_descending: bool,
    group_fields: Vec<String>,
    aggregations: Vec<DatasetAggregation>,
    derived_fields: Option<Vec<String>>,
}

impl SupportedDatasetView<'_> {
    fn require_projected_fields<'a>(
        &self,
        fields: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), String> {
        for field in fields {
            if self
                .projected_fields
                .as_ref()
                .is_some_and(|projected| !projected.contains(&field))
            {
                return Err(format!(
                    "DatasetView projection does not contain required field {field:?}"
                ));
            }
            if self
                .derived_fields
                .as_ref()
                .is_some_and(|derived| !derived.iter().any(|candidate| candidate == field))
            {
                return Err(format!(
                    "DatasetView aggregate does not produce required field {field:?}"
                ));
            }
        }
        Ok(())
    }
}

fn aggregate_chart_rows(
    store: &DatasetFrameStore,
    resource_id: &str,
    view: &SupportedDatasetView<'_>,
    point_limit: usize,
) -> Result<Option<AggregatedRows>, String> {
    if view.aggregations.is_empty() {
        return Ok(None);
    }
    let (start, count) = view.row_range.map_or((0, point_limit), |(start, stop)| {
        (start, stop.saturating_sub(start).min(point_limit))
    });
    store
        .aggregate_rows_filtered(
            resource_id,
            &view.group_fields,
            &view.aggregations,
            view.filter.as_ref(),
            view.sort_field,
            view.sort_descending,
            start,
            count,
        )
        .map_err(|error| error.to_string())
}

fn filtered_chart_rows(
    store: &DatasetFrameStore,
    resource_id: &str,
    view: &SupportedDatasetView<'_>,
    roles: Option<&serde_json::Map<String, Value>>,
    point_limit: usize,
) -> Result<Option<AggregatedRows>, String> {
    let Some(filter) = view
        .filter
        .as_ref()
        .filter(|_| view.truthy_filter_field.is_none())
    else {
        return Ok(None);
    };
    let mut fields = roles
        .ok_or("typed DatasetView chart filter requires data-binding roles")?
        .values()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    fields.sort();
    fields.dedup();
    store
        .sample_filtered_rows(resource_id, &fields, filter, view.row_range, point_limit)
        .map_err(|error| error.to_string())?
        .map(Some)
        .ok_or_else(|| "awaiting completed filtered dataset generation".into())
}

fn dataset_filter_value(value: &Value) -> Result<DatasetFilterValue, String> {
    match value {
        Value::Null => Ok(DatasetFilterValue::Null),
        Value::Bool(value) => Ok(DatasetFilterValue::Bool(*value)),
        Value::Number(value) => value
            .as_f64()
            .filter(|value| value.is_finite())
            .map(DatasetFilterValue::Number)
            .ok_or_else(|| "DatasetView filter number must be finite".into()),
        Value::String(value) => Ok(DatasetFilterValue::String(value.clone())),
        _ => Err("DatasetView filter literals must be scalar values".into()),
    }
}

fn dataset_filter_expression(value: &Value) -> Result<DatasetFilter, String> {
    let Some(object) = value.as_object() else {
        return dataset_filter_value(value).map(DatasetFilter::Literal);
    };
    let operation = object
        .get("op")
        .and_then(Value::as_str)
        .ok_or("DatasetView filter expression requires op")?;
    let arguments = object
        .get("args")
        .and_then(Value::as_array)
        .ok_or("DatasetView filter expression requires args")?;
    let unary = || {
        if arguments.len() != 1 {
            return Err(format!(
                "DatasetView filter {operation} requires one argument"
            ));
        }
        dataset_filter_expression(&arguments[0]).map(Box::new)
    };
    let binary = || {
        if arguments.len() != 2 {
            return Err(format!(
                "DatasetView filter {operation} requires two arguments"
            ));
        }
        Ok::<_, String>((
            Box::new(dataset_filter_expression(&arguments[0])?),
            Box::new(dataset_filter_expression(&arguments[1])?),
        ))
    };
    match operation {
        "field" => {
            if arguments.len() != 1 {
                return Err("DatasetView field filter requires one argument".into());
            }
            arguments[0]
                .as_str()
                .filter(|field| !field.is_empty())
                .map(|field| DatasetFilter::Field(field.to_owned()))
                .ok_or_else(|| "DatasetView field filter requires a non-empty field".into())
        }
        "eq" => binary().map(|(left, right)| DatasetFilter::Eq(left, right)),
        "ne" => binary().map(|(left, right)| DatasetFilter::Ne(left, right)),
        "lt" => binary().map(|(left, right)| DatasetFilter::Lt(left, right)),
        "le" => binary().map(|(left, right)| DatasetFilter::Le(left, right)),
        "gt" => binary().map(|(left, right)| DatasetFilter::Gt(left, right)),
        "ge" => binary().map(|(left, right)| DatasetFilter::Ge(left, right)),
        "and" => binary().map(|(left, right)| DatasetFilter::And(left, right)),
        "or" => binary().map(|(left, right)| DatasetFilter::Or(left, right)),
        "not" => unary().map(DatasetFilter::Not),
        "is_null" => unary().map(DatasetFilter::IsNull),
        "in" => {
            if arguments.len() != 2 {
                return Err("DatasetView filter in requires two arguments".into());
            }
            let values = arguments[1]
                .as_array()
                .ok_or("DatasetView filter in requires a literal array")?
                .iter()
                .map(dataset_filter_value)
                .collect::<Result<Vec<_>, _>>()?;
            if values.is_empty() {
                return Err("DatasetView filter in requires at least one literal".into());
            }
            Ok(DatasetFilter::In(
                Box::new(dataset_filter_expression(&arguments[0])?),
                values,
            ))
        }
        unsupported => Err(format!(
            "DatasetView filter operation {unsupported:?} is unsupported"
        )),
    }
}

fn supported_dataset_view(
    source: &Value,
    supports_sort: bool,
) -> Result<SupportedDatasetView<'_>, String> {
    if source.get("kind").and_then(Value::as_str) != Some("dataset_view") {
        return Ok(SupportedDatasetView::default());
    }
    let operations = source
        .get("operations")
        .and_then(Value::as_array)
        .ok_or("DatasetView requires an operations array")?;
    let mut result = SupportedDatasetView::default();
    for (index, operation) in operations.iter().enumerate() {
        let kind = operation
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("DatasetView operation {index} requires op"))?;
        match kind {
            "filter" => {
                if !result.aggregations.is_empty() {
                    return Err("DatasetView filter after aggregate is not supported".into());
                }
                if result.filter.is_some() {
                    return Err("multiple DatasetView filters are not yet supported".into());
                }
                if result.row_range.is_some() {
                    return Err(
                        "DatasetView filter after range is not yet supported; filter before range"
                            .into(),
                    );
                }
                let expression = operation
                    .get("expression")
                    .ok_or("DatasetView filter requires expression")?;
                let filter = dataset_filter_expression(expression)?;
                if result.projected_fields.as_ref().is_some_and(|fields| {
                    filter
                        .referenced_fields()
                        .iter()
                        .any(|field| !fields.iter().any(|candidate| candidate == field))
                }) {
                    return Err("DatasetView filter field is unavailable after projection".into());
                }
                result.truthy_filter_field = (expression.get("op").and_then(Value::as_str)
                    == Some("field"))
                .then(|| expression.get("args").and_then(Value::as_array))
                .flatten()
                .and_then(|arguments| arguments.first())
                .and_then(Value::as_str);
                result.filter = Some(filter);
            }
            "select" => {
                if result.projected_fields.is_some() {
                    return Err("multiple DatasetView projections not yet supported".into());
                }
                let fields = operation
                    .get("fields")
                    .and_then(Value::as_array)
                    .ok_or("DatasetView select requires fields array")?
                    .iter()
                    .map(|field| {
                        field
                            .as_str()
                            .filter(|field| !field.is_empty())
                            .ok_or_else(|| {
                                "DatasetView select fields must be non-empty strings".to_string()
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if fields.is_empty() {
                    return Err("DatasetView select requires at least one field".into());
                }
                let mut unique = std::collections::HashSet::new();
                if fields.iter().any(|field| !unique.insert(*field)) {
                    return Err("DatasetView select fields must be unique".into());
                }
                result.projected_fields = Some(fields);
            }
            "group_by" => {
                if !result.group_fields.is_empty() || !result.aggregations.is_empty() {
                    return Err("DatasetView supports one grouping stage".into());
                }
                let fields = operation
                    .get("fields")
                    .and_then(Value::as_array)
                    .ok_or("DatasetView group_by requires fields array")?
                    .iter()
                    .map(|field| {
                        field
                            .as_str()
                            .filter(|field| !field.is_empty())
                            .map(str::to_owned)
                            .ok_or_else(|| {
                                "DatasetView group_by fields must be non-empty strings".to_string()
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if fields.is_empty() {
                    return Err("DatasetView group_by requires at least one field".into());
                }
                let mut unique = HashSet::new();
                if fields.iter().any(|field| !unique.insert(field.clone())) {
                    return Err("DatasetView group_by fields must be unique".into());
                }
                result.group_fields = fields;
            }
            "aggregate" => {
                if !result.aggregations.is_empty() {
                    return Err("DatasetView supports one aggregation stage".into());
                }
                let values = operation
                    .get("aggregations")
                    .and_then(Value::as_object)
                    .ok_or("DatasetView aggregate requires an aggregations object")?;
                if values.is_empty() {
                    return Err("DatasetView aggregate requires at least one output".into());
                }
                let mut derived = result.group_fields.clone();
                for (output, expression) in values {
                    if output.is_empty() || derived.iter().any(|field| field == output) {
                        return Err(format!(
                            "DatasetView aggregate output {output:?} is empty or duplicated"
                        ));
                    }
                    let expression = expression.as_str().ok_or_else(|| {
                        format!("DatasetView aggregate {output:?} must be a string")
                    })?;
                    let (operation, field) = expression.split_once(':').ok_or_else(|| {
                        format!("DatasetView aggregate {output:?} must be operation:field")
                    })?;
                    let operation = match operation {
                        "count" => DatasetAggregationOp::Count,
                        "sum" => DatasetAggregationOp::Sum,
                        "mean" => DatasetAggregationOp::Mean,
                        "min" => DatasetAggregationOp::Min,
                        "max" => DatasetAggregationOp::Max,
                        "first" => DatasetAggregationOp::First,
                        "last" => DatasetAggregationOp::Last,
                        other => {
                            return Err(format!(
                                "DatasetView aggregate operation {other:?} is unsupported"
                            ));
                        }
                    };
                    let field = match (operation, field) {
                        (DatasetAggregationOp::Count, "*") => None,
                        (_, "") => {
                            return Err(format!(
                                "DatasetView aggregate {output:?} requires a field"
                            ));
                        }
                        (_, field) => Some(field.to_owned()),
                    };
                    result.aggregations.push(DatasetAggregation {
                        output: output.clone(),
                        operation,
                        field,
                    });
                    derived.push(output.clone());
                }
                result.derived_fields = Some(derived);
            }
            "sort" if supports_sort => {
                if result.sort_field.is_some() {
                    return Err("multiple DatasetView sorts not yet supported".into());
                }
                if result.row_range.is_some() {
                    return Err(
                        "DatasetView sort after range is not supported; sort before range".into(),
                    );
                }
                let field = operation
                    .get("field")
                    .and_then(Value::as_str)
                    .filter(|field| !field.is_empty())
                    .ok_or("DatasetView sort requires non-empty field")?;
                if result
                    .projected_fields
                    .as_ref()
                    .is_some_and(|fields| !fields.contains(&field))
                {
                    return Err("DatasetView sort field is unavailable after projection".into());
                }
                if result
                    .derived_fields
                    .as_ref()
                    .is_some_and(|fields| !fields.iter().any(|candidate| candidate == field))
                {
                    return Err("DatasetView sort field is unavailable after aggregate".into());
                }
                result.sort_field = Some(field);
                result.sort_descending = operation
                    .get("descending")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            }
            "sort" => {
                return Err("DatasetView sort is unavailable for this consumer".into());
            }
            "range" => {
                if result.row_range.is_some() {
                    return Err("multiple DatasetView ranges are not yet supported".into());
                }
                let start = operation
                    .get("start")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or("DatasetView range requires a valid start")?;
                let stop = operation
                    .get("stop")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or("DatasetView range requires a valid stop")?;
                if start > stop {
                    return Err("DatasetView range start must not exceed stop".into());
                }
                result.row_range = Some((start, stop));
            }
            unsupported => {
                return Err(format!(
                    "DatasetView operation {unsupported:?} is not yet supported by resource charts"
                ));
            }
        }
    }
    if !result.group_fields.is_empty() && result.aggregations.is_empty() {
        return Err("DatasetView group_by requires a following aggregate operation".into());
    }
    Ok(result)
}

fn px_legend_position(value: &str) -> gpui_px::LegendPosition {
    match value {
        "right" => gpui_px::LegendPosition::Right,
        "bottom" => gpui_px::LegendPosition::Bottom,
        "top" => gpui_px::LegendPosition::Top,
        "left" => gpui_px::LegendPosition::Left,
        "hidden" => gpui_px::LegendPosition::Hidden,
        _ => gpui_px::LegendPosition::Right,
    }
}

fn px_annotation_nodes(
    annotations: &[gpui_python_runtime::ui_ir::ChartAnnotationNode],
) -> Vec<gpui_px::ChartAnnotation> {
    annotations
        .iter()
        .map(|annotation| {
            let mut result = match annotation.target.as_str() {
                "x_value" => gpui_px::ChartAnnotation::x_value(
                    &annotation.id,
                    &annotation.label,
                    annotation.x.unwrap_or_default(),
                ),
                "y_value" => gpui_px::ChartAnnotation::y_value(
                    &annotation.id,
                    &annotation.label,
                    annotation.y.unwrap_or_default(),
                ),
                "category" => gpui_px::ChartAnnotation::category(
                    &annotation.id,
                    &annotation.label,
                    annotation.category.clone().unwrap_or_default(),
                ),
                _ => gpui_px::ChartAnnotation::point(
                    &annotation.id,
                    &annotation.label,
                    annotation.x.unwrap_or_default(),
                    annotation.y.unwrap_or_default(),
                ),
            };
            if let Some(color) = annotation.color.as_deref() {
                result = result.color(px_hex_color(color, 0x1f77b4));
            }
            if let Some(index) = annotation.series_index {
                result = result.series_index(index);
            }
            result
        })
        .collect()
}

fn wrap_resource_chart_interaction(
    id: &str,
    chart: AnyElement,
    interaction: Option<InteractiveChartState>,
) -> AnyElement {
    match interaction {
        Some(state) => interactive(
            stable_element_id(format_args!("python-resource-chart-interactive-{id}")),
            chart,
            state,
        )
        .build()
        .into_any_element(),
        None => chart,
    }
}

#[cfg(test)]
fn scene_selection_object_id(node_id: &str, spec: &Value) -> String {
    if let Some(children) = spec.get("children").and_then(Value::as_array) {
        let ids = children
            .iter()
            .filter_map(|child| child.get("id").and_then(Value::as_str))
            .filter(|id| !id.trim().is_empty())
            .collect::<Vec<_>>();
        // A single retained mesh has an unambiguous stable object ID. For a
        // compound scene, keep the scene ID until the host has a real depth
        // pick result rather than reporting an arbitrary child.
        if ids.len() == 1 {
            return ids[0].to_string();
        }
    }
    spec.get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .unwrap_or(node_id)
        .to_string()
}

// Match the desktop navigation width when estimating the Scene2D content budget.
const PYTHON_SHOWCASE_SIDEBAR_WIDTH: f32 = 240.0;
const MAX_TABLE_CELL_CACHE_ENTRIES: usize = 4_096;

/// Host-level chrome mode separating showcase navigation/jobs from standalone
/// desktop/mobile applications and inline embedded panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostChromeMode {
    #[default]
    Showcase,
    StandaloneHost,
    ChromelessEmbedded,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TableCacheKey {
    Id(String),
    AnonPtr(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Scene2DLayoutReserves {
    pub(super) show_navigation: bool,
    pub(super) compact_navigation: bool,
    pub(super) navigation_reserve: f32,
    pub(super) section_heading_reserve: f32,
    pub(super) desktop_sidebar_reserve: f32,
}

pub(super) fn shows_navigation_chrome(chrome_mode: HostChromeMode, app: &PythonAppIr) -> bool {
    match chrome_mode {
        HostChromeMode::ChromelessEmbedded => false,
        HostChromeMode::Showcase => app.chrome != Some(AppChromeMode::None),
        HostChromeMode::StandaloneHost => match app.chrome.unwrap_or_default() {
            AppChromeMode::None => false,
            AppChromeMode::Sidebar => true,
            AppChromeMode::Auto => app.sections.len() > 1,
        },
    }
}

pub(super) fn compute_scene2d_layout_reserves(
    chrome_mode: HostChromeMode,
    app: &PythonAppIr,
    viewport_width: f32,
    ds: &DesignSystem,
) -> Scene2DLayoutReserves {
    let show_navigation = shows_navigation_chrome(chrome_mode, app);
    if !show_navigation {
        return Scene2DLayoutReserves {
            show_navigation: false,
            compact_navigation: false,
            navigation_reserve: 0.0,
            section_heading_reserve: 0.0,
            desktop_sidebar_reserve: 0.0,
        };
    }
    let compact_navigation = viewport_width < 700.0;
    let navigation_reserve = if compact_navigation {
        ds.spacing.card_padding * 2.0
            + ds.typography.small_size * 3.0
            + ds.spacing.control_padding_y * 4.0
            + ds.spacing.grid_unit
    } else {
        0.0
    };
    let section_heading_reserve = ds.typography.large_size
        + ds.typography.small_size
        + ds.spacing.section_gap
        + ds.spacing.grid_unit;
    let desktop_sidebar_reserve = if compact_navigation {
        0.0
    } else {
        PYTHON_SHOWCASE_SIDEBAR_WIDTH
    };
    Scene2DLayoutReserves {
        show_navigation: true,
        compact_navigation,
        navigation_reserve,
        section_heading_reserve,
        desktop_sidebar_reserve,
    }
}

/// Bounded FIFO cache mapping `(row_index, col_index)` to a `SharedString` so
/// visible table row renders clone in O(1) without heap `String` allocation
/// and memory stays capped across large or scrolling tables.
pub(super) struct TableCellCache {
    entries: HashMap<(usize, usize), SharedString>,
    order: VecDeque<(usize, usize)>,
    capacity: usize,
}

impl TableCellCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    pub(super) fn get_or_insert(&mut self, key: (usize, usize), value: &str) -> SharedString {
        if let Some(existing) = self.entries.get_mut(&key) {
            if existing.as_ref() != value {
                *existing = SharedString::from(value.to_owned());
            }
            return existing.clone();
        }
        while self.entries.len() >= self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        let shared = SharedString::from(value.to_owned());
        self.order.push_back(key);
        self.entries.insert(key, shared.clone());
        shared
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Host callback rendering a [`CustomSlotNode`] (such as an embedded editor pane,
/// sanitized HTML view, or PTY terminal) directly inside the `PythonIrShowcase` tree.
pub type CustomSlotRenderer = Rc<
    dyn Fn(&CustomSlotNode, &Theme, &DesignSystem, &mut Context<PythonIrShowcase>) -> AnyElement,
>;

pub struct PythonIrShowcase {
    app: Option<PythonAppIr>,
    /// JSON form of the committed app, retained for patch/resource bookkeeping.
    /// Render code continues to use the typed IR above.
    app_value: Option<Value>,
    pub(super) load_error: Option<String>,
    pub(super) current_section: String,
    pub(super) gpui_3d: Gpui3DCache,
    pub(super) mesh_plots: GpuiMeshPlotCache,
    pub(super) spec_cache: TypedSpecCache,
    pub(super) table_cells: TableCellCache,
    form_focus: HashMap<String, FocusHandle>,
    /// Host-owned select dropdown open state, keyed by Python node id. The
    /// retained `Select` widget is rebuilt every frame, so without this the
    /// trigger could never open the popup (and it could never close).
    select_open: Rc<RefCell<HashMap<String, bool>>>,
    color_pickers: HashMap<String, Entity<ColorPickerView>>,
    color_picker_subscriptions: HashMap<String, Subscription>,
    color_picker_actions: HashMap<String, Option<String>>,
    thinking_orbs: HashMap<String, (OrbState, Entity<ThinkingOrb>)>,
    tab_focus: HashMap<String, FocusHandle>,
    /// Retained per-chart interaction state. Re-renders rebuild the draw list
    /// from this state, so data patches do not discard a user's zoom or pan.
    chart_interactions: HashMap<String, InteractiveChartState>,
    /// Resource surface camera state is host-owned and retained by chart ID.
    surface_chart_states: HashMap<String, Rc<RefCell<Surface3DState>>>,
    /// Host-local legend choices. They are keyed by Python's stable series ID
    /// and intentionally survive data patches without changing Python state.
    /// Latest-only decoded binary frames. Audio rendering reads these directly
    /// without routing high-rate decimal arrays through app patches.
    audio_frames: AudioFrameStore,
    mesh_frames: MeshFrameStore,
    dataset_frames: DatasetFrameStore,
    prepared_mesh_plots: HashMap<String, CachedNativeMeshPlot>,
    /// Native `MeshPlot` owners keep their decoded resource generations alive
    /// until the corresponding plot is replaced or removed.
    mesh_plot_resource_refs: HashMap<String, Vec<(String, u64)>>,
    /// Mesh interaction state is host-owned and survives declarative patches.
    mesh_plot_states: HashMap<String, Rc<RefCell<MeshPlotState>>>,
    /// Recoverable resource/patch failures are kept with the affected plot so
    /// its last valid frame remains visible instead of replacing the whole
    /// application with a session error screen.
    mesh_plot_errors: HashMap<String, String>,
    /// Native `Scene2D` state survives declarative frames and retargets
    /// animation from the currently presented values after each revision.
    scene2d_states: HashMap<String, Scene2DState>,
    /// Invalid surface patches are isolated to that surface; its last valid
    /// native scene remains visible while Python sends a corrected revision.
    scene2d_errors: HashMap<String, String>,
    /// Current viewport budget after the host navigation and content margins.
    scene2d_available_height: f32,
    scene2d_available_width: f32,
    tick_interval: Option<Duration>,
    tick_task: Option<Task<()>>,
    tick_in_flight: Option<String>,
    tick_frame: u64,
    tick_last_sent: Option<Instant>,
    window_active: bool,
    activation_subscription: Option<Subscription>,
    last_mesh_patch_id: Option<String>,
    table_scrolls: HashMap<String, UniformListScrollHandle>,
    // Named tables are keyed by their stable ID so unrelated patches preserve
    // their cached `Rc<TableRows>`. Anonymous tables are keyed by address and
    // invalidated when their enclosing container mutates or reallocates.
    table_rows: HashMap<(TableCacheKey, usize, usize), Rc<TableRows>>,
    /// Dataset-backed tables retain a host-owned row window offset. Resource
    /// data stays in Arrow frames; moving this offset never patches Python IR.
    dataset_table_offsets: HashMap<String, usize>,
    /// Stable primary-key selections for resource-backed tables. These remain
    /// host-owned across ordinary rerenders and dataset window changes.
    dataset_table_selections: HashMap<String, Vec<String>>,
    table_focus: HashMap<String, FocusHandle>,
    /// Anonymous legacy tables do not retain interaction state, but their
    /// element IDs must still be unique within a rendered GPUI tree.
    legacy_table_id_counter: u64,
    table_column_widths: Rc<RefCell<HashMap<(String, String), f32>>>,
    table_resize: Rc<RefCell<Option<TableResize>>>,
    #[allow(
        clippy::type_complexity,
        reason = "per-resizable optional width/height overrides keyed by node id"
    )]
    resizable_sizes: Rc<RefCell<HashMap<String, (Option<f32>, Option<f32>)>>>,
    job_log_scrolls: HashMap<String, UniformListScrollHandle>,
    superseded_requests: BoundedRequestSet,
    /// Cancellation flags for bounded host telemetry streams. The sender runs
    /// off the render thread and communicates only through the session pipe.
    profiler_subscriptions: HashMap<String, Arc<AtomicBool>>,
    applied_miniapp_shell: Option<MiniAppShellConfig>,
    observed_miniapp_theme: Option<ThemeVariant>,
    observed_miniapp_language: Option<Language>,
    pub(super) session: Option<super::python::PythonSession>,
    scene2d_event_sink: Option<super::python::PythonEventSink>,
    pub(super) session_state: SessionState,
    pub(super) jobs: JobRegistry,
    job_log_filter: Option<LogSeverity>,
    /// A paused view snapshots the visible lines but leaves the bounded live
    /// buffer intact, so following the tail later never loses diagnostics.
    paused_job_logs: HashMap<String, Vec<JobLogLine>>,
    pending_confirmation: Option<PendingConfirmation>,
    notification: Option<String>,
    presentation: PresentationStore,
    presentation_subscription: Option<Subscription>,
    content_scroll: ScrollHandle,
    close_handler_installed: bool,
    close_approved: bool,
    close_guard: bool,
    close_guard_pending: bool,
    qa_pointer_task: Option<Task<()>>,
    dev_api_task: Option<Task<()>>,
    dev_api_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    custom_slot_renderer: Option<CustomSlotRenderer>,
    chrome_mode: HostChromeMode,
    serve_stdio: bool,
}

const MAX_SUPERSEDED_REQUESTS: usize = 1024;

/// Bounded FIFO-evicting set of superseded request IDs so unmatched
/// `Superseded` messages cannot grow host memory without bound.
struct BoundedRequestSet {
    set: HashSet<String>,
    order: VecDeque<String>,
    capacity: usize,
}

impl BoundedRequestSet {
    fn new(capacity: usize) -> Self {
        Self {
            set: HashSet::new(),
            order: VecDeque::new(),
            capacity,
        }
    }

    fn insert(&mut self, id: String) {
        if self.capacity == 0 || !self.set.insert(id.clone()) {
            return;
        }
        self.order.push_back(id);
        while self.set.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn remove(&mut self, id: &str) -> bool {
        if self.set.remove(id) {
            if let Some(pos) = self.order.iter().position(|item| item == id) {
                self.order.remove(pos);
            }
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.set.len()
    }

    #[cfg(test)]
    fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }
}

/// Validates URLs accepted by the `open_url` host effect: allows only
/// `http://`, `https://`, and `mailto:` schemes with non-empty targets and
/// rejects ASCII control characters (`< 0x20` or `0x7F`).
fn is_allowed_external_url(url: &str) -> bool {
    if url.is_empty() || url.bytes().any(|byte| byte < 0x20 || byte == 0x7F) {
        return false;
    }
    let has_scheme = |prefix: &str| {
        url.len() > prefix.len()
            && url.is_char_boundary(prefix.len())
            && url[..prefix.len()].eq_ignore_ascii_case(prefix)
    };
    has_scheme("http://") || has_scheme("https://") || has_scheme("mailto:")
}

#[derive(Clone)]
struct PendingConfirmation {
    request_id: String,
    title: String,
    message: String,
    confirm_label: String,
    cancel_label: String,
}

#[derive(Clone)]
struct CachedNativeMeshPlot {
    source_address: usize,
    spec: Rc<MeshPlotSpec>,
    prepared: gpui_python_runtime::native_mesh_plot::PreparedMeshPlot,
}

/// A transient native drag; the authoritative width remains application state
/// once the corresponding resize action has been handled by Python.
#[derive(Clone)]
struct TableResize {
    table_id: String,
    column_id: String,
    start_x: f32,
    start_width: f32,
}

/// Shaped `(values, shape)` scene array decoded from an `array_data` node.
type SceneArray<T> = Result<Option<(Vec<T>, Vec<usize>)>, String>;

/// Callback reporting chart export completion to the Python session.
type ChartExportCallback = Rc<dyn Fn(Result<String, gpui_px::ChartError>)>;

impl PythonIrShowcase {
    fn new_empty(presentation: PresentationStore) -> Self {
        let presentation_state = presentation.snapshot();
        let content_scroll = ScrollHandle::new();
        content_scroll.set_offset(point(px(0.0), px(-presentation_state.scroll_y)));
        Self {
            app: None,
            app_value: None,
            load_error: None,
            current_section: presentation_state.section.unwrap_or_default(),
            gpui_3d: Gpui3DCache::new(),
            mesh_plots: GpuiMeshPlotCache::new(),
            spec_cache: TypedSpecCache::new(),
            table_cells: TableCellCache::new(MAX_TABLE_CELL_CACHE_ENTRIES),
            form_focus: HashMap::new(),
            select_open: Rc::new(RefCell::new(HashMap::new())),
            color_pickers: HashMap::new(),
            color_picker_subscriptions: HashMap::new(),
            color_picker_actions: HashMap::new(),
            thinking_orbs: HashMap::new(),
            tab_focus: HashMap::new(),
            chart_interactions: HashMap::new(),
            surface_chart_states: HashMap::new(),
            audio_frames: AudioFrameStore::new(),
            mesh_frames: MeshFrameStore::new(),
            dataset_frames: DatasetFrameStore::default(),
            prepared_mesh_plots: HashMap::new(),
            mesh_plot_resource_refs: HashMap::new(),
            mesh_plot_states: HashMap::new(),
            mesh_plot_errors: HashMap::new(),
            scene2d_states: HashMap::new(),
            scene2d_errors: HashMap::new(),
            scene2d_available_height: f32::INFINITY,
            scene2d_available_width: f32::INFINITY,
            tick_interval: None,
            tick_task: None,
            tick_in_flight: None,
            tick_frame: 0,
            tick_last_sent: None,
            window_active: false,
            activation_subscription: None,
            last_mesh_patch_id: None,
            table_scrolls: HashMap::new(),
            table_rows: HashMap::new(),
            dataset_table_offsets: HashMap::new(),
            dataset_table_selections: HashMap::new(),
            table_focus: HashMap::new(),
            legacy_table_id_counter: 0,
            table_column_widths: Rc::new(RefCell::new(HashMap::new())),
            table_resize: Rc::new(RefCell::new(None)),
            resizable_sizes: Rc::new(RefCell::new(HashMap::new())),
            job_log_scrolls: HashMap::new(),
            superseded_requests: BoundedRequestSet::new(MAX_SUPERSEDED_REQUESTS),
            profiler_subscriptions: HashMap::new(),
            applied_miniapp_shell: None,
            observed_miniapp_theme: None,
            observed_miniapp_language: None,
            session: None,
            scene2d_event_sink: None,
            session_state: SessionState::new(
                gpui_python_runtime::session::DEFAULT_HOST_CAPABILITIES
                    .iter()
                    .map(|capability| (*capability).into())
                    .collect(),
            ),
            // Retain the required scientific-workload history while rendering
            // only the latest 200 filtered lines below. This keeps incoming
            // log updates bounded and avoids rebuilding a 10k-row view.
            jobs: JobRegistry::new(10_000),
            job_log_filter: None,
            paused_job_logs: HashMap::new(),
            pending_confirmation: None,
            notification: None,
            presentation,
            presentation_subscription: None,
            content_scroll,
            close_handler_installed: false,
            close_approved: false,
            close_guard: false,
            close_guard_pending: false,
            qa_pointer_task: None,
            dev_api_task: None,
            dev_api_bounds: Rc::new(RefCell::new(HashMap::new())),
            custom_slot_renderer: None,
            chrome_mode: HostChromeMode::Showcase,
            serve_stdio: false,
        }
    }

    pub fn new_ready(
        cx: &mut Context<Self>,
        presentation: PresentationStore,
        app: PythonAppIr,
        session: super::python::PythonSession,
    ) -> Self {
        let mut showcase = Self::new_empty(presentation);
        showcase.install_loaded_session(app, session, cx);
        showcase
    }

    /// Creates a standalone host [`PythonIrShowcase`] honoring `app.chrome`
    /// and omitting showcase-only `"Simulation jobs"` chrome.
    pub fn new_standalone(
        cx: &mut Context<Self>,
        presentation: PresentationStore,
        app: PythonAppIr,
        session: super::python::PythonSession,
    ) -> Self {
        let mut showcase = Self::new_empty(presentation);
        showcase.chrome_mode = HostChromeMode::StandaloneHost;
        showcase.install_loaded_session(app, session, cx);
        showcase
    }

    /// Creates an embedded in-process [`PythonIrShowcase`] ready for inline node rendering and resource ingestion.
    pub fn new_in_process_empty(
        cx: &mut Context<Self>,
        session: super::python::PythonSession,
    ) -> Self {
        let mut showcase = Self::new_empty(PresentationStore::in_memory());
        showcase.chrome_mode = HostChromeMode::ChromelessEmbedded;
        showcase.scene2d_event_sink = Some(session.event_sink());
        showcase.session = Some(session);
        showcase.start_session_updates(cx);
        showcase
    }

    /// Creates an embedded in-process [`PythonIrShowcase`] without outer showcase chrome or disk state.
    pub fn new_in_process(
        cx: &mut Context<Self>,
        app: PythonAppIr,
        session: super::python::PythonSession,
    ) -> Self {
        let mut showcase = Self::new_empty(PresentationStore::in_memory());
        showcase.chrome_mode = HostChromeMode::ChromelessEmbedded;
        showcase.install_loaded_session(app, session, cx);
        showcase
    }

    /// Installs or clears the custom-slot callback invoked for [`UiNode::CustomSlot`].
    pub fn set_custom_slot_renderer(&mut self, renderer: Option<CustomSlotRenderer>) {
        self.custom_slot_renderer = renderer;
    }

    /// Controls whether outer showcase navigation/window chrome is omitted.
    pub fn set_chromeless_embedded(&mut self, chromeless: bool) {
        self.chrome_mode = if chromeless {
            HostChromeMode::ChromelessEmbedded
        } else {
            HostChromeMode::Showcase
        };
    }

    /// Returns the active [`HostChromeMode`].
    #[must_use]
    pub fn chrome_mode(&self) -> HostChromeMode {
        self.chrome_mode
    }

    /// Sets the active [`HostChromeMode`].
    pub fn set_chrome_mode(&mut self, mode: HostChromeMode) {
        self.chrome_mode = mode;
    }

    /// Selects the active section ID for rendering.
    pub fn set_current_section(&mut self, section_id: impl Into<String>) {
        let next = section_id.into();
        if self.current_section != next {
            self.current_section = next;
        }
    }

    /// Returns the currently selected section ID.
    #[must_use]
    pub fn current_section(&self) -> &str {
        &self.current_section
    }

    /// Returns the committed [`PythonAppIr`], if present.
    #[must_use]
    pub fn app_ir(&self) -> Option<&PythonAppIr> {
        self.app.as_ref()
    }

    /// Returns the most recent load or patch error, if any.
    #[must_use]
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// Clears any recorded load/patch error.
    pub fn clear_load_error(&mut self) {
        self.load_error = None;
    }

    /// Synchronously applies an in-process [`PythonMessage`] (snapshot, patch, dataset, mesh, or audio frame).
    pub fn apply_direct_message(&mut self, message: PythonMessage) {
        match message {
            PythonMessage::Snapshot { app_ir } => self.apply_snapshot_message(app_ir),
            PythonMessage::Patch(patch) => self.apply_patch_message(patch),
            PythonMessage::ResourceDescriptor(descriptor) => {
                if let Err(error) = self.session_state.apply_resource_descriptor(&descriptor) {
                    self.load_error = Some(error.to_string());
                }
            }
            PythonMessage::DatasetFrame(frame) => {
                if let Err(error) = self.dataset_frames.ingest(frame) {
                    self.load_error = Some(error.to_string());
                }
            }
            PythonMessage::MeshFrame(frame) => {
                if let Err(error) = self.apply_mesh_frame_message(frame) {
                    self.load_error = Some(error);
                }
            }
            PythonMessage::ResourceFrame(frame) => {
                if let Err(error) = self.audio_frames.ingest(frame) {
                    self.load_error = Some(error.to_string());
                }
            }
            PythonMessage::DropResource {
                resource_id,
                generation,
            } => {
                if let Err(error) = self.session_state.drop_resource(&resource_id, generation) {
                    self.load_error = Some(error.to_string());
                } else {
                    self.release_runtime_resource(&resource_id, generation);
                }
            }
            _ => {}
        }
    }

    fn commit_app(&mut self, app: PythonAppIr, app_value: Option<Value>) {
        self.table_rows.clear();
        self.close_guard = app.close_guard;
        self.close_guard_pending = false;
        self.app = Some(app);
        self.app_value = app_value;
    }

    fn retained_table_rows(
        &mut self,
        node: &TableNode,
        offset: usize,
        count: usize,
    ) -> Rc<TableRows> {
        let table_key = match node.id.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => TableCacheKey::Id(id.to_owned()),
            None => TableCacheKey::AnonPtr(std::ptr::from_ref(node) as usize),
        };
        let key = (table_key.clone(), offset, count);
        if let Some(cached) = self.table_rows.get(&key) {
            return Rc::clone(cached);
        }
        self.table_rows
            .retain(|(existing_key, _, _), _| *existing_key != table_key);
        let rows = Rc::new(TableRows::new(node, offset, count));
        self.table_rows.insert(key, Rc::clone(&rows));
        rows
    }

    fn invalidate_table_rows(&mut self, report: &IncrementalPatchReport) {
        if report.touched_table_ids.is_empty() && report.touched_table_ptrs.is_empty() {
            return;
        }
        self.table_rows.retain(|(key, _, _), _| match key {
            TableCacheKey::Id(id) => !report.touched_table_ids.iter().any(|touched| touched == id),
            TableCacheKey::AnonPtr(ptr) => !report.touched_table_ptrs.contains(ptr),
        });
    }

    fn install_loaded_session(
        &mut self,
        app: PythonAppIr,
        session: super::python::PythonSession,
        cx: &mut Context<Self>,
    ) {
        if !app
            .sections
            .iter()
            .any(|section| section.id == self.current_section)
            && let Some(section) = app.sections.first()
        {
            self.current_section.clone_from(&section.id);
            self.presentation.set_section(Some(section.id.clone()));
        }
        #[cfg(test)]
        let app_value = serde_json::to_value(&app).ok();
        #[cfg(not(test))]
        let app_value = None;
        let tick_interval = app.tick_interval;
        self.serve_stdio = session.is_serve_stdio();
        self.scene2d_event_sink = Some(session.event_sink());
        self.commit_app(app, app_value);
        self.session = Some(session);
        self.start_session_updates(cx);
        self.set_tick_interval(tick_interval);
        self.refresh_tick_task(cx);
    }

    fn sync_mesh_plot_resource_refs(
        &mut self,
        next: HashMap<String, Vec<(String, u64)>>,
    ) -> Result<(), String> {
        let mut retained: Vec<(String, u64)> = Vec::new();
        for (plot_id, handles) in &next {
            let previous = self.mesh_plot_resource_refs.get(plot_id);
            for (resource_id, generation) in handles {
                if previous.is_some_and(|handles| {
                    handles
                        .iter()
                        .any(|handle| handle == &(resource_id.clone(), *generation))
                }) {
                    continue;
                }
                if !self.mesh_frames.retain(resource_id, *generation)
                    && !self.dataset_frames.retain(resource_id, *generation)
                {
                    for (retained_id, retained_generation) in retained {
                        self.mesh_frames
                            .release_reference(&retained_id, retained_generation);
                        self.dataset_frames
                            .release_reference(&retained_id, retained_generation);
                    }
                    return Err(format!(
                        "mesh plot {plot_id:?} resource {resource_id:?} generation {generation} disappeared while retaining"
                    ));
                }
                retained.push((resource_id.clone(), *generation));
            }
        }

        for (plot_id, handles) in &self.mesh_plot_resource_refs {
            let next_handles = next.get(plot_id);
            for (resource_id, generation) in handles {
                if next_handles.is_some_and(|handles| {
                    handles
                        .iter()
                        .any(|handle| handle == &(resource_id.clone(), *generation))
                }) {
                    continue;
                }
                self.mesh_frames.release_reference(resource_id, *generation);
                self.dataset_frames
                    .release_reference(resource_id, *generation);
            }
        }
        self.mesh_plot_resource_refs = next;
        Ok(())
    }

    fn sync_mesh_plot_resource_refs_for_spec(&mut self, spec: &MeshPlotSpec) -> Result<(), String> {
        let mut next = self.mesh_plot_resource_refs.clone();
        next.insert(spec.id.clone(), mesh_plot_resource_handles(spec)?);
        self.sync_mesh_plot_resource_refs(next)
    }

    fn release_mesh_plot_resource_refs(&mut self) {
        let refs = std::mem::take(&mut self.mesh_plot_resource_refs);
        for handles in refs.into_values() {
            for (resource_id, generation) in handles {
                self.mesh_frames.release_reference(&resource_id, generation);
                self.dataset_frames
                    .release_reference(&resource_id, generation);
            }
        }
    }

    fn reset_mesh_plot_runtime_state(&mut self) {
        self.release_mesh_plot_resource_refs();
        self.session_state.reset_for_new_session();
        // A new Python child may restart generation numbering. Use a fresh
        // frame store for a new session rather than preserving stale history
        // across unrelated producers.
        self.mesh_frames = MeshFrameStore::new();
        self.mesh_plots.retain_only(std::iter::empty::<&str>());
        self.prepared_mesh_plots.clear();
        self.mesh_plot_states.clear();
        self.mesh_plot_errors.clear();
        self.chart_interactions.clear();
        self.last_mesh_patch_id = None;
    }

    fn record_mesh_patch_error(&mut self, patch: &Patch, error: impl Into<String>) {
        let error = error.into();
        let mut recorded = false;
        for operation in &patch.ops {
            if let Some(plot_id) = mesh_plot_operation_id(operation) {
                self.mesh_plot_errors
                    .insert(plot_id.to_owned(), error.clone());
                if let Some(spec_id) = self
                    .app
                    .as_ref()
                    .and_then(|app| app.mesh_plot_spec_id_for_node(plot_id))
                {
                    self.mesh_plot_errors.insert(spec_id, error.clone());
                }
                recorded = true;
            }
        }
        if !recorded {
            self.load_error = Some(error);
        }
    }

    fn clear_mesh_patch_errors(&mut self, patch: &Patch) {
        for operation in &patch.ops {
            if let Some(plot_id) = mesh_plot_operation_id(operation) {
                self.mesh_plot_errors.remove(plot_id);
                if let Some(spec_id) = self
                    .app
                    .as_ref()
                    .and_then(|app| app.mesh_plot_spec_id_for_node(plot_id))
                {
                    self.mesh_plot_errors.remove(&spec_id);
                }
            }
        }
    }

    fn record_patch_error(&mut self, patch: &Patch, error: impl Into<String>) {
        let error = error.into();
        let mut recorded_scene = false;
        for operation in &patch.ops {
            let (PatchOp::Scene2DReplace { id, .. } | PatchOp::Scene2DPatch { id, .. }) = operation
            else {
                continue;
            };
            self.scene2d_errors.insert(id.clone(), error.clone());
            recorded_scene = true;
        }
        let recorded_mesh = patch
            .ops
            .iter()
            .any(|operation| mesh_plot_operation_id(operation).is_some());
        if recorded_mesh {
            self.record_mesh_patch_error(patch, error);
        } else if !recorded_scene {
            self.load_error = Some(error);
        }
    }

    fn clear_patch_errors(&mut self, patch: &Patch) {
        self.clear_mesh_patch_errors(patch);
        for operation in &patch.ops {
            if let PatchOp::Scene2DReplace { id, .. } | PatchOp::Scene2DPatch { id, .. } = operation
            {
                self.scene2d_errors.remove(id);
            }
        }
    }

    fn record_mesh_resource_error(
        &mut self,
        resource_id: &str,
        generation: u64,
        error: impl Into<String>,
    ) {
        let error = error.into();
        let mut plot_ids = Vec::new();
        let mut add_plot_id = |plot_id: &str| {
            if !plot_ids.iter().any(|existing| existing == plot_id) {
                plot_ids.push(plot_id.to_owned());
            }
        };
        for (plot_id, handles) in &self.mesh_plot_resource_refs {
            if handles.iter().any(|(id, retained_generation)| {
                id == resource_id && *retained_generation == generation
            }) {
                add_plot_id(plot_id);
            }
        }
        // A snapshot may commit before its binary frames arrive. In that
        // interval there are no retained owners yet, but the declarative app
        // still identifies the plot that should receive a resource-local
        // diagnostic rather than a global error.
        if let Some(app) = self.app.as_ref() {
            let mut declared_refs = HashMap::new();
            if collect_mesh_plot_resource_refs_in_ir(app, &mut declared_refs).is_ok() {
                for (plot_id, handles) in declared_refs {
                    if handles.iter().any(|(id, retained_generation)| {
                        id == resource_id && *retained_generation == generation
                    }) {
                        add_plot_id(&plot_id);
                    }
                }
            }
        }
        if plot_ids.is_empty() {
            self.load_error = Some(error);
        } else {
            for plot_id in plot_ids {
                self.mesh_plot_errors.insert(plot_id, error.clone());
            }
        }
    }

    fn clear_mesh_resource_error(&mut self, resource_id: &str, generation: u64) {
        let prefix = format!("mesh resource {resource_id:?} generation {generation}");
        self.mesh_plot_errors
            .retain(|_, message| !message.starts_with(&prefix));
        if self
            .load_error
            .as_deref()
            .is_some_and(|message| message.starts_with(&prefix))
        {
            self.load_error = None;
        }
    }

    /// Commit a Python snapshot as one resource-ownership transaction.
    ///
    /// Snapshots may legally arrive before their binary `MeshFrames`. In that
    /// case the new declarative app is committed so the first complete frame
    /// can render it, while the previous plot cache remains available for the
    /// last-valid fallback. If a snapshot is malformed, or retaining a fully
    /// available snapshot fails, the previously committed app and ownership
    /// remain untouched.
    fn apply_snapshot_message(&mut self, app_ir: PythonAppIr) {
        if let Err(error) = app_ir.validate() {
            self.load_error = Some(error.to_string());
            return;
        }

        if !app_ir
            .sections
            .iter()
            .any(|section| section.id == self.current_section)
            && let Some(section) = app_ir.sections.first()
        {
            self.cancel_scene2d_surfaces_in_section(
                &self.current_section.clone(),
                gpui_ui_kit::Scene2DLifecycleReason::SectionChanged,
            );
            self.current_section.clone_from(&section.id);
            self.presentation.set_section(Some(section.id.clone()));
        }
        let mut next_resource_refs = HashMap::new();
        let mut live_mesh_ids = HashSet::new();
        app_ir.collect_mesh_plot_ids(&mut live_mesh_ids);
        let mut live_chart_ids = HashSet::new();
        app_ir.collect_px_chart_ids(&mut live_chart_ids);
        if let Err(error) = collect_mesh_plot_resource_refs_in_ir(&app_ir, &mut next_resource_refs) {
            self.load_error = Some(error);
            return;
        }

        let resources_available =
            next_resource_refs
                .values()
                .flatten()
                .all(|(resource_id, generation)| {
                    self.mesh_frames.get(resource_id, *generation).is_some()
                });
        if resources_available {
            if let Err(error) = self.sync_mesh_plot_resource_refs(next_resource_refs) {
                self.load_error = Some(error);
                return;
            }
        } else {
            // Frames may legally arrive after a snapshot. Release the old
            // owners now and let the first successful render acquire the new
            // generations without mixing sessions or producers.
            self.release_mesh_plot_resource_refs();
        }

        self.prune_scene2d_runtime_ids(&app_ir);
        self.set_tick_interval(app_ir.tick_interval);
        #[cfg(test)]
        let app_value = serde_json::to_value(&app_ir).ok();
        #[cfg(not(test))]
        let app_value = None;
        self.commit_app(app_ir, app_value);
        self.prune_mesh_plot_runtime_ids(&live_mesh_ids, &live_chart_ids);
        self.load_error = None;
        for live_id in live_mesh_ids {
            self.mesh_plot_errors.remove(&live_id);
        }
    }

    fn release_runtime_resource(&mut self, resource_id: &str, generation: u64) {
        let released_audio = self.audio_frames.release(resource_id, generation);
        let released_mesh = self.mesh_frames.release(resource_id, generation);
        let released_dataset = self.dataset_frames.release(resource_id, generation);
        let active_plot_owns_generation =
            self.mesh_plot_resource_refs
                .values()
                .flatten()
                .any(|(id, retained_generation)| {
                    id == resource_id && *retained_generation == generation
                });
        if !released_mesh && !released_dataset && (active_plot_owns_generation || !released_audio) {
            let message = if active_plot_owns_generation && !released_mesh && !released_dataset {
                format!(
                    "mesh resource {resource_id:?} generation {generation} is still owned by an active plot"
                )
            } else {
                format!("mesh resource {resource_id:?} generation {generation} was not retained")
            };
            self.record_mesh_resource_error(resource_id, generation, message);
        }
    }

    fn prune_mesh_plot_runtime_ids(
        &mut self,
        live_mesh_ids: &HashSet<String>,
        live_chart_ids: &HashSet<String>,
    ) {
        self.session_state
            .retain_mesh_plot_generations(live_mesh_ids);
        self.mesh_plots
            .retain_only(live_mesh_ids.iter().map(String::as_str));
        self.prepared_mesh_plots
            .retain(|id, _| live_mesh_ids.contains(id));
        self.mesh_plot_states
            .retain(|id, _| live_mesh_ids.contains(id));
        self.mesh_plot_errors
            .retain(|id, _| live_mesh_ids.contains(id));
        self.chart_interactions
            .retain(|id, _| live_chart_ids.contains(id));
    }

    fn load_session(&mut self, cx: &mut Context<Self>) {
        self.load_error = None;
        self.shutdown_scene2d_runtime(gpui_ui_kit::Scene2DLifecycleReason::Disconnected);
        self.reset_mesh_plot_runtime_state();
        self.table_rows.clear();
        self.resizable_sizes.borrow_mut().clear();
        self.close_guard = false;
        self.close_guard_pending = false;
        self.app = None;
        self.app_value = None;
        self.session = None;
        let standalone_host = self.chrome_mode == HostChromeMode::StandaloneHost;
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let result = super::python::load_python_session_async_for_mode(standalone_host).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((app, session)) => {
                        this.install_loaded_session(app, session, cx);
                    }
                    Err(error) => {
                        this.load_error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_section(&mut self, section: String, cx: &mut Context<Self>) {
        let changed = self.current_section != section;
        if changed {
            self.table_rows.clear();
            self.cancel_scene2d_surfaces_in_section(
                &self.current_section.clone(),
                gpui_ui_kit::Scene2DLifecycleReason::SectionChanged,
            );
        }
        self.current_section.clone_from(&section);
        self.presentation.set_section(Some(section));
        if changed {
            self.resume_scene2d_surfaces_in_section(&self.current_section.clone(), cx);
        }
        self.refresh_tick_task(cx);
    }

    fn cancel_scene2d_surfaces_in_section(
        &mut self,
        section: &str,
        reason: gpui_ui_kit::Scene2DLifecycleReason,
    ) {
        let ids = self
            .app
            .as_ref()
            .map_or_default(|app| app.scene2d_surface_ids_in_section(section));
        for id in ids {
            if let Some(state) = self.scene2d_states.get(&id) {
                state.set_suspended(true);
                if let Some(sink) = self.scene2d_sink() {
                    dispatch_scene2d_inputs(&sink, &id, state.cancel_inputs(reason));
                }
            }
        }
    }

    fn resume_scene2d_surfaces_in_section(&mut self, section: &str, cx: &mut Context<Self>) {
        let ids = self
            .app
            .as_ref()
            .map_or_default(|app| app.scene2d_surface_ids_in_section(section));
        let sink = self.scene2d_sink();
        let mut resumed_animation = false;
        for id in ids {
            if let Some(state) = self.scene2d_states.get(&id) {
                let active = self.window_active;
                resumed_animation |= state.set_suspended(!active);
                if active && let Some(sink) = &sink {
                    dispatch_scene2d_inputs(
                        sink,
                        &id,
                        state.cancel_inputs(gpui_ui_kit::Scene2DLifecycleReason::Resumed),
                    );
                }
            }
        }
        if resumed_animation {
            cx.notify();
        }
    }

    fn prune_scene2d_runtime_ids(&mut self, app: &PythonAppIr) {
        let mut live = HashSet::new();
        app.collect_scene2d_ids(&mut live);
        let removed = self
            .scene2d_states
            .keys()
            .filter(|id| !live.contains(id.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        let sink = self.scene2d_sink();
        for id in &removed {
            if let Some(state) = self.scene2d_states.get(id) {
                let inputs = state.remove();
                if let Some(sink) = &sink {
                    dispatch_scene2d_inputs(sink, id, inputs);
                }
            }
        }
        for id in removed {
            self.scene2d_states.remove(&id);
            self.scene2d_errors.remove(&id);
        }
        self.scene2d_errors.retain(|id, _| live.contains(id));
    }

    fn scene2d_sink(&self) -> Option<super::python::PythonEventSink> {
        self.scene2d_event_sink.clone().or_else(|| {
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink)
        })
    }

    fn set_tick_interval(&mut self, seconds: Option<f64>) {
        let interval = seconds
            .filter(|value| value.is_finite() && *value > 0.0 && *value <= 60.0)
            .map(Duration::from_secs_f64);
        if self.tick_interval == interval {
            return;
        }
        self.tick_task.take();
        self.tick_interval = interval;
        self.tick_last_sent = None;
    }

    fn refresh_tick_task(&mut self, cx: &mut Context<Self>) {
        let should_run = self.window_active
            && self.tick_interval.is_some()
            && self.session.is_some()
            && self.app.as_ref().is_some_and(|app| {
                !app.scene2d_surface_ids_in_section(&self.current_section)
                    .is_empty()
            });
        if !should_run {
            self.tick_task.take();
            self.tick_last_sent = None;
            return;
        }
        if self.tick_task.is_some() {
            return;
        }
        let interval = self.tick_interval.expect("active tick interval");
        self.tick_last_sent = Some(Instant::now());
        self.tick_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                if this
                    .update(cx, |this, _cx| this.deliver_scene2d_tick())
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn deliver_scene2d_tick(&mut self) {
        if self.tick_in_flight.is_some() {
            return;
        }
        let Some(surface_id) = self.app.as_ref().and_then(|app| {
            app.scene2d_surface_ids_in_section(&self.current_section)
                .into_iter()
                .next()
        }) else {
            return;
        };
        let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        else {
            return;
        };
        let now = Instant::now();
        let elapsed = self
            .tick_last_sent
            .replace(now)
            .map_or_default(|last| now.saturating_duration_since(last))
            .min(Duration::from_millis(250));
        let frame = self.tick_frame.saturating_add(1);
        let payload = serde_json::json!({
            "type": "scene2d.tick",
            "tick": {
                "surface_id": surface_id,
                "elapsed_ns": elapsed.as_nanos().min(u128::from(u64::MAX)) as u64,
                "frame": frame,
            }
        });
        if let Ok(event_id) = sink.dispatch_with_id(
            surface_id,
            "scene2d.tick",
            Some("scene2d_tick".into()),
            payload,
        ) {
            self.tick_frame = frame;
            self.tick_in_flight = Some(event_id);
        }
    }

    fn clear_tick_request(&mut self, request_id: &str) -> bool {
        clear_matching_tick_request(&mut self.tick_in_flight, request_id)
    }

    fn observe_presentation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.presentation_subscription.is_some() {
            return;
        }
        self.presentation_subscription =
            Some(cx.observe_window_bounds(window, |this, window, _| {
                let bounds = window.bounds();
                this.presentation
                    .set_window_size(bounds.size.width.into(), bounds.size.height.into());
            }));
    }

    fn observe_window_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.activation_subscription.is_some() {
            return;
        }
        self.window_active = window.is_window_active();
        self.activation_subscription =
            Some(cx.observe_window_activation(window, |this, window, cx| {
                this.set_window_active(window.is_window_active(), cx);
            }));
    }

    fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        self.tick_task.take();
        self.tick_last_sent = None;
        if active {
            self.resume_scene2d_surfaces_in_section(&self.current_section.clone(), cx);
            self.refresh_tick_task(cx);
        } else {
            self.cancel_scene2d_surfaces_in_section(
                &self.current_section.clone(),
                gpui_ui_kit::Scene2DLifecycleReason::Suspended,
            );
        }
    }

    fn observe_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_handler_installed {
            return;
        }
        self.close_handler_installed = true;
        let entity = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            entity
                .update(cx, PythonIrShowcase::request_window_close)
                .unwrap_or(true)
        });
    }

    fn evaluate_window_close(&mut self) -> bool {
        if self.close_approved {
            return true;
        }
        let has_active_jobs = self.jobs.has_active_jobs();
        if !has_active_jobs && !self.close_guard {
            return true;
        }
        if has_active_jobs {
            if self.pending_confirmation.is_none() {
                if let Some(sink) = self
                    .session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink)
                {
                    let _ = sink.dispatch(
                        "window",
                        "close_requested",
                        Some("window_close_requested".into()),
                        serde_json::json!({
                            "active_jobs": true,
                            "close_guard": self.close_guard,
                        }),
                    );
                }
                self.pending_confirmation = Some(PendingConfirmation {
                    request_id: "__host_close_while_jobs_running__".into(),
                    title: "Jobs are still running".into(),
                    message: "Closing now stops this application session. Running jobs are not marked successful.".into(),
                    confirm_label: "Close anyway".into(),
                    cancel_label: "Keep running".into(),
                });
            }
            return false;
        }
        if !self.close_guard_pending {
            self.close_guard_pending = true;
            if let Some(sink) = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink)
            {
                let _ = sink.dispatch(
                    "window",
                    "close_requested",
                    Some("window_close_requested".into()),
                    serde_json::json!({
                        "active_jobs": false,
                        "close_guard": true,
                    }),
                );
            }
        }
        false
    }

    fn apply_close_guard_action(
        &mut self,
        action: &str,
        arguments: &Value,
    ) -> Result<(Value, bool), String> {
        match action {
            "window.set_close_guard" | "set_close_guard" => {
                let enabled = arguments
                    .get("enabled")
                    .or_else(|| arguments.get("close_guard"))
                    .and_then(Value::as_bool)
                    .ok_or_else(|| "set_close_guard requires boolean enabled".to_string())?;
                self.close_guard = enabled;
                if !enabled {
                    self.close_guard_pending = false;
                }
                Ok((
                    serde_json::json!({"ok": true, "close_guard": enabled}),
                    false,
                ))
            }
            "window.confirm_close" | "confirm_close" => {
                self.close_approved = true;
                self.close_guard_pending = false;
                if self
                    .pending_confirmation
                    .as_ref()
                    .is_some_and(|p| p.request_id == "__host_close_while_jobs_running__")
                {
                    self.pending_confirmation = None;
                }
                Ok((serde_json::json!({"ok": true, "confirmed": true}), true))
            }
            "window.cancel_close" | "cancel_close" => {
                self.close_guard_pending = false;
                self.close_approved = false;
                if self
                    .pending_confirmation
                    .as_ref()
                    .is_some_and(|p| p.request_id == "__host_close_while_jobs_running__")
                {
                    self.pending_confirmation = None;
                }
                Ok((serde_json::json!({"ok": true, "cancelled": true}), false))
            }
            _ => Err(format!("unknown close guard action: {action}")),
        }
    }

    fn request_window_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.evaluate_window_close() {
            return true;
        }
        cx.notify();
        false
    }

    fn start_session_updates(&mut self, cx: &mut Context<Self>) {
        let Some(wake) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::wake_handle)
        else {
            return;
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            loop {
                wake.clone().await;
                if this
                    .update(cx, |this, cx| {
                        this.drain_session(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Schedule one explicit QA-only pointer click after the first live frame.
    ///
    /// This is intentionally opt-in: it exists so a real native host session
    /// can exercise the same GPUI event path as a user click and produce the
    /// Python selection log without relying on an external automation tool.
    fn schedule_qa_pointer_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.qa_pointer_task.is_some()
            || env::var("GPUI_TOOLKIT_QA_AUTO_SELECT").ok().as_deref() != Some("1")
            || self.app.is_none()
        {
            return;
        }
        let parse_coordinate = |name: &str, default: f32| {
            env::var(name)
                .ok()
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(default)
        };
        let default_position = point(
            px(parse_coordinate("GPUI_TOOLKIT_QA_POINTER_X", 560.0)),
            px(parse_coordinate("GPUI_TOOLKIT_QA_POINTER_Y", 360.0)),
        );
        let positions = env::var("GPUI_TOOLKIT_QA_POINTER_POINTS")
            .ok()
            .into_iter()
            .flat_map(|points| {
                points
                    .split(';')
                    .filter_map(|pair| {
                        let mut values = pair.split(',');
                        let x = values.next()?.parse::<f32>().ok()?;
                        let y = values.next()?.parse::<f32>().ok()?;
                        (x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0)
                            .then(|| point(px(x), px(y)))
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let positions = if positions.is_empty() {
            vec![default_position]
        } else {
            positions
        };
        let delay = env::var("GPUI_TOOLKIT_QA_POINTER_DELAY_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .map_or_else(
                || Duration::from_millis(750),
                |value| Duration::from_millis(value.clamp(100, 30_000)),
            );
        self.qa_pointer_task = Some(cx.spawn_in(
            window,
            async move |_this, cx: &mut AsyncWindowContext| {
                cx.background_executor().timer(delay).await;
                let total = positions.len();
                let mut completed = 0;
                let mut failure = None;
                for (index, position) in positions.iter().copied().enumerate() {
                    match cx.update(|window, app| {
                        window.dispatch_event(
                            MouseDownEvent {
                                position,
                                modifiers: Modifiers::default(),
                                button: MouseButton::Left,
                                click_count: 1,
                                first_mouse: false,
                            }
                            .to_platform_input(),
                            app,
                        );
                        window.dispatch_event(
                            MouseUpEvent {
                                position,
                                modifiers: Modifiers::default(),
                                button: MouseButton::Left,
                                click_count: 1,
                            }
                            .to_platform_input(),
                            app,
                        );
                    }) {
                        Ok(()) => completed += 1,
                        Err(error) => {
                            failure = Some(error.to_string());
                            break;
                        }
                    }
                    if index + 1 < total {
                        cx.background_executor()
                            .timer(Duration::from_millis(120))
                            .await;
                    }
                }
                write_qa_json_artifact(
                    "GPUI_TOOLKIT_QA_POINTER_TRACE",
                    &match failure {
                        None => serde_json::json!({
                            "dispatch": "completed",
                            "count": completed,
                        }),
                        Some(error) => serde_json::json!({
                            "dispatch": "failed",
                            "count": completed,
                            "error": error,
                        }),
                    },
                );
            },
        ));
    }

    pub(super) fn render_sidebar(
        &mut self,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> Div {
        let app = self.app.as_ref().expect("render_sidebar called after load");
        div()
            .w(px(PYTHON_SHOWCASE_SIDEBAR_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.control_gap))
            .p(px(ds.spacing.card_padding))
            .bg(theme.surface)
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .mb(px(ds.spacing.section_gap))
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .child(
                        div()
                            .text_size(px(ds.typography.large_size))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(app.sidebar_title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .text_color(theme.text_muted)
                            .child(app.sidebar_subtitle.clone()),
                    ),
            )
            .children(app.sections.iter().map(|section| {
                let selected = section.id == self.current_section;
                let section_id = section.id.clone();
                let bg = if selected {
                    theme.accent
                } else {
                    theme.surface
                };
                let hover_bg = if selected {
                    theme.accent_hover
                } else {
                    theme.surface_hover
                };
                let text = if selected {
                    theme.text_on_accent
                } else {
                    theme.text_primary
                };

                div()
                    .id(ElementId::Name(section_id.clone().into()))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .cursor_pointer()
                    .bg(bg)
                    .hover(move |style| style.bg(hover_bg))
                    .text_color(text)
                    .child(section.label.clone())
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.select_section(section_id.clone(), cx);
                        cx.notify();
                    }))
            }))
    }

    fn render_compact_section_navigation(
        &mut self,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> Div {
        let app = self
            .app
            .as_ref()
            .expect("render_compact_section_navigation called after load");
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(ds.spacing.grid_unit))
            .p(px(ds.spacing.card_padding))
            .bg(theme.surface)
            .border_b_1()
            .border_color(theme.border)
            .children(app.sections.iter().map(|section| {
                let selected = section.id == self.current_section;
                let section_id = section.id.clone();
                let bg = if selected {
                    theme.accent
                } else {
                    theme.surface
                };
                let hover_bg = if selected {
                    theme.accent_hover
                } else {
                    theme.surface_hover
                };
                let text = if selected {
                    theme.text_on_accent
                } else {
                    theme.text_primary
                };

                div()
                    .id(ElementId::Name(section_id.clone().into()))
                    .flex_shrink_0()
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .cursor_pointer()
                    .bg(bg)
                    .hover(move |style| style.bg(hover_bg))
                    .text_color(text)
                    .child(section.label.clone())
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.select_section(section_id.clone(), cx);
                        cx.notify();
                    }))
            }))
    }

    pub(super) fn render_content(
        &mut self,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Temporarily move the app out so a section can be borrowed while the
        // renderer mutates its independent retained caches. This avoids a
        // per-frame deep clone of potentially large IR subtrees.
        let app = self.app.take().expect("render_content called after load");
        let scrollable = app.miniapp.as_ref().is_none_or(|config| config.scrollable);
        let selected_content = app
            .sections
            .iter()
            .find(|section| section.id == self.current_section)
            .or_else(|| app.sections.first())
            .map(|section| &section.content);
        // Two separate closures cannot both borrow `self` mutably, so
        // dispatch with a match instead of `map_or_else`.
        let content = match selected_content {
            Some(node) => self.render_node(node, theme, ds, cx),
            None => self.render_error("Python app did not define any sections", theme, ds),
        };
        self.app = Some(app);

        let jobs = if self.chrome_mode == HostChromeMode::Showcase {
            self.render_job_panel(theme, ds, cx)
        } else {
            None
        };
        let scroll_handle = self.content_scroll.clone();
        let persisted_scroll = self.presentation.clone();
        let content = div()
            .id("python-showcase-content")
            .flex_1()
            .h_full()
            // Automatic minimums would clamp the flexed size back up to the
            // content size and the container could never overflow to scroll.
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .p(px(ds.spacing.section_gap * 1.5))
            .child(content)
            .children(jobs);
        if scrollable {
            content
                .overflow_y_scroll()
                .track_scroll(&scroll_handle)
                .on_scroll_wheel(move |event, window, _cx| {
                    let delta = event.delta.pixel_delta(window.line_height());
                    let offset = scroll_handle.offset();
                    let max = scroll_handle.max_offset();
                    let bounds = scroll_handle.bounds();
                    let viewport = window.bounds().size;
                    let next_y = offset.y - delta.y;
                    persisted_scroll.set_scroll_y((-next_y.as_f32()).max(0.0));
                    append_qa_json_line(
                        "GPUI_TOOLKIT_QA_SCROLL_TRACE",
                        &serde_json::json!({
                            "container": "python-showcase-content",
                            "host_build": "viewport-root-1",
                            "delta": [delta.x.as_f32(), delta.y.as_f32()],
                            "offset": [offset.x.as_f32(), offset.y.as_f32()],
                            "max_offset": [max.x.as_f32(), max.y.as_f32()],
                            "bounds": [
                                bounds.size.width.as_f32(),
                                bounds.size.height.as_f32()
                            ],
                            "window": [viewport.width.as_f32(), viewport.height.as_f32()],
                        }),
                    );
                })
        } else {
            content
        }
    }

    pub fn render_node(
        &mut self,
        node: &UiNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            UiNode::Vstack(node) => {
                self.render_stack(node, StackDirection::Vertical, theme, ds, cx)
            }
            UiNode::Hstack(node) => {
                self.render_stack(node, StackDirection::Horizontal, theme, ds, cx)
            }
            UiNode::Wrap(node) => self.render_stack(node, StackDirection::Wrap, theme, ds, cx),
            UiNode::Heading(node) => self.render_heading(node, theme, ds),
            UiNode::Text(node) => self.render_text(node, theme, ds),
            UiNode::Code(node) => self.render_code(node, theme, ds),
            UiNode::SectionHeader(node) => self.render_section_header(node, theme, ds),
            UiNode::Card(node) => self.render_card(node, theme, ds, cx),
            UiNode::Form(node) => self.render_form(node, theme, ds, cx),
            UiNode::Button(node) => self.render_button(node, theme, ds, cx),
            UiNode::Badge(node) => self.render_badge(node, theme, ds),
            UiNode::Metric(node) => self.render_metric(node, theme, ds),
            UiNode::Progress(node) => self.render_progress(node, theme, ds),
            UiNode::Spinner(node) => self.render_spinner(node, theme, ds),
            UiNode::ThinkingOrb(node) => self.render_thinking_orb(node, theme, ds, cx),
            UiNode::Breadcrumbs(node) => self.render_breadcrumbs(node),
            UiNode::Alert(node) => self.render_alert(node),
            UiNode::Toast(node) => self.render_toast(node),
            UiNode::Tooltip(node) => self.render_tooltip(node, theme, ds, cx),
            UiNode::EmptyState(node) => self.render_empty_state(node, theme, ds, cx),
            UiNode::Dialog(node) => self.render_dialog(node, theme, ds, cx),
            UiNode::ConfirmDialog(node) => self.render_confirm_dialog(node, cx),
            UiNode::Menu(node) => self.render_menu(node, cx),
            UiNode::MenuBar(node) => self.render_menu_bar(node, cx),
            UiNode::ContextMenu(node) => self.render_context_menu(node, cx),
            UiNode::AppShell(node) => self.render_app_shell(node, theme, ds, cx),
            UiNode::TopNav(node) => self.render_top_nav(node),
            UiNode::MobileNav(node) => self.render_mobile_nav(node),
            UiNode::Popover(node) => self.render_popover(node, theme, ds, cx),
            UiNode::Tabs(node) => self.render_tabs(node, theme, ds, cx),
            UiNode::Stepper(node) => self.render_stepper(node, theme, ds),
            UiNode::Accordion(node) => self.render_accordion(node, theme, ds, cx),
            UiNode::ListEditor(node) => self.render_list_editor(node, theme, ds),
            UiNode::Table(node) => self.render_table(node, theme, ds, cx),
            UiNode::TableV2(node) => self.render_resource_table(node, theme, ds, cx),
            UiNode::Divider(node) => self.render_divider(node, theme),
            UiNode::Spacer(node) => self.render_spacer(node),
            UiNode::Grid(node) => self.render_grid(node, theme, ds, cx),
            UiNode::Center(node) => self.render_center(node, theme, ds, cx),
            UiNode::AspectRatio(node) => self.render_aspect_ratio(node, theme, ds, cx),
            UiNode::Resizable(node) => self.render_resizable(node, theme, ds, cx),
            UiNode::VisuallyHidden(node) => self.render_visually_hidden(node, theme, ds, cx),
            UiNode::PxChartV2(node) => self.render_resource_chart(node, theme, ds, cx),
            UiNode::Scene2D(node) => self.render_scene2d(node, theme, ds),
            UiNode::Scene3d(node) => self.render_scene3d(node, theme, ds, cx),
            UiNode::MeshPlot(node) => self.render_meshplot(node, theme, ds, cx, true),
            UiNode::CustomSlot(node) => self.render_custom_slot(node, theme, ds, cx),
            UiNode::TextInput(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::TextInput(node) => self.render_text_input(node, theme, ds, cx),
            UiNode::NumberInput(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::NumberInput(node) => self.render_number_input(node, theme, ds, cx),
            UiNode::Slider(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::Slider(node) => self.render_slider(node, theme, ds),
            UiNode::AudioPotentiometer(node) => self.render_audio_potentiometer(node),
            UiNode::AudioVerticalSlider(node) => self.render_audio_vertical_slider(node),
            UiNode::AudioVolumeKnob(node) => self.render_audio_volume_knob(node),
            UiNode::AudioHorizontalMeter(node) => self.render_audio_horizontal_meter(node),
            UiNode::AudioLevelMeter(node) => self.render_audio_level_meter(node),
            UiNode::AudioSpectrum(node) => self.render_audio_spectrum(node),
            UiNode::Select(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::Select(node) => self.render_select(node, theme, ds),
            UiNode::ColorPicker(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::ColorPicker(node) => self.render_color_picker(node, theme, ds, cx),
            UiNode::PathInput(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::PathInput(node) => self.render_path_input(node, theme, ds, cx),
            UiNode::Checkbox(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::Checkbox(node) => self.render_checkbox(node, theme, ds),
            UiNode::Toggle(node) if !node.presentation.visible => div().into_any_element(),
            UiNode::Toggle(node) => self.render_toggle(node, theme, ds),
            UiNode::DateRangeInput(node) => self.render_date_range_input(node),
            UiNode::TimeInput(node) => self.render_time_input(node),
            UiNode::DateTimeInput(node) => self.render_date_time_input(node),
            UiNode::Chat(node) => self.render_chat(node),
            UiNode::Markdown(node) => self.render_markdown(node),
            UiNode::Blockquote(node) => self.render_blockquote(node),
            UiNode::Carousel(node) => self.render_carousel(node),
            UiNode::SelectableCard(node) => self.render_selectable_card(node),
            UiNode::Citation(node) => self.render_citation(node),
            UiNode::Timestamp(node) => self.render_timestamp(node),
            UiNode::MetadataList(node) => self.render_metadata_list(node),
            UiNode::FileInput(node) => self.render_file_input(node),
            UiNode::Tokenizer(node) => self.render_tokenizer(node),
            UiNode::Field(node) => self.render_field(node, theme, ds, cx),
            UiNode::FieldStatus(node) => self.render_field_status(node),
            UiNode::Skeleton(node) => self.render_skeleton(node),
            UiNode::Lightbox(node) => self.render_lightbox(node),
            UiNode::HoverCard(node) => self.render_hover_card(node),
            UiNode::Layer(node) => self.render_layer(node, theme, ds, cx),
            UiNode::Calendar(node) => self.render_calendar(node),
            UiNode::Pagination(node) => self.render_pagination(node),
            UiNode::List(node) => self.render_list(node),
        }
    }

    fn render_color_picker(
        &mut self,
        node: &ColorPickerNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = Color::from_hex_string(&node.value).unwrap_or_else(|| Color::from_hex(0));
        self.color_picker_actions
            .insert(node.id.clone(), node.action.clone());
        let picker = self
            .color_pickers
            .entry(node.id.clone())
            .or_insert_with(|| {
                cx.new(|_| {
                    ColorPickerView::new(
                        node.label.clone().unwrap_or_else(|| node.id.clone()),
                        color,
                    )
                })
            })
            .clone();
        if !self.color_picker_subscriptions.contains_key(&node.id) {
            let id = node.id.clone();
            let subscription = cx.observe(&picker, move |this, picker, cx| {
                let Some(sink) = this
                    .session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink)
                else {
                    return;
                };
                let color = picker.read(cx).color().to_hex_string();
                let action = this.color_picker_actions.get(&id).cloned().flatten();
                let _ = sink.dispatch(
                    id.clone(),
                    "change",
                    action,
                    serde_json::json!({ "value": color }),
                );
            });
            self.color_picker_subscriptions
                .insert(node.id.clone(), subscription);
        }
        if node.disabled {
            return self.present_form_control(
                div()
                    .text_color(theme.text_muted)
                    .child("Color picker disabled")
                    .into_any_element(),
                &node.presentation,
                theme,
                ds,
            );
        }
        self.present_form_control(picker.into_any_element(), &node.presentation, theme, ds)
    }

    fn render_custom_slot(
        &mut self,
        node: &CustomSlotNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(renderer) = self.custom_slot_renderer.clone() {
            return renderer(node, theme, ds, cx);
        }
        apply_size(
            div()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(theme.border)
                .rounded(px(ds.corners.md))
                .bg(theme.surface)
                .p(px(ds.spacing.control_padding_x))
                .text_size(px(ds.typography.small_size))
                .text_color(theme.text_muted)
                .child(format!("CustomSlot {} ({})", node.id, node.slot_kind)),
            node.width,
            node.height,
        )
        .into_any_element()
    }

    fn resolve_stack_color(spec: &str, theme: &Theme) -> Option<Rgba> {
        match spec.trim().to_ascii_lowercase().as_str() {
            "background" => Some(theme.background),
            "surface" => Some(theme.surface),
            "surface_hover" => Some(theme.surface_hover),
            "muted" => Some(theme.muted),
            "accent" => Some(theme.accent),
            "border" => Some(theme.border),
            "transparent" => Some(gpui::transparent_black().into()),
            _ => Color::from_hex_string(spec).map(|color| color.to_rgba()),
        }
    }

    pub(super) fn render_stack(
        &mut self,
        node: &StackNode,
        direction: StackDirection,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gap = px(node.gap.unwrap_or(ds.spacing.control_gap));
        let mut element = div().flex().gap(gap).children(
            node.children
                .iter()
                .map(|child| self.render_node(child, theme, ds, cx)),
        );
        element = match direction {
            StackDirection::Vertical => element.flex_col(),
            StackDirection::Horizontal => element.flex_row(),
            StackDirection::Wrap => element.flex_row().flex_wrap(),
        };
        if let Some(padding) = node.padding {
            element = element.p(px(padding));
        }
        if let Some(background) = node.background.as_deref()
            && let Some(color) = Self::resolve_stack_color(background, theme)
        {
            element = element.bg(color);
        }
        if let Some(border_color) = node.border_color.as_deref()
            && let Some(color) = Self::resolve_stack_color(border_color, theme)
        {
            element = element.border_color(color);
            if node.border_width.is_none() {
                element = element.border_1();
            }
        }
        if let Some(border_width) = node.border_width
            && border_width > 0.0
        {
            let bw: AbsoluteLength = px(border_width).into();
            element.style().border_widths = EdgesRefinement {
                top: Some(bw),
                right: Some(bw),
                bottom: Some(bw),
                left: Some(bw),
            };
            if node.border_color.is_none() {
                element = element.border_color(theme.border);
            }
        }
        if let Some(corner_radius) = node.corner_radius {
            element = element.rounded(px(corner_radius));
        }
        if let Some(flex_grow) = node.flex_grow
            && flex_grow > 0.0
        {
            element = element.flex_grow(flex_grow);
        }
        apply_size(element, node.width, node.height).into_any_element()
    }

    fn render_form(
        &mut self,
        node: &FormNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut form = div().flex().flex_col().gap(px(ds.spacing.control_gap));
        // Build controls first so the summary can reference their retained focus handles
        // in the same frame while still rendering above the controls.
        let children = node
            .children
            .iter()
            .map(|child| self.render_node(child, theme, ds, cx))
            .collect::<Vec<_>>();
        if let Some(label) = &node.label {
            form = form.child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(label.clone()),
            );
        }
        if !node.errors.is_empty() {
            let mut summary = div()
                .flex()
                .flex_col()
                .gap(px(ds.spacing.grid_unit))
                .p(px(ds.spacing.control_padding_x))
                .rounded(px(ds.corners.sm))
                .bg(theme.alert_error_bg)
                .text_color(theme.error)
                .child(format!(
                    "{} validation issue{}",
                    node.errors.len(),
                    if node.errors.len() == 1 { "" } else { "s" }
                ));
            if let Some(handle) = node
                .errors
                .first()
                .and_then(|error| self.form_focus.get(&error.control_id))
                .cloned()
            {
                summary = summary.child(
                    div()
                        .id(stable_element_id(format_args!(
                            "python-form-focus-first-{}",
                            node.id
                        )))
                        .cursor_pointer()
                        .child("Focus first invalid control")
                        .on_click(move |_, window, cx| handle.focus(window, cx)),
                );
            }
            for (index, error) in node.errors.iter().enumerate() {
                let entry = div()
                    .id(stable_element_id(format_args!(
                        "python-form-error-{}-{index}",
                        node.id
                    )))
                    .cursor_pointer()
                    .child(format!("{}: {}", error.control_id, error.message));
                summary = if let Some(handle) = self.form_focus.get(&error.control_id).cloned() {
                    summary.child(entry.on_click(move |_, window, cx| handle.focus(window, cx)))
                } else {
                    summary.child(entry)
                };
            }
            form = form.child(summary);
        }
        form.children(children).into_any_element()
    }

    pub(super) fn render_heading(
        &self,
        node: &TextNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let size = match node.level.unwrap_or(1) {
            1 => ds.typography.large_size + 6.0,
            2 => ds.typography.large_size + 2.0,
            _ => ds.typography.large_size,
        };
        div()
            .text_size(px(size))
            .font_weight(FontWeight::BOLD)
            .text_color(theme.text_primary)
            .child(node.text.clone())
            .into_any_element()
    }

    pub(super) fn render_text(
        &self,
        node: &TextNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        div()
            .text_size(px(ds.typography.small_size))
            .text_color(tone_color(&node.tone, theme))
            .child(node.text.clone())
            .into_any_element()
    }

    pub(super) fn render_code(
        &self,
        node: &TextNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        div()
            .px(px(ds.spacing.control_padding_x))
            .py(px(ds.spacing.control_padding_y))
            .rounded(px(ds.corners.sm))
            .bg(theme.muted)
            .text_size(px(ds.typography.small_size))
            .text_color(theme.code_text)
            .child(node.text.clone())
            .into_any_element()
    }

    pub(super) fn render_section_header(
        &self,
        node: &SectionHeaderNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.grid_unit))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(node.title.clone()),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child(node.subtitle.clone()),
            )
            .into_any_element()
    }

    pub(super) fn render_card(
        &mut self,
        node: &CardNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut element = div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.control_gap))
            .p(px(ds.spacing.card_padding))
            .bg(theme.surface)
            .rounded(px(ds.corners.md))
            .border_1()
            .border_color(theme.border);

        if let Some(title) = &node.title {
            element = element.child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(title.clone()),
            );
        }

        apply_size(
            element.children(
                node.children
                    .iter()
                    .map(|child| self.render_node(child, theme, ds, cx)),
            ),
            node.width,
            node.height,
        )
        .into_any_element()
    }

    pub(super) fn render_button(
        &self,
        node: &ButtonNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bg = if node.selected {
            theme.accent
        } else {
            theme.surface_hover
        };
        let text = if node.disabled {
            theme.text_muted
        } else if node.selected {
            theme.text_on_accent
        } else {
            theme.text_primary
        };

        let element = apply_native_accessibility(
            div().id(ElementId::Name(
                node.id.clone().unwrap_or_else(|| node.label.clone()).into(),
            )),
            node.label.clone(),
            &AriaProps::with_role(AriaRole::Button)
                .maybe_state(node.disabled, AriaState::Disabled)
                .maybe_state(node.selected, AriaState::Pressed(true)),
        )
        .focusable()
        .px(px(ds.spacing.control_padding_x))
        .py(px(ds.spacing.control_padding_y))
        .rounded(px(ds.corners.md))
        .bg(bg)
        .text_color(text)
        .cursor_pointer()
        .child(node.label.clone())
        .when(env::var_os("GPUI_TOOLKIT_DEV_API").is_some(), |element| {
            element.relative().child(
                self.dev_bounds_element(node.id.clone().unwrap_or_else(|| node.label.clone())),
            )
        });

        if node.disabled {
            return element.into_any_element();
        }

        if let Some(section_id) = node
            .action
            .as_deref()
            .and_then(|action| action.strip_prefix("select:"))
        {
            let section_id = section_id.to_string();
            let key_section_id = section_id.clone();
            return element
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.select_section(section_id.clone(), cx);
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.select_section(key_section_id.clone(), cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .into_any_element();
        }

        if let (Some(action), Some(sink)) = (
            node.action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
        ) {
            let node_id = node
                .id
                .as_deref()
                .filter(|id| !id.is_empty())
                .map_or_else(|| node.label.clone(), str::to_owned);
            let key_sink = sink.clone();
            let key_node_id = node_id.clone();
            let key_action = action.clone();
            return element
                .on_click(move |_, _, _| {
                    let _ =
                        sink.dispatch(node_id.clone(), "click", Some(action.clone()), Value::Null);
                })
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        let _ = key_sink.dispatch(
                            key_node_id.clone(),
                            "click",
                            Some(key_action.clone()),
                            Value::Null,
                        );
                        cx.stop_propagation();
                    }
                })
                .into_any_element();
        }

        element.into_any_element()
    }

    fn render_text_input(
        &mut self,
        node: &TextInputNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = node.id.clone();
        let focus_handle = self
            .form_focus
            .entry(node.id.clone())
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let label = node.label.as_ref().map(|label| {
            if node.required {
                format!("{label} *")
            } else {
                label.clone()
            }
        });
        let mut input = Input::new(stable_element_id(format_args!("python-form-{id}")))
            .value(node.value.clone())
            .disabled(node.disabled)
            .readonly(node.read_only)
            .password(node.password)
            .focus_handle(focus_handle)
            .aria_label(label.clone().unwrap_or_else(|| id.clone()));
        if let Some(label) = label {
            input = input.label(label);
        }
        if let Some(placeholder) = &node.placeholder {
            input = input.placeholder(placeholder.clone());
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            input = input.on_text_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            input = input.on_edit_start(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "focus", action.clone(), Value::Null);
            });
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            input = input.on_edit_end(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "blur",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.commit_action.clone();
            input = input.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "commit",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.selection_action.clone();
            input = input.on_selection_change(move |selection, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "selection",
                    action.clone(),
                    serde_json::json!({
                        "start": selection.start,
                        "end": selection.end,
                        "reversed": selection.reversed,
                    }),
                );
            });
        }
        self.present_form_control(
            self.wrap_form_control(
                input.into_any_element(),
                node.validation.as_ref(),
                theme,
                ds,
            ),
            &node.presentation,
            theme,
            ds,
        )
    }

    fn render_number_input(
        &mut self,
        node: &NumberInputNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = node.id.clone();
        let focus_handle = self
            .form_focus
            .entry(node.id.clone())
            .or_insert_with(|| cx.focus_handle())
            .clone();
        if let Some(raw_value) = node.value.as_str() {
            let mut input = Input::new(stable_element_id(format_args!("python-form-{id}")))
                .value(raw_value.to_string())
                .disabled(node.disabled)
                .readonly(node.read_only)
                .focus_handle(focus_handle.clone())
                .aria_label(node.label.clone().unwrap_or_else(|| id.clone()));
            if let Some(label) = &node.label {
                input = input.label(if node.required {
                    format!("{label} *")
                } else {
                    label.clone()
                });
            }
            if let Some(sink) = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink)
            {
                let node_id = node.id.clone();
                let action = node.action.clone();
                input = input.on_text_change(move |value, _, _| {
                    let _ = sink.dispatch(
                        node_id.clone(),
                        "change",
                        action.clone(),
                        serde_json::json!({ "value": value, "intermediate": true }),
                    );
                });
            }
            if let Some(sink) = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink)
            {
                let node_id = node.id.clone();
                let action = node.commit_action.clone();
                input = input.on_change(move |value, _, _| {
                    let _ = sink.dispatch(
                        node_id.clone(),
                        "commit",
                        action.clone(),
                        serde_json::json!({ "value": value }),
                    );
                });
            }
            let control = if let Some(unit) = &node.unit {
                div()
                    .flex()
                    .items_end()
                    .gap(px(ds.spacing.control_gap))
                    .child(input)
                    .child(
                        div()
                            .pb(px(ds.spacing.control_padding_y))
                            .text_color(theme.text_muted)
                            .child(unit.clone()),
                    )
                    .into_any_element()
            } else {
                input.into_any_element()
            };
            return self.present_form_control(
                self.wrap_form_control(control, node.validation.as_ref(), theme, ds),
                &node.presentation,
                theme,
                ds,
            );
        }
        let mut input = NumberInput::new(stable_element_id(format_args!("python-form-{id}")))
            .range(
                node.minimum.unwrap_or(f64::NEG_INFINITY),
                node.maximum.unwrap_or(f64::INFINITY),
            )
            .value(node.value.as_f64().unwrap_or_default())
            .step(node.step.unwrap_or(1.0))
            .disabled(node.disabled || node.read_only)
            .focus_handle(focus_handle)
            .aria_label(node.label.clone().unwrap_or_else(|| id.clone()));
        if let Some(label) = &node.label {
            input = input.label(label.clone());
        }
        if let Some(unit) = &node.unit {
            input = input.unit(unit.clone());
        }
        if let Some(precision) = node.precision {
            input = input.decimals(precision.into());
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            input = input.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        self.present_form_control(
            self.wrap_form_control(
                input.into_any_element(),
                node.validation.as_ref(),
                theme,
                ds,
            ),
            &node.presentation,
            theme,
            ds,
        )
    }

    fn render_slider(&self, node: &SliderNode, theme: &Theme, ds: &DesignSystem) -> AnyElement {
        let id = node.id.clone();
        let mut slider = Slider::new(stable_element_id(format_args!("python-slider-{id}")))
            .range(node.minimum, node.maximum)
            .value(node.value)
            .disabled(node.disabled)
            .show_value(node.show_value)
            .aria_label(node.label.clone().unwrap_or_else(|| id.clone()));
        if let Some(label) = &node.label {
            slider = slider.label(label.clone());
        }
        if let Some(step) = node.step {
            slider = slider.step(step);
        }
        if let Some(width) = node.presentation.width {
            slider = slider.width(width);
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            slider = slider.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.commit_action.clone();
            slider = slider.on_drag_end(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "commit",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        self.present_form_control(slider.into_any_element(), &node.presentation, theme, ds)
    }

    fn render_audio_potentiometer(&self, node: &AudioControlNode) -> AnyElement {
        let size = match node.size.as_str() {
            "xs" => gpui_audio_kit::PotentiometerSize::Xs,
            "sm" => gpui_audio_kit::PotentiometerSize::Sm,
            "lg" => gpui_audio_kit::PotentiometerSize::Lg,
            _ => gpui_audio_kit::PotentiometerSize::Md,
        };
        let scale = if node.scale == "logarithmic" {
            gpui_audio_kit::AudioScale::Logarithmic
        } else {
            gpui_audio_kit::AudioScale::Linear
        };
        let mut control = Potentiometer::new(stable_element_id(format_args!(
            "python-audio-potentiometer-{}",
            node.id
        )))
        .value(node.value)
        .min(node.minimum)
        .max(node.maximum)
        .label(node.label.clone())
        .unit(node.unit.clone())
        .size(size)
        .scale(scale)
        .selected(node.selected)
        .disabled(node.disabled)
        .aria_label(
            node.aria_label
                .clone()
                .unwrap_or_else(|| node.label.clone()),
        );
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let id = node.id.clone();
            control = control.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    id.clone(),
                    "preview",
                    Some(action.clone()),
                    serde_json::json!({"value": value}),
                );
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.commit_action.clone(),
        ) {
            let id = node.id.clone();
            control = control.on_commit(move |value, _, _| {
                let _ = sink.dispatch(
                    id.clone(),
                    "commit",
                    Some(action.clone()),
                    serde_json::json!({"value": value}),
                );
            });
        }
        control.into_any_element()
    }

    fn render_audio_vertical_slider(&self, node: &AudioControlNode) -> AnyElement {
        let size = match node.size.as_str() {
            "sm" | "xs" => gpui_audio_kit::VerticalSliderSize::Sm,
            "lg" => gpui_audio_kit::VerticalSliderSize::Lg,
            _ => gpui_audio_kit::VerticalSliderSize::Md,
        };
        let scale = if node.scale == "logarithmic" {
            gpui_audio_kit::AudioScale::Logarithmic
        } else {
            gpui_audio_kit::AudioScale::Linear
        };
        let mut control = VerticalSlider::new(stable_element_id(format_args!(
            "python-audio-vertical-slider-{}",
            node.id
        )))
        .value(node.value)
        .min(node.minimum)
        .max(node.maximum)
        .label(node.label.clone())
        .unit(node.unit.clone())
        .size(size)
        .scale(scale)
        .selected(node.selected)
        .disabled(node.disabled)
        .peak(node.peak)
        .aria_label(
            node.aria_label
                .clone()
                .unwrap_or_else(|| node.label.clone()),
        );
        if node.with_ticks {
            control = control.with_ticks();
        }
        if let Some(height) = node.height {
            control = control.height(height);
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let id = node.id.clone();
            control = control.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    id.clone(),
                    "preview",
                    Some(action.clone()),
                    serde_json::json!({"value": value}),
                );
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.commit_action.clone(),
        ) {
            let id = node.id.clone();
            control = control.on_commit(move |value, _, _| {
                let _ = sink.dispatch(
                    id.clone(),
                    "commit",
                    Some(action.clone()),
                    serde_json::json!({"value": value}),
                );
            });
        }
        control.into_any_element()
    }

    fn render_audio_volume_knob(&self, node: &AudioControlNode) -> AnyElement {
        let mut control = VolumeKnob::new()
            .id(stable_element_id(format_args!(
                "python-audio-volume-knob-{}",
                node.id
            )))
            .value(node.value as f32)
            .label(node.label.clone())
            .muted(node.muted)
            .size(px(node.width.unwrap_or(80.0)))
            .aria_label(
                node.aria_label
                    .clone()
                    .unwrap_or_else(|| node.label.clone()),
            );
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let id = node.id.clone();
            control = control.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    id.clone(),
                    "preview",
                    Some(action.clone()),
                    serde_json::json!({"value": value}),
                );
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.commit_action.clone(),
        ) {
            let id = node.id.clone();
            control = control.on_commit(move |value, _, _| {
                let _ = sink.dispatch(
                    id.clone(),
                    "commit",
                    Some(action.clone()),
                    serde_json::json!({"value": value}),
                );
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.mute_action.clone(),
        ) {
            let id = node.id.clone();
            control = control.on_mute_toggle(move |muted, _, _| {
                let _ = sink.dispatch(
                    id.clone(),
                    "mute_toggle",
                    Some(action.clone()),
                    serde_json::json!({"muted": muted}),
                );
            });
        }
        control.into_any_element()
    }

    fn render_audio_horizontal_meter(&self, node: &AudioMeterNode) -> AnyElement {
        let tick_config = gpui_audio_kit::TickConfig::db_linear(-60.0, 0.0);
        let streamed = node
            .stream_id
            .as_deref()
            .and_then(|id| self.audio_frames.get(id))
            .filter(|frame| frame.frame_kind == AudioFrameKind::Meter)
            .and_then(|frame| frame.meter_levels())
            .map(|levels| {
                levels
                    .iter()
                    .map(|value| f64::from(*value))
                    .collect::<Vec<_>>()
            });
        let levels = streamed.as_deref().unwrap_or(&node.levels);
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(levels.iter().enumerate().map(|(index, level)| {
                let label = node
                    .channel_names
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("Channel {}", index + 1));
                gpui_audio_kit::render_horizontal_meter_bar(
                    label,
                    *level,
                    &tick_config,
                    gpui_audio_kit::HorizontalMeterTheme::default(),
                )
            }))
            .into_any_element()
    }

    fn render_audio_level_meter(&self, node: &AudioMeterNode) -> AnyElement {
        let stream = node
            .stream_id
            .as_deref()
            .and_then(|id| self.audio_frames.get(id))
            .filter(|frame| frame.frame_kind == AudioFrameKind::Meter);
        let streamed_levels = stream.and_then(|frame| frame.meter_levels()).map(|levels| {
            levels
                .iter()
                .map(|value| f64::from(*value))
                .collect::<Vec<_>>()
        });
        let streamed_peaks = stream.and_then(|frame| frame.meter_peaks()).map(|peaks| {
            peaks
                .iter()
                .map(|value| f64::from(*value))
                .collect::<Vec<_>>()
        });
        let levels = streamed_levels.as_deref().unwrap_or(&node.levels);
        let peaks = streamed_peaks.as_deref().unwrap_or(&node.peaks);
        div()
            .flex()
            .gap(px(8.0))
            .children(levels.iter().enumerate().map(|(index, level)| {
                let label = node
                    .channel_names
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("Channel {}", index + 1));
                let mut meter =
                    LevelMeterElement::new(*level, label).width(px(node.width.unwrap_or(16.0)));
                if let Some(peak) = peaks.get(index) {
                    meter = meter.peak(*peak);
                }
                meter
            }))
            .into_any_element()
    }

    fn render_audio_spectrum(&self, node: &AudioSpectrumNode) -> AnyElement {
        let stream = node
            .stream_id
            .as_deref()
            .and_then(|id| self.audio_frames.get(id))
            .filter(|frame| frame.frame_kind == AudioFrameKind::Spectrum);
        let magnitudes =
            stream.map_or_else(|| node.magnitudes.clone(), |frame| frame.values.clone());
        let minimum_frequency = stream
            .and_then(|frame| frame.minimum_frequency)
            .map_or(node.minimum_frequency, |value| value as f32);
        let maximum_frequency = stream
            .and_then(|frame| frame.maximum_frequency)
            .map_or(node.maximum_frequency, |value| value as f32);
        let mut spectrum = SpectrumElement::new(Arc::<[f32]>::from(magnitudes))
            .frequency_range(minimum_frequency, maximum_frequency)
            .smoothing(node.smoothing);
        if !node.previous.is_empty() {
            spectrum = spectrum.previous(Arc::<[f32]>::from(node.previous.clone()));
        }
        if let Some(height) = node.height {
            spectrum = spectrum.height(px(height));
        }
        if let Some(gap) = node.bar_gap {
            spectrum = spectrum.bar_gap(px(gap));
        }
        spectrum.into_any_element()
    }

    fn render_select(&mut self, node: &SelectNode, theme: &Theme, ds: &DesignSystem) -> AnyElement {
        let id = node.id.clone();
        // The Select widget is rebuilt every frame, so open state lives here.
        // Without the toggle handler below the trigger could never open it.
        let open_state = self.select_open.clone();
        let is_open = open_state.borrow().get(&id).copied().unwrap_or(false);
        let choices: Vec<(String, Value)> = node
            .options
            .iter()
            .map(|option| (select_wire_value(&option.value), option.value.clone()))
            .collect();
        let options = node
            .options
            .iter()
            .map(|option| {
                gpui_ui_kit::select::SelectOption::new(
                    select_wire_value(&option.value),
                    option.label.clone(),
                )
                .disabled(option.disabled)
            })
            .collect();
        let mut select = Select::new(stable_element_id(format_args!("python-form-{id}")))
            .options(options)
            .selected(select_wire_value(&node.value))
            .disabled(node.disabled)
            .aria_label(node.label.clone().unwrap_or_else(|| id.clone()))
            .is_open(is_open);
        if let Some(label) = &node.label {
            select = select.label(label.clone());
        }
        {
            let toggle_id = id.clone();
            let toggle_state = open_state.clone();
            select = select.on_toggle(move |open, window, _| {
                toggle_state.borrow_mut().insert(toggle_id.clone(), open);
                window.refresh();
            });
        };
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            // A `theme:`-prefixed action lets an in-app picker drive the
            // shell theme (mirroring the `select:` section-navigation
            // prefix). The host switches its ThemeState and still dispatches
            // the stripped action so Python app state stays in sync.
            let (apply_theme, action) = match node.action.clone() {
                Some(action) => match action.strip_prefix("theme:") {
                    Some(stripped) => (true, Some(stripped.to_string())),
                    None => (false, Some(action)),
                },
                None => (false, None),
            };
            select = select.on_change(move |value, window, app| {
                if apply_theme && let Some(variant) = python_theme_variant(value.as_ref()) {
                    app.set_global(ThemeState::with_variant(variant));
                    window.refresh();
                }
                let selected = choices
                    .iter()
                    .find(|(wire_value, _)| wire_value == value.as_ref())
                    .map_or_else(
                        || Value::String(value.to_string()),
                        |(_, value)| value.clone(),
                    );
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({ "value": selected }),
                );
            });
        }
        self.present_form_control(
            self.wrap_form_control(select.into_any_element(), None, theme, ds),
            &node.presentation,
            theme,
            ds,
        )
    }

    fn render_path_input(
        &self,
        node: &PathInputNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = node.id.clone();
        let label = node.label.as_ref().map(|label| {
            if node.required {
                format!("{label} *")
            } else {
                label.clone()
            }
        });
        let mut input = Input::new(stable_element_id(format_args!("python-path-{id}")))
            .value(node.value.clone())
            .disabled(node.disabled)
            .readonly(node.read_only)
            .aria_label(label.clone().unwrap_or_else(|| id.clone()));
        if let Some(label) = label {
            input = input.label(label);
        }
        if let Some(placeholder) = &node.placeholder {
            input = input.placeholder(placeholder.clone());
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            let mode = node.mode.clone();
            let filters = node.filters.clone();
            let must_exist = node.must_exist;
            input = input.on_text_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    path_event_payload(Path::new(&value), &mode, &filters, must_exist, "manual"),
                );
            });
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.commit_action.clone();
            let mode = node.mode.clone();
            let filters = node.filters.clone();
            let must_exist = node.must_exist;
            input = input.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "commit",
                    action.clone(),
                    path_event_payload(Path::new(value), &mode, &filters, must_exist, "manual"),
                );
            });
        }

        let mut row = div()
            .flex()
            .items_end()
            .gap(px(ds.spacing.control_gap))
            .child(input);
        if !node.disabled {
            let node_id = node.id.clone();
            let mode = node.mode.clone();
            let action = node.action.clone();
            let filters = node.filters.clone();
            let must_exist = node.must_exist;
            let initial_path = node.value.clone();
            let sink = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink);
            row = row.child(
                div()
                    .id(stable_element_id(format_args!(
                        "python-path-browse-{node_id}"
                    )))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .bg(theme.surface_hover)
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .child("Browse…")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let Some(sink) = sink.clone() else { return };
                        let picked_mode = mode.clone();
                        let picked_filters = filters.clone();
                        let picked_node_id = node_id.clone();
                        let picked_action = action.clone();
                        let picked_initial_path = initial_path.clone();
                        let receiver = if picked_mode == "save_file" {
                            let initial = PathBuf::from(&picked_initial_path);
                            let directory = if initial.is_dir() {
                                initial
                            } else {
                                initial
                                    .parent()
                                    .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
                            };
                            let suggested_name = Path::new(&picked_initial_path)
                                .file_name()
                                .and_then(|name| name.to_str());
                            cx.prompt_for_new_path(&directory, suggested_name)
                        } else {
                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                files: picked_mode == "open_file",
                                directories: picked_mode == "directory",
                                multiple: false,
                                prompt: None,
                                initial_directory: Path::new(&picked_initial_path)
                                    .parent()
                                    .filter(|path| path.is_dir())
                                    .map(Path::to_path_buf),
                                extensions: picked_filters
                                    .iter()
                                    .flat_map(|filter| filter.extensions.iter())
                                    .map(|extension| {
                                        SharedString::from(extension.trim_start_matches('.'))
                                    })
                                    .collect(),
                            });
                            cx.spawn(async move |_, _| {
                                let payload = match receiver.await {
                                    Ok(Ok(Some(paths))) => paths.first().map_or_else(
                                        || serde_json::json!({"cancelled": true}),
                                        |path| {
                                            path_event_payload(
                                                path,
                                                &picked_mode,
                                                &picked_filters,
                                                must_exist,
                                                "browse",
                                            )
                                        },
                                    ),
                                    Ok(Ok(None)) => serde_json::json!({"cancelled": true}),
                                    Ok(Err(error)) => {
                                        serde_json::json!({"error": error.to_string()})
                                    }
                                    Err(error) => serde_json::json!({"error": error.to_string()}),
                                };
                                let event = if payload.get("valid") == Some(&Value::Bool(false)) {
                                    "browse_rejected"
                                } else if payload.get("cancelled") == Some(&Value::Bool(true)) {
                                    "browse_cancelled"
                                } else {
                                    "change"
                                };
                                let _ =
                                    sink.dispatch(picked_node_id, event, picked_action, payload);
                            })
                            .detach();
                            return;
                        };
                        cx.spawn(async move |_, _| {
                            let payload = match receiver.await {
                                Ok(Ok(Some(path))) => path_event_payload(
                                    &path,
                                    &picked_mode,
                                    &picked_filters,
                                    must_exist,
                                    "browse",
                                ),
                                Ok(Ok(None)) => serde_json::json!({"cancelled": true}),
                                Ok(Err(error)) => serde_json::json!({"error": error.to_string()}),
                                Err(error) => serde_json::json!({"error": error.to_string()}),
                            };
                            let event = if payload.get("valid") == Some(&Value::Bool(false)) {
                                "browse_rejected"
                            } else if payload.get("cancelled") == Some(&Value::Bool(true)) {
                                "browse_cancelled"
                            } else {
                                "change"
                            };
                            let _ = sink.dispatch(picked_node_id, event, picked_action, payload);
                        })
                        .detach();
                    })),
            );
        }

        let mut field = div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.grid_unit))
            .child(row);
        if !node.recent_values.is_empty() {
            let action = node.action.clone();
            let node_id = node.id.clone();
            let sink = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink);
            field = field.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(ds.spacing.grid_unit))
                    .children(node.recent_values.iter().enumerate().map(|(index, path)| {
                        let path = path.clone();
                        let sink = sink.clone();
                        let action = action.clone();
                        let node_id = node_id.clone();
                        div()
                            .id(stable_element_id(format_args!(
                                "python-path-recent-{node_id}-{index}"
                            )))
                            .px(px(ds.spacing.grid_unit))
                            .py(px(ds.spacing.grid_unit / 2.0))
                            .rounded(px(ds.corners.sm))
                            .bg(theme.surface_hover)
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .child(path.clone())
                            .on_click(move |_, _, _| {
                                if let Some(sink) = &sink {
                                    let _ = sink.dispatch(
                                        node_id.clone(),
                                        "change",
                                        action.clone(),
                                        serde_json::json!({"value": path, "source": "recent"}),
                                    );
                                }
                            })
                    })),
            );
        }
        self.present_form_control(
            self.wrap_form_control(
                field.into_any_element(),
                node.validation.as_ref(),
                theme,
                ds,
            ),
            &node.presentation,
            theme,
            ds,
        )
    }

    fn render_checkbox(
        &self,
        node: &BooleanInputNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let mut checkbox =
            Checkbox::new(stable_element_id(format_args!("python-form-{}", node.id)))
                .checked(node.value)
                .indeterminate(node.indeterminate)
                .label(node.label.clone())
                .disabled(node.disabled)
                .aria_label(node.label.clone());
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            checkbox = checkbox.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        self.present_form_control(checkbox.into_any_element(), &node.presentation, theme, ds)
    }

    fn render_toggle(
        &self,
        node: &BooleanInputNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let mut toggle = Toggle::new(stable_element_id(format_args!("python-form-{}", node.id)))
            .checked(node.value)
            .label(node.label.clone())
            .disabled(node.disabled)
            .aria_label(node.label.clone());
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            toggle = toggle.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({ "value": value }),
                );
            });
        }
        self.present_form_control(toggle.into_any_element(), &node.presentation, theme, ds)
    }

    fn wrap_form_control(
        &self,
        control: AnyElement,
        validation: Option<&gpui_python_runtime::ui_ir::ValidationState>,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let mut field = div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.grid_unit))
            .child(control);
        if let Some(validation) = validation {
            let color = if validation.severity.eq_ignore_ascii_case("error") {
                theme.error
            } else {
                theme.text_muted
            };
            field = field.child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(color)
                    .child(validation.message.clone()),
            );
        }
        field.into_any_element()
    }

    fn present_form_control(
        &self,
        control: AnyElement,
        presentation: &gpui_python_runtime::ui_ir::FormControlProps,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let mut field = div().flex().flex_col().gap(px(ds.spacing.grid_unit));
        if let Some(width) = presentation.width {
            field = field.w(px(width));
        }
        field = field.child(control);
        if let Some(help) = &presentation.help {
            field = field.child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_muted)
                    .child(help.clone()),
            );
        }
        field.into_any_element()
    }

    fn render_job_panel(
        &mut self,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut jobs = self.jobs.iter().cloned().collect::<Vec<_>>();
        jobs.sort_by(|left, right| left.id.cmp(&right.id));
        if jobs.is_empty() {
            return None;
        }

        let filter_label = match self.job_log_filter {
            None => "All",
            Some(LogSeverity::Error) => "Errors",
            Some(LogSeverity::Warn) => "Warnings",
            Some(LogSeverity::Info) => "Info",
            Some(LogSeverity::Debug) => "Debug",
            Some(LogSeverity::Trace) => "Trace",
        };
        let filter_button = |label: &'static str, filter: Option<LogSeverity>| {
            let selected = self.job_log_filter == filter;
            div()
                .id(stable_element_id(format_args!(
                    "python-job-log-filter-{label}"
                )))
                .px(px(ds.spacing.grid_unit))
                .py(px(ds.spacing.grid_unit / 2.0))
                .rounded(px(ds.corners.sm))
                .bg(if selected {
                    theme.accent
                } else {
                    theme.surface_hover
                })
                .text_color(if selected {
                    theme.text_on_accent
                } else {
                    theme.text_secondary
                })
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.job_log_filter.clone_from(&filter);
                    cx.notify();
                }))
        };

        Some(
            div()
                .mt(px(ds.spacing.section_gap))
                .p(px(ds.spacing.card_padding))
                .flex()
                .flex_col()
                .gap(px(ds.spacing.control_gap))
                .bg(theme.surface)
                .rounded(px(ds.corners.md))
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child("Simulation jobs"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(ds.spacing.grid_unit))
                                .text_size(px(ds.typography.small_size))
                                .text_color(theme.text_muted)
                                .child(format!("Log filter: {filter_label}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(ds.spacing.grid_unit))
                        .child(filter_button("All", None))
                        .child(filter_button("Errors", Some(LogSeverity::Error)))
                        .child(filter_button("Warnings", Some(LogSeverity::Warn)))
                        .child(filter_button("Info", Some(LogSeverity::Info))),
                )
                .children(jobs.into_iter().map(|job| {
                    let status = job
                        .message
                        .clone()
                        .unwrap_or_else(|| format!("{:?}", job.state).to_lowercase());
                    let progress = match (job.completed, job.total) {
                        (Some(completed), Some(total)) if total > 0 => {
                            format!("{completed} / {total}")
                        }
                        _ => "working…".into(),
                    };
                    let cancel = !job.state.is_terminal() && job.state != JobState::Cancelling;
                    let job_id = job.id.clone();
                    let is_paused = self.paused_job_logs.contains_key(&job.id);
                    let visible_logs = self
                        .paused_job_logs
                        .get(&job.id)
                        .cloned()
                        .unwrap_or_else(|| job.logs().cloned().collect::<Vec<_>>());
                    let visible_logs = visible_logs
                        .into_iter()
                        .filter(|line| {
                            self.job_log_filter
                                .as_ref()
                                .is_none_or(|filter| line.severity == *filter)
                        })
                        .collect::<Vec<_>>();
                    let copied_logs = visible_logs
                        .iter()
                        .map(|line| format!("[{:?}] {}", line.severity, line.message))
                        .collect::<Vec<_>>()
                        .join("\n");
                    let log_scroll = self
                        .job_log_scrolls
                        .entry(job_id.clone())
                        .or_default()
                        .clone();
                    if !is_paused {
                        log_scroll.scroll_to_bottom();
                    }
                    let log_lines = visible_logs.clone();
                    let log_text_size = ds.typography.small_size;
                    let log_error = theme.error;
                    let log_text = theme.text_muted;
                    let pause_job_id = job_id.clone();
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .gap(px(ds.spacing.grid_unit))
                        .p(px(ds.spacing.control_padding_y))
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child(job.id.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(ds.typography.small_size))
                                        .text_color(theme.text_secondary)
                                        .child(progress),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(ds.typography.small_size))
                                .text_color(theme.text_secondary)
                                .child(status),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(ds.spacing.grid_unit))
                                .child(
                                    div()
                                        .id(stable_element_id(format_args!(
                                            "python-job-log-pause-{job_id}"
                                        )))
                                        .px(px(ds.spacing.grid_unit))
                                        .py(px(ds.spacing.grid_unit / 2.0))
                                        .rounded(px(ds.corners.sm))
                                        .bg(theme.surface_hover)
                                        .text_color(theme.text_secondary)
                                        .cursor_pointer()
                                        .child(if is_paused { "Follow tail" } else { "Pause" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.paused_job_logs.remove(&pause_job_id).is_none()
                                                && let Some(job) = this.jobs.get(&pause_job_id)
                                            {
                                                this.paused_job_logs.insert(
                                                    pause_job_id.clone(),
                                                    job.logs().cloned().collect(),
                                                );
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child({
                                    let copied_logs = copied_logs.clone();
                                    div()
                                        .id(stable_element_id(format_args!(
                                            "python-job-log-copy-{}",
                                            job.id
                                        )))
                                        .px(px(ds.spacing.grid_unit))
                                        .py(px(ds.spacing.grid_unit / 2.0))
                                        .rounded(px(ds.corners.sm))
                                        .bg(theme.surface_hover)
                                        .text_color(theme.text_secondary)
                                        .cursor_pointer()
                                        .child("Copy")
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copied_logs.clone(),
                                            ));
                                        })
                                })
                                .child({
                                    let job_id = job.id.clone();
                                    div()
                                        .id(stable_element_id(format_args!(
                                            "python-job-log-clear-{job_id}"
                                        )))
                                        .px(px(ds.spacing.grid_unit))
                                        .py(px(ds.spacing.grid_unit / 2.0))
                                        .rounded(px(ds.corners.sm))
                                        .bg(theme.surface_hover)
                                        .text_color(theme.text_secondary)
                                        .cursor_pointer()
                                        .child("Clear")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Err(error) = this.jobs.clear_logs(&job_id) {
                                                this.load_error = Some(error.to_string());
                                            }
                                            this.paused_job_logs.remove(&job_id);
                                            cx.notify();
                                        }))
                                })
                                .child({
                                    let copied_logs = copied_logs.clone();
                                    div()
                                        .id(stable_element_id(format_args!(
                                            "python-job-log-export-{}",
                                            job.id
                                        )))
                                        .px(px(ds.spacing.grid_unit))
                                        .py(px(ds.spacing.grid_unit / 2.0))
                                        .rounded(px(ds.corners.sm))
                                        .bg(theme.surface_hover)
                                        .text_color(theme.text_secondary)
                                        .cursor_pointer()
                                        .child("Export…")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            let receiver = cx.prompt_for_new_path(
                                                Path::new("."),
                                                Some("simulation-job.log"),
                                            );
                                            let copied_logs = copied_logs.clone();
                                            cx.spawn(async move |_, _| {
                                                if let Ok(Ok(Some(path))) = receiver.await {
                                                    std::thread::spawn(move || {
                                                        let _ = std::fs::write(path, copied_logs);
                                                    });
                                                }
                                            })
                                            .detach();
                                        }))
                                }),
                        )
                        .child(
                            uniform_list(
                                stable_element_id(format_args!("python-job-log-lines-{job_id}")),
                                log_lines.len(),
                                move |range, _, _| {
                                    range
                                        .map(|index| {
                                            let line = &log_lines[index];
                                            div()
                                                .h(px(20.0))
                                                .text_size(px(log_text_size))
                                                .text_color(
                                                    if matches!(line.severity, LogSeverity::Error) {
                                                        log_error
                                                    } else {
                                                        log_text
                                                    },
                                                )
                                                .child(line.message.clone())
                                        })
                                        .collect::<Vec<_>>()
                                },
                            )
                            .h(px(180.0))
                            .w_full()
                            .track_scroll(&log_scroll),
                        );
                    if cancel {
                        row = row.child(
                            div()
                                .id(stable_element_id(format_args!("python-cancel-{job_id}")))
                                .self_start()
                                .px(px(ds.spacing.control_padding_x))
                                .py(px(ds.spacing.grid_unit))
                                .rounded(px(ds.corners.sm))
                                .bg(theme.alert_error_bg)
                                .text_color(theme.error)
                                .cursor_pointer()
                                .child("Cancel")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(session) = &this.session {
                                        if let Err(error) = session.send(&HostMessage::Cancel {
                                            request_id: job_id.clone(),
                                        }) {
                                            this.load_error = Some(error.to_string());
                                        } else if let Err(error) = this.jobs.update(JobUpdate {
                                            id: job_id.clone(),
                                            state: JobState::Cancelling,
                                            completed: None,
                                            total: None,
                                            message: Some("Cancellation requested".into()),
                                        }) {
                                            this.load_error = Some(error.to_string());
                                        }
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                    row
                }))
                .into_any_element(),
        )
    }

    pub(super) fn render_badge(
        &self,
        node: &BadgeNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let (bg, text) = badge_colors(&node.tone, theme);
        div()
            .px(px(ds.spacing.control_padding_x))
            .py(px(ds.spacing.grid_unit))
            .rounded(px(ds.corners.sm))
            .bg(bg)
            .text_color(text)
            .text_size(px(ds.typography.small_size))
            .child(node.label.clone())
            .into_any_element()
    }

    pub(super) fn render_metric(
        &self,
        node: &gpui_python_runtime::ui_ir::MetricNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        div()
            .w(px(180.0))
            .p(px(ds.spacing.card_padding))
            .bg(theme.surface)
            .rounded(px(ds.corners.md))
            .border_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap(px(ds.spacing.grid_unit))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(node.value.clone()),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_muted)
                    .child(node.label.clone()),
            )
            .into_any_element()
    }

    pub(super) fn render_progress(
        &self,
        node: &ProgressNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let value = node.value.clamp(0.0, 1.0);
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.grid_unit))
            .children(node.label.as_ref().map(|label| {
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child(label.clone())
            }))
            .child(
                div()
                    .w(px(260.0))
                    .h(px(8.0))
                    .rounded(px(4.0))
                    .bg(theme.muted)
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(260.0 * value))
                            .h_full()
                            .rounded(px(4.0))
                            .bg(theme.accent),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_spinner(
        &self,
        node: &SpinnerNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let size = if ds.typography.small_size >= 14.0 {
            SpinnerSize::Md
        } else {
            SpinnerSize::Sm
        };
        let mut spinner = Spinner::new().size(size).color(theme.accent);
        if let Some(label) = &node.label {
            spinner = spinner.label(label.clone());
        }
        spinner.build_with_theme(theme).into_any_element()
    }

    fn render_thinking_orb(
        &mut self,
        node: &ThinkingOrbNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Ok(state) = node.state.parse::<OrbState>() else {
            return self.render_error(
                &format!("Invalid thinking orb state {:?}", node.state),
                theme,
                ds,
            );
        };
        let color = match Color::from_hex_string(&node.dot_color) {
            Some(color) => color.to_rgba(),
            None => {
                return self.render_error(
                    &format!("Invalid thinking orb color {:?}", node.dot_color),
                    theme,
                    ds,
                );
            }
        };
        let preset_size = if node.size <= 40.0 {
            OrbSize::Px20
        } else {
            OrbSize::Px64
        };
        let resolved = thinking_orb_presets::resolve_preset(state, preset_size);
        let base_count =
            thinking_orb_engine::frame(resolved.mode, f64::from(node.size), 0.0, &resolved.opts)
                .dots
                .len()
                .max(1);
        let count_scale = f64::from(node.points_per_sphere) / base_count as f64;
        let size = px(node.size);

        if self
            .thinking_orbs
            .get(&node.id)
            .is_none_or(|(current_state, _)| *current_state != state)
        {
            let aria_label = node.aria_label.clone();
            let speed = node.speed;
            let dot_scale = node.dot_scale;
            let paused = node.paused;
            let entity = cx.new(move |cx| {
                let mut orb = ThinkingOrb::new(state, size, cx)
                    .speed(speed)
                    .count_scale(count_scale)
                    .dot_scale(dot_scale)
                    .dot_color(color)
                    .paused(paused);
                if let Some(label) = aria_label {
                    orb = orb.aria_label(label);
                }
                orb
            });
            self.thinking_orbs.insert(node.id.clone(), (state, entity));
        }

        let orb = self
            .thinking_orbs
            .get(&node.id)
            .expect("thinking orb cache populated")
            .1
            .clone();
        orb.update(cx, |orb, cx| {
            orb.set_size(size, cx);
            orb.set_speed(node.speed, cx);
            orb.set_count_scale(count_scale, cx);
            orb.set_dot_scale(node.dot_scale, cx);
            orb.set_dot_color(color, cx);
            orb.set_paused(node.paused, cx);
        });

        div().w(size).h(size).child(orb).into_any_element()
    }

    fn render_breadcrumbs(&self, node: &BreadcrumbsNode) -> AnyElement {
        let separator = match node.separator.as_str() {
            "chevron" => BreadcrumbSeparator::Chevron,
            "dot" => BreadcrumbSeparator::Dot,
            _ => BreadcrumbSeparator::Slash,
        };
        let items = node
            .items
            .iter()
            .map(|source| {
                let mut item = BreadcrumbItem::new(source.id.clone(), source.label.clone());
                if let Some(icon) = &source.icon {
                    item = item.icon(icon.clone());
                }
                if let Some(href) = &source.href {
                    item = item.href(href.clone());
                }
                item
            })
            .collect();
        let mut breadcrumbs = Breadcrumbs::new().items(items).separator(separator);
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            breadcrumbs = breadcrumbs.on_click(move |item_id, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    Some(action.clone()),
                    serde_json::json!({"item_id": item_id.as_ref()}),
                );
            });
        }
        breadcrumbs.into_any_element()
    }

    fn render_alert(&self, node: &AlertNode) -> AnyElement {
        let variant = match node.variant.as_str() {
            "success" => AlertVariant::Success,
            "warning" => AlertVariant::Warning,
            "error" => AlertVariant::Error,
            _ => AlertVariant::Info,
        };
        let mut alert = Alert::new(
            stable_element_id(format_args!("python-alert-{}", node.id)),
            node.message.clone(),
        )
        .variant(variant)
        .closeable(node.closeable);
        if let Some(title) = &node.title {
            alert = alert.title(title.clone());
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            alert = alert.on_close(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "close", Some(action.clone()), Value::Null);
            });
        }
        alert.into_any_element()
    }

    fn render_toast(&self, node: &ToastNode) -> AnyElement {
        let variant = match node.variant.as_str() {
            "success" => ToastVariant::Success,
            "warning" => ToastVariant::Warning,
            "error" => ToastVariant::Error,
            _ => ToastVariant::Info,
        };
        let mut toast = Toast::new(
            stable_element_id(format_args!("python-toast-{}", node.id)),
            node.message.clone(),
        )
        .variant(variant)
        .closeable(node.closeable)
        .duration_secs(node.duration_secs);
        if let Some(title) = &node.title {
            toast = toast.title(title.clone());
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            toast = toast.on_close(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "close", Some(action.clone()), Value::Null);
            });
        }
        toast.into_any_element()
    }

    fn render_tooltip(
        &mut self,
        node: &TooltipNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let placement = match node.placement.as_str() {
            "bottom" => TooltipPlacement::Bottom,
            "left" => TooltipPlacement::Left,
            "right" => TooltipPlacement::Right,
            _ => TooltipPlacement::Top,
        };
        let mut tooltip = WithTooltip::new(
            self.render_node(&node.child, theme, ds, cx),
            node.content.clone(),
        )
        .id(stable_element_id(format_args!(
            "python-tooltip-{}",
            node.id
        )))
        .placement(placement)
        .delay(node.delay_ms);
        if let Some(show) = node.show {
            tooltip = tooltip.show(show);
        }
        tooltip.into_any_element()
    }

    fn render_empty_state(
        &mut self,
        node: &EmptyStateNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut empty = EmptyState::new(node.title.clone());
        if let Some(description) = &node.description {
            empty = empty.description(description.clone());
        }
        if let Some(icon) = &node.icon {
            empty = empty.icon(icon.clone());
        }
        if let Some(action) = &node.action {
            empty = empty.action(self.render_node(action, theme, ds, cx));
        }
        empty.into_any_element()
    }

    fn render_dialog(
        &mut self,
        node: &DialogNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = match node.size.as_str() {
            "sm" => DialogSize::Sm,
            "lg" => DialogSize::Lg,
            "xl" => DialogSize::Xl,
            "full" => DialogSize::Full,
            _ => DialogSize::Md,
        };
        let content = div().flex().flex_col().children(
            node.content
                .iter()
                .map(|child| self.render_node(child, theme, ds, cx)),
        );
        let footer = div()
            .flex()
            .items_center()
            .gap(px(ds.spacing.control_gap))
            .children(
                node.footer
                    .iter()
                    .map(|child| self.render_node(child, theme, ds, cx)),
            );
        let mut dialog = Dialog::new(stable_element_id(format_args!("python-dialog-{}", node.id)))
            .size(size)
            .content(content)
            .footer(footer)
            .show_close_button(node.show_close_button)
            .close_on_backdrop(node.close_on_backdrop);
        if let Some(title) = &node.title {
            dialog = dialog.title(title.clone());
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.close_action.clone(),
        ) {
            let node_id = node.id.clone();
            dialog = dialog.on_close(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "close", Some(action.clone()), Value::Null);
            });
        }
        dialog.into_any_element()
    }

    fn render_confirm_dialog(
        &self,
        node: &ConfirmDialogNode,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let variant = match node.variant.as_str() {
            "destructive" => ConfirmDialogVariant::Destructive,
            "warning" => ConfirmDialogVariant::Warning,
            _ => ConfirmDialogVariant::Default,
        };
        let mut dialog = ConfirmDialog::new(stable_element_id(format_args!(
            "python-confirm-dialog-{}",
            node.id
        )))
        .message(node.message.clone())
        .variant(variant)
        .confirm_label(node.confirm_label.clone())
        .cancel_label(node.cancel_label.clone())
        .focus_handle(cx.focus_handle());
        if let Some(title) = &node.title {
            dialog = dialog.title(title.clone());
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.confirm_action.clone(),
        ) {
            let node_id = node.id.clone();
            dialog = dialog.on_confirm(move |_, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "confirm",
                    Some(action.clone()),
                    Value::Null,
                );
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.cancel_action.clone(),
        ) {
            let node_id = node.id.clone();
            dialog = dialog.on_cancel(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "cancel", Some(action.clone()), Value::Null);
            });
        }
        dialog.into_any_element()
    }

    fn menu_items(items: &[MenuItemNode]) -> Vec<MenuItem> {
        items
            .iter()
            .map(|item| {
                if item.separator {
                    return MenuItem::separator();
                }
                let mut rendered = if item.checkbox {
                    MenuItem::checkbox(item.id.clone(), item.label.clone(), item.checked)
                } else {
                    MenuItem::new(item.id.clone(), item.label.clone())
                }
                .disabled(item.disabled);
                if let Some(shortcut) = &item.shortcut {
                    rendered = rendered.with_shortcut(shortcut.clone());
                }
                if item.danger {
                    rendered = rendered.danger();
                }
                if !item.children.is_empty() {
                    rendered = rendered.with_children(Self::menu_items(&item.children));
                }
                rendered
            })
            .collect()
    }

    fn render_context_menu(&self, node: &ContextMenuNode, cx: &mut Context<Self>) -> AnyElement {
        let mut menu = ContextMenu::new(
            stable_element_id(format_args!("python-context-menu-{}", node.id)),
            Self::menu_items(&node.items),
        )
        .position(point(px(node.position[0]), px(node.position[1])))
        .min_width(px(node.min_width));
        menu = menu.focus_handle(cx.focus_handle());
        if let Some(index) = node.focused_index {
            menu = menu.focused_index(index);
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            menu = menu.on_select(move |item_id, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "select",
                    Some(action.clone()),
                    serde_json::json!({"item_id": item_id.as_ref()}),
                );
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.close_action.clone(),
        ) {
            let node_id = node.id.clone();
            menu = menu.on_close(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "close", Some(action.clone()), Value::Null);
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.focus_action.clone(),
        ) {
            let node_id = node.id.clone();
            menu = menu.on_focus_change(move |index, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "focus",
                    Some(action.clone()),
                    serde_json::json!({"index": index}),
                );
            });
        }
        menu.into_any_element()
    }

    fn render_menu(&self, node: &MenuNode, cx: &mut Context<Self>) -> AnyElement {
        let mut menu = Menu::new(
            stable_element_id(format_args!("python-menu-{}", node.id)),
            Self::menu_items(&node.items),
        )
        .min_width(px(node.min_width))
        .focus_handle(cx.focus_handle());
        if let Some(index) = node.focused_index {
            menu = menu.focused_index(index);
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            menu = menu.on_select(move |item_id, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "select",
                    Some(action.clone()),
                    serde_json::json!({"item_id": item_id.as_ref()}),
                );
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.close_action.clone(),
        ) {
            let node_id = node.id.clone();
            menu = menu.on_close(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "close", Some(action.clone()), Value::Null);
            });
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.focus_action.clone(),
        ) {
            let node_id = node.id.clone();
            menu = menu.on_focus_change(move |index, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "focus",
                    Some(action.clone()),
                    serde_json::json!({"index": index}),
                );
            });
        }
        menu.into_any_element()
    }

    fn render_menu_bar(&self, node: &MenuBarNode, cx: &mut Context<Self>) -> AnyElement {
        let bar_items = node
            .items
            .iter()
            .map(|item| {
                MenuBarItem::new(item.id.clone(), item.label.clone())
                    .with_items(Self::menu_items(&item.items))
            })
            .collect();
        let mut bar = MenuBar::new(bar_items).active_menu(node.active_menu.clone().map(Into::into));
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.toggle_action.clone(),
        ) {
            let node_id = node.id.clone();
            bar = bar.on_menu_toggle(move |menu_id, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "toggle",
                    Some(action.clone()),
                    serde_json::json!({"menu_id": menu_id.map(std::convert::AsRef::as_ref)}),
                );
            });
        }
        let mut rendered = div().relative().child(bar);
        if let Some(active_id) = &node.active_menu
            && let Some(active) = node.items.iter().find(|item| &item.id == active_id)
        {
            let mut menu = Menu::new(
                stable_element_id(format_args!("python-menu-bar-{}-{active_id}", node.id)),
                Self::menu_items(&active.items),
            )
            .focus_handle(cx.focus_handle());
            if let (Some(sink), Some(action)) = (
                self.session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink),
                node.action.clone(),
            ) {
                let node_id = node.id.clone();
                menu = menu.on_select(move |item_id, _, _| {
                    let _ = sink.dispatch(
                        node_id.clone(),
                        "select",
                        Some(action.clone()),
                        serde_json::json!({"item_id": item_id.as_ref()}),
                    );
                });
            }
            if let (Some(sink), Some(action)) = (
                self.session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink),
                node.toggle_action.clone(),
            ) {
                let node_id = node.id.clone();
                menu = menu.on_close(move |_, _| {
                    let _ = sink.dispatch(
                        node_id.clone(),
                        "toggle",
                        Some(action.clone()),
                        serde_json::json!({"menu_id": Value::Null}),
                    );
                });
            }
            rendered = rendered.child(div().absolute().top_full().left_0().mt_1().child(menu));
        }
        rendered.into_any_element()
    }

    fn render_app_shell(
        &mut self,
        node: &AppShellNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on_right = matches!(
            node.sidebar_side,
            gpui_python_runtime::ui_ir::AppShellSidebarSide::Right
        );
        let mut shell = AppShell::new(stable_element_id(format_args!(
            "python-app-shell-{}",
            node.id
        )))
        .sidebar_side(if on_right {
            AppShellSidebarSide::Right
        } else {
            AppShellSidebarSide::Left
        });
        if let Some(header) = &node.header {
            shell = shell.header(self.render_node(header, theme, ds, cx));
        }
        if let Some(sidebar) = &node.sidebar {
            shell = shell.sidebar(self.render_node(sidebar, theme, ds, cx));
        }
        if let Some(content) = &node.content {
            shell = shell.content(self.render_node(content, theme, ds, cx));
        }
        if let Some(footer) = &node.footer {
            shell = shell.footer(self.render_node(footer, theme, ds, cx));
        }
        shell.into_any_element()
    }

    fn render_top_nav(&self, node: &TopNavNode) -> AnyElement {
        let mut nav = TopNav::new(stable_element_id(format_args!(
            "python-top-nav-{}",
            node.id
        )));
        if let Some(brand) = &node.brand {
            nav = nav.brand(div().child(brand.clone()));
        }
        for item in &node.items {
            let mut nav_item = TopNavItem::new(item.id.clone(), item.label.clone())
                .active(item.active)
                .disabled(item.disabled);
            if let (Some(sink), Some(action)) = (
                self.session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink),
                node.action.clone(),
            ) {
                let node_id = node.id.clone();
                let item_id = item.id.clone();
                nav_item = nav_item.on_click(move |_, _| {
                    let _ = sink.dispatch(
                        node_id.clone(),
                        "select",
                        Some(action.clone()),
                        serde_json::json!({"item_id": item_id}),
                    );
                });
            }
            nav = nav.item(nav_item);
        }
        nav.into_any_element()
    }

    fn render_mobile_nav(&self, node: &MobileNavNode) -> AnyElement {
        let mut nav = MobileNav::new(stable_element_id(format_args!(
            "python-mobile-nav-{}",
            node.id
        )));
        for item in &node.items {
            let mut tab = MobileNavItem::new(item.id.clone(), item.label.clone());
            if let Some(icon) = &item.icon {
                tab = tab.icon(icon.clone());
            }
            nav = nav.item(tab);
        }
        if let Some(selected) = &node.selected {
            nav = nav.selected(selected.clone());
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            nav = nav.on_select(move |tab_id, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "select",
                    Some(action.clone()),
                    serde_json::json!({"item_id": tab_id.as_ref()}),
                );
            });
        }
        nav.into_any_element()
    }

    fn render_date_range_input(&self, node: &DateRangeInputNode) -> AnyElement {
        let mut field = DateRangeInput::new(stable_element_id(format_args!(
            "python-date-range-{}",
            node.id
        )));
        if let Some(start) = node.start.as_deref().and_then(CalendarDate::parse_ymd) {
            field = field.start(start);
        }
        if let Some(end) = node.end.as_deref().and_then(CalendarDate::parse_ymd) {
            field = field.end(end);
        }
        if let Some(placeholder) = &node.placeholder {
            field = field.placeholder(placeholder.clone());
        }
        field = field.disabled(node.disabled).clearable(node.clearable);
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            field = field.on_change(move |start, end, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    Some(action.clone()),
                    serde_json::json!({
                        "start": start.map(gpui_ui_kit::CalendarDate::to_ymd_string),
                        "end": end.map(gpui_ui_kit::CalendarDate::to_ymd_string),
                    }),
                );
            });
        }
        field.into_any_element()
    }

    fn render_time_input(&self, node: &TimeInputNode) -> AnyElement {
        let mut field = TimeInput::new(stable_element_id(format_args!("python-time-{}", node.id)));
        if let Some(value) = node.value.as_deref().and_then(ClockTime::parse_hm) {
            field = field.value(value);
        }
        if let Some(placeholder) = &node.placeholder {
            field = field.placeholder(placeholder.clone());
        }
        field = field.disabled(node.disabled).clearable(node.clearable);
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            field = field.on_change(move |value, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    Some(action.clone()),
                    serde_json::json!({
                        "value": value.map(gpui_ui_kit::ClockTime::to_hm_string),
                    }),
                );
            });
        }
        field.into_any_element()
    }

    fn render_date_time_input(&self, node: &DateTimeInputNode) -> AnyElement {
        let mut field = DateTimeInput::new(stable_element_id(format_args!(
            "python-date-time-{}",
            node.id
        )));
        if let Some(date) = node.date.as_deref().and_then(CalendarDate::parse_ymd) {
            field = field.date(date);
        }
        if let Some(time) = node.time.as_deref().and_then(ClockTime::parse_hm) {
            field = field.time(time);
        }
        if let Some(placeholder) = &node.placeholder {
            field = field.placeholder(placeholder.clone());
        }
        field = field.disabled(node.disabled).clearable(node.clearable);
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            field = field.on_change(move |date, time, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    Some(action.clone()),
                    serde_json::json!({
                        "date": date.map(gpui_ui_kit::CalendarDate::to_ymd_string),
                        "time": time.map(gpui_ui_kit::ClockTime::to_hm_string),
                    }),
                );
            });
        }
        field.into_any_element()
    }

    fn render_chat(&self, node: &ChatNode) -> AnyElement {
        let mut chat = Chat::new(stable_element_id(format_args!("python-chat-{}", node.id)));
        for message in &node.messages {
            let role = match message.role.as_str() {
                "assistant" => ChatRole::Assistant,
                "system" => ChatRole::System,
                _ => ChatRole::User,
            };
            chat = chat.message(ChatMessage {
                author: message.author.clone().into(),
                body: message.body.clone().into(),
                role,
            });
        }
        chat.into_any_element()
    }

    fn render_markdown(&self, node: &MarkdownNode) -> AnyElement {
        Markdown::new(
            stable_element_id(format_args!(
                "python-markdown-{}",
                node.id.clone().unwrap_or_else(|| "doc".to_string())
            )),
            node.source.clone(),
        )
        .into_any_element()
    }

    fn render_blockquote(&self, node: &BlockquoteNode) -> AnyElement {
        let mut quote = Blockquote::new(
            stable_element_id(format_args!(
                "python-blockquote-{}",
                node.id.clone().unwrap_or_else(|| "quote".to_string())
            )),
            node.quote.clone(),
        );
        if let Some(cite) = &node.cite {
            quote = quote.cite(cite.clone());
        }
        quote.into_any_element()
    }

    fn render_carousel(&self, node: &CarouselNode) -> AnyElement {
        let mut carousel = Carousel::new(stable_element_id(format_args!(
            "python-carousel-{}",
            node.id.clone().unwrap_or_else(|| "slides".to_string())
        )))
        .index(node.index);
        for slide in &node.slides {
            carousel = carousel.slide(CarouselSlide::new(slide.title.clone(), slide.body.clone()));
        }
        if let (Some(action), Some(sink), Some(node_id)) = (
            node.change_action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.id.clone(),
        ) {
            carousel = carousel.on_change(move |index, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    Some(action.clone()),
                    serde_json::json!({ "index": index }),
                );
            });
        }
        carousel.into_any_element()
    }

    fn render_selectable_card(&self, node: &SelectableCardNode) -> AnyElement {
        let mut card = SelectableCard::new(
            stable_element_id(format_args!(
                "python-selectable-card-{}",
                node.id.clone().unwrap_or_else(|| node.title.clone())
            )),
            node.title.clone(),
        )
        .selected(node.selected)
        .disabled(node.disabled);
        if let Some(description) = &node.description {
            card = card.description(description.clone());
        }
        if let (Some(action), Some(sink), Some(node_id)) = (
            node.action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.id.clone(),
        ) {
            card = card.on_click(move |_, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "click",
                    Some(action.clone()),
                    serde_json::json!({}),
                );
            });
        }
        card.into_any_element()
    }

    fn render_citation(&self, node: &CitationNode) -> AnyElement {
        let mut citation = Citation::new(
            stable_element_id(format_args!(
                "python-citation-{}",
                node.id.clone().unwrap_or_else(|| "ref".to_string())
            )),
            node.text.clone(),
        );
        if let Some(source) = &node.source {
            citation = citation.source(source.clone());
        }
        if matches!(node.variant.as_deref(), Some("block")) {
            citation = citation.variant(CitationVariant::Block);
        }
        citation.into_any_element()
    }

    fn render_timestamp(&self, node: &TimestampNode) -> AnyElement {
        Timestamp::new(
            stable_element_id(format_args!(
                "python-timestamp-{}",
                node.id.clone().unwrap_or_else(|| "stamp".to_string())
            )),
            node.text.clone(),
        )
        .into_any_element()
    }

    fn render_metadata_list(&self, node: &MetadataListNode) -> AnyElement {
        let mut list = MetadataList::new(stable_element_id(format_args!(
            "python-metadata-list-{}",
            node.id.clone().unwrap_or_else(|| "meta".to_string())
        )));
        for entry in &node.entries {
            list = list.entry(MetadataEntry::new(entry.label.clone(), entry.value.clone()));
        }
        list.into_any_element()
    }

    fn render_file_input(&self, node: &FileInputNode) -> AnyElement {
        let mut input = FileInput::new(stable_element_id(format_args!(
            "python-file-input-{}",
            node.id
        )));
        if let Some(file_name) = &node.file_name {
            input = input.file_name(file_name.clone());
        }
        if let Some(accept) = &node.accept {
            input = input.accept(accept.clone());
        }
        input = input.disabled(node.disabled);
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            input = input.on_browse(move |_, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "browse",
                    Some(action.clone()),
                    serde_json::json!({}),
                );
            });
        }
        input.into_any_element()
    }

    fn render_tokenizer(&self, node: &TokenizerNode) -> AnyElement {
        let mut tokens = Tokenizer::new(stable_element_id(format_args!(
            "python-tokenizer-{}",
            node.id
        )))
        .tokens(node.tokens.clone());
        if let Some(placeholder) = &node.placeholder {
            tokens = tokens.placeholder(placeholder.clone());
        }
        tokens = tokens.disabled(node.disabled);
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.action.clone(),
        ) {
            let node_id = node.id.clone();
            tokens = tokens.on_remove(move |index, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "remove",
                    Some(action.clone()),
                    serde_json::json!({"index": index}),
                );
            });
        }
        tokens.into_any_element()
    }

    fn render_field(
        &mut self,
        node: &FieldNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut field = Field::new(stable_element_id(format_args!(
            "python-field-{}",
            node.id.clone().unwrap_or_else(|| "field".to_string())
        )));
        if let Some(label) = &node.label {
            field = field.label(label.clone());
        }
        field = field.required(node.required);
        if let Some(help) = &node.help {
            field = field.help(help.clone());
        }
        if let Some(error) = &node.error {
            field = field.error(error.clone());
        }
        if let Some(child) = &node.child {
            field = field.child(self.render_node(child, theme, ds, cx));
        }
        field.into_any_element()
    }

    fn render_field_status(&self, node: &FieldStatusNode) -> AnyElement {
        let mut status = FieldStatus::new(
            stable_element_id(format_args!(
                "python-field-status-{}",
                node.id.clone().unwrap_or_else(|| "status".to_string())
            )),
            node.message.clone(),
        );
        status = match node.variant.as_deref() {
            Some("success") => status.variant(FieldStatusVariant::Success),
            Some("warning") => status.variant(FieldStatusVariant::Warning),
            Some("error") => status.variant(FieldStatusVariant::Error),
            _ => status.variant(FieldStatusVariant::Info),
        };
        status.into_any_element()
    }

    fn render_skeleton(&self, node: &SkeletonNode) -> AnyElement {
        let mut bones = Skeleton::new(stable_element_id(format_args!(
            "python-skeleton-{}",
            node.id.clone().unwrap_or_else(|| "bones".to_string())
        )));
        bones = match node.variant.as_deref() {
            Some("rectangular") => bones.variant(SkeletonVariant::Rectangular),
            Some("circular") => bones.variant(SkeletonVariant::Circular),
            _ => bones.variant(SkeletonVariant::Text),
        };
        bones = match node.size.as_deref() {
            Some("sm") => bones.size(SkeletonSize::Sm),
            Some("lg") => bones.size(SkeletonSize::Lg),
            _ => bones.size(SkeletonSize::Md),
        };
        if let Some(width) = node.width {
            bones = bones.width(width);
        }
        if let Some(height) = node.height {
            bones = bones.height(height);
        }
        bones.into_any_element()
    }

    fn render_lightbox(&self, node: &LightboxNode) -> AnyElement {
        let mut viewer = Lightbox::new(
            stable_element_id(format_args!(
                "python-lightbox-{}",
                node.id.clone().unwrap_or_else(|| "viewer".to_string())
            )),
            node.src.clone(),
        )
        .alt(node.alt.clone())
        .open(true);
        if let Some(caption) = &node.caption {
            viewer = viewer.caption(caption.clone());
        }
        viewer.into_any_element()
    }

    fn render_hover_card(&self, node: &HoverCardNode) -> AnyElement {
        let mut card = HoverCard::new(
            stable_element_id(format_args!(
                "python-hover-card-{}",
                node.id.clone().unwrap_or_else(|| "card".to_string())
            )),
            node.title.clone(),
        )
        .open(true);
        if let Some(description) = &node.description {
            card = card.description(description.clone());
        }
        card = match node.placement.as_deref() {
            Some("top") => card.placement(HoverCardPlacement::Top),
            Some("left") => card.placement(HoverCardPlacement::Left),
            Some("right") => card.placement(HoverCardPlacement::Right),
            _ => card.placement(HoverCardPlacement::Bottom),
        };
        card = match node.size.as_deref() {
            Some("sm") => card.size(HoverCardSize::Sm),
            Some("lg") => card.size(HoverCardSize::Lg),
            _ => card.size(HoverCardSize::Md),
        };
        card.into_any_element()
    }

    fn render_layer(
        &mut self,
        node: &LayerNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = div().flex().flex_col().children(
            node.children
                .iter()
                .map(|child| self.render_node(child, theme, ds, cx)),
        );
        Layer::new(stable_element_id(format_args!(
            "python-layer-{}",
            node.id.clone().unwrap_or_else(|| "overlay".to_string())
        )))
        .open(true)
        .show_backdrop(node.show_backdrop)
        .child(content)
        .into_any_element()
    }

    fn render_calendar(&self, node: &CalendarNode) -> AnyElement {
        let mut calendar = Calendar::new(stable_element_id(format_args!(
            "python-calendar-{}",
            node.id.clone().unwrap_or_else(|| "month".to_string())
        )))
        .visible(node.year, node.month);
        if let Some(selected) = node.selected.as_deref().and_then(CalendarDate::parse_ymd) {
            calendar = calendar.selected(selected);
        }
        if let Some(min) = node.min.as_deref().and_then(CalendarDate::parse_ymd) {
            calendar = calendar.min(min);
        }
        if let Some(max) = node.max.as_deref().and_then(CalendarDate::parse_ymd) {
            calendar = calendar.max(max);
        }
        if let (Some(action), Some(sink), Some(node_id)) = (
            node.select_action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.id.clone(),
        ) {
            calendar = calendar.on_select(move |date, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "select",
                    Some(action.clone()),
                    serde_json::json!({ "date": date.to_ymd_string() }),
                );
            });
        }
        calendar.into_any_element()
    }

    fn render_pagination(&self, node: &PaginationNode) -> AnyElement {
        let mut pager = Pagination::new(stable_element_id(format_args!(
            "python-pagination-{}",
            node.id.clone().unwrap_or_else(|| "pages".to_string())
        )))
        .page(node.page)
        .total_pages(node.total_pages)
        .siblings(node.siblings);
        if let (Some(action), Some(sink), Some(node_id)) = (
            node.change_action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.id.clone(),
        ) {
            pager = pager.on_change(move |page, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    Some(action.clone()),
                    serde_json::json!({ "page": page }),
                );
            });
        }
        pager.into_any_element()
    }

    fn render_list(&self, node: &ListNode) -> AnyElement {
        let mut list = List::new(
            stable_element_id(format_args!(
                "python-list-{}",
                node.id.clone().unwrap_or_else(|| "rows".to_string())
            )),
            node.items
                .iter()
                .map(|item| {
                    let mut row =
                        ListItem::new(item.id.clone(), item.label.clone()).disabled(item.disabled);
                    if let Some(description) = &item.description {
                        row = row.description(description.clone());
                    }
                    row
                })
                .collect(),
        );
        if let Some(selected) = &node.selected {
            list = list.selected(selected.clone());
        }
        if let (Some(action), Some(sink), Some(node_id)) = (
            node.select_action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.id.clone(),
        ) {
            list = list.on_select(move |id, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "select",
                    Some(action.clone()),
                    serde_json::json!({ "id": id.to_string() }),
                );
            });
        }
        list.into_any_element()
    }

    fn render_popover(
        &mut self,
        node: &PopoverNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let placement = match node.placement.as_str() {
            "top" => PopoverPlacement::Top,
            "left" => PopoverPlacement::Left,
            "right" => PopoverPlacement::Right,
            "top_start" => PopoverPlacement::TopStart,
            "top_end" => PopoverPlacement::TopEnd,
            "bottom_start" => PopoverPlacement::BottomStart,
            "bottom_end" => PopoverPlacement::BottomEnd,
            _ => PopoverPlacement::Bottom,
        };
        let content = div().flex().flex_col().children(
            node.content
                .iter()
                .map(|child| self.render_node(child, theme, ds, cx)),
        );
        let mut popover = Popover::new(stable_element_id(format_args!(
            "python-popover-{}",
            node.id
        )))
        .placement(placement)
        .content(content)
        .show_backdrop(node.show_backdrop)
        .focus_handle(cx.focus_handle());
        if let Some(width) = node.width {
            popover = popover.width(px(width));
        }
        if let (Some(sink), Some(action)) = (
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
            node.close_action.clone(),
        ) {
            let node_id = node.id.clone();
            popover = popover.on_close(move |_, _| {
                let _ = sink.dispatch(node_id.clone(), "close", Some(action.clone()), Value::Null);
            });
        }
        div()
            .relative()
            .child(self.render_node(&node.trigger, theme, ds, cx))
            .child(popover)
            .into_any_element()
    }

    pub(super) fn render_tabs(
        &mut self,
        node: &TabsNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab_id = node.id.clone().unwrap_or_else(|| "static".into());
        let focus_handle = self
            .tab_focus
            .entry(tab_id.clone())
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let action = node.action.clone();
        let sink = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink);
        let node_id = node.id.clone();
        let items = node.items.clone();
        let active = node.active;
        apply_native_accessibility(
            div().id(stable_element_id(format_args!("python-tablist-{tab_id}"))),
            format!("Tabs {tab_id}"),
            &AriaProps::with_role(AriaRole::Tablist),
        )
        .track_focus(&focus_handle)
        .focusable()
        .flex()
        .gap(px(ds.spacing.grid_unit))
        .children(node.items.iter().enumerate().map(|(index, item)| {
            let active = index == node.active;
            let tab = apply_native_accessibility(
                div()
                    .id(stable_element_id(format_args!(
                        "python-tab-{}-{index}",
                        node.id.as_deref().unwrap_or("unbound")
                    )))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.surface_hover
                    })
                    .text_color(if active {
                        theme.text_on_accent
                    } else {
                        theme.text_primary
                    })
                    .child(item.clone()),
                item.clone(),
                &AriaProps::with_role(AriaRole::Tab).maybe_state(active, AriaState::Selected(true)),
            );
            if let (Some(sink), Some(node_id)) = (sink.clone(), node_id.clone()) {
                let action = node.action.clone();
                let item = item.clone();
                let click_focus = focus_handle.clone();
                tab.cursor_pointer().on_click(move |_, window, cx| {
                    click_focus.focus(window, cx);
                    let _ = sink.dispatch(
                        node_id.clone(),
                        "change",
                        action.clone(),
                        serde_json::json!({"index": index, "item": item}),
                    );
                })
            } else {
                tab
            }
        }))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if !focus_handle.is_focused(window) || items.is_empty() {
                return;
            }
            let next = match event.keystroke.key.as_str() {
                "left" => active.saturating_sub(1),
                "right" => (active + 1).min(items.len() - 1),
                "home" => 0,
                "end" => items.len() - 1,
                _ => return,
            };
            if let (Some(sink), Some(node_id)) = (&sink, node_id.as_ref()) {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({"index": next, "item": items[next].clone()}),
                );
                cx.stop_propagation();
            }
        })
        .into_any_element()
    }

    fn render_stepper(&self, node: &StepperNode, theme: &Theme, ds: &DesignSystem) -> AnyElement {
        div()
            .flex()
            .gap(px(ds.spacing.grid_unit))
            .children(node.steps.iter().enumerate().map(|(index, step)| {
                let active = index == node.active;
                let disabled = node.disabled_steps.contains(&index);
                let mut item = div()
                    .id(stable_element_id(format_args!(
                        "python-stepper-{}-{index}",
                        node.id
                    )))
                    .flex()
                    .items_center()
                    .gap(px(ds.spacing.grid_unit))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.surface_hover
                    })
                    .text_color(if active {
                        theme.text_on_accent
                    } else if disabled {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .child(format!("{}  {}", index + 1, step));
                if disabled {
                    item = item.cursor_not_allowed();
                } else if let Some(sink) = self
                    .session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink)
                {
                    let node_id = node.id.clone();
                    let action = node.action.clone();
                    let step = step.clone();
                    item = item.cursor_pointer().on_click(move |_, _, _| {
                        let _ = sink.dispatch(
                            node_id.clone(),
                            "change",
                            action.clone(),
                            serde_json::json!({"index": index, "step": step}),
                        );
                    });
                }
                item
            }))
            .into_any_element()
    }

    fn render_accordion(
        &mut self,
        node: &AccordionNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = node
            .items
            .iter()
            .map(|item| {
                let content = div().flex().flex_col().children(
                    item.children
                        .iter()
                        .map(|child| self.render_node(child, theme, ds, cx)),
                );
                let mut native =
                    AccordionItem::new(item.id.clone(), item.title.clone()).content(content);
                if item.disabled {
                    native = native.disabled(true);
                }
                if let Some(trailing) = &item.trailing {
                    native = native.trailing(trailing.clone());
                }
                native
            })
            .collect();
        let mut accordion = Accordion::new().items(items).expanded(
            node.expanded
                .iter()
                .cloned()
                .map(SharedString::from)
                .collect(),
        );
        if node.multiple {
            accordion = accordion.mode(AccordionMode::Multiple);
        }
        if let Some(sink) = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink)
        {
            let node_id = node.id.clone();
            let action = node.action.clone();
            accordion = accordion.on_change(move |item_id, expanded, _, _| {
                let _ = sink.dispatch(
                    node_id.clone(),
                    "change",
                    action.clone(),
                    serde_json::json!({"item_id": item_id.as_ref(), "expanded": expanded}),
                );
            });
        }
        accordion.into_any_element()
    }

    fn render_list_editor(
        &self,
        node: &ListEditorNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let mut items = Vec::with_capacity(node.rows.len());
        for row in &node.rows {
            let row_id = row.id.clone();
            let row_value = row.value.clone();
            let remove = if node.disabled || row.disabled || node.remove_action.is_none() {
                div()
                    .id(stable_element_id(format_args!(
                        "python-list-remove-{}-{}",
                        node.id, row.id
                    )))
                    .text_color(theme.text_muted)
                    .child("Remove")
            } else if let Some(sink) = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink)
            {
                let list_id = node.id.clone();
                let action = node.remove_action.clone();
                div()
                    .id(stable_element_id(format_args!(
                        "python-list-remove-{}-{}",
                        node.id, row.id
                    )))
                    .px(px(ds.spacing.grid_unit))
                    .py(px(ds.spacing.grid_unit / 2.0))
                    .rounded(px(ds.corners.sm))
                    .bg(theme.surface_hover)
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .child("Remove")
                    .on_click(move |_, _, _| {
                        let _ = sink.dispatch(
                            list_id.clone(),
                            "remove",
                            action.clone(),
                            serde_json::json!({"row_id": row_id, "value": row_value}),
                        );
                    })
            } else {
                div()
                    .id(stable_element_id(format_args!(
                        "python-list-remove-{}-{}",
                        node.id, row.id
                    )))
                    .text_color(theme.text_muted)
                    .child("Remove")
            };
            let mut content = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(ds.spacing.control_gap))
                .child(div().flex().flex_col().child(row.label.clone()).children(
                    row.validation.as_ref().map(|validation| {
                        div()
                            .text_size(px(ds.typography.small_size))
                            .text_color(if validation.severity == "error" {
                                theme.error
                            } else {
                                theme.warning
                            })
                            .child(validation.message.clone())
                    }),
                ))
                .child(remove);
            if row.disabled {
                content = content.opacity(0.5);
            }
            items.push(DragItem::new(row.id.clone(), content));
        }
        let mut list = DragList::new(
            stable_element_id(format_args!("python-list-editor-{}", node.id)),
            items,
        )
        .show_handles(!node.disabled)
        .gap(px(ds.spacing.grid_unit));
        if !node.disabled
            && let Some(sink) = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink)
        {
            let list_id = node.id.clone();
            let action = node.reorder_action.clone();
            let row_ids = node
                .rows
                .iter()
                .map(|row| row.id.clone())
                .collect::<Vec<_>>();
            list = list.on_reorder(move |from, to, _, _| {
                let _ = sink.dispatch(
                    list_id.clone(),
                    "reorder",
                    action.clone(),
                    serde_json::json!({
                        "from_index": from,
                        "to_index": to,
                        "row_id": row_ids.get(from),
                        "before_row_id": row_ids.get(to),
                    }),
                );
            });
        }
        let mut editor = div().flex().flex_col().gap(px(ds.spacing.control_gap));
        if let Some(label) = &node.label {
            editor = editor.child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(label.clone()),
            );
        }
        editor = editor.child(list);
        if !node.disabled
            && let (Some(action), Some(sink)) = (
                node.add_action.clone(),
                self.session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink),
            )
        {
            let list_id = node.id.clone();
            editor = editor.child(
                div()
                    .id(stable_element_id(format_args!(
                        "python-list-add-{}",
                        node.id
                    )))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.sm))
                    .bg(theme.surface_hover)
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .child(node.add_label.clone().unwrap_or_else(|| "Add row".into()))
                    .on_click(move |_, _, _| {
                        let _ = sink.dispatch(
                            list_id.clone(),
                            "add",
                            Some(action.clone()),
                            Value::Null,
                        );
                    }),
            );
        }
        editor.into_any_element()
    }

    /// Render a bounded resource window without materializing rows in UI IR.
    fn render_resource_table(
        &mut self,
        node: &TableV2Node,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let truthy_filter_field = node
            .data
            .get("operations")
            .and_then(Value::as_array)
            .and_then(|operations| {
                operations.iter().rev().find_map(|operation| {
                    (operation.get("op").and_then(Value::as_str) == Some("filter"))
                        .then_some(operation)
                        .and_then(|operation| operation.get("expression"))
                        .filter(|expression| {
                            expression.get("op").and_then(Value::as_str) == Some("field")
                        })
                        .and_then(|expression| expression.get("args"))
                        .and_then(Value::as_array)
                        .and_then(|args| args.first())
                        .and_then(Value::as_str)
                })
            });
        let source = if node.data.get("kind").and_then(Value::as_str) == Some("dataset_view") {
            node.data.get("dataset").unwrap_or(&node.data)
        } else {
            &node.data
        };
        let resource_id = source
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("dataset")
            .to_owned();
        let fields = node
            .columns
            .iter()
            .map(|column| column.field.clone())
            .collect::<Vec<_>>();
        let primary_key = (node.selection_mode != "none")
            .then(|| source.get("key").and_then(Value::as_str))
            .flatten()
            .filter(|key| !key.is_empty())
            .map(str::to_owned);
        let mut preview_fields = fields.clone();
        if let Some(key) = &primary_key
            && !preview_fields.iter().any(|field| field == key)
        {
            preview_fields.push(key.clone());
        }
        let view_validation_error = supported_dataset_view(&node.data, true)
            .and_then(|view| {
                view.require_projected_fields(preview_fields.iter().map(String::as_str))
            })
            .err();
        let table_sort = supported_dataset_view(&node.data, true)
            .ok()
            .and_then(|view| {
                view.sort_field
                    .map(|field| (field.to_owned(), view.sort_descending))
            });
        let table_aggregation = supported_dataset_view(&node.data, true)
            .ok()
            .and_then(|view| {
                (!view.aggregations.is_empty()).then_some((view.group_fields, view.aggregations))
            });
        let table_filter = supported_dataset_view(&node.data, true)
            .ok()
            .and_then(|view| view.filter);
        let declared_rows = source
            .get("row_count")
            .and_then(Value::as_u64)
            .and_then(|count| usize::try_from(count).ok())
            .unwrap_or_default();
        let source_rows = if let Some(filter) = &table_filter {
            match self
                .dataset_frames
                .count_rows_filtered(&resource_id, filter)
            {
                Ok(Some(count)) => count,
                Ok(None) => declared_rows,
                Err(error) => {
                    self.load_error = Some(format!(
                        "dataset resource {resource_id:?} filter count failed: {error}"
                    ));
                    declared_rows
                }
            }
        } else {
            declared_rows
        };
        let source_rows = if let Some((group_fields, aggregations)) = &table_aggregation {
            match self.dataset_frames.aggregate_rows_filtered(
                &resource_id,
                group_fields,
                aggregations,
                table_filter.as_ref(),
                None,
                false,
                0,
                0,
            ) {
                Ok(Some(result)) => result.total_rows,
                Ok(None) => 0,
                Err(error) => {
                    self.load_error = Some(format!(
                        "dataset resource {resource_id:?} aggregate count failed: {error}"
                    ));
                    0
                }
            }
        } else {
            source_rows
        };
        let (view_start, total_rows) = node
            .data
            .get("operations")
            .and_then(Value::as_array)
            .and_then(|operations| {
                operations.iter().rev().find_map(|operation| {
                    (operation.get("op").and_then(Value::as_str) == Some("range")).then(|| {
                        let start = operation
                            .get("start")
                            .and_then(Value::as_u64)
                            .and_then(|value| usize::try_from(value).ok())
                            .unwrap_or_default()
                            .min(source_rows);
                        let stop = operation
                            .get("stop")
                            .and_then(Value::as_u64)
                            .and_then(|value| usize::try_from(value).ok())
                            .unwrap_or(source_rows)
                            .clamp(start, source_rows);
                        (start, stop.saturating_sub(start))
                    })
                })
            })
            .unwrap_or((0, source_rows));
        let requested_rows = 24_usize
            .saturating_add(node.virtualize.overscan)
            .min(gpui_python_runtime::dataset_frames::MAX_DATASET_PREVIEW_ROWS);
        let offset = self
            .dataset_table_offsets
            .entry(node.id.clone())
            .or_default();
        *offset = (*offset).min(total_rows.saturating_sub(1));
        let offset = *offset;
        let row_start = view_start.saturating_add(offset);
        let preview = if let Some(error) = view_validation_error {
            Err(gpui_python_runtime::dataset_frames::DatasetFrameError::Decode(error))
        } else if let Some((group_fields, aggregations)) = &table_aggregation {
            self.dataset_frames
                .aggregate_rows_filtered(
                    &resource_id,
                    group_fields,
                    aggregations,
                    table_filter.as_ref(),
                    table_sort.as_ref().map(|(field, _)| field.as_str()),
                    table_sort
                        .as_ref()
                        .is_some_and(|(_, descending)| *descending),
                    row_start,
                    requested_rows,
                )
                .and_then(|result| {
                    let Some(result) = result else {
                        return Ok(None);
                    };
                    let indexes = preview_fields
                        .iter()
                        .map(|field| {
                            result
                                .fields
                                .iter()
                                .position(|candidate| candidate == field)
                                .ok_or(gpui_python_runtime::dataset_frames::DatasetFrameError::InvalidMetadata)
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(Some(
                        result
                            .rows
                            .into_iter()
                            .map(|row| indexes.iter().map(|index| row[*index].clone()).collect())
                            .collect(),
                    ))
                })
        } else if let (Some((sort_field, descending)), Some(filter)) =
            (table_sort.as_ref(), table_filter.as_ref())
        {
            self.dataset_frames.preview_rows_sorted_filtered(
                &resource_id,
                &preview_fields,
                filter,
                sort_field,
                *descending,
                row_start,
                requested_rows,
            )
        } else if let Some((sort_field, descending)) = table_sort {
            self.dataset_frames.preview_rows_sorted(
                &resource_id,
                &preview_fields,
                truthy_filter_field,
                &sort_field,
                descending,
                row_start,
                requested_rows,
            )
        } else if let Some(filter) = &table_filter {
            self.dataset_frames.preview_rows_filtered(
                &resource_id,
                &preview_fields,
                filter,
                row_start,
                requested_rows,
            )
        } else {
            match truthy_filter_field {
                Some(field) => self.dataset_frames.preview_rows_where_truthy(
                    &resource_id,
                    &preview_fields,
                    field,
                    row_start,
                    requested_rows,
                ),
                None => self.dataset_frames.preview_rows(
                    &resource_id,
                    &preview_fields,
                    row_start,
                    requested_rows,
                ),
            }
        };
        let rows = match preview {
            Ok(Some(rows)) => rows,
            Ok(None) => Vec::new(),
            Err(error) => {
                self.load_error = Some(format!(
                    "dataset resource {resource_id:?} preview failed: {error}"
                ));
                Vec::new()
            }
        };
        let primary_key_index = primary_key.as_ref().map(|key| {
            fields
                .iter()
                .position(|field| field == key)
                .unwrap_or(fields.len())
        });
        let rows = rows
            .into_iter()
            .map(|mut cells| {
                let row_key = primary_key_index.and_then(|index| cells.get(index).cloned());
                if primary_key_index == Some(fields.len()) {
                    cells.pop();
                }
                (cells, row_key)
            })
            .collect::<Vec<_>>();
        let rendered_rows = rows.len();
        let entity = cx.entity().clone();
        let next_entity = entity.clone();
        let previous_table_id = node.id.clone();
        let next_table_id = node.id.clone();
        let previous_offset = offset.saturating_sub(requested_rows);
        let next_offset = offset
            .saturating_add(requested_rows)
            .min(total_rows.saturating_sub(1));
        let selection_action = node.selection_action.clone();
        let selection_mode = node.selection_mode.clone();
        let selection_sink = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink);
        let selection_table_id = node.id.clone();
        let selected_keys = self
            .dataset_table_selections
            .get(&node.id)
            .cloned()
            .unwrap_or_default();
        let window_label = if rendered_rows == 0 {
            format!("no rows available ({total_rows} declared)")
        } else {
            format!(
                "rows {}–{} of {}",
                offset.saturating_add(1),
                offset.saturating_add(rendered_rows),
                total_rows
            )
        };
        div()
            .id(stable_element_id(format_args!(
                "python-resource-table-{}",
                node.id
            )))
            .flex()
            .flex_col()
            .gap(px(ds.spacing.control_gap))
            .p(px(ds.spacing.card_padding))
            .rounded(px(ds.corners.md))
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(format!("Dataset: {resource_id}")),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child(format!(
                        "{} columns · virtual rows {} px · overscan {} · rendering {} rows",
                        node.columns.len(),
                        node.virtualize.row_height,
                        node.virtualize.overscan,
                        rendered_rows
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(ds.spacing.control_gap))
                    .children(node.columns.iter().map(|column| {
                        div()
                            .text_color(theme.text_primary)
                            .child(column.field.clone())
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.control_gap))
                    .children(
                        rows.into_iter()
                            .enumerate()
                            .map(|(row_index, (row, row_key))| {
                                let selected = row_key
                                    .as_ref()
                                    .is_some_and(|key| selected_keys.contains(key));
                                let row_entity = entity.clone();
                                let row_action = selection_action.clone();
                                let row_mode = selection_mode.clone();
                                let row_sink = selection_sink.clone();
                                let row_table_id = selection_table_id.clone();
                                let mut element = div()
                                    .id(stable_element_id(format_args!(
                                        "python-resource-table-{}-row-{}",
                                        node.id, row_index
                                    )))
                                    .flex()
                                    .gap(px(ds.spacing.control_gap))
                                    .bg(if selected {
                                        theme.accent
                                    } else {
                                        theme.surface
                                    })
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_secondary)
                                    .children(row.into_iter().map(|value| div().child(value)));
                                if let Some(row_key) = row_key {
                                    element = element.cursor_pointer().on_click(move |_, _, cx| {
                                        let selected = row_entity.update(cx, |this, cx| {
                                            let selected = this
                                                .dataset_table_selections
                                                .entry(row_table_id.clone())
                                                .or_default();
                                            match row_mode.as_str() {
                                                "single" => {
                                                    selected.clear();
                                                    selected.push(row_key.clone());
                                                }
                                                "multiple" => {
                                                    if let Some(index) = selected
                                                        .iter()
                                                        .position(|key| key == &row_key)
                                                    {
                                                        selected.remove(index);
                                                    } else {
                                                        selected.push(row_key.clone());
                                                    }
                                                }
                                                _ => return Vec::new(),
                                            }
                                            let result = selected.clone();
                                            cx.notify();
                                            result
                                        });
                                        if let (keys, Some(sink), Some(action)) =
                                            (selected, row_sink.as_ref(), row_action.as_ref())
                                        {
                                            let _ = sink.dispatch(
                                                row_table_id.clone(),
                                                "selection_change",
                                                Some(action.clone()),
                                                serde_json::json!({"keys": keys}),
                                            );
                                        }
                                    });
                                }
                                element
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(ds.spacing.control_gap))
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child(window_label)
                    .child(
                        div()
                            .id(stable_element_id(format_args!(
                                "python-resource-table-{}-previous",
                                node.id
                            )))
                            .cursor_pointer()
                            .text_color(theme.text_primary)
                            .child("Previous")
                            .on_click(move |_, _, cx| {
                                next_entity.update(cx, |this, cx| {
                                    this.dataset_table_offsets
                                        .insert(previous_table_id.clone(), previous_offset);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div()
                            .id(stable_element_id(format_args!(
                                "python-resource-table-{}-next",
                                node.id
                            )))
                            .cursor_pointer()
                            .text_color(theme.text_primary)
                            .child("Next")
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.dataset_table_offsets
                                        .insert(next_table_id.clone(), next_offset);
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    fn resource_chart_interaction(
        &mut self,
        node: &PxChartV2Node,
        x: &[f64],
        y: &[f64],
        cx: &mut Context<Self>,
    ) -> Option<InteractiveChartState> {
        let action = node.viewport_action.clone().unwrap_or_default();
        if action.is_empty() && node.selection_action.is_none() {
            return None;
        }
        let extent = |values: &[f64]| -> Option<(f64, f64)> {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for value in values.iter().copied().filter(|value| value.is_finite()) {
                min = min.min(value);
                max = max.max(value);
            }
            if !min.is_finite() || !max.is_finite() {
                return None;
            }
            if min == max {
                let padding = min.abs().mul_add(0.05, 0.5);
                Some((min - padding, max + padding))
            } else {
                Some((min, max))
            }
        };
        let (x_min, x_max) = node
            .x_range
            .map(|[min, max]| (min, max))
            .or_else(|| extent(x))?;
        let (y_min, y_max) = node
            .y_range
            .map(|[min, max]| (min, max))
            .or_else(|| extent(y))?;
        if let Some(state) = self.chart_interactions.get(&node.id) {
            return Some(state.clone());
        }
        let entity = cx.weak_entity();
        let sink = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink);
        let node_id = node.id.clone();
        let state = InteractiveChartState::new(x_min, x_max, y_min, y_max)
            .with_size(node.width.unwrap_or(640.0), node.height.unwrap_or(320.0))
            .on_zoom_change(move |x, y| {
                if !action.is_empty()
                    && let Some(sink) = &sink
                {
                    let _ = sink.dispatch(
                        node_id.clone(),
                        "viewport_change",
                        Some(action.clone()),
                        serde_json::json!({"x": [x.0, x.1], "y": [y.0, y.1]}),
                    );
                }
            })
            .on_interaction_change(move |cx| {
                let _ = entity.update(cx, |_, cx| cx.notify());
            });
        self.chart_interactions
            .insert(node.id.clone(), state.clone());
        Some(state)
    }

    /// Visible category window for an interactive bar chart. The px bar
    /// renderer maps category `i` to index space `[i, i + 1]`, so an active x
    /// domain selects whole categories by slot intersection. Always keeps at
    /// least one category so deep zooms degrade to a single bar.
    fn bar_visible_range(x_min: f64, x_max: f64, categories: usize) -> (usize, usize) {
        if categories == 0 {
            return (0, 0);
        }
        let (lo, hi) = if x_min <= x_max {
            (x_min, x_max)
        } else {
            (x_max, x_min)
        };
        let mut start = (lo.floor() as usize).min(categories.saturating_sub(1));
        let mut end = (hi.ceil() as usize).clamp(start + 1, categories);
        if end <= start {
            end = (start + 1).min(categories);
        }
        if start >= end {
            start = end.saturating_sub(1);
        }
        (start, end)
    }

    fn resource_chart_svg(
        &self,
        node: &PxChartV2Node,
        options: gpui_px::StaticSvgOptions,
        theme: &Theme,
    ) -> Result<String, String> {
        self.resource_chart_export_result(node, options, theme)
            .map(|(svg, _summary)| svg)
    }

    fn resource_chart_accessibility_summary(
        &self,
        node: &PxChartV2Node,
        theme: &Theme,
    ) -> Result<Value, String> {
        self.resource_chart_static_result(node, None, theme)
            .map(|(_svg, results)| results.accessibility)
    }

    fn resource_chart_metadata(
        &self,
        node: &PxChartV2Node,
        theme: &Theme,
    ) -> Result<PxResourceChartResults, String> {
        self.resource_chart_static_result(node, None, theme)
            .map(|(_svg, results)| results)
    }

    fn resource_chart_export_result(
        &self,
        node: &PxChartV2Node,
        options: gpui_px::StaticSvgOptions,
        theme: &Theme,
    ) -> Result<(String, Value), String> {
        let (svg, results) = self.resource_chart_static_result(node, Some(options), theme)?;
        Ok((
            svg.ok_or("resource chart export did not produce SVG")?,
            results.accessibility,
        ))
    }

    fn resource_chart_static_result(
        &self,
        node: &PxChartV2Node,
        options: Option<gpui_px::StaticSvgOptions>,
        theme: &Theme,
    ) -> Result<(Option<String>, PxResourceChartResults), String> {
        let binding_source = node
            .data
            .get("source")
            .ok_or("resource chart export requires data-binding source")?;
        let view = supported_dataset_view(binding_source, true)?;
        if view.sort_field.is_some()
            && view.aggregations.is_empty()
            && !matches!(node.chart.as_str(), "scatter" | "line")
        {
            return Err(format!(
                "DatasetView sort is not yet supported by {} export",
                node.chart
            ));
        }
        if view.sort_field.is_some() && view.row_range.is_some() && view.aggregations.is_empty() {
            return Err("DatasetView sort plus range is not yet supported by chart export".into());
        }
        let source = if binding_source.get("kind").and_then(Value::as_str) == Some("dataset_view") {
            binding_source
                .get("dataset")
                .ok_or("DatasetView export requires dataset")?
        } else {
            binding_source
        };
        let resource_id = source
            .get("id")
            .and_then(Value::as_str)
            .ok_or("resource chart export requires resource id")?;
        let point_limit = match node.lod.as_str() {
            "aggressive" => 128,
            "auto" => 512,
            "off" => 4096,
            _ => return Err("unsupported resource chart LOD policy".into()),
        };
        let title = node.title.clone().unwrap_or_else(|| node.chart.clone());
        let roles = node.data.get("roles").and_then(Value::as_object);
        if let Some(roles) = roles {
            view.require_projected_fields(roles.values().filter_map(Value::as_str))?;
        }
        let aggregated = if view.aggregations.is_empty() {
            None
        } else {
            Some(
                aggregate_chart_rows(&self.dataset_frames, resource_id, &view, point_limit)?
                    .ok_or("awaiting completed aggregate dataset generation")?,
            )
        };
        let filtered = if aggregated.is_none() {
            filtered_chart_rows(&self.dataset_frames, resource_id, &view, roles, point_limit)?
        } else {
            None
        };

        if node.chart == "treemap" {
            let roles = roles.ok_or("treemap export requires data-binding roles")?;
            let field = |name: &str| {
                roles
                    .get(name)
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("treemap export requires {name} field"))
            };
            let rows = match &aggregated {
                Some(rows) => rows
                    .treemap_rows(field("row_id")?, field("parent")?, field("size")?)
                    .map_err(|error| error.to_string())?,
                None if filtered.is_some() => filtered
                    .as_ref()
                    .expect("checked above")
                    .treemap_rows(field("row_id")?, field("parent")?, field("size")?)
                    .map_err(|error| error.to_string())?,
                None => self
                    .dataset_frames
                    .treemap_rows(
                        resource_id,
                        field("row_id")?,
                        field("parent")?,
                        field("size")?,
                    )
                    .map_err(|error| error.to_string())?
                    .ok_or("awaiting completed dataset generation")?,
            };
            let root = resource_treemap_node(&rows)?;
            let method = match node.tiling_method.as_deref().unwrap_or("squarify") {
                "binary" => gpui_px::TilingMethod::Binary,
                "slice" => gpui_px::TilingMethod::Slice,
                "dice" => gpui_px::TilingMethod::Dice,
                "slice_dice" => gpui_px::TilingMethod::SliceDice,
                _ => gpui_px::TilingMethod::Squarify,
            };
            let mut chart = treemap(&root)
                .title(title)
                .tiling_method(method)
                .padding(node.padding.unwrap_or(1.0));
            chart = px_apply_treemap_presentation(chart, node, theme);
            if let Some(ratio) = node.aspect_ratio {
                chart = chart.aspect_ratio(ratio);
            }
            return chart
                .resource_static_result(options)
                .map_err(|error| error.clone());
        }

        if matches!(
            node.chart.as_str(),
            "heatmap" | "contour" | "isoline" | "surface"
        ) {
            let shape = source
                .get("shape")
                .and_then(Value::as_array)
                .ok_or("ArrayData export requires shape")?
                .iter()
                .map(|value| value.as_u64().and_then(|size| usize::try_from(size).ok()))
                .collect::<Option<Vec<_>>>()
                .ok_or("ArrayData export shape must contain integer dimensions")?;
            let dtype = source
                .get("dtype")
                .and_then(Value::as_str)
                .ok_or("ArrayData export requires dtype")?;
            let payload = self
                .dataset_frames
                .raw_payload(resource_id)
                .ok_or("awaiting completed ArrayData generation")?;
            let (z, grid_width, grid_height) =
                dense_grid(payload, &shape, dtype).map_err(|error| error.to_string())?;
            return match node.chart.as_str() {
                "heatmap" => {
                    let mut chart = heatmap(&z, grid_width, grid_height)
                        .color_scale(color_scale(
                            node.color_scale.as_deref().unwrap_or("viridis"),
                        ))
                        .title(title);
                    chart = px_dense_axes!(chart, node);
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart.resource_static_result(options)
                }
                "contour" => {
                    let mut chart = contour(&z, grid_width, grid_height)
                        .color_scale(color_scale(
                            node.color_scale.as_deref().unwrap_or("viridis"),
                        ))
                        .title(title);
                    chart = px_dense_axes!(chart, node);
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    if let Some(factor) = node.contour_upsample_factor {
                        chart = chart.contour_upsample_factor(factor);
                    }
                    if let Some(thresholds) = &node.thresholds {
                        chart = chart.thresholds(thresholds.clone());
                    }
                    chart.resource_static_result(options)
                }
                "isoline" => {
                    let mut chart = isoline(&z, grid_width, grid_height).title(title);
                    chart = px_apply_isoline_presentation(chart, node, theme);
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    if let Some(width) = node.stroke_width {
                        chart = chart.stroke_width(width);
                    }
                    if let Some(factor) = node.contour_upsample_factor {
                        chart = chart.contour_upsample_factor(factor);
                    }
                    if let Some(smooth) = node.smooth_strokes {
                        chart = chart.smooth_strokes(smooth);
                    }
                    if let Some(iterations) = node.smoothing_iterations {
                        chart = chart.smoothing_iterations(iterations);
                    }
                    if let Some(deviation) = node.smoothing_max_deviation_px {
                        chart = chart.smoothing_max_deviation_px(deviation);
                    }
                    if let Some(levels) = &node.levels {
                        chart = chart.levels(levels.clone());
                    }
                    chart.resource_static_result(options)
                }
                "surface" => {
                    let mut chart = surface3d(&z, grid_width, grid_height)
                        .colormap(px_resource_surface_colormap(node.color_scale.as_deref()))
                        .title(title);
                    if let Some(wireframe) = node.wireframe {
                        chart = chart.wireframe(wireframe);
                    }
                    if node.x_log.unwrap_or(false) {
                        chart = chart.x_log(true);
                    }
                    if node.y_log.unwrap_or(false) {
                        chart = chart.y_log(true);
                    }
                    if let Some([min, max]) = node.z_range {
                        chart = chart.z_range(min, max);
                    }
                    if let Some(label) = &node.x_label {
                        chart = chart.x_label(label.clone());
                    }
                    if let Some(label) = &node.y_label {
                        chart = chart.y_label(label.clone());
                    }
                    if let Some(label) = &node.z_label {
                        chart = chart.z_label(label.clone());
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart.resource_static_result(options)
                }
                _ => unreachable!("guarded grid chart kind"),
            }
            .map_err(|error| error.clone());
        }

        let roles = roles.ok_or("resource chart export requires data-binding roles")?;
        let x_field = roles
            .get("x")
            .or_else(|| roles.get("label"))
            .and_then(Value::as_str)
            .ok_or("resource chart export requires x or label field")?;
        let y_field = roles
            .get("y")
            .and_then(Value::as_str)
            .ok_or("resource chart export requires y field")?;
        if matches!(node.chart.as_str(), "bar" | "pie" | "donut") {
            let series_field = roles.get("series").and_then(Value::as_str);
            let color_field = roles.get("color").and_then(Value::as_str);
            if node.chart == "bar" && (series_field.is_some() || color_field.is_some()) {
                let grouped = match aggregated.as_ref().or(filtered.as_ref()) {
                    Some(rows) => rows
                        .sample_bar_series(x_field, y_field, series_field, color_field)
                        .map_err(|error| error.to_string())?,
                    None => self
                        .dataset_frames
                        .sample_bar_series(
                            resource_id,
                            x_field,
                            y_field,
                            series_field,
                            color_field,
                            view.truthy_filter_field,
                            view.row_range,
                            point_limit,
                        )
                        .map_err(|error| error.to_string())?
                        .ok_or("awaiting completed dataset generation")?,
                };
                let first = grouped
                    .series
                    .first()
                    .ok_or("resource bar export has no finite series values")?;
                let mut chart = bar(&grouped.categories, &first.values)
                    .title(title)
                    .label(first.label.clone())
                    .color(px_resource_series_color(first.color.as_deref(), 0, theme));
                chart = px_apply_bar_primary(chart, node, theme);
                if let Some(gap) = node.bar_gap {
                    chart = chart.bar_gap(gap);
                }
                if let Some(radius) = node.border_radius {
                    chart = chart.border_radius(radius);
                }
                if let Some(opacity) = node.opacity {
                    chart = chart.opacity(opacity);
                }
                if let Some(ratio) = node.aspect_ratio {
                    chart = chart.aspect_ratio(ratio);
                }
                if node.y_log.unwrap_or(false) {
                    chart = chart.y_scale(gpui_px::ScaleType::Log);
                }
                if let Some([min, max]) = node.y_range {
                    chart = chart.y_range(min, max);
                }
                for (index, series) in grouped.series.iter().enumerate().skip(1) {
                    chart = chart.add_series(
                        &series.values,
                        Some(series.label.clone()),
                        px_resource_series_color(series.color.as_deref(), index, theme),
                        1.0,
                    );
                }
                return chart
                    .resource_static_result(options)
                    .map_err(|error| error.clone());
            }
            let (labels, values) = match aggregated.as_ref().or(filtered.as_ref()) {
                Some(rows) => rows
                    .sample_label_values(x_field, y_field)
                    .map_err(|error| error.to_string())?,
                None => self
                    .dataset_frames
                    .sample_label_values(
                        resource_id,
                        x_field,
                        y_field,
                        view.truthy_filter_field,
                        view.row_range,
                        point_limit,
                    )
                    .map_err(|error| error.to_string())?
                    .ok_or("awaiting completed dataset generation")?,
            };
            return match node.chart.as_str() {
                "bar" => {
                    let mut chart = bar(&labels, &values).title(title);
                    chart = px_apply_bar_primary(chart, node, theme);
                    if let Some(gap) = node.bar_gap {
                        chart = chart.bar_gap(gap);
                    }
                    if let Some(radius) = node.border_radius {
                        chart = chart.border_radius(radius);
                    }
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    if node.y_log.unwrap_or(false) {
                        chart = chart.y_scale(gpui_px::ScaleType::Log);
                    }
                    if let Some([min, max]) = node.y_range {
                        chart = chart.y_range(min, max);
                    }
                    chart.resource_static_result(options)
                }
                "pie" => {
                    let mut chart = pie(&values).labels(&labels).title(title);
                    chart = px_apply_pie_presentation(chart, node, theme);
                    if let Some(hole) = node.hole {
                        chart = chart.hole(hole);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart.resource_static_result(options)
                }
                "donut" => {
                    let mut chart = donut(&values).labels(&labels).title(title);
                    chart = px_apply_pie_presentation(chart, node, theme);
                    if let Some(hole) = node.hole {
                        chart = chart.hole(hole);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart.resource_static_result(options)
                }
                _ => unreachable!("guarded categorical chart kind"),
            }
            .map_err(|error| error.clone());
        }

        let series_field = roles.get("series").and_then(Value::as_str);
        let color_field = roles.get("color").and_then(Value::as_str);
        let dash_field = roles.get("dash").and_then(Value::as_str);
        let y2_field = roles.get("y2").and_then(Value::as_str);
        if matches!(node.chart.as_str(), "scatter" | "line")
            && (series_field.is_some()
                || color_field.is_some()
                || dash_field.is_some()
                || y2_field.is_some())
        {
            let mut series = match aggregated.as_ref().or(filtered.as_ref()) {
                Some(rows) => rows
                    .sample_xy_series(
                        x_field,
                        y_field,
                        series_field,
                        color_field,
                        None,
                        dash_field,
                        None,
                    )
                    .map_err(|error| error.to_string())?,
                None => self
                    .dataset_frames
                    .sample_xy_series(XySeriesSampleRequest {
                        resource_id,
                        x_field,
                        y_field,
                        series_field,
                        color_field,
                        key_field: None,
                        dash_field,
                        y0_field: None,
                        predicate_field: view.truthy_filter_field,
                        row_range: view.row_range,
                        max_points: point_limit,
                    })
                    .map_err(|error| error.to_string())?
                    .ok_or("awaiting completed dataset generation")?,
            };
            let mut y2_series = if let Some(y2_field) = y2_field {
                match aggregated.as_ref().or(filtered.as_ref()) {
                    Some(rows) => rows
                        .sample_xy_series(
                            x_field,
                            y2_field,
                            series_field,
                            color_field,
                            None,
                            dash_field,
                            None,
                        )
                        .map_err(|error| error.to_string())?,
                    None => self
                        .dataset_frames
                        .sample_xy_series(XySeriesSampleRequest {
                            resource_id,
                            x_field,
                            y_field: y2_field,
                            series_field,
                            color_field,
                            key_field: None,
                            dash_field,
                            y0_field: None,
                            predicate_field: view.truthy_filter_field,
                            row_range: view.row_range,
                            max_points: point_limit,
                        })
                        .map_err(|error| error.to_string())?
                        .ok_or("awaiting completed dataset generation")?,
                }
            } else {
                Vec::new()
            };
            if series.is_empty() {
                return Err("resource chart export has no finite series values".into());
            }
            let sort_axis = match view.sort_field {
                Some(field) if field == x_field => 0,
                Some(field) if field == y_field => 1,
                Some(field) => {
                    return Err(format!(
                        "DatasetView sort field {field:?} must match chart x or y role"
                    ));
                }
                None => 0,
            };
            if node.chart == "line" || view.sort_field.is_some() {
                for item in series.iter_mut().chain(y2_series.iter_mut()) {
                    let mut points = item
                        .x
                        .iter()
                        .copied()
                        .zip(item.y.iter().copied())
                        .collect::<Vec<_>>();
                    points.sort_by(|left, right| {
                        let ordering = if sort_axis == 0 {
                            left.0.total_cmp(&right.0)
                        } else {
                            left.1.total_cmp(&right.1)
                        };
                        if view.sort_descending {
                            ordering.reverse()
                        } else {
                            ordering
                        }
                    });
                    (item.x, item.y) = points.into_iter().unzip();
                }
            }
            let first = &series[0];
            if node.chart == "scatter" {
                let mut chart = scatter(&first.x, &first.y)
                    .title(title)
                    .label(first.label.clone())
                    .color(px_resource_series_color(first.color.as_deref(), 0, theme))
                    .point_radius(node.point_radius.unwrap_or(5.0));
                chart = px_apply_scatter_primary(chart, node, theme);
                if let Some(opacity) = node.opacity {
                    chart = chart.opacity(opacity);
                }
                if let Some(ratio) = node.aspect_ratio {
                    chart = chart.aspect_ratio(ratio);
                }
                if node.x_log.unwrap_or(false) {
                    chart = chart.x_scale(gpui_px::ScaleType::Log);
                }
                if node.y_log.unwrap_or(false) {
                    chart = chart.y_scale(gpui_px::ScaleType::Log);
                }
                if let Some([min, max]) = node.x_range {
                    chart = chart.x_range(min, max);
                }
                if let Some([min, max]) = node.y_range {
                    chart = chart.y_range(min, max);
                }
                for (index, item) in series.iter().enumerate().skip(1) {
                    chart = chart.add_series(
                        &item.x,
                        &item.y,
                        Some(item.label.clone()),
                        px_resource_series_color(item.color.as_deref(), index, theme),
                        node.point_radius.unwrap_or(5.0),
                        1.0,
                    );
                }
                return chart
                    .resource_static_result(options)
                    .map_err(|error| error.clone());
            }
            let mut chart = line(&first.x, &first.y)
                .title(title)
                .label(first.label.clone())
                .color(px_resource_series_color(first.color.as_deref(), 0, theme));
            chart = px_apply_line_primary(chart, node, theme);
            if let Some(curve) = node.curve.as_deref() {
                chart = chart.curve(px_curve(curve));
            }
            if let Some(dash) = node.dash_style.as_deref() {
                chart = chart.dash_style(dash);
            }
            if let Some(show) = node.show_points {
                chart = chart.show_points(show);
            }
            if let Some(dash) = first.dash.as_deref() {
                chart = chart.dash_style(dash);
            }
            if let Some(width) = node.stroke_width {
                chart = chart.stroke_width(width);
            }
            if let Some(opacity) = node.opacity {
                chart = chart.opacity(opacity);
            }
            if let Some(ratio) = node.aspect_ratio {
                chart = chart.aspect_ratio(ratio);
            }
            if node.x_log.unwrap_or(false) {
                chart = chart.x_scale(gpui_px::ScaleType::Log);
            }
            if node.y_log.unwrap_or(false) {
                chart = chart.y_scale(gpui_px::ScaleType::Log);
            }
            if let Some(label) = &node.x_label {
                chart = chart.x_label(label.clone());
            }
            if let Some(label) = &node.y_label {
                chart = chart.y_label(label.clone());
            }
            if let Some(label) = &node.y2_label {
                chart = chart.y2_label(label.clone());
            }
            if let Some([min, max]) = node.x_range {
                chart = chart.x_range(min, max);
            }
            if let Some([min, max]) = node.y_range {
                chart = chart.y_range(min, max);
            }
            if let Some([min, max]) = node.y2_range {
                chart = chart.y2_range(min, max);
            }
            for (index, item) in series.iter().enumerate().skip(1) {
                chart = chart.add_series_with_x(
                    &item.x,
                    &item.y,
                    Some(item.label.clone()),
                    px_resource_series_color(item.color.as_deref(), index, theme),
                    2.0,
                    1.0,
                );
                if let Some(dash) = item.dash.as_deref() {
                    chart = chart.series_dash_style(dash);
                }
            }
            for (index, item) in y2_series.iter().enumerate() {
                chart = chart.add_series_y2_with_x(
                    &item.x,
                    &item.y,
                    Some(format!("{} (y2)", item.label)),
                    px_resource_series_color(item.color.as_deref(), series.len() + index, theme),
                    2.0,
                    1.0,
                );
                if let Some(dash) = item.dash.as_deref() {
                    chart = chart.series_dash_style(dash);
                }
            }
            return chart
                .resource_static_result(options)
                .map_err(|error| error.clone());
        }

        if node.chart == "area"
            && let Some(y0_field) = roles.get("y0").and_then(Value::as_str)
        {
            let mut series = match aggregated.as_ref().or(filtered.as_ref()) {
                Some(rows) => rows
                    .sample_xy_series(x_field, y_field, None, None, None, None, Some(y0_field))
                    .map_err(|error| error.to_string())?,
                None => self
                    .dataset_frames
                    .sample_xy_series(XySeriesSampleRequest {
                        resource_id,
                        x_field,
                        y_field,
                        series_field: None,
                        color_field: None,
                        key_field: None,
                        dash_field: None,
                        y0_field: Some(y0_field),
                        predicate_field: view.truthy_filter_field,
                        row_range: view.row_range,
                        max_points: point_limit,
                    })
                    .map_err(|error| error.to_string())?
                    .ok_or("awaiting completed dataset generation")?,
            };
            let first = series
                .first_mut()
                .ok_or("resource area chart has no finite values")?;
            if first.y0.len() != first.x.len() {
                return Err("resource area chart y0 values are not aligned".into());
            }
            if view.sort_field.is_some() {
                let sort_axis = match view.sort_field {
                    Some(field) if field == x_field => 0,
                    Some(field) if field == y_field => 1,
                    _ => {
                        return Err("DatasetView sort field must match chart x or y role".into());
                    }
                };
                let mut points = first
                    .x
                    .iter()
                    .copied()
                    .zip(first.y.iter().copied())
                    .zip(first.y0.iter().copied())
                    .map(|((x, y), y0)| (x, y, y0))
                    .collect::<Vec<_>>();
                points.sort_by(|left, right| {
                    let ordering = if sort_axis == 0 {
                        left.0.total_cmp(&right.0)
                    } else {
                        left.1.total_cmp(&right.1)
                    };
                    if view.sort_descending {
                        ordering.reverse()
                    } else {
                        ordering
                    }
                });
                (first.x, first.y, first.y0) = points.into_iter().fold(
                    (Vec::new(), Vec::new(), Vec::new()),
                    |mut values, (x, y, y0)| {
                        values.0.push(x);
                        values.1.push(y);
                        values.2.push(y0);
                        values
                    },
                );
            }
            let mut chart = area(&first.x, &first.y).y0(&first.y0).title(title);
            chart = px_apply_area_presentation(chart, node, theme);
            if let Some(opacity) = node.opacity {
                chart = chart.opacity(opacity);
            }
            if let Some(ratio) = node.aspect_ratio {
                chart = chart.aspect_ratio(ratio);
            }
            return chart
                .resource_static_result(options)
                .map_err(|error| error.clone());
        }

        let (mut x, mut y) = if let Some(rows) = aggregated.as_ref().or(filtered.as_ref()) {
            let series = rows
                .sample_xy_series(x_field, y_field, None, None, None, None, None)
                .map_err(|error| error.to_string())?;
            let first = series
                .into_iter()
                .next()
                .ok_or("aggregate chart export has no finite values")?;
            (first.x, first.y)
        } else if source.get("kind").and_then(Value::as_str) == Some("array_data") {
            let shape = source
                .get("shape")
                .and_then(Value::as_array)
                .ok_or("ArrayData export requires shape")?
                .iter()
                .map(|value| value.as_u64().and_then(|size| usize::try_from(size).ok()))
                .collect::<Option<Vec<_>>>()
                .ok_or("ArrayData export shape must contain integer dimensions")?;
            let dtype = source
                .get("dtype")
                .and_then(Value::as_str)
                .ok_or("ArrayData export requires dtype")?;
            let payload = self
                .dataset_frames
                .raw_payload(resource_id)
                .ok_or("awaiting completed ArrayData generation")?;
            sample_dense_xy(payload, &shape, dtype, point_limit)
                .map_err(|error| error.to_string())?
        } else {
            match view.row_range {
                Some((start, stop)) => self.dataset_frames.sample_xy_window(
                    resource_id,
                    x_field,
                    y_field,
                    view.truthy_filter_field,
                    start,
                    stop,
                    point_limit,
                ),
                None if view.truthy_filter_field.is_some() => {
                    self.dataset_frames.sample_xy_where_truthy(
                        resource_id,
                        x_field,
                        y_field,
                        view.truthy_filter_field.expect("checked above"),
                        point_limit,
                    )
                }
                None => self
                    .dataset_frames
                    .sample_xy(resource_id, x_field, y_field, point_limit),
            }
            .map_err(|error| error.to_string())?
            .ok_or("awaiting completed dataset generation")?
        };
        let sort_axis = match view.sort_field {
            Some(field) if field == x_field => 0,
            Some(field) if field == y_field => 1,
            Some(field) => {
                return Err(format!(
                    "DatasetView sort field {field:?} must match chart x or y role"
                ));
            }
            None => 0,
        };
        if matches!(node.chart.as_str(), "line" | "area" | "box_plot") || view.sort_field.is_some()
        {
            let mut points = x.into_iter().zip(y).collect::<Vec<_>>();
            points.sort_by(|left, right| {
                let ordering = if sort_axis == 0 {
                    left.0.total_cmp(&right.0)
                } else {
                    left.1.total_cmp(&right.1)
                };
                if view.sort_descending {
                    ordering.reverse()
                } else {
                    ordering
                }
            });
            (x, y) = points.into_iter().unzip();
        }
        match node.chart.as_str() {
            "scatter" => {
                let mut chart = scatter(&x, &y).title(title);
                chart = px_apply_scatter_primary(chart, node, theme);
                if let Some(radius) = node.point_radius {
                    chart = chart.point_radius(radius);
                }
                if let Some(opacity) = node.opacity {
                    chart = chart.opacity(opacity);
                }
                if let Some(ratio) = node.aspect_ratio {
                    chart = chart.aspect_ratio(ratio);
                }
                if node.x_log.unwrap_or(false) {
                    chart = chart.x_scale(gpui_px::ScaleType::Log);
                }
                if node.y_log.unwrap_or(false) {
                    chart = chart.y_scale(gpui_px::ScaleType::Log);
                }
                if let Some([min, max]) = node.x_range {
                    chart = chart.x_range(min, max);
                }
                if let Some([min, max]) = node.y_range {
                    chart = chart.y_range(min, max);
                }
                chart.resource_static_result(options)
            }
            "line" => {
                let mut chart = line(&x, &y).title(title);
                chart = px_apply_line_primary(chart, node, theme);
                if let Some(curve) = node.curve.as_deref() {
                    chart = chart.curve(px_curve(curve));
                }
                if let Some(dash) = node.dash_style.as_deref() {
                    chart = chart.dash_style(dash);
                }
                if let Some(show) = node.show_points {
                    chart = chart.show_points(show);
                }
                if let Some(width) = node.stroke_width {
                    chart = chart.stroke_width(width);
                }
                if let Some(opacity) = node.opacity {
                    chart = chart.opacity(opacity);
                }
                if let Some(ratio) = node.aspect_ratio {
                    chart = chart.aspect_ratio(ratio);
                }
                if node.x_log.unwrap_or(false) {
                    chart = chart.x_scale(gpui_px::ScaleType::Log);
                }
                if node.y_log.unwrap_or(false) {
                    chart = chart.y_scale(gpui_px::ScaleType::Log);
                }
                if let Some(label) = &node.x_label {
                    chart = chart.x_label(label.clone());
                }
                if let Some(label) = &node.y_label {
                    chart = chart.y_label(label.clone());
                }
                if let Some(label) = &node.y2_label {
                    chart = chart.y2_label(label.clone());
                }
                if let Some([min, max]) = node.x_range {
                    chart = chart.x_range(min, max);
                }
                if let Some([min, max]) = node.y_range {
                    chart = chart.y_range(min, max);
                }
                if let Some([min, max]) = node.y2_range {
                    chart = chart.y2_range(min, max);
                }
                chart.resource_static_result(options)
            }
            "area" => {
                let mut chart = area(&x, &y).title(title);
                chart = px_apply_area_presentation(chart, node, theme);
                if let Some(opacity) = node.opacity {
                    chart = chart.opacity(opacity);
                }
                if let Some(ratio) = node.aspect_ratio {
                    chart = chart.aspect_ratio(ratio);
                }
                chart.resource_static_result(options)
            }
            "box_plot" => {
                let mut chart = boxplot(&x, &y).title(title);
                chart = px_apply_boxplot_presentation(chart, node, theme);
                if let Some(opacity) = node.box_opacity {
                    chart = chart.box_opacity(opacity);
                }
                if let Some(width) = node.box_width {
                    chart = chart.box_width(width);
                }
                if let Some(radius) = node.outlier_radius {
                    chart = chart.outlier_radius(radius);
                }
                if let Some(bins) = node.bins {
                    chart = chart.bins(bins);
                }
                if let Some(width) = node.stroke_width {
                    chart = chart.stroke_width(width);
                }
                if let Some(ratio) = node.aspect_ratio {
                    chart = chart.aspect_ratio(ratio);
                }
                chart.resource_static_result(options)
            }
            other => return Err(format!("unsupported resource chart export {other:?}")),
        }
        .map_err(|error| error.clone())
    }

    fn render_resource_chart(
        &mut self,
        node: &PxChartV2Node,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A chart can keep its stable ID while its interaction handlers are
        // removed by a snapshot. Do not let the old host-owned zoom/brush
        // state remain queryable in that non-interactive configuration.
        if node.viewport_action.is_none() && node.selection_action.is_none() {
            self.chart_interactions.remove(&node.id);
        }
        let source = node.data.get("source").unwrap_or(&node.data);
        let parsed_view = supported_dataset_view(source, true);
        let view_validation_error = parsed_view
            .clone()
            .and_then(|view| {
                if view.sort_field.is_some()
                    && view.aggregations.is_empty()
                    && !matches!(node.chart.as_str(), "scatter" | "line")
                {
                    return Err(format!(
                        "DatasetView sort is not yet supported by {} charts",
                        node.chart
                    ));
                }
                if view.sort_field.is_some()
                    && view.row_range.is_some()
                    && view.aggregations.is_empty()
                {
                    return Err("DatasetView sort plus range is not yet supported by charts".into());
                }
                if let Some(roles) = node.data.get("roles").and_then(Value::as_object) {
                    view.require_projected_fields(roles.values().filter_map(Value::as_str))?;
                }
                Ok(())
            })
            .err();
        // Support the deliberately small, serializable predicate used by the
        // Python d3rs showcase: `view.filter(data.col("enabled"))`. Other
        // DatasetView operations remain declarations until the host has their
        // corresponding columnar kernels.
        let truthy_filter_field =
            source
                .get("operations")
                .and_then(Value::as_array)
                .and_then(|operations| {
                    operations.iter().rev().find_map(|operation| {
                        (operation.get("op").and_then(Value::as_str) == Some("filter"))
                            .then_some(operation)
                            .and_then(|operation| operation.get("expression"))
                            .filter(|expression| {
                                expression.get("op").and_then(Value::as_str) == Some("field")
                            })
                            .and_then(|expression| expression.get("args"))
                            .and_then(Value::as_array)
                            .and_then(|args| args.first())
                            .and_then(Value::as_str)
                    })
                });
        let view_range =
            source
                .get("operations")
                .and_then(Value::as_array)
                .and_then(|operations| {
                    operations.iter().find_map(|operation| {
                        (operation.get("op").and_then(Value::as_str) == Some("range")).then(
                            || {
                                let start = operation
                                    .get("start")
                                    .and_then(Value::as_u64)
                                    .and_then(|value| usize::try_from(value).ok())?;
                                let stop = operation
                                    .get("stop")
                                    .and_then(Value::as_u64)
                                    .and_then(|value| usize::try_from(value).ok())?;
                                Some((start, stop))
                            },
                        )?
                    })
                });
        let source = if source.get("kind").and_then(Value::as_str) == Some("dataset_view") {
            source.get("dataset").unwrap_or(source)
        } else {
            source
        };
        let resource_id = source
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("resource");
        let chart_element = (|| -> Result<AnyElement, String> {
            if let Some(error) = view_validation_error {
                return Err(error);
            }
            let point_limit = match node.lod.as_str() {
                "aggressive" => 128,
                "auto" => 512,
                "off" => 4096,
                _ => return Err("unsupported resource chart LOD policy".into()),
            };
            let view = parsed_view.as_ref().map_err(Clone::clone)?;
            let aggregated = if view.aggregations.is_empty() {
                None
            } else {
                Some(
                    aggregate_chart_rows(&self.dataset_frames, resource_id, view, point_limit)?
                        .ok_or("awaiting completed aggregate dataset generation")?,
                )
            };
            let filtered = if aggregated.is_none() {
                filtered_chart_rows(
                    &self.dataset_frames,
                    resource_id,
                    view,
                    node.data.get("roles").and_then(Value::as_object),
                    point_limit,
                )?
            } else {
                None
            };
            let grid_chart = matches!(
                node.chart.as_str(),
                "heatmap" | "contour" | "isoline" | "surface"
            );
            if node.chart == "treemap" {
                let roles = node
                    .data
                    .get("roles")
                    .and_then(Value::as_object)
                    .ok_or("treemap resource chart requires data-binding roles")?;
                let id_field = roles
                    .get("row_id")
                    .and_then(Value::as_str)
                    .ok_or("treemap resource chart requires row_id field")?;
                let parent_field = roles
                    .get("parent")
                    .and_then(Value::as_str)
                    .ok_or("treemap resource chart requires parent field")?;
                let value_field = roles
                    .get("size")
                    .and_then(Value::as_str)
                    .ok_or("treemap resource chart requires size field")?;
                let rows = match aggregated.as_ref().or(filtered.as_ref()) {
                    Some(rows) => rows
                        .treemap_rows(id_field, parent_field, value_field)
                        .map_err(|error| error.to_string())?,
                    None => self
                        .dataset_frames
                        .treemap_rows(resource_id, id_field, parent_field, value_field)
                        .map_err(|error| error.to_string())?
                        .ok_or("awaiting completed dataset generation")?,
                };
                let root = resource_treemap_node(&rows)?;
                let method = match node.tiling_method.as_deref().unwrap_or("squarify") {
                    "binary" => gpui_px::TilingMethod::Binary,
                    "slice" => gpui_px::TilingMethod::Slice,
                    "dice" => gpui_px::TilingMethod::Dice,
                    "slice_dice" => gpui_px::TilingMethod::SliceDice,
                    _ => gpui_px::TilingMethod::Squarify,
                };
                let mut chart = treemap(&root)
                    .title(node.title.clone().unwrap_or_else(|| node.chart.clone()))
                    .tiling_method(method)
                    .padding(node.padding.unwrap_or(1.0))
                    .size(640.0, 320.0)
                    .apply_resource_sizing(node)
                    .apply_resource_renderer(node);
                chart = px_apply_treemap_presentation(chart, node, theme);
                if let (Some(action), Some(sink)) = (
                    node.selection_action.clone(),
                    self.session
                        .as_ref()
                        .map(super::python::PythonSession::event_sink),
                ) {
                    let node_id = node.id.clone();
                    chart = chart.on_click(move |row_id, value| {
                        let _ = sink.dispatch(
                            node_id.clone(),
                            "selection_change",
                            Some(action.clone()),
                            serde_json::json!({"keys": [row_id], "row_id": row_id, "value": value}),
                        );
                    });
                }
                return chart
                    .build()
                    .map(IntoElement::into_any_element)
                    .map_err(|error| error.to_string());
            }
            if matches!(node.chart.as_str(), "bar" | "pie" | "donut")
                && source.get("kind").and_then(Value::as_str) != Some("array_data")
            {
                let roles = node
                    .data
                    .get("roles")
                    .and_then(Value::as_object)
                    .ok_or("categorical resource chart requires data-binding roles")?;
                let label_field = roles
                    .get("label")
                    .or_else(|| roles.get("x"))
                    .and_then(Value::as_str)
                    .ok_or("categorical resource chart requires a label or x field")?;
                let value_field = roles
                    .get("y")
                    .and_then(Value::as_str)
                    .ok_or("categorical resource chart requires a y field")?;
                let series_field = roles.get("series").and_then(Value::as_str);
                let color_field = roles.get("color").and_then(Value::as_str);
                if node.chart == "bar" && (series_field.is_some() || color_field.is_some()) {
                    let grouped = match aggregated.as_ref().or(filtered.as_ref()) {
                        Some(rows) => rows
                            .sample_bar_series(label_field, value_field, series_field, color_field)
                            .map_err(|error| error.to_string())?,
                        None => self
                            .dataset_frames
                            .sample_bar_series(
                                resource_id,
                                label_field,
                                value_field,
                                series_field,
                                color_field,
                                truthy_filter_field,
                                view_range,
                                point_limit,
                            )
                            .map_err(|error| error.to_string())?
                            .ok_or("awaiting completed dataset generation")?,
                    };
                    let first = grouped
                        .series
                        .first()
                        .ok_or("categorical resource chart has no finite series values")?;
                    let edges: Vec<f64> = (0..=grouped.categories.len())
                        .map(|index| index as f64)
                        .collect();
                    let all_values: Vec<f64> = grouped
                        .series
                        .iter()
                        .flat_map(|series| series.values.iter().copied())
                        .collect();
                    let interaction =
                        self.resource_chart_interaction(node, &edges, &all_values, cx);
                    let mut view = (0, grouped.categories.len());
                    let mut y_domain = None;
                    if let Some(state) = interaction.as_ref() {
                        let x = state.x_domain();
                        view = Self::bar_visible_range(x.0, x.1, grouped.categories.len());
                        y_domain = Some(state.y_domain());
                    }
                    let title = node.title.clone().unwrap_or_else(|| node.chart.clone());
                    let mut chart = bar(
                        &grouped.categories[view.0..view.1],
                        &first.values[view.0..view.1],
                    )
                    .title(title)
                    .label(first.label.clone())
                    .color(px_resource_series_color(first.color.as_deref(), 0, theme))
                    .annotations(px_annotation_nodes(&node.annotations))
                    .size(640.0, 320.0)
                    .apply_resource_sizing(node)
                    .apply_resource_renderer(node);
                    chart = px_apply_bar_primary(chart, node, theme);
                    if let Some(gap) = node.bar_gap {
                        chart = chart.bar_gap(gap);
                    }
                    if let Some(radius) = node.border_radius {
                        chart = chart.border_radius(radius);
                    }
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    if node.y_log.unwrap_or(false) {
                        chart = chart.y_scale(gpui_px::ScaleType::Log);
                    }
                    let y_range = y_domain.map(|(lo, hi)| [lo, hi]).or(node.y_range);
                    if let Some([min, max]) = y_range {
                        chart = chart.y_range(min, max);
                    }
                    for (index, series) in grouped.series.iter().enumerate().skip(1) {
                        chart = chart.add_series(
                            &series.values[view.0..view.1],
                            Some(series.label.clone()),
                            px_resource_series_color(series.color.as_deref(), index, theme),
                            1.0,
                        );
                    }
                    if let Some(position) = node.legend_position.as_deref() {
                        chart = chart.legend_position(px_legend_position(position));
                    }
                    return chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map(|chart| {
                            wrap_resource_chart_interaction(&node.id, chart, interaction.clone())
                        })
                        .map_err(|error| error.to_string());
                }
                let (categories, values) = match aggregated.as_ref().or(filtered.as_ref()) {
                    Some(rows) => rows
                        .sample_label_values(label_field, value_field)
                        .map_err(|error| error.to_string())?,
                    None => self
                        .dataset_frames
                        .sample_label_values(
                            resource_id,
                            label_field,
                            value_field,
                            truthy_filter_field,
                            view_range,
                            point_limit,
                        )
                        .map_err(|error| error.to_string())?
                        .ok_or("awaiting completed dataset generation")?,
                };
                if categories.is_empty() {
                    return Err("categorical resource chart has no finite values".into());
                }
                // Category edges in px index space align the retained
                // interaction domains with the rendered bar slots.
                let edges: Vec<f64> = (0..=categories.len()).map(|index| index as f64).collect();
                let interaction = self.resource_chart_interaction(node, &edges, &values, cx);
                let mut view = (0, categories.len());
                let mut y_domain = None;
                if let Some(state) = interaction.as_ref() {
                    let x = state.x_domain();
                    view = Self::bar_visible_range(x.0, x.1, categories.len());
                    y_domain = Some(state.y_domain());
                }
                let title = node.title.clone().unwrap_or_else(|| node.chart.clone());
                return match node.chart.as_str() {
                    "bar" => {
                        let mut chart = bar(&categories[view.0..view.1], &values[view.0..view.1])
                            .title(title)
                            .annotations(px_annotation_nodes(&node.annotations))
                            .size(640.0, 320.0)
                            .apply_resource_sizing(node)
                            .apply_resource_renderer(node);
                        chart = px_apply_bar_primary(chart, node, theme);
                        if let Some(gap) = node.bar_gap {
                            chart = chart.bar_gap(gap);
                        }
                        if let Some(radius) = node.border_radius {
                            chart = chart.border_radius(radius);
                        }
                        if let Some(opacity) = node.opacity {
                            chart = chart.opacity(opacity);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        if node.y_log.unwrap_or(false) {
                            chart = chart.y_scale(gpui_px::ScaleType::Log);
                        }
                        let y_range = y_domain.map(|(lo, hi)| [lo, hi]).or(node.y_range);
                        if let Some([min, max]) = y_range {
                            chart = chart.y_range(min, max);
                        }
                        if let Some(position) = node.legend_position.as_deref() {
                            chart = chart.legend_position(px_legend_position(position));
                        }
                        chart
                            .build()
                            .map(IntoElement::into_any_element)
                            .map(|chart| {
                                wrap_resource_chart_interaction(
                                    &node.id,
                                    chart,
                                    interaction.clone(),
                                )
                            })
                            .map_err(|error| error.to_string())
                    }
                    "pie" => {
                        let mut chart = pie(&values).labels(&categories).title(title);
                        chart = px_apply_pie_presentation(chart, node, theme);
                        if let Some(hole) = node.hole {
                            chart = chart.hole(hole);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        chart
                            .build()
                            .map(IntoElement::into_any_element)
                            .map_err(|error| error.to_string())
                    }
                    "donut" => {
                        let mut chart = donut(&values).labels(&categories).title(title);
                        chart = px_apply_pie_presentation(chart, node, theme);
                        if let Some(hole) = node.hole {
                            chart = chart.hole(hole);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        chart
                            .build()
                            .map(IntoElement::into_any_element)
                            .map_err(|error| error.to_string())
                    }
                    _ => unreachable!("guarded categorical chart kind"),
                };
            }
            if matches!(node.chart.as_str(), "scatter" | "line")
                && source.get("kind").and_then(Value::as_str) != Some("array_data")
            {
                let roles = node
                    .data
                    .get("roles")
                    .and_then(Value::as_object)
                    .ok_or("resource chart requires data-binding roles")?;
                let series_field = roles.get("series").and_then(Value::as_str);
                let color_field = roles.get("color").and_then(Value::as_str);
                let dash_field = roles.get("dash").and_then(Value::as_str);
                let y2_field = roles.get("y2").and_then(Value::as_str);
                let key_field = node
                    .selection_action
                    .as_ref()
                    .and_then(|_| roles.get("row_id"))
                    .and_then(Value::as_str);
                if series_field.is_some()
                    || color_field.is_some()
                    || key_field.is_some()
                    || dash_field.is_some()
                    || y2_field.is_some()
                {
                    let x_field = roles
                        .get("x")
                        .and_then(Value::as_str)
                        .ok_or("resource chart requires an x field")?;
                    let y_field = roles
                        .get("y")
                        .and_then(Value::as_str)
                        .ok_or("resource chart requires a y field")?;
                    let mut series = match aggregated.as_ref().or(filtered.as_ref()) {
                        Some(rows) => rows
                            .sample_xy_series(
                                x_field,
                                y_field,
                                series_field,
                                color_field,
                                key_field,
                                dash_field,
                                None,
                            )
                            .map_err(|error| error.to_string())?,
                        None => self
                            .dataset_frames
                            .sample_xy_series(XySeriesSampleRequest {
                                resource_id,
                                x_field,
                                y_field,
                                series_field,
                                color_field,
                                key_field,
                                dash_field,
                                y0_field: None,
                                predicate_field: truthy_filter_field,
                                row_range: view_range,
                                max_points: point_limit,
                            })
                            .map_err(|error| error.to_string())?
                            .ok_or("awaiting completed dataset generation")?,
                    };
                    let mut y2_series = if let Some(y2_field) = y2_field {
                        match aggregated.as_ref().or(filtered.as_ref()) {
                            Some(rows) => rows
                                .sample_xy_series(
                                    x_field,
                                    y2_field,
                                    series_field,
                                    color_field,
                                    None,
                                    dash_field,
                                    None,
                                )
                                .map_err(|error| error.to_string())?,
                            None => self
                                .dataset_frames
                                .sample_xy_series(XySeriesSampleRequest {
                                    resource_id,
                                    x_field,
                                    y_field: y2_field,
                                    series_field,
                                    color_field,
                                    key_field: None,
                                    dash_field,
                                    y0_field: None,
                                    predicate_field: truthy_filter_field,
                                    row_range: view_range,
                                    max_points: point_limit,
                                })
                                .map_err(|error| error.to_string())?
                                .ok_or("awaiting completed dataset generation")?,
                        }
                    } else {
                        Vec::new()
                    };
                    if series.is_empty() {
                        return Err("resource chart has no finite series values".into());
                    }
                    let sort_axis = match view.sort_field {
                        Some(field) if field == x_field => 0,
                        Some(field) if field == y_field => 1,
                        Some(field) => {
                            return Err(format!(
                                "DatasetView sort field {field:?} must match chart x or y role"
                            ));
                        }
                        None => 0,
                    };
                    if node.chart == "line" || view.sort_field.is_some() {
                        for item in &mut series {
                            let mut points = item
                                .x
                                .iter()
                                .copied()
                                .zip(item.y.iter().copied())
                                .zip(item.keys.iter().cloned())
                                .map(|((x, y), key)| (x, y, key))
                                .collect::<Vec<_>>();
                            points.sort_by(|left, right| {
                                let ordering = if sort_axis == 0 {
                                    left.0.total_cmp(&right.0)
                                } else {
                                    left.1.total_cmp(&right.1)
                                };
                                if view.sort_descending {
                                    ordering.reverse()
                                } else {
                                    ordering
                                }
                            });
                            item.x = points.iter().map(|point| point.0).collect();
                            item.y = points.iter().map(|point| point.1).collect();
                            item.keys = points.into_iter().map(|point| point.2).collect();
                        }
                        for item in &mut y2_series {
                            let mut points = item
                                .x
                                .iter()
                                .copied()
                                .zip(item.y.iter().copied())
                                .collect::<Vec<_>>();
                            points.sort_by(|left, right| {
                                let ordering = if sort_axis == 0 {
                                    left.0.total_cmp(&right.0)
                                } else {
                                    left.1.total_cmp(&right.1)
                                };
                                if view.sort_descending {
                                    ordering.reverse()
                                } else {
                                    ordering
                                }
                            });
                            (item.x, item.y) = points.into_iter().unzip();
                        }
                    }
                    let title = node.title.clone().unwrap_or_else(|| node.chart.clone());
                    let all_x = series
                        .iter()
                        .flat_map(|item| item.x.iter().copied())
                        .collect::<Vec<_>>();
                    let all_y = series
                        .iter()
                        .flat_map(|item| item.y.iter().copied())
                        .collect::<Vec<_>>();
                    let mut interaction = self.resource_chart_interaction(node, &all_x, &all_y, cx);
                    let active_domains = interaction
                        .as_ref()
                        .map(|state| (state.x_domain(), state.y_domain()));
                    if let (Some(state), Some(action), Some(sink), Some(domains)) = (
                        interaction.clone(),
                        node.selection_action.clone(),
                        self.session
                            .as_ref()
                            .map(super::python::PythonSession::event_sink),
                        active_domains,
                    ) {
                        let candidates = series
                            .iter()
                            .flat_map(|item| {
                                item.x
                                    .iter()
                                    .copied()
                                    .zip(item.y.iter().copied())
                                    .zip(item.keys.iter().cloned())
                                    .map(|((x, y), key)| (x, y, key, item.label.clone()))
                            })
                            .filter(|(_, _, key, _)| !key.is_empty())
                            .collect::<Vec<_>>();
                        let hit_points = candidates
                            .iter()
                            .map(|(x, y, _, _)| (*x, *y))
                            .collect::<Vec<_>>();
                        let node_id = node.id.clone();
                        let interaction_size = (
                            f64::from(node.width.unwrap_or(640.0)),
                            f64::from(node.height.unwrap_or(320.0)),
                        );
                        let selected_state = state.on_plot_click(move |(click_x, click_y)| {
                            if let Some(index) = gpui_px::interaction::nearest_point_index(
                                &hit_points,
                                (click_x, click_y),
                                domains.0,
                                domains.1,
                                interaction_size,
                                12.0,
                            ) {
                                let (x, y, key, label) = &candidates[index];
                                let _ = sink.dispatch(
                                    node_id.clone(),
                                    "selection_change",
                                    Some(action.clone()),
                                    serde_json::json!({
                                        "keys": [key],
                                        "row_id": key,
                                        "x": x,
                                        "y": y,
                                        "series": label,
                                        "point_index": index,
                                    }),
                                );
                            }
                        });
                        self.chart_interactions
                            .insert(node.id.clone(), selected_state.clone());
                        interaction = Some(selected_state);
                    }
                    let first = &series[0];
                    return if node.chart == "scatter" {
                        let mut chart = scatter(&first.x, &first.y)
                            .title(title)
                            .label(first.label.clone())
                            .color(px_resource_series_color(first.color.as_deref(), 0, theme))
                            .annotations(px_annotation_nodes(&node.annotations))
                            .point_radius(node.point_radius.unwrap_or(5.0))
                            .size(640.0, 320.0)
                            .apply_resource_sizing(node)
                            .apply_resource_renderer(node);
                        chart = px_apply_scatter_primary(chart, node, theme);
                        if let Some(opacity) = node.opacity {
                            chart = chart.opacity(opacity);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        if node.x_log.unwrap_or(false) {
                            chart = chart.x_scale(gpui_px::ScaleType::Log);
                        }
                        if node.y_log.unwrap_or(false) {
                            chart = chart.y_scale(gpui_px::ScaleType::Log);
                        }
                        if let Some([min, max]) = node.x_range {
                            chart = chart.x_range(min, max);
                        }
                        if let Some([min, max]) = node.y_range {
                            chart = chart.y_range(min, max);
                        }
                        for (index, item) in series.iter().enumerate().skip(1) {
                            chart = chart.add_series(
                                &item.x,
                                &item.y,
                                Some(item.label.clone()),
                                px_resource_series_color(item.color.as_deref(), index, theme),
                                node.point_radius.unwrap_or(5.0),
                                1.0,
                            );
                        }
                        if let Some(position) = node.legend_position.as_deref() {
                            chart = chart.legend_position(px_legend_position(position));
                        }
                        if let Some((x, y)) = active_domains {
                            chart = chart.x_range(x.0, x.1).y_range(y.0, y.1);
                        }
                        chart
                            .build()
                            .map(IntoElement::into_any_element)
                            .map(|chart| {
                                wrap_resource_chart_interaction(
                                    &node.id,
                                    chart,
                                    interaction.clone(),
                                )
                            })
                            .map_err(|error| error.to_string())
                    } else {
                        let mut chart = line(&first.x, &first.y)
                            .title(title)
                            .label(first.label.clone())
                            .color(px_resource_series_color(first.color.as_deref(), 0, theme))
                            .annotations(px_annotation_nodes(&node.annotations))
                            .size(640.0, 320.0)
                            .apply_resource_sizing(node)
                            .apply_resource_renderer(node);
                        chart = px_apply_line_primary(chart, node, theme);
                        if let (Some(action), Some(sink)) = (
                            node.legend_action.clone(),
                            self.session
                                .as_ref()
                                .map(super::python::PythonSession::event_sink),
                        ) {
                            let node_id = node.id.clone();
                            chart = chart.on_legend_click(move |index, _window, _cx| {
                                let _ = sink.dispatch(
                                    node_id.clone(),
                                    "legend_click",
                                    Some(action.clone()),
                                    serde_json::json!({"series_index": index}),
                                );
                            });
                        }
                        if let Some(curve) = node.curve.as_deref() {
                            chart = chart.curve(px_curve(curve));
                        }
                        if let Some(dash) = node.dash_style.as_deref() {
                            chart = chart.dash_style(dash);
                        }
                        if let Some(show) = node.show_points {
                            chart = chart.show_points(show);
                        }
                        if let Some(dash) = first.dash.as_deref() {
                            chart = chart.dash_style(dash);
                        }
                        if let Some(width) = node.stroke_width {
                            chart = chart.stroke_width(width);
                        }
                        if let Some(opacity) = node.opacity {
                            chart = chart.opacity(opacity);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        if node.x_log.unwrap_or(false) {
                            chart = chart.x_scale(gpui_px::ScaleType::Log);
                        }
                        if node.y_log.unwrap_or(false) {
                            chart = chart.y_scale(gpui_px::ScaleType::Log);
                        }
                        if let Some(label) = &node.x_label {
                            chart = chart.x_label(label.clone());
                        }
                        if let Some(label) = &node.y_label {
                            chart = chart.y_label(label.clone());
                        }
                        if let Some([min, max]) = node.x_range {
                            chart = chart.x_range(min, max);
                        }
                        if let Some([min, max]) = node.y_range {
                            chart = chart.y_range(min, max);
                        }
                        for (index, item) in series.iter().enumerate().skip(1) {
                            chart = chart.add_series_with_x(
                                &item.x,
                                &item.y,
                                Some(item.label.clone()),
                                px_resource_series_color(item.color.as_deref(), index, theme),
                                2.0,
                                1.0,
                            );
                            if let Some(dash) = item.dash.as_deref() {
                                chart = chart.series_dash_style(dash);
                            }
                        }
                        if let Some(label) = &node.y2_label {
                            chart = chart.y2_label(label.clone());
                        }
                        if let Some([min, max]) = node.y2_range {
                            chart = chart.y2_range(min, max);
                        }
                        for (index, item) in y2_series.iter().enumerate() {
                            chart = chart.add_series_y2_with_x(
                                &item.x,
                                &item.y,
                                Some(format!("{} (y2)", item.label)),
                                px_resource_series_color(
                                    item.color.as_deref(),
                                    series.len() + index,
                                    theme,
                                ),
                                2.0,
                                1.0,
                            );
                            if let Some(dash) = item.dash.as_deref() {
                                chart = chart.series_dash_style(dash);
                            }
                        }
                        if let Some(position) = node.legend_position.as_deref() {
                            chart = chart.legend_position(px_legend_position(position));
                        }
                        if let Some((x, y)) = active_domains {
                            chart = chart.x_range(x.0, x.1).y_range(y.0, y.1);
                        }
                        chart
                            .build()
                            .map(IntoElement::into_any_element)
                            .map(|chart| {
                                wrap_resource_chart_interaction(
                                    &node.id,
                                    chart,
                                    interaction.clone(),
                                )
                            })
                            .map_err(|error| error.to_string())
                    };
                }
            }
            if node.chart == "area"
                && source.get("kind").and_then(Value::as_str) != Some("array_data")
            {
                let roles = node
                    .data
                    .get("roles")
                    .and_then(Value::as_object)
                    .ok_or("resource area chart requires data-binding roles")?;
                if let Some(y0_field) = roles.get("y0").and_then(Value::as_str) {
                    let x_field = roles
                        .get("x")
                        .and_then(Value::as_str)
                        .ok_or("resource area chart requires an x field")?;
                    let y_field = roles
                        .get("y")
                        .and_then(Value::as_str)
                        .ok_or("resource area chart requires a y field")?;
                    let mut series = match aggregated.as_ref().or(filtered.as_ref()) {
                        Some(rows) => rows
                            .sample_xy_series(
                                x_field,
                                y_field,
                                None,
                                None,
                                None,
                                None,
                                Some(y0_field),
                            )
                            .map_err(|error| error.to_string())?,
                        None => self
                            .dataset_frames
                            .sample_xy_series(XySeriesSampleRequest {
                                resource_id,
                                x_field,
                                y_field,
                                series_field: None,
                                color_field: None,
                                key_field: None,
                                dash_field: None,
                                y0_field: Some(y0_field),
                                predicate_field: truthy_filter_field,
                                row_range: view_range,
                                max_points: point_limit,
                            })
                            .map_err(|error| error.to_string())?
                            .ok_or("awaiting completed dataset generation")?,
                    };
                    let first = series
                        .first_mut()
                        .ok_or("resource area chart has no finite values")?;
                    if first.y0.len() != first.x.len() {
                        return Err("resource area chart y0 values are not aligned".into());
                    }
                    if let Some(field) = view.sort_field {
                        let sort_axis = match field {
                            field if field == x_field => 0,
                            field if field == y_field => 1,
                            _ => {
                                return Err(
                                    "DatasetView sort field must match chart x or y role".into()
                                );
                            }
                        };
                        let mut points = first
                            .x
                            .iter()
                            .copied()
                            .zip(first.y.iter().copied())
                            .zip(first.y0.iter().copied())
                            .map(|((x, y), y0)| (x, y, y0))
                            .collect::<Vec<_>>();
                        points.sort_by(|left, right| {
                            let ordering = if sort_axis == 0 {
                                left.0.total_cmp(&right.0)
                            } else {
                                left.1.total_cmp(&right.1)
                            };
                            if view.sort_descending {
                                ordering.reverse()
                            } else {
                                ordering
                            }
                        });
                        (first.x, first.y, first.y0) = points.into_iter().fold(
                            (Vec::new(), Vec::new(), Vec::new()),
                            |mut values, (x, y, y0)| {
                                values.0.push(x);
                                values.1.push(y);
                                values.2.push(y0);
                                values
                            },
                        );
                    }
                    let mut chart = area(&first.x, &first.y)
                        .y0(&first.y0)
                        .title(node.title.clone().unwrap_or_else(|| "Area".into()))
                        .size(640.0, 320.0)
                        .apply_resource_sizing(node)
                        .apply_resource_renderer(node);
                    chart = px_apply_area_presentation(chart, node, theme);
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    return chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map_err(|error| error.to_string());
                }
            }

            let sampled = if grid_chart {
                Ok(None)
            } else if let Some(rows) = aggregated.as_ref().or(filtered.as_ref()) {
                let roles = node
                    .data
                    .get("roles")
                    .and_then(Value::as_object)
                    .ok_or("aggregate chart requires x/y data-binding roles")?;
                let x_field = roles
                    .get("x")
                    .and_then(Value::as_str)
                    .ok_or("aggregate chart requires an x field")?;
                let y_field = roles
                    .get("y")
                    .and_then(Value::as_str)
                    .ok_or("aggregate chart requires a y field")?;
                rows.sample_xy_series(x_field, y_field, None, None, None, None, None)
                    .map(|series| series.into_iter().next().map(|series| (series.x, series.y)))
            } else if source.get("kind").and_then(Value::as_str) == Some("array_data") {
                let shape = source
                    .get("shape")
                    .and_then(Value::as_array)
                    .ok_or("ArrayData chart requires shape")?
                    .iter()
                    .map(|value| value.as_u64().and_then(|size| usize::try_from(size).ok()))
                    .collect::<Option<Vec<_>>>()
                    .ok_or("ArrayData shape must contain positive integer dimensions")?;
                let dtype = source
                    .get("dtype")
                    .and_then(Value::as_str)
                    .ok_or("ArrayData chart requires dtype")?;
                self.dataset_frames
                    .raw_payload(resource_id)
                    .map(|payload| sample_dense_xy(payload, &shape, dtype, point_limit))
                    .transpose()
            } else {
                let roles = node
                    .data
                    .get("roles")
                    .and_then(Value::as_object)
                    .ok_or("resource chart requires x/y data-binding roles")?;
                let x_field = roles
                    .get("x")
                    .and_then(Value::as_str)
                    .ok_or("resource chart requires an x field")?;
                let y_field = roles
                    .get("y")
                    .and_then(Value::as_str)
                    .ok_or("resource chart requires a y field")?;
                match view_range {
                    Some((start, stop)) => self.dataset_frames.sample_xy_window(
                        resource_id,
                        x_field,
                        y_field,
                        truthy_filter_field,
                        start,
                        stop,
                        point_limit,
                    ),
                    None => match truthy_filter_field {
                        Some(field) => self.dataset_frames.sample_xy_where_truthy(
                            resource_id,
                            x_field,
                            y_field,
                            field,
                            point_limit,
                        ),
                        None => self.dataset_frames.sample_xy(
                            resource_id,
                            x_field,
                            y_field,
                            point_limit,
                        ),
                    },
                }
            };
            if matches!(
                node.chart.as_str(),
                "heatmap" | "contour" | "isoline" | "surface"
            ) {
                let shape = source
                    .get("shape")
                    .and_then(Value::as_array)
                    .ok_or("ArrayData grid chart requires shape")?
                    .iter()
                    .map(|value| value.as_u64().and_then(|size| usize::try_from(size).ok()))
                    .collect::<Option<Vec<_>>>()
                    .ok_or("ArrayData grid shape must contain positive integer dimensions")?;
                let dtype = source
                    .get("dtype")
                    .and_then(Value::as_str)
                    .ok_or("ArrayData grid chart requires dtype")?;
                let payload = self
                    .dataset_frames
                    .raw_payload(resource_id)
                    .ok_or("awaiting completed ArrayData generation")?;
                let (z, width, height) =
                    dense_grid(payload, &shape, dtype).map_err(|error| error.to_string())?;
                let title = node.title.clone().unwrap_or_else(|| node.chart.clone());
                return match node.chart.as_str() {
                    "heatmap" => {
                        let mut chart = heatmap(&z, width, height).color_scale(color_scale(
                            node.color_scale.as_deref().unwrap_or("viridis"),
                        ));
                        chart = px_dense_axes!(chart, node);
                        if let Some(opacity) = node.opacity {
                            chart = chart.opacity(opacity);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        chart
                            .title(title)
                            .size(640.0, 320.0)
                            .apply_resource_sizing(node)
                            .apply_resource_renderer(node)
                            .build()
                            .map(IntoElement::into_any_element)
                            .map_err(|error| error.to_string())
                    }
                    "contour" => {
                        let mut chart = contour(&z, width, height).color_scale(color_scale(
                            node.color_scale.as_deref().unwrap_or("viridis"),
                        ));
                        chart = px_dense_axes!(chart, node);
                        if let Some(opacity) = node.opacity {
                            chart = chart.opacity(opacity);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        if let Some(factor) = node.contour_upsample_factor {
                            chart = chart.contour_upsample_factor(factor);
                        }
                        if let Some(thresholds) = &node.thresholds {
                            chart = chart.thresholds(thresholds.clone());
                        }
                        chart
                            .title(title)
                            .size(640.0, 320.0)
                            .apply_resource_sizing(node)
                            .apply_resource_renderer(node)
                            .build()
                            .map(IntoElement::into_any_element)
                            .map_err(|error| error.to_string())
                    }
                    "isoline" => {
                        let mut chart = isoline(&z, width, height);
                        chart = px_apply_isoline_presentation(chart, node, theme);
                        if let Some(opacity) = node.opacity {
                            chart = chart.opacity(opacity);
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        if let Some(width) = node.stroke_width {
                            chart = chart.stroke_width(width);
                        }
                        if let Some(factor) = node.contour_upsample_factor {
                            chart = chart.contour_upsample_factor(factor);
                        }
                        if let Some(smooth) = node.smooth_strokes {
                            chart = chart.smooth_strokes(smooth);
                        }
                        if let Some(iterations) = node.smoothing_iterations {
                            chart = chart.smoothing_iterations(iterations);
                        }
                        if let Some(deviation) = node.smoothing_max_deviation_px {
                            chart = chart.smoothing_max_deviation_px(deviation);
                        }
                        if let Some(levels) = &node.levels {
                            chart = chart.levels(levels.clone());
                        }
                        chart
                            .title(title)
                            .size(640.0, 320.0)
                            .apply_resource_sizing(node)
                            .apply_resource_renderer(node)
                            .build()
                            .map(IntoElement::into_any_element)
                            .map_err(|error| error.to_string())
                    }
                    "surface" => {
                        let state = self
                            .surface_chart_states
                            .entry(node.id.clone())
                            .or_insert_with(|| Rc::new(RefCell::new(Surface3DState::default())))
                            .clone();
                        let mut chart = surface3d(&z, width, height)
                            .colormap(px_resource_surface_colormap(node.color_scale.as_deref()))
                            .title(title)
                            .size(640.0, 320.0)
                            .apply_resource_sizing(node)
                            .apply_resource_renderer(node)
                            .with_state(state);
                        if let Some(wireframe) = node.wireframe {
                            chart = chart.wireframe(wireframe);
                        }
                        if node.x_log.unwrap_or(false) {
                            chart = chart.x_log(true);
                        }
                        if node.y_log.unwrap_or(false) {
                            chart = chart.y_log(true);
                        }
                        if let Some([min, max]) = node.z_range {
                            chart = chart.z_range(min, max);
                        }
                        if let Some(label) = &node.x_label {
                            chart = chart.x_label(label.clone());
                        }
                        if let Some(label) = &node.y_label {
                            chart = chart.y_label(label.clone());
                        }
                        if let Some(label) = &node.z_label {
                            chart = chart.z_label(label.clone());
                        }
                        if let Some(ratio) = node.aspect_ratio {
                            chart = chart.aspect_ratio(ratio);
                        }
                        if let (Some(action), Some(sink)) = (
                            node.viewport_action.clone(),
                            self.session
                                .as_ref()
                                .map(super::python::PythonSession::event_sink),
                        ) {
                            let node_id = node.id.clone();
                            chart = chart.on_camera_change(move |camera| {
                                let _ = sink.dispatch(
                                    node_id.clone(),
                                    "viewport_change",
                                    Some(action.clone()),
                                    serde_json::json!({
                                        "camera": {
                                            "distance": camera.distance,
                                            "azimuth": camera.azimuth,
                                            "elevation": camera.elevation,
                                            "target": camera.target,
                                        }
                                    }),
                                );
                            });
                        }
                        chart
                            .build()
                            .map(IntoElement::into_any_element)
                            .map_err(|error| error.to_string())
                    }
                    _ => unreachable!("guarded grid chart kind"),
                };
            }
            let (mut x, mut y) = sampled
                .map_err(|error| error.to_string())?
                .ok_or("awaiting completed dataset generation")?;
            let view = supported_dataset_view(source, true)?;
            let roles = node
                .data
                .get("roles")
                .and_then(Value::as_object)
                .ok_or("resource chart requires x/y data-binding roles")?;
            let x_field = roles.get("x").and_then(Value::as_str).unwrap_or_default();
            let y_field = roles.get("y").and_then(Value::as_str).unwrap_or_default();
            let sort_axis = match view.sort_field {
                Some(field) if field == x_field => 0,
                Some(field) if field == y_field => 1,
                Some(field) => {
                    return Err(format!(
                        "DatasetView sort field {field:?} must match chart x or y role"
                    ));
                }
                None => 0,
            };
            if matches!(node.chart.as_str(), "line" | "area" | "box_plot")
                || view.sort_field.is_some()
            {
                let mut points = x.into_iter().zip(y).collect::<Vec<_>>();
                points.sort_by(|left, right| {
                    let ordering = if sort_axis == 0 {
                        left.0.total_cmp(&right.0)
                    } else {
                        left.1.total_cmp(&right.1)
                    };
                    if view.sort_descending {
                        ordering.reverse()
                    } else {
                        ordering
                    }
                });
                (x, y) = points.into_iter().unzip();
            }
            if x.is_empty() {
                return Err("resource chart has no finite x/y values".into());
            }
            let title = node.title.clone().unwrap_or_else(|| node.chart.clone());
            let interaction = self.resource_chart_interaction(node, &x, &y, cx);
            let active_domains = interaction
                .as_ref()
                .map(|state| (state.x_domain(), state.y_domain()));
            match node.chart.as_str() {
                "scatter" => {
                    let mut chart = scatter(&x, &y)
                        .title(title)
                        .annotations(px_annotation_nodes(&node.annotations))
                        .size(640.0, 320.0)
                        .apply_resource_sizing(node)
                        .apply_resource_renderer(node);
                    chart = px_apply_scatter_primary(chart, node, theme);
                    if let Some(radius) = node.point_radius {
                        chart = chart.point_radius(radius);
                    }
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    if node.x_log.unwrap_or(false) {
                        chart = chart.x_scale(gpui_px::ScaleType::Log);
                    }
                    if node.y_log.unwrap_or(false) {
                        chart = chart.y_scale(gpui_px::ScaleType::Log);
                    }
                    if let Some([min, max]) = node.x_range {
                        chart = chart.x_range(min, max);
                    }
                    if let Some([min, max]) = node.y_range {
                        chart = chart.y_range(min, max);
                    }
                    if let Some(position) = node.legend_position.as_deref() {
                        chart = chart.legend_position(px_legend_position(position));
                    }
                    if let Some((x, y)) = active_domains {
                        chart = chart.x_range(x.0, x.1).y_range(y.0, y.1);
                    }
                    chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map(|chart| {
                            wrap_resource_chart_interaction(&node.id, chart, interaction.clone())
                        })
                        .map_err(|error| error.to_string())
                }
                "line" => {
                    let mut chart = line(&x, &y)
                        .title(title)
                        .annotations(px_annotation_nodes(&node.annotations))
                        .size(640.0, 320.0)
                        .apply_resource_sizing(node)
                        .apply_resource_renderer(node);
                    chart = px_apply_line_primary(chart, node, theme);
                    if let (Some(action), Some(sink)) = (
                        node.legend_action.clone(),
                        self.session
                            .as_ref()
                            .map(super::python::PythonSession::event_sink),
                    ) {
                        let node_id = node.id.clone();
                        chart = chart.on_legend_click(move |index, _window, _cx| {
                            let _ = sink.dispatch(
                                node_id.clone(),
                                "legend_click",
                                Some(action.clone()),
                                serde_json::json!({"series_index": index}),
                            );
                        });
                    }
                    if let Some(curve) = node.curve.as_deref() {
                        chart = chart.curve(px_curve(curve));
                    }
                    if let Some(dash) = node.dash_style.as_deref() {
                        chart = chart.dash_style(dash);
                    }
                    if let Some(show) = node.show_points {
                        chart = chart.show_points(show);
                    }
                    if let Some(width) = node.stroke_width {
                        chart = chart.stroke_width(width);
                    }
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    if node.x_log.unwrap_or(false) {
                        chart = chart.x_scale(gpui_px::ScaleType::Log);
                    }
                    if node.y_log.unwrap_or(false) {
                        chart = chart.y_scale(gpui_px::ScaleType::Log);
                    }
                    if let Some(label) = &node.x_label {
                        chart = chart.x_label(label.clone());
                    }
                    if let Some(label) = &node.y_label {
                        chart = chart.y_label(label.clone());
                    }
                    if let Some([min, max]) = node.x_range {
                        chart = chart.x_range(min, max);
                    }
                    if let Some([min, max]) = node.y_range {
                        chart = chart.y_range(min, max);
                    }
                    if let Some(position) = node.legend_position.as_deref() {
                        chart = chart.legend_position(px_legend_position(position));
                    }
                    if let Some((x, y)) = active_domains {
                        chart = chart.x_range(x.0, x.1).y_range(y.0, y.1);
                    }
                    chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map(|chart| {
                            wrap_resource_chart_interaction(&node.id, chart, interaction.clone())
                        })
                        .map_err(|error| error.to_string())
                }
                "area" => {
                    let mut chart = area(&x, &y)
                        .title(title)
                        .size(640.0, 320.0)
                        .apply_resource_sizing(node)
                        .apply_resource_renderer(node);
                    chart = px_apply_area_presentation(chart, node, theme);
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map_err(|error| error.to_string())
                }
                "box_plot" => {
                    let mut chart = boxplot(&x, &y).title(title);
                    chart = px_apply_boxplot_presentation(chart, node, theme);
                    if let Some(opacity) = node.box_opacity {
                        chart = chart.box_opacity(opacity);
                    }
                    if let Some(width) = node.box_width {
                        chart = chart.box_width(width);
                    }
                    if let Some(radius) = node.outlier_radius {
                        chart = chart.outlier_radius(radius);
                    }
                    if let Some(bins) = node.bins {
                        chart = chart.bins(bins);
                    }
                    if let Some(width) = node.stroke_width {
                        chart = chart.stroke_width(width);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map_err(|error| error.to_string())
                }
                "pie" => {
                    let mut chart = pie(&y).title(title);
                    chart = px_apply_pie_presentation(chart, node, theme);
                    if let Some(hole) = node.hole {
                        chart = chart.hole(hole);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map_err(|error| error.to_string())
                }
                "donut" => {
                    let mut chart = donut(&y).title(title);
                    chart = px_apply_pie_presentation(chart, node, theme);
                    if let Some(hole) = node.hole {
                        chart = chart.hole(hole);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map_err(|error| error.to_string())
                }
                "bar" => {
                    let categories = x
                        .iter()
                        .map(std::string::ToString::to_string)
                        .collect::<Vec<_>>();
                    let mut chart = bar(&categories, &y)
                        .title(title)
                        .annotations(px_annotation_nodes(&node.annotations))
                        .size(640.0, 320.0)
                        .apply_resource_sizing(node)
                        .apply_resource_renderer(node);
                    chart = px_apply_bar_primary(chart, node, theme);
                    if let Some(gap) = node.bar_gap {
                        chart = chart.bar_gap(gap);
                    }
                    if let Some(radius) = node.border_radius {
                        chart = chart.border_radius(radius);
                    }
                    if let Some(opacity) = node.opacity {
                        chart = chart.opacity(opacity);
                    }
                    if let Some(ratio) = node.aspect_ratio {
                        chart = chart.aspect_ratio(ratio);
                    }
                    if node.y_log.unwrap_or(false) {
                        chart = chart.y_scale(gpui_px::ScaleType::Log);
                    }
                    if let Some([min, max]) = node.y_range {
                        chart = chart.y_range(min, max);
                    }
                    if let Some(position) = node.legend_position.as_deref() {
                        chart = chart.legend_position(px_legend_position(position));
                    }
                    chart
                        .build()
                        .map(IntoElement::into_any_element)
                        .map_err(|error| error.to_string())
                }
                _ => Err(format!("unsupported resource chart {:?}", node.chart)),
            }
        })()
        .unwrap_or_else(|error| {
            self.load_error = Some(format!("resource chart {resource_id:?} failed: {error}"));
            div()
                .text_color(theme.text_secondary)
                .child(error)
                .into_any_element()
        });
        div()
            .id(stable_element_id(format_args!(
                "python-resource-chart-{}",
                node.id
            )))
            .flex()
            .flex_col()
            .gap(px(ds.spacing.control_gap))
            .p(px(ds.spacing.card_padding))
            .rounded(px(ds.corners.md))
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(
                        node.title
                            .clone()
                            .unwrap_or_else(|| format!("{} chart", node.chart)),
                    ),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child(format!(
                        "{} bound to {resource_id} · LOD {} · awaiting resource batches",
                        node.chart, node.lod
                    )),
            )
            .child(chart_element)
            .into_any_element()
    }

    pub(super) fn render_table(
        &mut self,
        node: &TableNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dom_id = node.id.clone().unwrap_or_else(|| {
            self.legacy_table_id_counter += 1;
            format!("legacy-{}", self.legacy_table_id_counter)
        });
        let mut table = apply_native_accessibility(
            div().id(stable_element_id(format_args!("python-table-{dom_id}"))),
            format!("Table {dom_id}"),
            &AriaProps::with_role(AriaRole::Table),
        )
        .flex()
        .flex_col()
        .rounded(px(ds.corners.md))
        .border_1()
        .border_color(theme.border)
        .overflow_hidden();

        if node.columns.is_empty() {
            if !node.headers.is_empty() {
                table = table.child(self.render_table_row(&node.headers, 0, true, &[], theme, ds));
            }
        } else {
            table = table.child(self.render_table_header(node, theme, ds, cx.entity().clone()));
        }

        let offset = node.row_offset;
        let total_rows = if node.typed_rows.is_empty() {
            node.rows.len()
        } else {
            node.typed_rows.len()
        };
        let available = total_rows.saturating_sub(offset);
        // A supplied row limit remains useful for remote/application-windowed
        // tables. Otherwise UniformList virtualizes the whole retained data
        // set, materializing only rows inside the native viewport.
        let visible_count = node.row_limit.unwrap_or(available).min(available);
        if let Some(table_id) = node.id.as_ref().filter(|id| !id.is_empty()) {
            let rows = self.retained_table_rows(node, offset, visible_count);
            let scroll = self
                .table_scrolls
                .entry(table_id.clone())
                .or_default()
                .clone();
            let focus_handle = self
                .table_focus
                .entry(table_id.clone())
                .or_insert_with(|| cx.focus_handle())
                .clone();
            let mut columns = node.columns.iter().cloned().enumerate().collect::<Vec<_>>();
            columns.sort_by_key(|(_, column)| !column.pinned);
            let column_widths = self.table_column_widths.clone();
            let table_id = table_id.clone();
            let column_specs = columns
                .into_iter()
                .map(|(source, column)| {
                    (
                        source,
                        (table_id.clone(), column.id),
                        column.width.unwrap_or(180.0),
                    )
                })
                .collect::<Vec<_>>();
            let action = node
                .selection_action
                .clone()
                .or_else(|| node.row_action.clone());
            let sink = self
                .session
                .as_ref()
                .map(super::python::PythonSession::event_sink);
            let keyboard_rows = Rc::clone(&rows);
            let list_table_id = table_id.clone();
            let list_action = action.clone();
            let list_sink = sink.clone();
            let list_focus = focus_handle.clone();
            let row_height = 34.0;
            let table_surface = theme.surface;
            let table_accent = theme.accent;
            let table_border = theme.border;
            let table_text = theme.text_secondary;
            let table_selected_text = theme.text_on_accent;
            let table_padding_x = ds.spacing.control_padding_x;
            let table_small_text = ds.typography.small_size;
            table = table.child(
                uniform_list(
                    stable_element_id(format_args!("python-table-virtual-{table_id}")),
                    rows.len(),
                    move |range, _, _| {
                        let resolved_widths = {
                            let widths = column_widths.borrow();
                            column_specs
                                .iter()
                                .map(|(source, key, default_width)| {
                                    (*source, widths.get(key).copied().unwrap_or(*default_width))
                                })
                                .collect::<Vec<_>>()
                        };
                        range
                            .map(|index| {
                                let (row_id, display, selected) = rows
                                    .display_row(index)
                                    .expect("uniform list requested a row outside its window");
                                let click_rows = Rc::clone(&rows);
                                let table_id_for_event = list_table_id.clone();
                                let action = list_action.clone();
                                let sink = list_sink.clone();
                                let focus_handle = list_focus.clone();
                                div()
                                    .id(stable_element_id(format_args!(
                                        "python-table-row-{list_table_id}-{row_id}"
                                    )))
                                    .h(px(row_height))
                                    .flex()
                                    .items_center()
                                    .bg(if selected {
                                        table_accent
                                    } else {
                                        table_surface
                                    })
                                    .border_b_1()
                                    .border_color(table_border)
                                    .cursor_pointer()
                                    .children(resolved_widths.iter().map(|&(source, width)| {
                                        div()
                                            .w(px(width))
                                            .px(px(table_padding_x))
                                            .text_size(px(table_small_text))
                                            .text_color(if selected {
                                                table_selected_text
                                            } else {
                                                table_text
                                            })
                                            .child(display.get(source).cloned().unwrap_or_default())
                                    }))
                                    .on_click(move |_, window, cx| {
                                        focus_handle.focus(window, cx);
                                        if let Some(sink) = &sink
                                            && let Some((row_id, values, _)) =
                                                click_rows.row(index)
                                        {
                                            let _ = sink.dispatch(
                                                table_id_for_event.clone(),
                                                "select",
                                                action.clone(),
                                                serde_json::json!({"row_id": row_id, "cells": values}),
                                            );
                                        }
                                    })
                            })
                            .collect::<Vec<_>>()
                    },
                )
                .h(px(360.0))
                .w_full()
                .track_scroll(&scroll),
            );
            if action.is_some() {
                let action = action.clone();
                let sink = sink.clone();
                let table_id = table_id.clone();
                let selected_index = keyboard_rows.selected_index();
                let key_focus = focus_handle.clone();
                table = table.track_focus(&focus_handle).focusable().on_key_down(
                    move |event: &KeyDownEvent, window, cx| {
                        if !key_focus.is_focused(window) {
                            return;
                        }
                        let Some(navigation) =
                            DataNavigationAction::from_key(event.keystroke.key.as_str())
                        else {
                            return;
                        };
                        let next = match navigation {
                            DataNavigationAction::Previous
                            | DataNavigationAction::Next
                            | DataNavigationAction::First
                            | DataNavigationAction::Last => {
                                DataNavigationState::new(keyboard_rows.len())
                                    .selected_index(selected_index)
                                    .move_selection(navigation)
                            }
                            DataNavigationAction::Activate => selected_index,
                            _ => None,
                        };
                        let Some(index) = next else { return };
                        let Some(row_id) = keyboard_rows.id(index) else {
                            return;
                        };
                        if let Some(sink) = &sink {
                            let _ = sink.dispatch(
                                table_id.clone(),
                                "select",
                                action.clone(),
                                serde_json::json!({"row_id": row_id, "source": "keyboard"}),
                            );
                            cx.stop_propagation();
                        }
                    },
                );
            }
            if total_rows > visible_count {
                table = table.child(
                    div()
                        .px(px(ds.spacing.control_padding_x))
                        .py(px(ds.spacing.grid_unit))
                        .text_size(px(ds.typography.small_size))
                        .text_color(theme.text_muted)
                        .child(format!(
                            "Virtualized rows {}–{} of {total_rows}",
                            offset + 1,
                            offset + visible_count
                        )),
                );
            }
        } else {
            // Legacy tables without stable IDs cannot safely preserve native
            // scroll/selection state, so retain the bounded static renderer.
            if node.typed_rows.is_empty() {
                for (index, row) in node
                    .rows
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(visible_count)
                {
                    table = table.child(self.render_table_row(
                        row,
                        index + 1,
                        false,
                        &node.columns,
                        theme,
                        ds,
                    ));
                }
            } else {
                for (index, row) in node
                    .typed_rows
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(visible_count)
                {
                    let cells = row.cells.iter().map(table_cell_text).collect::<Vec<_>>();
                    table = table.child(self.render_table_row(
                        &cells,
                        index + 1,
                        false,
                        &node.columns,
                        theme,
                        ds,
                    ));
                }
            }
        }

        table.into_any_element()
    }

    fn render_table_header(
        &self,
        node: &TableNode,
        theme: &Theme,
        ds: &DesignSystem,
        entity: Entity<Self>,
    ) -> Div {
        let mut columns = node.columns.iter().collect::<Vec<_>>();
        columns.sort_by_key(|column| !column.pinned);
        let widths = self.table_column_widths.clone();
        let resize = self.table_resize.clone();
        div()
            .flex()
            .bg(theme.muted)
            .border_b_1()
            .border_color(theme.border)
            .children(columns.into_iter().map(|column| {
                let active = node.sort_column.as_deref() == Some(column.id.as_str());
                let next_direction = if active && node.sort_direction == "ascending" {
                    "descending"
                } else {
                    "ascending"
                };
                let label = if active {
                    format!("{} {}", column.label, if node.sort_direction == "ascending" { "↑" } else { "↓" })
                } else {
                    column.label.clone()
                };
                let width = node
                    .id
                    .as_ref()
                    .and_then(|table_id| widths.borrow().get(&(table_id.clone(), column.id.clone())).copied())
                    .unwrap_or_else(|| column.width.unwrap_or(180.0));
                let mut cell = div()
                    .id(stable_element_id(format_args!("python-table-header-{}", column.id)))
                    .relative()
                    .w(px(width))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .text_size(px(ds.typography.small_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(label);
                if let (Some(table_id), Some(action)) = (node.id.clone(), node.resize_action.clone()) {
                    let resize_on_down = resize.clone();
                    let resize_on_move = resize.clone();
                    let resize_on_up = resize.clone();
                    let widths_on_move = widths.clone();
                    let widths_on_up = widths.clone();
                    let notify_entity = entity.clone();
                    let sink = self.session.as_ref().map(super::python::PythonSession::event_sink);
                    let column_id = column.id.clone();
                    let initial_width = width;
                    let grip = div()
                        .id(stable_element_id(format_args!("python-table-resize-{table_id}-{column_id}")))
                        .absolute()
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .w(px(8.0))
                        .cursor_col_resize()
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            *resize_on_down.borrow_mut() = Some(TableResize {
                                table_id: table_id.clone(),
                                column_id: column_id.clone(),
                                start_x: event.position.x.as_f32(),
                                start_width: initial_width,
                            });
                            cx.stop_propagation();
                        })
                        .on_mouse_move(move |event, _window, cx| {
                            if let Some(drag) = resize_on_move.borrow().clone() {
                                let width = (drag.start_width + event.position.x.as_f32() - drag.start_x)
                                    .clamp(64.0, 960.0);
                                widths_on_move
                                    .borrow_mut()
                                    .insert((drag.table_id, drag.column_id), width);
                                notify_entity.update(cx, |_this, cx| cx.notify());
                                cx.stop_propagation();
                            }
                        })
                        .on_mouse_up(MouseButton::Left, move |_event, _window, cx| {
                            if let Some(drag) = resize_on_up.borrow_mut().take() {
                                let width = widths_on_up
                                    .borrow()
                                    .get(&(drag.table_id.clone(), drag.column_id.clone()))
                                    .copied()
                                    .unwrap_or(drag.start_width);
                                if let Some(sink) = &sink {
                                    let _ = sink.dispatch(
                                        drag.table_id,
                                        "resize",
                                        Some(action.clone()),
                                        serde_json::json!({"column_id": drag.column_id, "width": width}),
                                    );
                                }
                            }
                            cx.stop_propagation();
                        });
                    cell = cell.child(grip);
                }
                if column.sortable {
                    if let (Some(table_id), Some(action), Some(sink)) = (
                        node.id.clone(),
                        node.sort_action.clone(),
                        self.session.as_ref().map(super::python::PythonSession::event_sink),
                    ) {
                        let column_id = column.id.clone();
                        cell.cursor_pointer().on_click(move |_, _, _| {
                            let _ = sink.dispatch(
                                table_id.clone(),
                                "sort",
                                Some(action.clone()),
                                serde_json::json!({"column_id": column_id, "direction": next_direction}),
                            );
                        })
                    } else {
                        cell
                    }
                } else {
                    cell
                }
            }))
    }

    pub(super) fn render_table_row(
        &mut self,
        row: &[String],
        row_index: usize,
        header: bool,
        columns: &[gpui_python_runtime::ui_ir::TableColumn],
        theme: &Theme,
        ds: &DesignSystem,
    ) -> Div {
        let mut column_order = columns.iter().enumerate().collect::<Vec<_>>();
        column_order.sort_by_key(|(_, column)| !column.pinned);
        div()
            .flex()
            .bg(if header { theme.muted } else { theme.surface })
            .border_b_1()
            .border_color(theme.border)
            .children(column_order.into_iter().map(|(col, column)| {
                let cell = row.get(col).map_or("", String::as_str);
                let label = self.table_cells.get_or_insert((row_index, col), cell);
                div()
                    .w(px(column.width.unwrap_or(180.0)))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .text_size(px(ds.typography.small_size))
                    .font_weight(if header {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if header {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .child(label)
            }))
    }

    pub(super) fn render_divider(&self, node: &SimpleNode, theme: &Theme) -> AnyElement {
        apply_size(
            div()
                .h(px(node.height.unwrap_or(1.0)))
                .w_full()
                .bg(theme.border),
            node.width,
            node.height,
        )
        .into_any_element()
    }

    pub(super) fn render_spacer(&self, node: &SimpleNode) -> AnyElement {
        apply_size(div(), node.width.or(Some(1.0)), node.height.or(Some(1.0))).into_any_element()
    }

    pub(super) fn render_grid(
        &mut self,
        node: &GridNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let columns = u16::try_from(node.columns).unwrap_or(u16::MAX).max(1);
        let mut grid = div()
            .grid()
            .grid_cols(columns)
            .gap(px(node.gap.unwrap_or(ds.spacing.control_gap)))
            .children(
                node.children
                    .iter()
                    .map(|child| self.render_node(child, theme, ds, cx)),
            );
        if let Some(rows) = node.rows {
            grid = grid.grid_rows(u16::try_from(rows).unwrap_or(u16::MAX).max(1));
        }
        apply_size(grid, node.width, node.height).into_any_element()
    }

    pub(super) fn render_center(
        &mut self,
        node: &CenterNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut slot = div().flex().items_center().justify_center();
        if let Some(max_width) = node.max_width {
            slot = slot.max_w(px(max_width)).w_full();
        }
        let element = div().flex().items_center().justify_center().w_full().child(
            slot.children(
                node.children
                    .iter()
                    .map(|child| self.render_node(child, theme, ds, cx)),
            ),
        );
        apply_size(element, node.width, node.height).into_any_element()
    }

    pub(super) fn render_aspect_ratio(
        &mut self,
        node: &AspectRatioNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .aspect_ratio(node.ratio.max(f32::MIN_POSITIVE))
            .overflow_hidden()
            .children(
                node.children
                    .iter()
                    .map(|child| self.render_node(child, theme, ds, cx)),
            )
            .into_any_element()
    }

    pub(super) fn render_resizable(
        &mut self,
        node: &ResizableNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let handle = match node.handle.as_str() {
            "right" => ResizableHandle::Right,
            "bottom" => ResizableHandle::Bottom,
            _ => ResizableHandle::Corner,
        };
        let content = div()
            .size_full()
            .overflow_hidden()
            .children(
                node.children
                    .iter()
                    .map(|child| self.render_node(child, theme, ds, cx)),
            );
        let node_key = node
            .id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let resizable_theme = ResizableTheme {
            background: gpui::transparent_black().into(),
            handle: theme.border,
            handle_hover: theme.accent,
            handle_active: theme.accent,
        };
        let design = Arc::new(ds.clone());
        let (stored_w, stored_h) = node_key
            .as_ref()
            .and_then(|id| self.resizable_sizes.borrow().get(id).copied())
            .unwrap_or((None, None));
        let element_id = match &node_key {
            Some(id) => stable_element_id(format_args!("python-resizable-{id}")),
            None => ElementId::Name("python-resizable-anon".into()),
        };
        let mut resizable = Resizable::new(element_id)
            .handle(handle)
            .design(design.clone())
            .theme(resizable_theme.clone())
            .child(content);
        if let Some(width) = stored_w.or(node.width) {
            resizable = resizable.width(px(width));
        }
        if let Some(height) = stored_h.or(node.height) {
            resizable = resizable.height(px(height));
        }
        if let Some(min_width) = node.min_width {
            resizable = resizable.min_width(px(min_width));
        }
        if let Some(min_height) = node.min_height {
            resizable = resizable.min_height(px(min_height));
        }
        if let Some(max_width) = node.max_width {
            resizable = resizable.max_width(px(max_width));
        }
        if let Some(max_height) = node.max_height {
            resizable = resizable.max_height(px(max_height));
        }
        if let Some(key) = node_key {
            let sizes = self.resizable_sizes.clone();
            resizable
                .on_resize(move |width, height, _window, _cx| {
                    sizes.borrow_mut().insert(
                        key.clone(),
                        (width.map(f32::from), height.map(f32::from)),
                    );
                })
                .into_any_element()
        } else {
            resizable
                .build_with_theme_and_design(&resizable_theme, &design)
                .into_any_element()
        }
    }

    pub(super) fn render_visually_hidden(
        &mut self,
        node: &VisuallyHiddenNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .absolute()
            .w(px(1.0))
            .h(px(1.0))
            .overflow_hidden()
            .opacity(0.0)
            .children(
                node.children
                    .iter()
                    .map(|child| self.render_node(child, theme, ds, cx)),
            )
            .into_any_element()
    }

    fn render_scene2d(
        &mut self,
        node: &Scene2DWidgetNode,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let id = node.id.clone();
        let mut error = None;
        let state = if let Some(state) = self.scene2d_states.get(&id).cloned() {
            let current_revision = state.scene().revision;
            if node.scene.revision > current_revision {
                match scene2d_native_scene(&node.scene).and_then(|scene| {
                    state
                        .replace_scene(scene)
                        .map_err(|error| error.to_string())
                }) {
                    Ok(()) => {
                        self.scene2d_errors.remove(&id);
                    }
                    Err(scene_error) => {
                        self.scene2d_errors.insert(id.clone(), scene_error.clone());
                        error = Some(scene_error);
                    }
                }
            }
            Some(state)
        } else {
            match scene2d_native_scene(&node.scene)
                .and_then(|scene| Scene2DState::new(scene).map_err(|error| error.to_string()))
            {
                Ok(state) => {
                    self.scene2d_errors.remove(&id);
                    self.scene2d_states.insert(id.clone(), state.clone());
                    Some(state)
                }
                Err(scene_error) => {
                    self.scene2d_errors.insert(id.clone(), scene_error.clone());
                    error = Some(scene_error);
                    None
                }
            }
        };

        let Some(state) = state else {
            return self.render_error(
                &format!(
                    "Scene2D surface {id:?} was rejected: {}",
                    error.unwrap_or_default()
                ),
                theme,
                ds,
            );
        };
        if !self.window_active {
            state.set_suspended(true);
        }
        let sink = self.scene2d_sink();
        let callback_id = id.clone();
        let surface =
            GameSurface::from_state(id.clone(), state).on_input(move |event, _window, _cx| {
                let Some(sink) = &sink else {
                    return;
                };
                if let Ok(event) = serde_json::to_value(event) {
                    let _ = sink.dispatch(
                        callback_id.clone(),
                        "scene2d.event",
                        Some("scene2d_event".into()),
                        serde_json::json!({
                            "type": "scene2d.event",
                            "event": event,
                        }),
                    );
                }
            });
        // Fit authored dimensions into the viewport budget before asking GPUI
        // to lay out the board. Explicit dimensions keep the native surface
        // and inverse pointer transform aligned in narrow cards and short
        // landscape windows.
        let preferred_width = node.width.unwrap_or(node.scene.view_box.width).max(1.0);
        let preferred_height = node.height.unwrap_or(node.scene.view_box.height).max(1.0);
        let preferred_aspect_ratio = preferred_width / preferred_height;
        let aspect_ratio = if preferred_aspect_ratio.is_finite() && preferred_aspect_ratio > 0.0 {
            preferred_aspect_ratio
        } else {
            node.scene.view_box.width / node.scene.view_box.height
        };
        let max_width = preferred_width.min(self.scene2d_available_width).max(1.0);
        let max_height = preferred_height.min(self.scene2d_available_height).max(1.0);
        let fitted_width = max_width.min(max_height * aspect_ratio).max(1.0);
        let fitted_height = max_height.min(max_width / aspect_ratio).max(1.0);
        let mut container = div()
            .id(stable_element_id(format_args!("python-scene2d-{id}")))
            .debug_selector(|| format!("python-scene2d-{id}"))
            .w(px(fitted_width))
            .h(px(fitted_height))
            .flex_shrink_0()
            .min_w_0()
            .rounded(px(ds.corners.md))
            .overflow_hidden()
            .child(surface);
        if env::var_os("GPUI_TOOLKIT_DEV_API").is_some() {
            container = container
                .relative()
                .child(self.dev_bounds_element(id.clone()));
        }
        if let Some(message) = error.or_else(|| self.scene2d_errors.get(&id).cloned()) {
            container = container.child(
                div()
                    .p(px(ds.spacing.control_padding_x))
                    .text_color(theme.text_secondary)
                    .child(format!("Scene2D update rejected: {message}")),
            );
        }
        container.into_any_element()
    }

    pub(super) fn render_scene3d(
        &mut self,
        node: &Scene3dNode,
        theme: &Theme,
        ds: &DesignSystem,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = node.width.unwrap_or(560.0);
        let height = node.height.unwrap_or(360.0);
        let element = match node.spec.get("kind").and_then(Value::as_str) {
            Some("surface") => match self.resolve_surface_resource_spec(&node.spec) {
                Ok(spec) => self.render_surface_spec(&node.id, &spec, theme, ds),
                Err(error) => self.render_error(&error, theme, ds),
            },
            Some("lines") => match self.resolve_lines_resource_spec(&node.spec) {
                Ok(spec) => self.render_lines_spec(&node.id, &spec, theme, ds),
                Err(error) => self.render_error(&error, theme, ds),
            },
            Some("mesh") => match self.resolve_mesh_resource_spec(&node.spec) {
                Ok(spec) => self.render_mesh_summary(&node.id, &spec, theme, ds),
                Err(error) => self.render_error(&error, theme, ds),
            },
            Some("light") => self.render_error("light nodes render inside scene specs", theme, ds),
            Some(kind) => {
                self.render_error(&format!("unsupported scene3d kind: {kind}"), theme, ds)
            }
            None if node.spec.get("children").is_some() => {
                match self.resolve_scene_resources(&node.spec) {
                    Ok(spec) => self.render_scene_summary(&node.id, &spec, theme, ds),
                    Err(error) => self.render_error(&error, theme, ds),
                }
            }
            None => self.render_error("scene3d spec is missing kind or children", theme, ds),
        };

        let container = div()
            .id(stable_element_id(format_args!("python-scene-{}", node.id)))
            .w(px(width))
            .h(px(height))
            .rounded(px(ds.corners.md))
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .child(element);
        container.into_any_element()
    }

    fn resolve_surface_resource_spec(&self, value: &Value) -> Result<Value, String> {
        let Some(z) = value.get("z") else {
            return Err("scene3d surface requires z data".into());
        };
        if z.get("kind").and_then(Value::as_str) != Some("array_data") {
            return Ok(value.clone());
        }
        let resource_id = z
            .get("id")
            .and_then(Value::as_str)
            .ok_or("scene3d ArrayData surface requires id")?;
        let generation = z
            .get("generation")
            .and_then(Value::as_u64)
            .ok_or("scene3d ArrayData surface requires generation")?;
        let shape = z
            .get("shape")
            .and_then(Value::as_array)
            .ok_or("scene3d ArrayData surface requires shape")?
            .iter()
            .map(|value| value.as_u64().and_then(|size| usize::try_from(size).ok()))
            .collect::<Option<Vec<_>>>()
            .ok_or("scene3d ArrayData surface shape must contain integer dimensions")?;
        let dtype = z
            .get("dtype")
            .and_then(Value::as_str)
            .ok_or("scene3d ArrayData surface requires dtype")?;
        let payload = self
            .dataset_frames
            .raw_payload_at(resource_id, generation)
            .ok_or("awaiting completed scene3d ArrayData generation")?;
        let (values, width, height) =
            dense_grid(payload, &shape, dtype).map_err(|error| error.to_string())?;
        let mut resolved = value.clone();
        resolved
            .as_object_mut()
            .ok_or("scene3d surface spec must be an object")?
            .insert(
                "z".into(),
                serde_json::json!({"values": values, "width": width, "height": height}),
            );
        Ok(resolved)
    }

    fn resolve_scene_f64_array(&self, value: &Value, name: &str) -> SceneArray<f64> {
        if value.get("kind").and_then(Value::as_str) != Some("array_data") {
            return Ok(None);
        }
        let resource_id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| format!("{name} ArrayData requires id"))?;
        let generation = value
            .get("generation")
            .and_then(Value::as_u64)
            .filter(|generation| *generation > 0)
            .ok_or_else(|| format!("{name} ArrayData requires generation"))?;
        let shape = value
            .get("shape")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{name} ArrayData requires shape"))?
            .iter()
            .map(|dimension| {
                dimension
                    .as_u64()
                    .and_then(|size| usize::try_from(size).ok())
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("{name} ArrayData shape must contain integer dimensions"))?;
        let dtype = value
            .get("dtype")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{name} ArrayData requires dtype"))?;
        let payload = self
            .dataset_frames
            .raw_payload_at(resource_id, generation)
            .ok_or_else(|| format!("awaiting completed {name} ArrayData generation"))?;
        let values =
            dense_array_values(payload, &shape, dtype).map_err(|error| error.to_string())?;
        if values.iter().any(|value| !value.is_finite()) {
            return Err(format!("{name} ArrayData values must be finite"));
        }
        Ok(Some((values, shape)))
    }

    fn resolve_scene_u64_array(&self, value: &Value, name: &str) -> SceneArray<u64> {
        if value.get("kind").and_then(Value::as_str) != Some("array_data") {
            return Ok(None);
        }
        let resource_id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| format!("{name} ArrayData requires id"))?;
        let generation = value
            .get("generation")
            .and_then(Value::as_u64)
            .filter(|generation| *generation > 0)
            .ok_or_else(|| format!("{name} ArrayData requires generation"))?;
        let shape = value
            .get("shape")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{name} ArrayData requires shape"))?
            .iter()
            .map(|dimension| {
                dimension
                    .as_u64()
                    .and_then(|size| usize::try_from(size).ok())
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("{name} ArrayData shape must contain integer dimensions"))?;
        let dtype = value
            .get("dtype")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{name} ArrayData requires dtype"))?;
        let payload = self
            .dataset_frames
            .raw_payload_at(resource_id, generation)
            .ok_or_else(|| format!("awaiting completed {name} ArrayData generation"))?;
        let values =
            dense_array_unsigned(payload, &shape, dtype).map_err(|error| error.to_string())?;
        Ok(Some((values, shape)))
    }

    fn resolve_lines_resource_spec(&self, value: &Value) -> Result<Value, String> {
        let mut resolved = value.clone();
        let strips = resolved
            .get_mut("strips")
            .and_then(Value::as_array_mut)
            .ok_or("scene3d lines requires strips")?;
        for strip in strips {
            let points = strip
                .get_mut("points")
                .ok_or("scene3d line strip requires points")?;
            if let Some((values, shape)) =
                self.resolve_scene_f64_array(points, "line_strip.points")?
            {
                if shape.len() != 2 || shape[1] != 3 {
                    return Err("line_strip.points ArrayData shape must be [points, 3]".into());
                }
                *points = Value::Array(
                    values
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|point| serde_json::json!([point[0], point[1], point[2]]))
                        .collect(),
                );
            }
        }
        Ok(resolved)
    }

    fn resolve_mesh_resource_spec(&self, value: &Value) -> Result<Value, String> {
        let mut resolved = value.clone();
        let vertices = resolved
            .get_mut("vertices")
            .ok_or("scene3d mesh requires vertices")?;
        if let Some((values, shape)) = self.resolve_scene_f64_array(vertices, "mesh.vertices")? {
            if shape.len() != 2 || shape[1] != 3 {
                return Err("mesh.vertices ArrayData shape must be [vertices, 3]".into());
            }
            *vertices = Value::Array(
                values
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|point| serde_json::json!([point[0], point[1], point[2]]))
                    .collect(),
            );
        }
        let indices = resolved
            .get_mut("indices")
            .ok_or("scene3d mesh requires indices")?;
        if let Some((values, shape)) = self.resolve_scene_u64_array(indices, "mesh.indices")? {
            if !((shape.len() == 1 && shape[0].is_multiple_of(3))
                || (shape.len() == 2 && shape[1] == 3))
            {
                return Err(
                    "mesh.indices ArrayData shape must be [indices] or [triangles, 3]".into(),
                );
            }
            *indices = Value::Array(
                values
                    .into_iter()
                    .map(|index| {
                        u32::try_from(index)
                            .map(Value::from)
                            .map_err(|_| "mesh.indices ArrayData value exceeds u32".to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        if let Some(scalar_values) = resolved
            .get_mut("scalar_field")
            .and_then(Value::as_object_mut)
            .and_then(|field| field.get_mut("values"))
            && let Some((values, shape)) =
                self.resolve_scene_f64_array(scalar_values, "mesh.scalar_field.values")?
        {
            if shape.len() != 1 {
                return Err("mesh.scalar_field.values ArrayData shape must be [values]".into());
            }
            *scalar_values = Value::Array(values.into_iter().map(Value::from).collect());
        }
        Ok(resolved)
    }

    fn resolve_scene_resources(&self, value: &Value) -> Result<Value, String> {
        let mut resolved = value.clone();
        let children = resolved
            .get_mut("children")
            .and_then(Value::as_array_mut)
            .ok_or("scene3d scene requires children")?;
        for child in children {
            *child = match child.get("kind").and_then(Value::as_str) {
                Some("surface") => self.resolve_surface_resource_spec(child)?,
                Some("lines") => self.resolve_lines_resource_spec(child)?,
                Some("mesh") => self.resolve_mesh_resource_spec(child)?,
                _ => child.clone(),
            };
        }
        Ok(resolved)
    }

    fn render_meshplot_error_or_last_valid(
        &mut self,
        node: &MeshPlotNode,
        requested: &MeshPlotSpec,
        error: &str,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let previous = cached_meshplot_fallback(&self.mesh_plots, requested);
        if let Some(previous) = previous
            && let Ok(spec) = serde_json::to_value(previous)
        {
            let mut fallback = node.clone();
            fallback.spec = spec;
            // B2: the synthetic fallback node's spec Value dies with this
            // call, so its address must never key a cache entry (see the
            // insert guard in render_meshplot).
            return self.render_meshplot(&fallback, theme, ds, cx, false);
        }
        self.render_error(error, theme, ds)
    }

    /// Render the host-owned mesh-plot surface and dispatch selection only.
    ///
    /// Resource validation and native plot construction happen before the
    /// retained cache is committed, so a malformed patch leaves the previous
    /// frame visible. Hover is deliberately not sent across the Python pipe.
    ///
    /// `insert_cache` must be true only for mainline renders where `node`
    /// owns a live spec Value: the retained cache is keyed by that Value's
    /// address, so an entry written from a Value that is freed afterwards
    /// (the B2 error-fallback synthetic node) could false-hit on address
    /// reuse and silently skip the revision check, resource validation, and
    /// re-prepare.
    pub(super) fn render_meshplot(
        &mut self,
        node: &MeshPlotNode,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
        insert_cache: bool,
    ) -> AnyElement {
        let source_address = (&raw const node.spec) as usize;
        let cached = if insert_cache {
            self.prepared_mesh_plots.get(&node.id).cloned()
        } else {
            None
        };
        let (spec, prepared, unchanged_source) = if let Some(cached) = cached.as_ref()
            && cached.source_address == source_address
        {
            (Rc::clone(&cached.spec), cached.prepared.clone(), true)
        } else {
            let spec = match MeshPlotSpec::from_value(node.spec.clone()) {
                Ok(spec) => Rc::new(spec),
                Err(error) => return self.render_error(&error, theme, ds),
            };
            if self
                .mesh_plots
                .get(&spec.id)
                .is_some_and(|previous| spec.revision < previous.revision)
            {
                return self.render_meshplot_error_or_last_valid(
                    node,
                    &spec,
                    "stale mesh_plot revision",
                    theme,
                    ds,
                    cx,
                );
            }
            if let Err(error) = validate_mesh_plot_spec_resources(
                &spec,
                &self.mesh_frames,
                self.last_mesh_patch_id.as_deref(),
            ) {
                return self.render_meshplot_error_or_last_valid(
                    node,
                    &spec,
                    &error.to_string(),
                    theme,
                    ds,
                    cx,
                );
            }
            let prepared = match gpui_python_runtime::native_mesh_plot::prepare_with_array_data(
                &spec,
                &self.mesh_frames,
                &self.dataset_frames,
            ) {
                Ok(prepared) => prepared,
                Err(error) => {
                    return self
                        .render_meshplot_error_or_last_valid(node, &spec, &error, theme, ds, cx);
                }
            };
            // B2: only mainline renders may write the render cache. The error
            // fallback re-enters render_meshplot with a synthetic spec Value
            // whose address is freed when that call returns; a cache entry
            // keyed by it could false-hit if the allocator later reuses that
            // address for a different node.spec with the same node.id,
            // silently skipping the revision check, resource validation, and
            // re-prepare. The fallback render therefore passes
            // insert_cache = false and never populates the cache.
            if insert_cache {
                self.prepared_mesh_plots.insert(
                    node.id.clone(),
                    CachedNativeMeshPlot {
                        source_address,
                        spec: Rc::clone(&spec),
                        prepared: prepared.clone(),
                    },
                );
            }
            (spec, prepared, false)
        };
        let positions = prepared.mesh().positions.len();
        let triangles = prepared.mesh().triangles.len();
        let field_values = prepared.field().map_or(0, |field| field.values.len());
        let width = node.width.or(spec.width).unwrap_or(560.0);
        let height = node.height.or(spec.height).unwrap_or(360.0);
        let mesh_id = spec
            .geometry
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("mesh");

        let geometry_changed = self
            .mesh_plots
            .get(&spec.id)
            .is_none_or(|previous| previous.geometry != spec.geometry);
        let field_changed = self
            .mesh_plots
            .get(&spec.id)
            .is_some_and(|previous| previous.field != spec.field);
        // Retain the same live owner across both field and geometry patches.
        // Geometry replacement advances its dirty domain but deliberately
        // preserves the last complete renderer/camera while an expensive new
        // revolve is prepared; replacing this Rc here would defeat that
        // retained-frame contract before MeshPlot can apply it.
        let retained_state = self.mesh_plot_states.get(&spec.id).cloned();
        let host_selection_callback: Option<Rc<dyn Fn(Option<MeshPlotPick>)>> = match (
            node.selection_action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
        ) {
            (Some(action), Some(sink)) => {
                let node_id = node.id.clone();
                Some(Rc::new(move |selection| {
                    let payload = mesh_selection_event_payload(selection.as_ref());
                    write_qa_json_artifact(
                        "GPUI_TOOLKIT_QA_HOST_SELECTION_LOG",
                        &serde_json::json!({
                            "event": "host_selection_callback",
                            "action": action.clone(),
                            "node_id": node_id.clone(),
                            "payload": payload.clone(),
                        }),
                    );
                    let _ = sink.dispatch(node_id.clone(), "select", Some(action.clone()), payload);
                }))
            }
            _ => None,
        };
        let host_export_callback: Option<ChartExportCallback> = match (
            node.export_action.clone(),
            self.session
                .as_ref()
                .map(super::python::PythonSession::event_sink),
        ) {
            (Some(action), Some(sink)) => {
                let node_id = node.id.clone();
                Some(Rc::new(move |result| {
                    let payload = match result {
                        Ok(svg) => serde_json::json!({"ok": true, "svg": svg}),
                        Err(error) => {
                            serde_json::json!({"ok": false, "error": error.to_string()})
                        }
                    };
                    let _ = sink.dispatch(node_id.clone(), "export", Some(action.clone()), payload);
                }))
            }
            _ => None,
        };
        let (live_plot, live_state) = match Self::build_native_mesh_plot(
            &spec,
            &prepared,
            retained_state.clone(),
            host_selection_callback,
            host_export_callback,
        ) {
            Ok((element, state)) => (Some(element), Some(state)),
            Err(error) => {
                return self
                    .render_meshplot_error_or_last_valid(node, &spec, &error, theme, ds, cx);
            }
        };
        if let Some(state) = retained_state.as_ref() {
            // Commit dirty domains only after all native option/resource
            // validation succeeded. The builder returns a deferred GPUI
            // element, so this still happens before its next render while an
            // invalid patch leaves the prior live owner untouched.
            state
                .borrow_mut()
                .mark_resources_changed(geometry_changed, field_changed);
        }
        write_qa_json_artifact(
            "GPUI_TOOLKIT_QA_RENDER_TRACE",
            &serde_json::json!({
                "plot_id": spec.id.clone(),
                "mesh_id": mesh_id,
                "positions": positions,
                "triangles": triangles,
                "field_values": field_values,
                "selection_action": node.selection_action.is_some(),
                "session": self.session.is_some(),
                "live_plot": live_plot.is_some(),
            }),
        );
        if !unchanged_source {
            if let Err(error) = self.sync_mesh_plot_resource_refs_for_spec(&spec) {
                return self
                    .render_meshplot_error_or_last_valid(node, &spec, &error, theme, ds, cx);
            }
            if let Err(error) = self.mesh_plots.upsert((*spec).clone()) {
                return self.render_error(&error, theme, ds);
            }
        }
        if let Some(state) = live_state {
            self.mesh_plot_states.insert(spec.id.clone(), state);
        }
        let plot_error = self.mesh_plot_errors.get(&spec.id).cloned();
        let mut plot_container = div()
            .relative()
            .flex_1()
            .size_full()
            .rounded(px(ds.corners.sm))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface_hover)
            .child(live_plot.unwrap_or_else(|| {
                div()
                    .text_color(theme.text_secondary)
                    .child(format!(
                        "{} · {} · {}",
                        mesh_id, spec.mode, spec.color_scale
                    ))
                    .into_any_element()
            }));
        if let Some(error) = plot_error {
            plot_container = plot_container.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .p(px(ds.spacing.grid_unit))
                    .bg(theme.alert_error_bg)
                    .text_color(theme.error)
                    .text_size(px(ds.typography.small_size))
                    .child(format!("MeshPlot update rejected: {error}")),
            );
        }
        if env::var_os("GPUI_TOOLKIT_QA_INNER_HIT_TRACE").is_some() {
            let trace_node_id = node.id.clone();
            plot_container = plot_container.on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, _window, _cx| {
                    write_qa_json_artifact(
                        "GPUI_TOOLKIT_QA_INNER_HIT_TRACE",
                        &serde_json::json!({
                            "hit": true,
                            "node_id": trace_node_id,
                            "position": [event.position.x.as_f32(), event.position.y.as_f32()],
                        }),
                    );
                },
            );
        }

        let mut container = div()
            .id(stable_element_id(format_args!(
                "python-mesh-plot-{}",
                node.id
            )))
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .gap(px(ds.spacing.control_gap))
            .p(px(ds.spacing.card_padding))
            .rounded(px(ds.corners.md))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(
                div()
                    .text_color(theme.text_primary)
                    .font_weight(FontWeight::BOLD)
                    .child(spec.title.clone().unwrap_or_else(|| "Mesh plot".into())),
            )
            .child(div().text_color(theme.text_secondary).child(format!(
                "{} · {} vertices · {} triangles · {} field values",
                spec.view, positions, triangles, field_values
            )))
            .child(plot_container);
        if env::var_os("GPUI_TOOLKIT_QA_HIT_TRACE").is_some() {
            let trace_node_id = node.id.clone();
            container = container.on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, _window, _cx| {
                    write_qa_json_artifact(
                        "GPUI_TOOLKIT_QA_HIT_TRACE",
                        &serde_json::json!({
                            "hit": true,
                            "node_id": trace_node_id,
                            "position": [event.position.x.as_f32(), event.position.y.as_f32()],
                        }),
                    );
                },
            );
        }
        container.into_any_element()
    }

    #[allow(unreachable_code)] // Retained temporarily while the legacy builder is removed.
    fn build_native_mesh_plot(
        spec: &MeshPlotSpec,
        prepared: &gpui_python_runtime::native_mesh_plot::PreparedMeshPlot,
        retained_state: Option<Rc<RefCell<MeshPlotState>>>,
        selection_callback: Option<Rc<dyn Fn(Option<MeshPlotPick>)>>,
        export_callback: Option<ChartExportCallback>,
    ) -> Result<(gpui::AnyElement, Rc<RefCell<MeshPlotState>>), String> {
        gpui_python_runtime::native_mesh_plot::build_prepared(
            spec,
            prepared,
            retained_state,
            selection_callback,
            export_callback,
        )
    }

    pub(super) fn render_surface_spec(
        &mut self,
        node_id: &str,
        value: &Value,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let spec = match self.spec_cache.parse_surface(node_id, value) {
            Ok(spec) => spec.clone(),
            Err(error) => return self.render_error(&error, theme, ds),
        };

        match self.gpui_3d.surface_element(&spec) {
            Ok(element) => {
                let range = spec.z_range.map_or_else(
                    || {
                        spec.z
                            .values
                            .iter()
                            .copied()
                            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| {
                                (min.min(value), max.max(value))
                            })
                    },
                    |range| (range.min, range.max),
                );
                div()
                    .size_full()
                    .flex()
                    .child(div().flex_1().child(interactive_3d_view(
                        &spec.id,
                        element.clone(),
                        element.state(),
                        &spec.interactions,
                        theme,
                        ds,
                    )))
                    .child(scalar_colorbar(spec.labels.z.as_deref(), range, theme, ds))
                    .into_any_element()
            }
            Err(error) => self.render_error(&error.to_string(), theme, ds),
        }
    }

    pub(super) fn render_lines_spec(
        &mut self,
        node_id: &str,
        value: &Value,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let spec = match self.spec_cache.parse_lines(node_id, value) {
            Ok(spec) => spec.clone(),
            Err(error) => return self.render_error(&error, theme, ds),
        };

        match self.gpui_3d.lines_element(&spec) {
            // A match keeps the two arms' borrows of `element` disjoint
            // (map_or_else would hold both closures at once).
            Ok(element) => match self.gpui_3d.lines_state(&spec.id) {
                Some(state) => interactive_3d_view(
                    &spec.id,
                    element.clone(),
                    state,
                    &spec.interactions,
                    theme,
                    ds,
                ),
                None => element.into_any_element(),
            },
            Err(error) => self.render_error(&error.to_string(), theme, ds),
        }
    }

    pub(super) fn render_mesh_summary(
        &mut self,
        node_id: &str,
        value: &Value,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let spec = match self.spec_cache.parse_mesh(node_id, value) {
            Ok(spec) => spec.clone(),
            Err(error) => return self.render_error(&error, theme, ds),
        };
        match self.gpui_3d.mesh_element(&spec) {
            Ok(element) => {
                let viewport = match self.gpui_3d.mesh_state(&spec.id) {
                    Some(state) => {
                        interactive_3d_view(&spec.id, element.clone(), state, &[], theme, ds)
                    }
                    None => element.into_any_element(),
                };
                if let Some(field) = &spec.scalar_field {
                    let range =
                        field.range.map_or_else(
                            || {
                                field.values.iter().copied().fold(
                                    (f64::INFINITY, f64::NEG_INFINITY),
                                    |(min, max), value| (min.min(value), max.max(value)),
                                )
                            },
                            |range| (range.min, range.max),
                        );
                    div()
                        .size_full()
                        .flex()
                        .child(div().flex_1().child(viewport))
                        .child(scalar_colorbar(Some("Scalar"), range, theme, ds))
                        .into_any_element()
                } else {
                    viewport
                }
            }
            Err(error) => self.render_error(&error.to_string(), theme, ds),
        }
    }

    pub(super) fn render_scene_summary(
        &mut self,
        node_id: &str,
        value: &Value,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        let spec = match self.spec_cache.parse_scene(node_id, value) {
            Ok(spec) => spec.clone(),
            Err(error) => return self.render_error(&error, theme, ds),
        };
        match self.gpui_3d.scene_element(&spec) {
            Ok(element) => match self.gpui_3d.scene_state(&spec.id) {
                Some(state) => interactive_3d_view(
                    &spec.id,
                    element.clone(),
                    state,
                    &spec.interactions,
                    theme,
                    ds,
                ),
                None => element.into_any_element(),
            },
            Err(error) => self.render_error(&error.to_string(), theme, ds),
        }
    }

    pub(super) fn render_error(
        &self,
        message: &str,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> AnyElement {
        div()
            .p(px(ds.spacing.card_padding))
            .bg(theme.alert_error_bg)
            .text_color(theme.error)
            .text_size(px(ds.typography.small_size))
            .child(message.to_string())
            .into_any_element()
    }

    fn send_effect_result(&mut self, request_id: String, result: Value) {
        if let Some(session) = &self.session
            && let Err(error) = session.send(&HostMessage::EffectResult { request_id, result })
        {
            self.load_error = Some(error.to_string());
        }
    }

    fn send_command_result(&mut self, request_id: String, result: Value) {
        if let Some(session) = &self.session
            && let Err(error) = session.send(&HostMessage::CommandResult { request_id, result })
        {
            self.load_error = Some(format!("failed to send command result: {error}"));
        }
    }

    fn apply_editor_theme(&mut self, editor: &gpui_themes::EditorTheme, cx: &mut Context<Self>) {
        // gpui-themes owns the complete editor/audio palette. GPUI widgets use
        // this shared core palette, so map the corresponding tokens rather
        // than reimplementing community-theme parsing in Python.
        let mut theme = (*cx.theme()).clone();
        theme.background = editor.background.to_rgba();
        theme.surface = editor.surface.to_rgba();
        theme.surface_hover = editor.surface_hover.to_rgba();
        theme.muted = editor.background_secondary.to_rgba();
        theme.text_primary = editor.text_primary.to_rgba();
        theme.text_secondary = editor.text_secondary.to_rgba();
        theme.text_muted = editor.text_muted.to_rgba();
        theme.text_on_accent = editor.text_on_accent.to_rgba();
        theme.border = editor.border.to_rgba();
        theme.border_hover = editor.border_focused.to_rgba();
        theme.accent = editor.accent.to_rgba();
        theme.accent_hover = editor.accent_hover.to_rgba();
        theme.accent_muted = editor.accent_muted.to_rgba();
        theme.success = editor.success.to_rgba();
        theme.warning = editor.warning.to_rgba();
        theme.error = editor.error.to_rgba();
        theme.info = editor.info.to_rgba();
        cx.set_global(ThemeState {
            theme: Arc::new(theme),
            follow_system: false,
        });
        cx.refresh_windows();
    }

    fn handle_command(
        &mut self,
        request_id: String,
        command: String,
        arguments: Value,
        cx: &mut Context<Self>,
    ) {
        match command.as_str() {
            "runtime.capabilities" => self.send_command_result(
                request_id,
                serde_json::json!({
                    "ok": true,
                    "session_version": gpui_python_runtime::session::PYTHON_APP_SESSION_VERSION,
                    "capabilities": gpui_python_runtime::session::DEFAULT_HOST_CAPABILITIES,
                }),
            ),
            "chart.reset_view" => {
                let result = (|| -> Result<Value, String> {
                    let chart_id = arguments
                        .get("chart_id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| "chart.reset_view requires chart_id".to_string())?;
                    let state = self
                        .chart_interactions
                        .get(chart_id)
                        .ok_or_else(|| format!("chart {chart_id:?} has no interactive state"))?;
                    state.reset_zoom();
                    Ok(serde_json::json!({
                        "ok": true,
                        "chart_id": chart_id,
                        "x": [state.x_domain().0, state.x_domain().1],
                        "y": [state.y_domain().0, state.y_domain().1],
                    }))
                })();
                match result {
                    Ok(result) => {
                        self.send_command_result(request_id, result);
                        cx.notify();
                    }
                    Err(error) => self.send_command_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            "px.query_viewport" => {
                let result = (|| -> Result<Value, String> {
                    let chart_id = arguments
                        .get("chart_id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| "px.query_viewport requires chart_id".to_string())?;
                    let state = self
                        .chart_interactions
                        .get(chart_id)
                        .ok_or_else(|| format!("chart {chart_id:?} has no retained viewport"))?;
                    let x_domain = state.x_domain();
                    let y_domain = state.y_domain();
                    Ok(serde_json::json!({
                        "ok": true,
                        "chart_id": chart_id,
                        "x_domain": [x_domain.0, x_domain.1],
                        "y_domain": [y_domain.0, y_domain.1],
                        "zoom_level": state.zoom_level(),
                        "is_zoomed": state.is_zoomed(),
                    }))
                })();
                self.send_command_result(
                    request_id,
                    result.unwrap_or_else(
                        |error| serde_json::json!({"ok": false, "error": error}),
                    ),
                );
            }
            "px.query_surface_camera" => {
                let result = (|| -> Result<Value, String> {
                    let chart_id = arguments
                        .get("chart_id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| "px.query_surface_camera requires chart_id".to_string())?;
                    let state = self
                        .surface_chart_states
                        .get(chart_id)
                        .ok_or_else(|| format!("surface chart {chart_id:?} has no retained camera"))?
                        .borrow();
                    Ok(px_surface_camera_json(chart_id, &state))
                })();
                self.send_command_result(
                    request_id,
                    result.unwrap_or_else(
                        |error| serde_json::json!({"ok": false, "error": error}),
                    ),
                );
            }
            "px.reset_surface_camera" => {
                let result = (|| -> Result<Value, String> {
                    let chart_id = arguments
                        .get("chart_id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| "px.reset_surface_camera requires chart_id".to_string())?;
                    let mut state = self
                        .surface_chart_states
                        .get(chart_id)
                        .ok_or_else(|| format!("surface chart {chart_id:?} has no retained camera"))?
                        .borrow_mut();
                    state.controls.reset();
                    state.update_camera();
                    Ok(px_surface_camera_json(chart_id, &state))
                })();
                match result {
                    Ok(result) => {
                        self.send_command_result(request_id, result);
                        cx.notify();
                    }
                    Err(error) => self.send_command_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            "px.chart_accessibility_summary" => {
                let result = (|| -> Result<Value, String> {
                    let chart_value = arguments
                        .get("chart")
                        .ok_or_else(|| "px.chart_accessibility_summary requires chart".to_string())?;
                    let node: PxChartV2Node = serde_json::from_value(chart_value.clone())
                        .map_err(|error| format!("invalid resource chart summary payload: {error}"))?;
                    node.validate().map_err(|error| error.to_string())?;
                    let summary = self.resource_chart_accessibility_summary(&node, &cx.theme())?;
                    Ok(serde_json::json!({
                        "ok": true,
                        "chart_id": node.id,
                        "summary": summary,
                    }))
                })();
                self.send_command_result(
                    request_id,
                    result.unwrap_or_else(
                        |error| serde_json::json!({"ok": false, "error": error}),
                    ),
                );
            }
            "px.chart_metadata" => {
                let result = (|| -> Result<Value, String> {
                    let chart_value = arguments
                        .get("chart")
                        .ok_or_else(|| "px.chart_metadata requires chart".to_string())?;
                    let node: PxChartV2Node = serde_json::from_value(chart_value.clone())
                        .map_err(|error| format!("invalid resource chart metadata payload: {error}"))?;
                    node.validate().map_err(|error| error.to_string())?;
                    if !matches!(node.chart.as_str(), "scatter" | "line" | "bar") {
                        return Err(format!(
                            "{} charts do not expose native legend and annotation summaries",
                            node.chart
                        ));
                    }
                    let results = self.resource_chart_metadata(&node, &cx.theme())?;
                    Ok(serde_json::json!({
                        "ok": true,
                        "chart_id": node.id,
                        "accessibility": results.accessibility,
                        "legend": results.legend.ok_or("native legend summary missing")?,
                        "annotations": results.annotations.ok_or("native annotation summary missing")?,
                    }))
                })();
                self.send_command_result(
                    request_id,
                    result.unwrap_or_else(
                        |error| serde_json::json!({"ok": false, "error": error}),
                    ),
                );
            }
            "px.export_svg" => {
                let result = (|| -> Result<Value, String> {
                    let chart_value = arguments
                        .get("chart")
                        .ok_or_else(|| "px.export_svg requires chart".to_string())?;
                    let node: PxChartV2Node = serde_json::from_value(chart_value.clone())
                        .map_err(|error| format!("invalid resource chart export payload: {error}"))?;
                    node.validate().map_err(|error| error.to_string())?;
                    let options = px_static_svg_options(&arguments)?;
                    let svg = self.resource_chart_svg(&node, options, &cx.theme())?;
                    if svg.len() > 4 * 1024 * 1024 {
                        return Err("resource chart SVG exceeds 4 MiB limit".into());
                    }
                    Ok(serde_json::json!({"ok": true, "chart_id": node.id, "svg": svg}))
                })();
                self.send_command_result(
                    request_id,
                    result.unwrap_or_else(|error| serde_json::json!({"ok": false, "error": error})),
                );
            }
            "px.mesh_accessibility_summary" => {
                let result = (|| -> Result<Value, String> {
                    let plot_value = arguments
                        .get("plot")
                        .ok_or_else(|| "px.mesh_accessibility_summary requires plot".to_string())?;
                    let spec = MeshPlotSpec::from_value(plot_value.clone())
                        .map_err(|error| format!("invalid mesh summary payload: {error}"))?;
                    let prepared = gpui_python_runtime::native_mesh_plot::prepare_with_array_data(
                        &spec,
                        &self.mesh_frames,
                        &self.dataset_frames,
                    )?;
                    let summary =
                        gpui_python_runtime::native_mesh_plot::accessibility_summary_prepared(
                            &spec, &prepared,
                        )?;
                    Ok(serde_json::json!({
                        "ok": true,
                        "chart_id": spec.id,
                        "summary": px_accessibility_json(&summary),
                    }))
                })();
                self.send_command_result(
                    request_id,
                    result.unwrap_or_else(
                        |error| serde_json::json!({"ok": false, "error": error}),
                    ),
                );
            }
            "px.export_mesh_svg" => {
                let result = (|| -> Result<Value, String> {
                    let plot_value = arguments
                        .get("plot")
                        .ok_or_else(|| "px.export_mesh_svg requires plot".to_string())?;
                    let spec = MeshPlotSpec::from_value(plot_value.clone())
                        .map_err(|error| format!("invalid mesh export payload: {error}"))?;
                    let svg_options = px_static_svg_options(&arguments)?;
                    let prepared = gpui_python_runtime::native_mesh_plot::prepare_with_array_data(
                        &spec,
                        &self.mesh_frames,
                        &self.dataset_frames,
                    )?;
                    let svg =
                        gpui_python_runtime::native_mesh_plot::export_prepared_svg_with_options(
                            &spec,
                            &prepared,
                            svg_options,
                        )?;
                    if svg.len() > 4 * 1024 * 1024 {
                        return Err("resource mesh SVG exceeds 4 MiB limit".into());
                    }
                    Ok(serde_json::json!({"ok": true, "chart_id": spec.id, "svg": svg}))
                })();
                self.send_command_result(
                    request_id,
                    result.unwrap_or_else(|error| serde_json::json!({"ok": false, "error": error})),
                );
            }
            "d3.zoom" => {
                let result = (|| -> Result<Value, String> {
                    let original_x = command_domain(&arguments, "original_x")?;
                    let original_y = command_domain(&arguments, "original_y")?;
                    let mut zoom = d3rs::zoom::ZoomState::new(
                        original_x.0, original_x.1, original_y.0, original_y.1,
                    )
                    .with_log_x(arguments.get("log_x").and_then(Value::as_bool).unwrap_or(false))
                    .with_log_y(arguments.get("log_y").and_then(Value::as_bool).unwrap_or(false));
                    let mut back_results = Vec::new();
                    for operation in arguments.get("operations").and_then(Value::as_array).into_iter().flatten() {
                        let kind = operation.get("kind").and_then(Value::as_str)
                            .ok_or_else(|| "zoom operation requires kind".to_string())?;
                        match kind {
                            "zoom_to" => {
                                let x = command_domain(operation, "x")?;
                                let y = command_domain(operation, "y")?;
                                zoom.zoom_to(x.0, x.1, y.0, y.1);
                            }
                            "reset" => zoom.reset(),
                            "back" => back_results.push(zoom.zoom_back()),
                            _ => return Err(format!("unsupported zoom operation: {kind}")),
                        }
                    }
                    let x = zoom.x_domain();
                    let y = zoom.y_domain();
                    Ok(serde_json::json!({
                        "ok": true, "x": [x.0, x.1], "y": [y.0, y.1],
                        "zoomed": zoom.is_zoomed(), "level": zoom.zoom_level(),
                        "back_results": back_results,
                    }))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "d3.array" => {
                let result = (|| -> Result<Value, String> {
                    let data = command_numbers(&arguments, "data")?;
                    let operation = arguments.get("operation").and_then(Value::as_str)
                        .ok_or_else(|| "array command requires operation".to_string())?;
                    let value = match operation {
                        "bisect_left" => {
                            let needle = arguments.get("value").and_then(Value::as_f64)
                                .filter(|value| value.is_finite())
                                .ok_or_else(|| "bisect requires a finite value".to_string())?;
                            serde_json::json!(d3rs::array::bisect_left_f64(&data, needle))
                        }
                        "bisect_right" => {
                            let needle = arguments.get("value").and_then(Value::as_f64)
                                .filter(|value| value.is_finite())
                                .ok_or_else(|| "bisect requires a finite value".to_string())?;
                            serde_json::json!(d3rs::array::bisect_right_f64(&data, needle))
                        }
                        "quantile" => {
                            let percentile = arguments.get("percentile").and_then(Value::as_f64)
                                .ok_or_else(|| "quantile requires percentile".to_string())?;
                            let mut sorted = data.clone();
                            serde_json::json!(d3rs::array::quantile(&mut sorted, percentile))
                        }
                        _ => return Err(format!("unsupported array operation: {operation}")),
                    };
                    Ok(serde_json::json!({"ok": true, "value": value}))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "d3.scale" => {
                let result = (|| -> Result<Value, String> {
                    use d3rs::scale::Scale;
                    let kind = arguments
                        .get("kind")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "scale requires kind".to_string())?;
                    let numeric_values = || command_numbers(&arguments, "values");
                    let pair = |name: &str| -> Result<(f64, f64), String> {
                        let values = command_numbers(&arguments, name)?;
                        match values.as_slice() {
                            [minimum, maximum] => Ok((*minimum, *maximum)),
                            _ => Err(format!("{name} must contain two finite numbers")),
                        }
                    };
                    let strings = |name: &str| -> Result<Vec<String>, String> {
                        arguments
                            .get(name)
                            .and_then(Value::as_array)
                            .ok_or_else(|| format!("{name} must be an array"))?
                            .iter()
                            .map(|value| {
                                value
                                    .as_str()
                                    .map(str::to_string)
                                    .ok_or_else(|| format!("{name} values must be strings"))
                            })
                            .collect()
                    };
                    let clamped = arguments
                        .get("clamp")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let count = arguments
                        .get("tick_count")
                        .and_then(Value::as_u64)
                        .unwrap_or(10) as usize;
                    let output = match kind {
                        "linear" => {
                            let (d0, d1) = pair("domain")?;
                            let (r0, r1) = pair("range")?;
                            let scale = d3rs::scale::LinearScale::new()
                                .domain(d0, d1)
                                .range(r0, r1)
                                .clamp(clamped);
                            serde_json::json!({"values": numeric_values()?.into_iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "ticks": scale.ticks(count)})
                        }
                        "log" => {
                            let (d0, d1) = pair("domain")?;
                            let (r0, r1) = pair("range")?;
                            let scale = d3rs::scale::LogScale::new()
                                .domain(d0, d1)
                                .range(r0, r1)
                                .base(arguments.get("base").and_then(Value::as_f64).unwrap_or(10.0))
                                .clamp(clamped);
                            serde_json::json!({"values": numeric_values()?.into_iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "ticks": scale.ticks(count)})
                        }
                        "power" | "sqrt" => {
                            let (d0, d1) = pair("domain")?;
                            let (r0, r1) = pair("range")?;
                            let exponent = if kind == "sqrt" { 0.5 } else { arguments.get("exponent").and_then(Value::as_f64).unwrap_or(1.0) };
                            let scale = d3rs::scale::PowScale::new().domain(d0, d1).range(r0, r1).exponent(exponent).clamp(clamped);
                            serde_json::json!({"values": numeric_values()?.into_iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "ticks": scale.ticks(count)})
                        }
                        "symlog" => {
                            let (d0, d1) = pair("domain")?;
                            let (r0, r1) = pair("range")?;
                            let scale = d3rs::scale::SymlogScale::new().domain(d0, d1).range(r0, r1).constant(arguments.get("constant").and_then(Value::as_f64).unwrap_or(1.0)).clamp(clamped);
                            serde_json::json!({"values": numeric_values()?.into_iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "ticks": scale.ticks(count)})
                        }
                        "quantize" => {
                            let (d0, d1) = pair("domain")?;
                            let scale = d3rs::scale::QuantizeScale::with_range(strings("range")?).domain(d0, d1);
                            serde_json::json!({"values": numeric_values()?.into_iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "thresholds": scale.thresholds()})
                        }
                        "quantile" => {
                            let scale = d3rs::scale::QuantileScale::with_range(strings("range")?).domain(command_numbers(&arguments, "domain")?);
                            serde_json::json!({"values": numeric_values()?.into_iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "thresholds": scale.quantiles()})
                        }
                        "threshold" => {
                            let scale = d3rs::scale::ThresholdScale::with_range(strings("range")?).domain(command_numbers(&arguments, "domain")?);
                            serde_json::json!({"values": numeric_values()?.into_iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "thresholds": scale.thresholds()})
                        }
                        "ordinal" => {
                            let scale = d3rs::scale::OrdinalScale::new().domain(strings("domain")?).range(strings("range")?);
                            serde_json::json!({"values": strings("values")?.iter().map(|value| scale.scale(value)).collect::<Vec<_>>()})
                        }
                        "band" => {
                            let (r0, r1) = pair("range")?;
                            let scale = d3rs::scale::BandScale::new().domain(strings("domain")?).range(r0, r1).padding_inner(arguments.get("padding_inner").and_then(Value::as_f64).unwrap_or(0.0)).padding_outer(arguments.get("padding_outer").and_then(Value::as_f64).unwrap_or(0.0)).align(arguments.get("align").and_then(Value::as_f64).unwrap_or(0.5)).round(arguments.get("round").and_then(Value::as_bool).unwrap_or(false));
                            serde_json::json!({"values": strings("values")?.iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "bandwidth": scale.bandwidth(), "step": scale.step()})
                        }
                        "point" => {
                            let (r0, r1) = pair("range")?;
                            let scale = d3rs::scale::PointScale::new().domain(strings("domain")?).range(r0, r1).padding(arguments.get("padding_outer").and_then(Value::as_f64).unwrap_or(0.0)).align(arguments.get("align").and_then(Value::as_f64).unwrap_or(0.5)).round(arguments.get("round").and_then(Value::as_bool).unwrap_or(false));
                            serde_json::json!({"values": strings("values")?.iter().map(|value| scale.scale(value)).collect::<Vec<_>>(), "step": scale.step()})
                        }
                        _ => return Err(format!("unsupported scale kind: {kind}")),
                    };
                    Ok(serde_json::json!({"ok": true, "output": output}))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "d3.statistics" => {
                let result = (|| -> Result<Value, String> {
                    let data = command_numbers(&arguments, "data")?;
                    let operation = arguments
                        .get("operation")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "statistics requires operation".to_string())?;
                    let value = match operation {
                        "sum" => serde_json::json!(d3rs::array::sum(&data)),
                        "mean" => serde_json::json!(d3rs::array::mean(&data)),
                        "median" => {
                            let mut values = data.clone();
                            serde_json::json!(d3rs::array::median(&mut values))
                        }
                        "variance" => serde_json::json!(d3rs::array::variance(&data)),
                        "deviation" => serde_json::json!(d3rs::array::deviation(&data)),
                        "quantile" => {
                            let percentile = arguments
                                .get("percentile")
                                .and_then(Value::as_f64)
                                .filter(|value| (0.0..=1.0).contains(value))
                                .ok_or_else(|| {
                                    "quantile requires percentile in [0, 1]".to_string()
                                })?;
                            let mut values = data.clone();
                            serde_json::json!(d3rs::array::quantile(&mut values, percentile))
                        }
                        "extent" => {
                            let minimum = data.iter().copied().reduce(f64::min);
                            let maximum = data.iter().copied().reduce(f64::max);
                            serde_json::json!(minimum.zip(maximum))
                        }
                        "cumsum" => serde_json::json!(d3rs::array::cumsum(&data)),
                        _ => return Err(format!("unsupported statistics operation: {operation}")),
                    };
                    Ok(serde_json::json!({"ok": true, "value": value}))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            "d3.ticks" => {
                let result = (|| -> Result<Value, String> {
                    let operation = arguments
                        .get("operation")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "ticks requires operation".to_string())?;
                    let start = arguments
                        .get("start")
                        .and_then(Value::as_f64)
                        .filter(|value| value.is_finite())
                        .ok_or_else(|| "ticks requires finite start".to_string())?;
                    let stop = arguments
                        .get("stop")
                        .and_then(Value::as_f64)
                        .filter(|value| value.is_finite())
                        .ok_or_else(|| "ticks requires finite stop".to_string())?;
                    let count = arguments
                        .get("count")
                        .and_then(Value::as_u64)
                        .unwrap_or(10) as usize;
                    let value = match operation {
                        "ticks" => serde_json::json!(d3rs::array::ticks(start, stop, count)),
                        "tick_step" => {
                            serde_json::json!(d3rs::array::tick_step(start, stop, count))
                        }
                        "tick_increment" => {
                            serde_json::json!(d3rs::array::tick_increment(start, stop, count))
                        }
                        "nice" => serde_json::json!(d3rs::array::nice(start, stop, count)),
                        "time_ticks" => {
                            serde_json::json!(d3rs::array::time_ticks(start, stop, count))
                        }
                        "interval" => {
                            let interval = arguments
                                .get("interval")
                                .and_then(Value::as_f64)
                                .filter(|value| value.is_finite() && *value > 0.0)
                                .ok_or_else(|| {
                                    "interval ticks require positive finite interval".to_string()
                                })?;
                            serde_json::json!(d3rs::array::ticks_interval(start, stop, interval))
                        }
                        "log" => {
                            let base = arguments
                                .get("base")
                                .and_then(Value::as_f64)
                                .unwrap_or(10.0);
                            if !base.is_finite() || base <= 1.0 {
                                return Err("log ticks require finite base > 1".into());
                            }
                            serde_json::json!(d3rs::array::log_ticks(
                                start,
                                stop,
                                base,
                                arguments
                                    .get("subdivisions")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(true),
                            ))
                        }
                        _ => return Err(format!("unsupported ticks operation: {operation}")),
                    };
                    Ok(serde_json::json!({"ok": true, "value": value}))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            "d3.algorithms" => {
                let result = d3_algorithm_command(&arguments);
                match result {
                    Ok(value) => self.send_command_result(request_id, value),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "d3.modules" => {
                let groups: &[(&[&str], &str, &str, &str)] = &[
                    (
                        &["array", "scale", "color", "format", "time", "fetch", "interpolate", "ease", "random"],
                        "direct_command",
                        "gpui_toolkit.d3",
                        "renderer-independent native Rust algorithms",
                    ),
                    (
                        &["axis", "grid", "legend", "text", "shape", "contour", "chord", "force", "hierarchy", "sankey", "hexbin", "delaunay", "polygon", "quadtree", "tile", "lod"],
                        "chart_spec",
                        "gpui_toolkit.charts",
                        "host-native retained chart and geometry specifications",
                    ),
                    (
                        &["brush", "zoom", "dispatch", "drag", "selection", "timer", "transition"],
                        "host_interaction",
                        "gpui_toolkit.events",
                        "host-owned GPUI event and interaction lifecycle",
                    ),
                    (
                        &["surface", "gpu2d", "gpu3d", "sphere_gallery"],
                        "scene_spec",
                        "gpui_toolkit.scene3d",
                        "feature-gated native GPU scene specifications",
                    ),
                ];
                let _modules = groups
                    .iter()
                    .flat_map(|(modules, bridge, python_path, evidence)| {
                        modules.iter().map(move |module| {
                            serde_json::json!({
                                "module": module,
                                "bridge": bridge,
                                "python_path": python_path,
                                "evidence": evidence,
                            })
                        })
                    })
                    .collect::<Vec<_>>();
                self.send_command_result(request_id, d3_module_catalog());
            }
            "d3.reports" => {
                let parity = d3rs::feature_parity::feature_parity_report();
                let benchmark = d3rs::feature_parity::d3_benchmark_coverage_report();
                self.send_command_result(
                    request_id,
                    serde_json::json!({
                        "ok": true,
                        "parity": {
                            "schema_version": parity.schema_version,
                            "report_type": parity.report_type,
                            "reviewed_on": parity.reviewed_on,
                            "entries": parity.entries.iter().map(|entry| serde_json::json!({
                                "id": entry.id,
                                "d3_area": entry.d3_area,
                                "gpui_d3rs_modules": entry.gpui_d3rs_modules,
                                "status": entry.status.as_str(),
                                "evidence": entry.evidence,
                                "release_requirement": entry.release_requirement,
                            })).collect::<Vec<_>>(),
                            "markdown": parity.to_markdown_table(),
                        },
                        "benchmark": {
                            "schema_version": benchmark.schema_version,
                            "report_type": benchmark.report_type,
                            "reviewed_on": benchmark.reviewed_on,
                            "command": benchmark.command,
                            "baseline_policy": benchmark.baseline_policy,
                            "case_count": benchmark.case_count(),
                            "cases": benchmark.cases.iter().map(|case| serde_json::json!({
                                "id": case.id,
                                "module": case.module,
                                "bench_target": case.bench_target,
                                "benchmark_group": case.benchmark_group,
                                "benchmark_id": case.benchmark_id,
                                "dataset_scale": case.dataset_scale,
                                "evidence": case.evidence,
                            })).collect::<Vec<_>>(),
                            "markdown": benchmark.to_markdown_table(),
                        },
                    }),
                );
            }
            "text.rich" => {
                let result = (|| -> Result<Value, String> {
                    let text = arguments.get("text").and_then(Value::as_str).ok_or_else(|| "text.rich requires text".to_string())?;
                    let spans = gpui_pretext::parse_inline_markdown(text);
                    let runs = gpui_pretext::accessibility_runs_for_spans(&spans);
                    let mut segment_starts = Vec::with_capacity(spans.len());
                    let mut offset = 0;
                    for span in &spans { segment_starts.push(offset); offset += span.text.len(); }
                    let bidi_levels = gpui_pretext::bidi::compute_segment_levels(text, &segment_starts);
                    let mut settings = gpui_pretext::FontVariationSettings::default();
                    let mut axes = Vec::new();
                    for axis in arguments.get("axes").and_then(Value::as_array).into_iter().flatten() {
                        let tag = axis.get("tag").and_then(Value::as_str).ok_or_else(|| "variable axis requires tag".to_string())?;
                        let minimum = axis.get("min").and_then(Value::as_f64).ok_or_else(|| "variable axis requires min".to_string())? as f32;
                        let default = axis.get("default").and_then(Value::as_f64).ok_or_else(|| "variable axis requires default".to_string())? as f32;
                        let maximum = axis.get("max").and_then(Value::as_f64).ok_or_else(|| "variable axis requires max".to_string())? as f32;
                        let descriptor = gpui_pretext::VariableFontAxis::new(tag, minimum, default, maximum)?;
                        let value = axis.get("value").and_then(Value::as_f64).unwrap_or(f64::from(default)) as f32;
                        if !value.is_finite() || value < minimum || value > maximum { return Err(format!("variable axis {tag} value is out of range")); }
                        settings = settings.set(tag, value);
                        axes.push(serde_json::json!({"tag": descriptor.tag, "min": descriptor.min, "default": descriptor.default, "max": descriptor.max, "value": value}));
                    }
                    let spans = spans.iter().map(|span| serde_json::json!({"text": span.text, "style": {"bold": span.style.bold, "italic": span.style.italic, "code": span.style.code, "link": span.style.link}})).collect::<Vec<_>>();
                    let runs = runs.iter().map(|run| serde_json::json!({"byte_start": run.byte_range.start, "byte_end": run.byte_range.end, "label": run.label, "role": format!("{:?}", run.role).to_lowercase()})).collect::<Vec<_>>();
                    Ok(serde_json::json!({"ok": true, "spans": spans, "accessibility_runs": runs, "bidi_levels": bidi_levels, "axes": axes, "css_settings": settings.css_settings()}))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "text.reports" => {
                let language = gpui_pretext::language_support_report();
                let locale = gpui_pretext::locale_golden_report();
                let benchmark = gpui_pretext::benchmark_baseline_report();
                let language_notes = language.notes.iter().map(|note| serde_json::json!({"category":note.category,"level":note.level.as_str(),"summary":note.summary,"recommendation":note.recommendation})).collect::<Vec<_>>();
                let locale_cases = locale.cases.iter().map(|case| serde_json::json!({"id":case.id,"locale":case.locale,"category":case.category,"text":case.text,"white_space":format!("{:?}",case.white_space).to_lowercase(),"max_width":case.max_width,"line_height":case.line_height,"expected_lines":case.expected_lines,"note":case.note})).collect::<Vec<_>>();
                let benchmark_cases = benchmark.cases.iter().map(|case| serde_json::json!({"id":case.id,"benchmark_id":case.benchmark_id,"focus":case.focus,"baseline_artifact":case.baseline_artifact,"comparator_artifact":case.comparator_artifact,"release_requirement":case.release_requirement})).collect::<Vec<_>>();
                let comparators = benchmark.comparators.iter().map(|value| serde_json::json!({"id":value.id,"platform":value.platform,"backend":value.backend,"artifact":value.artifact,"requirement":value.requirement})).collect::<Vec<_>>();
                self.send_command_result(request_id, serde_json::json!({"ok":true,
                    "language":{"schema_version":language.schema_version,"report_type":language.report_type,"notes":language_notes},
                    "locale":{"schema_version":locale.schema_version,"report_type":locale.report_type,"cases":locale_cases,"markdown":locale.to_markdown()},
                    "benchmark":{"schema_version":benchmark.schema_version,"report_type":benchmark.report_type,"criterion_command":benchmark.criterion_command,"baseline_policy":benchmark.baseline_policy,"cases":benchmark_cases,"comparators":comparators,"locale_case_ids":benchmark.locale_case_ids,"markdown":benchmark.to_markdown()},
                }));
            }
            "text.prepare_layout" => {
                let result = (|| -> Result<Value, String> {
                    let text = arguments.get("text").and_then(Value::as_str)
                        .ok_or_else(|| "text layout requires text".to_string())?;
                    let max_width = arguments.get("max_width").and_then(Value::as_f64)
                        .filter(|value| value.is_finite() && *value > 0.0)
                        .ok_or_else(|| "text layout requires positive finite max_width".to_string())?;
                    let line_height = arguments.get("line_height").and_then(Value::as_f64).unwrap_or(16.0);
                    let char_width = arguments.get("char_width").and_then(Value::as_f64).unwrap_or(8.0);
                    if !line_height.is_finite() || line_height <= 0.0 || !char_width.is_finite() || char_width <= 0.0 {
                        return Err("text layout line_height and char_width must be positive finite".into());
                    }
                    let measure = FixedTextMeasure(char_width);
                    let mut profile = gpui_pretext::EngineProfile::default();
                    if let Some(value) = arguments.get("profile").and_then(Value::as_object) {
                        profile.line_fit_epsilon = value.get("line_fit_epsilon").and_then(Value::as_f64).unwrap_or(profile.line_fit_epsilon);
                        profile.carry_cjk_after_closing_quote = value.get("carry_cjk_after_closing_quote").and_then(Value::as_bool).unwrap_or(profile.carry_cjk_after_closing_quote);
                        profile.prefer_prefix_widths_for_breakable_runs = value.get("prefer_prefix_widths_for_breakable_runs").and_then(Value::as_bool).unwrap_or(profile.prefer_prefix_widths_for_breakable_runs);
                        profile.prefer_early_soft_hyphen_break = value.get("prefer_early_soft_hyphen_break").and_then(Value::as_bool).unwrap_or(profile.prefer_early_soft_hyphen_break);
                    }
                    if !profile.line_fit_epsilon.is_finite() || profile.line_fit_epsilon < 0.0 {
                        return Err("text layout profile line_fit_epsilon must be finite and non-negative".into());
                    }
                    let white_space = match arguments.get("options").and_then(|value| value.get("white_space")).and_then(Value::as_str).unwrap_or("normal") {
                        "normal" => gpui_pretext::WhiteSpaceMode::Normal,
                        "pre_wrap" => gpui_pretext::WhiteSpaceMode::PreWrap,
                        _ => return Err("text layout white_space must be normal or pre_wrap".into()),
                    };
                    let options = gpui_pretext::PrepareOptions { white_space };
                    let budget_value = arguments.get("budget").and_then(Value::as_object);
                    let budget = gpui_pretext::TextBudget::new(
                        budget_value.and_then(|value| value.get("max_input_bytes")).and_then(Value::as_u64).unwrap_or(16 * 1024 * 1024) as usize,
                        budget_value.and_then(|value| value.get("max_graphemes")).and_then(Value::as_u64).unwrap_or(4_000_000) as usize,
                        budget_value.and_then(|value| value.get("max_segments")).and_then(Value::as_u64).unwrap_or(1_000_000) as usize,
                    );
                    let prepared = gpui_pretext::prepare_with_segments_with_budget(
                        text, &measure, &profile, &options, budget,
                    ).map_err(|error| error.to_string())?;
                    let mut kp = gpui_pretext::KnuthPlassParams::default();
                    if let Some(value) = arguments.get("knuth_plass").and_then(Value::as_object) {
                        kp.line_penalty = value.get("line_penalty").and_then(Value::as_f64).unwrap_or(kp.line_penalty);
                        kp.hyphen_penalty = value.get("hyphen_penalty").and_then(Value::as_f64).unwrap_or(kp.hyphen_penalty);
                        kp.flagged_demerits = value.get("flagged_demerits").and_then(Value::as_f64).unwrap_or(kp.flagged_demerits);
                        kp.fitness_demerits = value.get("fitness_demerits").and_then(Value::as_f64).unwrap_or(kp.fitness_demerits);
                        kp.tolerance = value.get("tolerance").and_then(Value::as_f64).unwrap_or(kp.tolerance);
                        kp.looseness_recovery = value.get("looseness_recovery").and_then(Value::as_bool).unwrap_or(kp.looseness_recovery);
                    }
                    if ![kp.line_penalty, kp.hyphen_penalty, kp.flagged_demerits, kp.fitness_demerits, kp.tolerance].into_iter().all(f64::is_finite) || kp.tolerance < 0.0 {
                        return Err("text layout Knuth-Plass parameters must be finite with non-negative tolerance".into());
                    }
                    let strategy = match arguments.get("strategy").and_then(Value::as_str).unwrap_or("greedy") {
                        "greedy" => gpui_pretext::LineBreakStrategy::Greedy,
                        "optimal" => gpui_pretext::LineBreakStrategy::Optimal,
                        _ => return Err("text layout strategy must be greedy or optimal".into()),
                    };
                    let layout = gpui_pretext::layout_with_lines_and_strategy(
                        &prepared, max_width, line_height, &profile, strategy, &kp,
                    );
                    let lines = layout.lines.into_iter().map(|line| serde_json::json!({
                        "text": line.text, "width": line.width,
                        "start": {"segment_index": line.start.segment_index, "grapheme_index": line.start.grapheme_index},
                        "end": {"segment_index": line.end.segment_index, "grapheme_index": line.end.grapheme_index},
                    })).collect::<Vec<_>>();
                    Ok(serde_json::json!({
                        "ok": true, "line_count": layout.line_count, "height": layout.height,
                        "lines": lines, "segments": prepared.segments,
                    }))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "audio.accessibility" => {
                let result = arguments.get("node").cloned()
                    .ok_or_else(|| "audio.accessibility requires node".to_string())
                    .and_then(|value| serde_json::from_value::<UiNode>(value).map_err(|error| error.to_string()))
                    .and_then(|node| match node {
                        UiNode::AudioPotentiometer(node) => {
                            let scale = if node.scale == "logarithmic" { gpui_audio_kit::AudioScale::Logarithmic } else { gpui_audio_kit::AudioScale::Linear };
                            let summary = Potentiometer::new("audio-accessibility-potentiometer").value(node.value).min(node.minimum).max(node.maximum).label(node.label).unit(node.unit).scale(scale).selected(node.selected).disabled(node.disabled).aria_label(node.aria_label.unwrap_or(node.id)).accessibility_summary();
                            Ok(vec![audio_accessibility_json(&summary)])
                        }
                        UiNode::AudioVerticalSlider(node) => {
                            let scale = if node.scale == "logarithmic" { gpui_audio_kit::AudioScale::Logarithmic } else { gpui_audio_kit::AudioScale::Linear };
                            let summary = VerticalSlider::new("audio-accessibility-slider").value(node.value).min(node.minimum).max(node.maximum).label(node.label).unit(node.unit).scale(scale).selected(node.selected).disabled(node.disabled).peak(node.peak).aria_label(node.aria_label.unwrap_or(node.id)).accessibility_summary();
                            Ok(vec![audio_accessibility_json(&summary)])
                        }
                        UiNode::AudioVolumeKnob(node) => {
                            let summary = VolumeKnob::new().value(node.value as f32).label(node.label).muted(node.muted).aria_label(node.aria_label.unwrap_or(node.id)).accessibility_summary();
                            Ok(vec![audio_accessibility_json(&summary)])
                        }
                        UiNode::AudioHorizontalMeter(node) => {
                            let streamed = node.stream_id.as_deref().and_then(|id| self.audio_frames.get(id)).and_then(|frame| frame.meter_levels()).map(|values| values.iter().map(|value| f64::from(*value)).collect::<Vec<_>>());
                            let levels = streamed.as_deref().unwrap_or(&node.levels);
                            Ok(levels.iter().enumerate().map(|(index, level)| {
                                let label = node.channel_names.get(index).cloned().unwrap_or_else(|| format!("Channel {}", index + 1));
                                let summary = gpui_audio_kit::horizontal_meter_accessibility_summary(label, *level, &gpui_audio_kit::TickConfig::db_linear(-60.0, 0.0));
                                audio_accessibility_json(&summary)
                            }).collect())
                        }
                        UiNode::AudioLevelMeter(node) => {
                            let stream = node.stream_id.as_deref().and_then(|id| self.audio_frames.get(id));
                            let streamed_levels = stream.and_then(|frame| frame.meter_levels()).map(|values| values.iter().map(|value| f64::from(*value)).collect::<Vec<_>>());
                            let streamed_peaks = stream.and_then(|frame| frame.meter_peaks()).map(|values| values.iter().map(|value| f64::from(*value)).collect::<Vec<_>>());
                            let levels = streamed_levels.as_deref().unwrap_or(&node.levels);
                            let peaks = streamed_peaks.as_deref().unwrap_or(&node.peaks);
                            Ok(levels.iter().enumerate().map(|(index, level)| {
                                let label = node.channel_names.get(index).cloned().unwrap_or_else(|| format!("Channel {}", index + 1));
                                let mut meter = LevelMeterElement::new(*level, label);
                                if let Some(peak) = peaks.get(index) { meter = meter.peak(*peak); }
                                audio_accessibility_json(&meter.accessibility_summary())
                            }).collect())
                        }
                        UiNode::AudioSpectrum(node) => {
                            let stream = node.stream_id.as_deref().and_then(|id| self.audio_frames.get(id)).filter(|frame| frame.frame_kind == AudioFrameKind::Spectrum);
                            let bins = stream.map_or(node.magnitudes.len(), |frame| frame.values.len());
                            let minimum_frequency = stream.and_then(|frame| frame.minimum_frequency).unwrap_or(f64::from(node.minimum_frequency));
                            let maximum_frequency = stream.and_then(|frame| frame.maximum_frequency).unwrap_or(f64::from(node.maximum_frequency));
                            Ok(vec![serde_json::json!({
                            "control_type":"spectrum", "label":node.id, "role":"img",
                            "value_now":null, "value_min":null, "value_max":null, "value_text":null,
                            "unit":"dB", "normalized":null, "scale":"logarithmic", "selected":false,
                            "disabled":false, "muted":false, "peak_value":null,
                            "description":format!("Audio spectrum with {} bins from {:.0} to {:.0} Hz", bins, minimum_frequency, maximum_frequency),
                        })])
                        }
                        _ => Err("node is not an audio declaration".into()),
                    });
                match result {
                    Ok(summaries) => self.send_command_result(request_id, serde_json::json!({"ok": true, "summaries": summaries})),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "audio.reports" => {
                let automation = gpui_audio_kit::audio_automation_pattern_report();
                let visual = gpui_audio_kit::audio_visual_regression_manifest();
                let tokens = gpui_audio_kit::AudioDesignTokens::default();
                self.send_command_result(request_id, serde_json::json!({
                    "ok": true,
                    "automation": {
                        "schema_version": automation.schema_version,
                        "report_type": automation.report_type,
                        "unique_ids": automation.validate_unique_ids(),
                        "patterns": automation.patterns.iter().map(|pattern| serde_json::json!({
                            "id": pattern.id,
                            "parameter_family": pattern.parameter_family,
                            "recommended_control": pattern.recommended_control,
                            "scale": pattern.scale,
                            "automation_sources": pattern.automation_sources,
                            "expected_interactions": pattern.expected_interactions,
                            "accessibility_summary_contract": pattern.accessibility_summary_contract,
                            "release_evidence": pattern.release_evidence,
                            "status": pattern.status.label(),
                        })).collect::<Vec<_>>(),
                        "markdown": automation.to_markdown(),
                    },
                    "visual": {
                        "schema_version": visual.schema_version,
                        "report_type": visual.report_type,
                        "crate_name": visual.crate_name,
                        "crate_version": visual.crate_version,
                        "capture_count": visual.capture_count(),
                        "expected_capture_count": visual.expected_capture_count(),
                        "unique_capture_ids": visual.validate_unique_capture_ids(),
                        "components": visual.components().into_iter().collect::<Vec<_>>(),
                        "markdown": visual.to_markdown_table(),
                    },
                    "design_tokens": {
                        "knob_arc_start_deg": tokens.knob_arc_start_deg,
                        "knob_arc_sweep_deg": tokens.knob_arc_sweep_deg,
                        "knob_arc_widths": tokens.knob_arc_widths,
                        "knob_arc_track_widths": tokens.knob_arc_track_widths,
                        "knob_arc_glow": tokens.knob_arc_glow,
                        "knob_arc_segments": tokens.knob_arc_segments,
                        "knob_border_width": tokens.knob_border_width,
                        "knob_label_style": tokens.knob_label_style,
                        "knob_indicator_style": tokens.knob_indicator_style,
                        "slider_track_widths": tokens.slider_track_widths,
                        "meter_label_style": tokens.meter_label_style,
                        "meter_use_gradient": tokens.meter_use_gradient,
                        "meter_corner_radius": tokens.meter_corner_radius,
                        "meter_glow": tokens.meter_glow,
                        "spectrum_bar_gap": tokens.spectrum_bar_gap,
                        "spectrum_corner_radius": tokens.spectrum_corner_radius,
                        "spectrum_peak_height": tokens.spectrum_peak_height,
                        "toggle_variant": tokens.toggle_variant,
                        "corner_radius": tokens.corner_radius,
                        "min_touch_target": tokens.min_touch_target,
                        "control_padding_x": tokens.control_padding_x,
                        "control_padding_y": tokens.control_padding_y,
                        "animation_duration_ms": tokens.animation_duration_ms,
                        "prefer_spring": tokens.prefer_spring,
                        "spring_stiffness": tokens.spring_stiffness,
                        "spring_damping": tokens.spring_damping,
                    },
                }));
            }
            "px.reports" => {
                let capability = gpui_px::chart_capability_report();
                let visual = gpui_px::chart_visual_regression_manifest();
                let result = serde_json::json!({
                    "ok": true,
                    "capability": {
                        "schema_version": capability.schema_version,
                        "report_type": capability.report_type,
                        "reviewed_on": capability.reviewed_on,
                        "all_release_ready": capability.all_release_ready(),
                        "entries": capability.entries.iter().map(|entry| serde_json::json!({
                            "id": entry.id,
                            "capability": entry.capability,
                            "chart_families": entry.chart_families,
                            "story_ids": entry.story_ids,
                            "test_contracts": entry.test_contracts,
                            "status": entry.status.as_str(),
                            "evidence": entry.evidence,
                            "release_requirement": entry.release_requirement,
                        })).collect::<Vec<_>>(),
                        "markdown": capability.to_markdown_table(),
                    },
                    "visual": {
                        "schema_version": visual.schema_version,
                        "report_type": visual.report_type,
                        "crate_name": visual.crate_name,
                        "crate_version": visual.crate_version,
                        "capture_count": visual.capture_count(),
                        "expected_capture_count": visual.expected_capture_count(),
                        "unique_capture_ids": visual.validate_unique_capture_ids(),
                        "chart_families": visual.chart_families().into_iter().collect::<Vec<_>>(),
                        "markdown": visual.to_markdown_table(),
                    },
                });
                self.send_command_result(request_id, result);
            }
            "builder.solve_matrix" => {
                let result = (|| -> Result<Value, String> {
                    let root: BuilderLayoutSpec = serde_json::from_value(
                        arguments
                            .get("root")
                            .cloned()
                            .ok_or_else(|| "builder matrix requires root".to_string())?,
                    )
                    .map_err(|error| format!("invalid builder root: {error}"))?;
                    let viewports = serde_json::from_value::<Vec<BuilderViewportSpec>>(
                        arguments
                            .get("viewports")
                            .cloned()
                            .ok_or_else(|| "builder matrix requires viewports".to_string())?,
                    )
                    .map_err(|error| format!("invalid builder viewports: {error}"))?;
                    for viewport in &viewports {
                        if viewport.label.is_empty()
                            || !viewport.width.is_finite()
                            || viewport.width < 0.0
                            || !viewport.height.is_finite()
                            || viewport.height < 0.0
                        {
                            return Err(
                                "builder viewports require labels and finite non-negative sizes"
                                    .into(),
                            );
                        }
                    }
                    let preference_value = arguments.get("preferences");
                    let ratios = preference_value
                        .and_then(|value| value.get("ratios"))
                        .cloned()
                        .map(serde_json::from_value::<Vec<BuilderRatioPreference>>)
                        .transpose()
                        .map_err(|error| format!("invalid builder ratio preferences: {error}"))?
                        .unwrap_or_default();
                    let collapsed = preference_value
                        .and_then(|value| value.get("collapsed"))
                        .cloned()
                        .map(serde_json::from_value::<Vec<BuilderCollapsePreference>>)
                        .transpose()
                        .map_err(|error| {
                            format!("invalid builder collapse preferences: {error}")
                        })?
                        .unwrap_or_default();
                    let ratio_values = ratios
                        .iter()
                        .map(|value| {
                            if !value.ratio.is_finite() {
                                return Err(format!(
                                    "builder ratio for {} must be finite",
                                    value.id
                                ));
                            }
                            let axis = match value.axis.as_str() {
                                "horizontal" => gpui_builder::Axis::Horizontal,
                                "vertical" => gpui_builder::Axis::Vertical,
                                other => {
                                    return Err(format!(
                                        "unsupported builder preference axis: {other}"
                                    ));
                                }
                            };
                            Ok((value.id.as_str(), axis, value.ratio))
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    let collapsed_values = collapsed
                        .iter()
                        .map(|value| (value.id.as_str(), value.collapsed))
                        .collect::<Vec<_>>();
                    let preferences =
                        gpui_builder::LayoutPreferences::new(&ratio_values, &collapsed_values);
                    let char_width = arguments
                        .get("char_width")
                        .and_then(Value::as_f64)
                        .unwrap_or(8.0);
                    if !char_width.is_finite() || char_width <= 0.0 {
                        return Err(
                            "builder matrix char_width must be positive and finite".into(),
                        );
                    }
                    let include_retained = arguments
                        .get("include_retained")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    let measure = FixedTextMeasure(char_width);
                    with_builder_node(
                        &root,
                        &measure,
                        Box::new(|root| {
                            let native_viewports = viewports
                                .iter()
                                .map(|viewport| gpui_builder::LayoutViewport::new(
                                    &viewport.label,
                                    viewport.width,
                                    viewport.height,
                                ))
                                .collect::<Vec<_>>();
                            let matrix = gpui_builder::solve_snapshot_matrix(
                                &root,
                                &native_viewports,
                                &preferences,
                            );
                            let snapshots = matrix
                                .snapshots
                                .iter()
                                .map(|snapshot| {
                                    serde_json::json!({
                                        "label": snapshot.label,
                                        "width": snapshot.width,
                                        "height": snapshot.height,
                                        "root": builder_solved_node(&snapshot.root),
                                        "visible_ids": snapshot.visible_ids(),
                                        "collapsed_labels": snapshot.collapsed_labels(),
                                        "active_tiers": snapshot.active_tiers(),
                                        "resolved_axes": snapshot.resolved_axes(),
                                    })
                                })
                                .collect::<Vec<_>>();
                            let retained_snapshots = if include_retained {
                                let mut solver = gpui_builder::RetainedLayoutSolver::with_capacity(
                                    gpui_builder::inspect_layout(&root).nodes().len(),
                                );
                                native_viewports
                                    .iter()
                                    .map(|viewport| {
                                        let tree = solver.solve(
                                            &root,
                                            viewport.width,
                                            viewport.height,
                                            &preferences,
                                        );
                                        serde_json::json!({
                                            "label": viewport.label,
                                            "width": viewport.width,
                                            "height": viewport.height,
                                            "root": builder_solved_ref(tree.root()),
                                        })
                                    })
                                    .collect::<Vec<_>>()
                            } else {
                                Vec::new()
                            };
                            Ok(serde_json::json!({
                                "ok": true,
                                "snapshots": snapshots,
                                "retained_snapshots": retained_snapshots,
                                "report": matrix.to_text(),
                                "markdown": matrix.to_markdown_table(),
                            }))
                        }),
                    )
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            "builder.solve" => {
                let result = (|| -> Result<Value, String> {
                    let width = arguments
                        .get("width")
                        .and_then(Value::as_f64)
                        .filter(|value| value.is_finite() && *value >= 0.0)
                        .ok_or_else(|| {
                            "builder solve requires finite non-negative width".to_string()
                        })? as f32;
                    let height = arguments
                        .get("height")
                        .and_then(Value::as_f64)
                        .filter(|value| value.is_finite() && *value >= 0.0)
                        .ok_or_else(|| {
                            "builder solve requires finite non-negative height".to_string()
                        })? as f32;
                    let char_width = arguments
                        .get("char_width")
                        .and_then(Value::as_f64)
                        .unwrap_or(8.0);
                    if !char_width.is_finite() || char_width <= 0.0 {
                        return Err("builder solve char_width must be positive and finite".into());
                    }
                    let root: BuilderLayoutSpec = serde_json::from_value(
                        arguments
                            .get("root")
                            .cloned()
                            .ok_or_else(|| "builder solve requires root".to_string())?,
                    )
                    .map_err(|error| format!("invalid builder root: {error}"))?;
                    let preferences = arguments.get("preferences");
                    let ratios = preferences
                        .and_then(|value| value.get("ratios"))
                        .cloned()
                        .map(serde_json::from_value::<Vec<BuilderRatioPreference>>)
                        .transpose()
                        .map_err(|error| format!("invalid builder ratio preferences: {error}"))?
                        .unwrap_or_default();
                    let collapsed = preferences
                        .and_then(|value| value.get("collapsed"))
                        .cloned()
                        .map(serde_json::from_value::<Vec<BuilderCollapsePreference>>)
                        .transpose()
                        .map_err(|error| {
                            format!("invalid builder collapse preferences: {error}")
                        })?
                        .unwrap_or_default();
                    let accessibility = arguments
                        .get("accessibility")
                        .cloned()
                        .map(serde_json::from_value::<Vec<BuilderAccessibilitySpec>>)
                        .transpose()
                        .map_err(|error| format!("invalid builder accessibility metadata: {error}"))?
                        .unwrap_or_default();
                    let ratio_values = ratios
                        .iter()
                        .map(|value| {
                            if !value.ratio.is_finite() {
                                return Err(format!(
                                    "builder ratio for {} must be finite",
                                    value.id
                                ));
                            }
                            Ok((value.id.as_str(), builder_axis(match value.axis.as_str() {
                                "horizontal" => BuilderAxis::Horizontal,
                                "vertical" => BuilderAxis::Vertical,
                                other => {
                                    return Err(format!(
                                        "unsupported builder preference axis: {other}"
                                    ));
                                }
                            }), value.ratio))
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    let collapsed_values = collapsed
                        .iter()
                        .map(|value| (value.id.as_str(), value.collapsed))
                        .collect::<Vec<_>>();
                    let preferences =
                        gpui_builder::LayoutPreferences::new(&ratio_values, &collapsed_values);
                    let measure = FixedTextMeasure(char_width);
                    with_builder_node(
                        &root,
                        &measure,
                        Box::new(|root| {
                            let validation = gpui_builder::validate_layout(&root);
                            let declaration_inspection = gpui_builder::inspect_layout(&root);
                            let solved =
                                gpui_builder::solve(&root, width, height, &preferences);
                            let solved_inspection = gpui_builder::inspect_solved(&solved);
                            let debug = solved.debug_report_with_source(&root);
                            let accessibility_metadata = accessibility
                                .iter()
                                .map(|value| {
                                    Ok((
                                        value.id.as_str(),
                                        gpui_builder::AccessibilityMetadata {
                                            role: builder_accessibility_role(value.role.as_deref())?,
                                            label: value.label.as_deref(),
                                            description: value.description.as_deref(),
                                        },
                                    ))
                                })
                                .collect::<Result<Vec<_>, String>>()?;
                            let accessibility = gpui_builder::accessibility_tree_from_solved(
                                &solved,
                                &accessibility_metadata,
                            );
                            let issues = validation
                                .issues()
                                .iter()
                                .map(|issue| {
                                    serde_json::json!({
                                        "severity": match issue.severity {
                                            gpui_builder::LayoutIssueSeverity::Error => "error",
                                            gpui_builder::LayoutIssueSeverity::Warning => "warning",
                                        },
                                        "kind": builder_issue_kind(&issue.kind),
                                        "node_id": issue.node_id,
                                        "path": issue.path,
                                        "message": issue.message,
                                    })
                                })
                                .collect::<Vec<_>>();
                            let warnings = debug
                                .warnings()
                                .iter()
                                .map(|warning| {
                                    serde_json::json!({
                                        "code": warning.code(),
                                        "node_id": warning.node_id,
                                        "message": warning.to_string(),
                                        "remediation": warning.remediation(),
                                    })
                                })
                                .collect::<Vec<_>>();
                            Ok(serde_json::json!({
                                "ok": true,
                                "solved": builder_solved_node(&solved),
                                "collapsed_tabs": solved.collapsed_tabs().into_iter().map(|(id, label)| serde_json::json!({"id": id, "label": label})).collect::<Vec<_>>(),
                                "accessibility": builder_accessibility_node(&accessibility.root),
                                "validation": {
                                    "clean": validation.is_clean(),
                                    "error_count": validation.error_count(),
                                    "warning_count": validation.warning_count(),
                                    "issues": issues,
                                    "report": validation.to_text(),
                                },
                                "inspection": {
                                    "declaration_report": declaration_inspection.to_text(),
                                    "solved_report": solved_inspection.to_text(),
                                },
                                "debug": {
                                    "report": debug.to_string(),
                                    "warnings": warnings,
                                },
                            }))
                        }),
                    )
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            "builder.solve_chassis" => {
                let result = (|| -> Result<Value, String> {
                    let width = arguments.get("width").and_then(Value::as_f64)
                        .filter(|value| value.is_finite() && *value >= 0.0)
                        .ok_or_else(|| "builder chassis requires finite non-negative width".to_string())? as f32;
                    let sections = arguments.get("sections").and_then(Value::as_array)
                        .ok_or_else(|| "builder chassis requires sections".to_string())?
                        .iter().map(|section| {
                            let id = section.get("id").and_then(Value::as_str).filter(|value| !value.is_empty())
                                .ok_or_else(|| "builder section requires id".to_string())?.to_string();
                            let min_width = section.get("min_width").and_then(Value::as_f64)
                                .filter(|value| value.is_finite() && *value >= 0.0)
                                .ok_or_else(|| format!("builder section {id} requires min_width"))? as f32;
                            let preferred_width = section.get("preferred_width").and_then(Value::as_f64)
                                .filter(|value| value.is_finite() && *value >= f64::from(min_width))
                                .ok_or_else(|| format!("builder section {id} requires preferred_width >= min_width"))? as f32;
                            let priority = section.get("priority").and_then(Value::as_f64).unwrap_or(1.0);
                            if !priority.is_finite() { return Err(format!("builder section {id} priority must be finite")); }
                            Ok(gpui_builder::plugin_chassis::SectionSpec {
                                id,
                                eyebrow: section.get("eyebrow").and_then(Value::as_str).unwrap_or("").to_string(),
                                title: section.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
                                caption: section.get("caption").and_then(Value::as_str).map(str::to_string),
                                rows: section.get("rows").and_then(Value::as_array).map(|rows| rows.iter().map(builder_chassis_row).collect::<Result<Vec<_>, String>>()).transpose()?.unwrap_or_default(),
                                min_width, preferred_width, priority: priority as f32,
                            })
                        }).collect::<Result<Vec<_>, String>>()?;
                    let header = arguments.get("header");
                    let header = gpui_builder::plugin_chassis::HeaderSpec {
                        brand_mark: header.and_then(|value| value.get("brand_mark")).and_then(Value::as_str).unwrap_or("").to_string(),
                        title: header.and_then(|value| value.get("title")).and_then(Value::as_str).unwrap_or("").to_string(),
                        subtitle: header.and_then(|value| value.get("subtitle")).and_then(Value::as_str).unwrap_or("").to_string(),
                    };
                    let mut chassis = gpui_builder::plugin_chassis::ChassisLayout::new(header, sections);
                    if let Some(footer) = arguments.get("footer").filter(|value| !value.is_null()) {
                        let ticks = footer.get("ticks").and_then(Value::as_array).ok_or_else(|| "builder chassis footer requires ticks".to_string())?.iter().map(|tick| tick.as_str().map(str::to_string).ok_or_else(|| "builder chassis footer ticks must be strings".to_string())).collect::<Result<Vec<_>, String>>()?;
                        chassis = chassis.with_footer(gpui_builder::plugin_chassis::FooterSpec {
                            ticks,
                            serial: footer.get("serial").and_then(Value::as_str).unwrap_or("").to_string(),
                        });
                    }
                    let solved = chassis.solve(width);
                    Ok(serde_json::json!({"ok": true, "total_width": solved.total_width, "sections": solved.sections.into_iter().map(|section| serde_json::json!({"id": section.id, "width": section.width, "visible": section.visible})).collect::<Vec<_>>() }))
                })();
                match result { Ok(result) => self.send_command_result(request_id, result), Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})) }
            }
            "design.tokens" => {
                let result = (|| -> Result<Value, String> {
                    let format = arguments.get("format").and_then(Value::as_str)
                        .ok_or_else(|| "design-token command requires format".to_string())?;
                    let format = gpui_design_tools::DesignTokenFormat::parse(format)
                        .map_err(|error| error.to_string())?;
                    let operation = arguments.get("operation").and_then(Value::as_str)
                        .ok_or_else(|| "design-token command requires operation".to_string())?;
                    match operation {
                        "export" => Ok(serde_json::json!({
                            "ok": true,
                            "output": gpui_design_tools::export_design_tokens(format)
                                .map_err(|error| error.to_string())?,
                        })),
                        "import" => {
                            let input = arguments.get("input").and_then(Value::as_str)
                                .ok_or_else(|| "design-token import requires input".to_string())?;
                            let imported = gpui_design_tools::import_design_tokens(input, format)
                                .map_err(|error| error.to_string())?;
                            Ok(serde_json::json!({
                                "ok": true, "preset_count": imported.preset_count,
                                "token_count": imported.token_count, "raw": imported.raw,
                            }))
                        }
                        "validate" => {
                            let input = arguments.get("input").and_then(Value::as_str)
                                .ok_or_else(|| "design-token validation requires input".to_string())?;
                            let report = gpui_design_tools::validate_design_tokens(
                                input, format,
                                arguments.get("render_markdown").and_then(Value::as_bool).unwrap_or(false),
                            ).map_err(|error| error.to_string())?;
                            let report = serde_json::to_value(report).map_err(|error| error.to_string())?;
                            Ok(serde_json::json!({"ok": true, "report": report}))
                        }
                        "handoff" => {
                            let report = gpui_design_tools::design_tooling_handoff_report();
                            let report = serde_json::to_value(report).map_err(|error| error.to_string())?;
                            Ok(serde_json::json!({"ok": true, "report": report}))
                        }
                        _ => Err(format!("unsupported design-token operation: {operation}")),
                    }
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "design.reports" => {
                let result = (|| -> Result<Value, String> {
                    let tokens = serde_json::to_value(gpui_design::DesignTokenExport::for_all_presets()).map_err(|error| error.to_string())?;
                    let documentation = serde_json::to_value(gpui_design::DesignDocumentationReport::for_all_presets()).map_err(|error| error.to_string())?;
                    let release = serde_json::to_value(gpui_design::DesignReleasePresentation::for_all_presets()).map_err(|error| error.to_string())?;
                    Ok(serde_json::json!({"ok": true, "tokens": tokens, "documentation": documentation, "release": release}))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "scaffolder.preview" | "scaffolder.write" => {
                let result = (|| -> Result<Value, String> {
                    let name = arguments.get("name").and_then(Value::as_str)
                        .ok_or_else(|| "scaffolder command requires name".to_string())?;
                    let output_dir = arguments.get("output_dir").and_then(Value::as_str)
                        .ok_or_else(|| "scaffolder command requires output_dir".to_string())?;
                    let options = gpui_scaffolder::ScaffoldOptions {
                        name: name.into(), output_dir: PathBuf::from(output_dir),
                        force: arguments.get("force").and_then(Value::as_bool).unwrap_or(false),
                        dry_run: arguments.get("dry_run").and_then(Value::as_bool).unwrap_or(false),
                    };
                    let flags = gpui_scaffolder::ScaffoldFlags {
                        template: arguments.get("template").and_then(Value::as_str).unwrap_or(gpui_scaffolder::DEFAULT_TEMPLATE).into(),
                        no_ios: arguments.get("no_ios").and_then(Value::as_bool).unwrap_or(false),
                        no_android: arguments.get("no_android").and_then(Value::as_bool).unwrap_or(false),
                    };
                    if command == "scaffolder.preview" {
                        let preview = gpui_scaffolder::preview_scaffold_with_flags(&options, &flags).map_err(|error| error.to_string())?;
                        Ok(serde_json::json!({
                            "ok": true, "app_dir": preview.app.app_dir, "package_name": preview.app.package_name,
                            "title": preview.app.title, "files": preview.files,
                        }))
                    } else {
                        let app = gpui_scaffolder::scaffold_app_with_flags(&options, &flags).map_err(|error| error.to_string())?;
                        Ok(serde_json::json!({"ok": true, "app_dir": app.app_dir, "package_name": app.package_name, "title": app.title}))
                    }
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "ui.reports" => {
                let accessibility = gpui_ui_kit::accessibility_readiness_report();
                let focus = gpui_ui_kit::focus_integration_report();
                let behavior = gpui_ui_kit::component_behavior_report();
                self.send_command_result(
                    request_id,
                    serde_json::json!({
                        "ok": true,
                        "accessibility": {
                            "schema_version": accessibility.schema_version,
                            "report_type": accessibility.report_type,
                            "reviewed_on": accessibility.reviewed_on,
                            "entry_count": accessibility.entries.len(),
                            "all_release_ready": accessibility.all_release_ready(),
                            "markdown": accessibility.to_markdown_table(),
                        },
                        "focus": {
                            "schema_version": focus.schema_version,
                            "report_type": focus.report_type,
                            "reviewed_on": focus.reviewed_on,
                            "entry_count": focus.entries.len(),
                            "all_release_ready": focus.all_release_ready(),
                            "markdown": focus.to_markdown_table(),
                        },
                        "behavior": {
                            "schema_version": behavior.schema_version,
                            "report_type": behavior.report_type,
                            "reviewed_on": behavior.reviewed_on,
                            "entry_count": behavior.entries.len(),
                            "all_release_ready": behavior.all_release_ready(),
                            "markdown": behavior.to_markdown_table(),
                        },
                    }),
                );
            }
            "themes.gallery" => {
                let gallery = gpui_themes::ThemeGallery::from_built_ins();
                let entries = gallery
                    .entries
                    .into_iter()
                    .map(|entry| {
                        serde_json::json!({
                            "id": entry.id,
                            "display_name": entry.display_name,
                            "tags": entry.tags,
                            "accessibility": entry.accessibility,
                            "appearance": entry.appearance,
                        })
                    })
                    .collect::<Vec<_>>();
                self.send_command_result(
                    request_id,
                    serde_json::json!({"ok": true, "entries": entries}),
                );
            }
            "themes.community_validate" => {
                let result = (|| -> Result<Value, String> {
                    let input = arguments.get("input").and_then(Value::as_str)
                        .ok_or_else(|| "community-theme validation requires input".to_string())?;
                    let bundle = gpui_themes::CommunityThemeBundle::from_json(input)
                        .map_err(|error| error.to_string())?;
                    bundle.validate()?;
                    let gallery = gpui_themes::ThemeGallery::from_built_ins().with_community_bundle(&bundle);
                    let entry = gallery.entries.into_iter().find(|entry| entry.id == bundle.manifest.id)
                        .ok_or_else(|| "validated community theme was not added to gallery".to_string())?;
                    Ok(serde_json::json!({
                        "ok": true, "id": entry.id, "display_name": entry.display_name,
                        "tags": entry.tags, "accessibility": entry.accessibility,
                        "appearance": entry.appearance,
                    }))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "themes.community_activate" => {
                let result = (|| -> Result<Value, String> {
                    let input = arguments.get("input").and_then(Value::as_str)
                        .ok_or_else(|| "community-theme activation requires input".to_string())?;
                    let bundle = gpui_themes::CommunityThemeBundle::from_json(input)
                        .map_err(|error| error.to_string())?;
                    bundle.validate()?;
                    let gallery = gpui_themes::ThemeGallery::from_built_ins().with_community_bundle(&bundle);
                    let entry = gallery.entries.into_iter().find(|entry| entry.id == bundle.manifest.id)
                        .ok_or_else(|| "validated community theme was not added to gallery".to_string())?;
                    self.apply_editor_theme(&bundle.theme, cx);
                    Ok(serde_json::json!({
                        "ok": true, "id": entry.id, "display_name": entry.display_name,
                        "tags": entry.tags, "accessibility": entry.accessibility,
                        "appearance": entry.appearance, "active": true,
                    }))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "profiler.snapshot" => {
                let sample = gpui_profiler::AllocSnapshot::now();
                self.send_command_result(request_id, serde_json::json!({
                    "ok": true, "mode": PROFILER_TELEMETRY_MODE, "bytes": sample.bytes, "count": sample.count,
                }));
            }
            "profiler.subscribe" => {
                let result = (|| -> Result<Value, String> {
                    let subscription_id = arguments.get("subscription_id").and_then(Value::as_str)
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| "profiler subscription requires subscription_id".to_string())?
                        .to_string();
                    let interval_ms = arguments.get("interval_ms").and_then(Value::as_u64).unwrap_or(1_000);
                    if !(50..=60_000).contains(&interval_ms) {
                        return Err("profiler interval_ms must be between 50 and 60000".into());
                    }
                    let sink = self.session.as_ref()
                        .ok_or_else(|| "profiler subscription requires an active Python session".to_string())?
                        .event_sink();
                    if let Some(previous) = self.profiler_subscriptions.remove(&subscription_id) {
                        previous.store(true, Ordering::Release);
                    }
                    let cancelled = Arc::new(AtomicBool::new(false));
                    self.profiler_subscriptions.insert(subscription_id.clone(), cancelled.clone());
                    let stream_id = subscription_id.clone();
                    std::thread::spawn(move || {
                        let mut sequence = 0_u64;
                        while !cancelled.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(interval_ms));
                            if cancelled.load(Ordering::Acquire) { break; }
                            sequence = sequence.saturating_add(1);
                            let snapshot = gpui_profiler::AllocSnapshot::now();
                            let message = HostMessage::ProfilerSample {
                                subscription_id: stream_id.clone(), sequence,
                                sample: serde_json::json!({
                                    "mode": PROFILER_TELEMETRY_MODE, "bytes": snapshot.bytes, "count": snapshot.count,
                                }),
                            };
                            if sink.send(&message).is_err() { break; }
                        }
                    });
                    Ok(serde_json::json!({
                        "ok": true, "subscription_id": subscription_id,
                        "interval_ms": interval_ms, "mode": PROFILER_TELEMETRY_MODE,
                    }))
                })();
                match result {
                    Ok(result) => self.send_command_result(request_id, result),
                    Err(error) => self.send_command_result(request_id, serde_json::json!({"ok": false, "error": error})),
                }
            }
            "profiler.unsubscribe" => {
                let subscription_id = arguments.get("subscription_id").and_then(Value::as_str).unwrap_or("");
                let cancelled = self.profiler_subscriptions.remove(subscription_id).is_some_and(|flag| {
                    flag.store(true, Ordering::Release);
                    true
                });
                self.send_command_result(request_id, serde_json::json!({
                    "ok": true, "subscription_id": subscription_id, "cancelled": cancelled,
                }));
            }
            "window.set_close_guard"
            | "set_close_guard"
            | "window.confirm_close"
            | "confirm_close"
            | "window.cancel_close"
            | "cancel_close" => {
                match self.apply_close_guard_action(command.as_str(), &arguments) {
                    Ok((result, should_quit)) => {
                        self.send_command_result(request_id, result);
                        if should_quit {
                            cx.quit();
                        } else {
                            cx.notify();
                        }
                    }
                    Err(error) => self.send_command_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            _ => self.send_command_result(
                request_id,
                serde_json::json!({"ok": false, "unsupported": true, "error": format!("unsupported command: {command}")}),
            ),
        }
    }

    fn handle_effect(
        &mut self,
        request_id: String,
        effect: String,
        arguments: Value,
        cx: &mut Context<Self>,
    ) {
        match effect.as_str() {
            "notification" => {
                let message = arguments
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Notification")
                    .to_string();
                self.notification = Some(message);
                self.send_effect_result(request_id, serde_json::json!({"ok": true}));
            }
            "confirm" => {
                self.pending_confirmation = Some(PendingConfirmation {
                    request_id,
                    title: arguments
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("Confirm")
                        .to_string(),
                    message: arguments
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    confirm_label: arguments
                        .get("confirm_label")
                        .and_then(Value::as_str)
                        .unwrap_or("Confirm")
                        .to_string(),
                    cancel_label: arguments
                        .get("cancel_label")
                        .and_then(Value::as_str)
                        .unwrap_or("Cancel")
                        .to_string(),
                });
            }
            "clipboard_write" => match arguments.get("text").and_then(Value::as_str) {
                Some(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
                    self.send_effect_result(request_id, serde_json::json!({"ok": true}));
                }
                None => self.send_effect_result(
                    request_id,
                    serde_json::json!({"ok": false, "error": "clipboard_write requires text"}),
                ),
            },
            "clipboard_read" => {
                let result = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .map_or_else(
                        || serde_json::json!({"ok": true, "empty": true}),
                        |text| serde_json::json!({"ok": true, "text": text}),
                    );
                self.send_effect_result(request_id, result);
            }
            "open_with_system" | "reveal_path" => {
                let Some(raw_path) = arguments.get("path").and_then(Value::as_str) else {
                    self.send_effect_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": "path effect requires path"}),
                    );
                    return;
                };
                let path = PathBuf::from(raw_path);
                if raw_path.trim().is_empty() || raw_path.contains('\0') {
                    self.send_effect_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": "path effect path is invalid"}),
                    );
                    return;
                }
                if effect == "open_with_system" {
                    cx.open_with_system(&path);
                } else {
                    cx.reveal_path(&path);
                }
                self.send_effect_result(request_id, serde_json::json!({"ok": true}));
            }
            "credential_store" => match super::credentials::handle(&arguments) {
                Ok(result) => self.send_effect_result(request_id, result),
                Err(error) => self.send_effect_result(
                    request_id,
                    serde_json::json!({"ok": false, "error": error}),
                ),
            },
            "open_url" => match arguments.get("url").and_then(Value::as_str) {
                Some(url) if is_allowed_external_url(url) => {
                    cx.open_url(url);
                    self.send_effect_result(request_id, serde_json::json!({"ok": true}));
                }
                Some(_) => self.send_effect_result(
                    request_id,
                    serde_json::json!({
                        "ok": false,
                        "error": "open_url only allows http://, https://, and mailto: URLs without control characters",
                    }),
                ),
                None => self.send_effect_result(
                    request_id,
                    serde_json::json!({"ok": false, "error": "open_url requires url"}),
                ),
            },
            "open_file" | "open_directory" => {
                let prompt = arguments
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(SharedString::from);
                let receiver = cx.prompt_for_paths(PathPromptOptions {
                    files: effect == "open_file",
                    directories: effect == "open_directory",
                    multiple: arguments
                        .get("multiple")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    prompt,
                    initial_directory: arguments
                        .get("initial_directory")
                        .and_then(Value::as_str)
                        .map(PathBuf::from),
                    extensions: arguments
                        .get("filters")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(|extension| SharedString::from(extension.trim_start_matches('.')))
                        .collect(),
                });
                let Some(sink) = self
                    .session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink)
                else {
                    return;
                };
                cx.spawn(async move |_, _| {
                    let result = match receiver.await {
                        Ok(Ok(Some(paths))) => serde_json::json!({
                            "ok": true,
                            "paths": paths.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
                        }),
                        Ok(Ok(None)) => serde_json::json!({"ok": true, "cancelled": true}),
                        Ok(Err(error)) => serde_json::json!({"ok": false, "error": error.to_string()}),
                        Err(error) => serde_json::json!({"ok": false, "error": error.to_string()}),
                    };
                    let _ = sink.send(&HostMessage::EffectResult { request_id, result });
                })
                .detach();
            }
            "save_file" => {
                let directory = arguments
                    .get("initial_directory")
                    .and_then(Value::as_str)
                    .map_or_else(|| PathBuf::from("."), PathBuf::from);
                let suggested_name = arguments.get("suggested_name").and_then(Value::as_str);
                let receiver = cx.prompt_for_new_path(Path::new(&directory), suggested_name);
                let Some(sink) = self
                    .session
                    .as_ref()
                    .map(super::python::PythonSession::event_sink)
                else {
                    return;
                };
                cx.spawn(async move |_, _| {
                    let result = match receiver.await {
                        Ok(Ok(Some(path))) => {
                            serde_json::json!({"ok": true, "path": path.to_string_lossy()})
                        }
                        Ok(Ok(None)) => serde_json::json!({"ok": true, "cancelled": true}),
                        Ok(Err(error)) => {
                            serde_json::json!({"ok": false, "error": error.to_string()})
                        }
                        Err(error) => serde_json::json!({"ok": false, "error": error.to_string()}),
                    };
                    let _ = sink.send(&HostMessage::EffectResult { request_id, result });
                })
                .detach();
            }
            "close_window" => {
                self.send_effect_result(request_id, serde_json::json!({"ok": true}));
                self.close_approved = true;
                self.close_guard_pending = false;
                cx.quit();
            }
            "set_close_guard"
            | "window.set_close_guard"
            | "confirm_close"
            | "window.confirm_close"
            | "cancel_close"
            | "window.cancel_close" => {
                match self.apply_close_guard_action(effect.as_str(), &arguments) {
                    Ok((result, should_quit)) => {
                        self.send_effect_result(request_id, result);
                        if should_quit {
                            cx.quit();
                        } else {
                            cx.notify();
                        }
                    }
                    Err(error) => self.send_effect_result(
                        request_id,
                        serde_json::json!({"ok": false, "error": error}),
                    ),
                }
            }
            _ => self.send_effect_result(
                request_id,
                serde_json::json!({"ok": false, "error": format!("unsupported effect: {effect}")}),
            ),
        }
    }

    fn render_effect_ui(
        &mut self,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut elements = Vec::new();
        if let Some(notification) = &self.notification {
            elements.push(
                div()
                    .m(px(ds.spacing.control_gap))
                    .p(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .bg(theme.surface_hover)
                    .text_color(theme.text_primary)
                    .child(notification.clone())
                    .into_any_element(),
            );
        }
        if let Some(confirmation) = self.pending_confirmation.clone() {
            let request_id = confirmation.request_id.clone();
            let confirm_id = request_id.clone();
            let cancel_id = request_id.clone();
            let confirm_button = div()
                .id(stable_element_id(format_args!(
                    "python-confirm-{confirm_id}"
                )))
                .px(px(ds.spacing.control_padding_x))
                .py(px(ds.spacing.control_padding_y))
                .rounded(px(ds.corners.md))
                .bg(theme.accent)
                .text_color(theme.text_on_accent)
                .cursor_pointer()
                .child(confirmation.confirm_label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(pending) = this.pending_confirmation.take() {
                        if pending.request_id == "__host_close_while_jobs_running__" {
                            this.close_approved = true;
                            cx.quit();
                        } else {
                            this.send_effect_result(
                                pending.request_id,
                                serde_json::json!({"ok": true, "confirmed": true}),
                            );
                        }
                    }
                    cx.notify();
                }));
            let cancel_button = div()
                .id(stable_element_id(format_args!(
                    "python-cancel-confirm-{cancel_id}"
                )))
                .px(px(ds.spacing.control_padding_x))
                .py(px(ds.spacing.control_padding_y))
                .rounded(px(ds.corners.md))
                .bg(theme.surface_hover)
                .text_color(theme.text_primary)
                .cursor_pointer()
                .child(confirmation.cancel_label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(pending) = this.pending_confirmation.take() {
                        if pending.request_id == "__host_close_while_jobs_running__" {
                            this.close_guard_pending = false;
                        } else {
                            this.send_effect_result(
                                pending.request_id,
                                serde_json::json!({"ok": true, "confirmed": false, "cancelled": true}),
                            );
                        }
                    }
                    cx.notify();
                }));
            elements.push(
                div()
                    .id(stable_element_id(format_args!(
                        "python-confirm-overlay-{request_id}"
                    )))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000099))
                    .on_mouse_down(MouseButton::Left, |_event, _window, _cx| {})
                    .child(
                        div()
                            .w(px(420.0))
                            .p(px(ds.spacing.card_padding))
                            .flex()
                            .flex_col()
                            .gap(px(ds.spacing.control_gap))
                            .bg(theme.surface)
                            .rounded(px(ds.corners.md))
                            .border_1()
                            .border_color(theme.border)
                            .on_mouse_down(MouseButton::Left, |_event, _window, _cx| {})
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(confirmation.title),
                            )
                            .child(
                                div()
                                    .text_color(theme.text_secondary)
                                    .child(confirmation.message),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(ds.spacing.control_gap))
                                    .child(confirm_button)
                                    .child(cancel_button),
                            ),
                    )
                    .into_any_element(),
            );
        }
        elements
    }

    /// Apply a revisioned UI patch incrementally in place after validating both
    /// generic session ordering and all touched `MeshPlot` resource references.
    /// Keeping this transaction separate from the GPUI message-drain loop makes
    /// ownership and reverse-order rollback testable without a native window.
    fn apply_patch_message(&mut self, patch: Patch) {
        let mut next_state = self.session_state.clone();
        if let Err(error) = next_state.apply_patch_revision(&patch) {
            self.record_patch_error(&patch, error.to_string());
            return;
        }
        if patch
            .request_id
            .as_ref()
            .is_some_and(|request_id| self.superseded_requests.remove(request_id))
        {
            // Consume the revision without mutating the UI. The handler
            // completed after a newer event superseded it.
            self.session_state = next_state;
            return;
        }
        let Some(mut app) = self.app.take() else {
            self.load_error = Some("patch before snapshot".into());
            return;
        };
        let (report, undo) = match app.apply_patch_ops_with_undo(&patch.ops) {
            Ok(outcome) => outcome,
            Err(error) => {
                self.app = Some(app);
                self.record_patch_error(&patch, error.to_string());
                return;
            }
        };
        if !report.touched_mesh_plots.is_empty()
            && let Err(error) = validate_touched_mesh_plot_resources_in_ir(
                &app,
                &report.touched_mesh_plots,
                &self.mesh_frames,
                patch.request_id.as_deref(),
            )
        {
            // Resource-backed patches are committed only when every
            // referenced generation is already retained; roll back the IR so the
            // previous valid frame remains visible.
            undo.rollback(&mut app);
            self.app = Some(app);
            self.record_patch_error(&patch, error.to_string());
            return;
        }
        if report.mesh_plots_changed || !report.touched_mesh_plots.is_empty() {
            let mut next_resource_refs = HashMap::new();
            if let Err(error) =
                collect_mesh_plot_resource_refs_in_ir(&app, &mut next_resource_refs)
            {
                undo.rollback(&mut app);
                self.app = Some(app);
                self.record_patch_error(&patch, error);
                return;
            }
            if let Err(error) = self.sync_mesh_plot_resource_refs(next_resource_refs) {
                undo.rollback(&mut app);
                self.app = Some(app);
                self.record_patch_error(&patch, error);
                return;
            }
        }

        self.last_mesh_patch_id.clone_from(&patch.request_id);
        self.session_state = next_state;
        for operation in &patch.ops {
            match operation {
                PatchOp::ClearMeshPlotSelection { plot_id, .. } => {
                    let runtime_id = app
                        .mesh_plot_spec_id_for_node(plot_id)
                        .unwrap_or_else(|| plot_id.clone());
                    if let Some(state) = self.mesh_plot_states.get(&runtime_id) {
                        state.borrow_mut().clear_selection();
                    }
                }
                PatchOp::ResetMeshPlotViewport { plot_id, .. } => {
                    let runtime_id = app
                        .mesh_plot_spec_id_for_node(plot_id)
                        .unwrap_or_else(|| plot_id.clone());
                    if let Some(state) = self.mesh_plot_states.get(&runtime_id) {
                        state.borrow_mut().interaction.reset_zoom();
                    }
                }
                #[cfg(feature = "gpu-3d")]
                PatchOp::ResetMeshPlotCamera { plot_id, .. } => {
                    let runtime_id = app
                        .mesh_plot_spec_id_for_node(plot_id)
                        .unwrap_or_else(|| plot_id.clone());
                    if let Some(state) = self.mesh_plot_states.get(&runtime_id) {
                        state.borrow_mut().orbit_reset();
                    }
                }
                _ => {}
            }
        }
        if report.mesh_plots_changed
            || !report.touched_mesh_plots.is_empty()
            || report.structural_mutation
        {
            let mut live_mesh_ids = HashSet::new();
            app.collect_mesh_plot_ids(&mut live_mesh_ids);
            let mut live_chart_ids = HashSet::new();
            app.collect_px_chart_ids(&mut live_chart_ids);
            self.prune_mesh_plot_runtime_ids(&live_mesh_ids, &live_chart_ids);
        }
        if report.scene2d_ids_changed || report.structural_mutation {
            self.prune_scene2d_runtime_ids(&app);
        }
        if report.structural_mutation {
            self.resizable_sizes
                .borrow_mut()
                .retain(|id, _| app.find_node(id).is_some());
        }
        self.invalidate_table_rows(&report);
        if let Some(mut app_value) = self.app_value.take() {
            if report.has_structural_insert {
                self.app_value = serde_json::to_value(&app).ok();
            } else if PythonAppIr::apply_patch_ops_to_value(&mut app_value, &patch.ops).is_ok() {
                self.app_value = Some(app_value);
            } else {
                self.app_value = serde_json::to_value(&app).ok();
            }
        }
        self.app = Some(app);
        self.clear_patch_errors(&patch);
    }

    fn apply_mesh_frame_message(&mut self, frame: MeshFrame) -> Result<bool, String> {
        let resource_id = frame.resource_id.clone();
        let generation = frame.generation;
        match self.mesh_frames.ingest(frame) {
            Ok(MeshFrameOutcome::Assembled(_)) => {
                self.clear_mesh_resource_error(&resource_id, generation);
                Ok(true)
            }
            Ok(MeshFrameOutcome::Incomplete | MeshFrameOutcome::DroppedStale) => Ok(false),
            Err(error) => {
                let patch_id = self.last_mesh_patch_id.as_deref().unwrap_or("<stream>");
                let error = format!(
                    "mesh resource {resource_id:?} generation {generation} (patch {patch_id}) failed: {error}"
                );
                self.record_mesh_resource_error(&resource_id, generation, error.clone());
                Err(error)
            }
        }
    }

    fn drain_session(&mut self, cx: &mut Context<Self>) {
        const MAX_MESSAGES_PER_FRAME: usize = 64;
        const MAX_APPLY_BUDGET: Duration = Duration::from_millis(4);
        let started = Instant::now();
        let mut processed = 0;
        let mut budget_exhausted = false;
        loop {
            if processed >= MAX_MESSAGES_PER_FRAME || started.elapsed() >= MAX_APPLY_BUDGET {
                budget_exhausted = true;
                break;
            }
            let Some(message) = self
                .session
                .as_ref()
                .and_then(super::python::PythonSession::try_recv)
            else {
                break;
            };
            processed += 1;
            match message {
                Ok(PythonMessage::Patch(patch)) => self.apply_patch_message(patch),
                Ok(PythonMessage::Snapshot { app_ir }) => self.apply_snapshot_message(app_ir),
                Ok(PythonMessage::Job(update)) => {
                    if let Err(error) = self.jobs.update(update) {
                        self.load_error = Some(error.to_string());
                    }
                }
                Ok(PythonMessage::JobLog(log)) => {
                    if let Err(error) = self.jobs.append_log(&log.id, log.line) {
                        self.load_error = Some(error.to_string());
                    }
                }
                Ok(PythonMessage::ResourceFrame(frame)) => {
                    if let Err(error) = self.audio_frames.ingest(frame) {
                        self.load_error = Some(error.to_string());
                    }
                }
                Ok(PythonMessage::DatasetFrame(frame)) => {
                    let resource_id = frame.resource_id.clone();
                    let generation = frame.generation;
                    let sequence = frame.sequence;
                    let byte_length = frame.byte_length;
                    let outcome: Result<bool, String> = match self
                        .session_state
                        .resource_generation(&resource_id)
                    {
                        Some(generation)
                            if generation == frame.generation
                                && self
                                    .session_state
                                    .resource_schema_fingerprint(&resource_id)
                                    .is_some_and(|expected| {
                                        expected == frame.schema_fingerprint
                                    }) =>
                        {
                            self.dataset_frames
                                .ingest(frame)
                                .map_err(|error| error.to_string())
                        }
                        Some(declared_generation) if declared_generation == generation => {
                            Err(format!(
                                "dataset resource {resource_id:?} schema fingerprint does not match its declaration"
                            ))
                        }
                        Some(declared_generation) => Err(format!(
                            "dataset resource {resource_id:?} generation {generation} does not match declared generation {declared_generation}"
                        )),
                        None => Err(format!(
                            "dataset frame references undeclared resource {resource_id:?}"
                        )),
                    };
                    let (accepted, complete, error) = match outcome {
                        Ok(complete) => (true, complete, None),
                        Err(error) => {
                            self.load_error = Some(error.clone());
                            (false, false, Some(error))
                        }
                    };
                    if let Some(session) = &self.session
                        && let Err(send_error) = session.send(&HostMessage::ResourceFrameResult {
                            resource_id,
                            generation,
                            sequence,
                            byte_length,
                            complete,
                            accepted,
                            error,
                        })
                    {
                        self.load_error = Some(send_error.to_string());
                    }
                }
                Ok(PythonMessage::MappedDatasetFrame(frame)) => {
                    let resource_id = frame.resource_id.clone();
                    let generation = frame.generation;
                    let sequence = frame.sequence;
                    let byte_length = frame.byte_length;
                    let outcome: Result<bool, String> = match self
                        .session_state
                        .resource_generation(&resource_id)
                    {
                        Some(declared_generation)
                            if declared_generation == generation
                                && self
                                    .session_state
                                    .resource_schema_fingerprint(&resource_id)
                                    .is_some_and(|expected| {
                                        expected == frame.schema_fingerprint
                                    }) =>
                        {
                            self.dataset_frames
                                .ingest_mapped(frame)
                                .map_err(|error| error.to_string())
                        }
                        Some(declared_generation) if declared_generation == generation => {
                            Err(format!(
                                "mapped dataset resource {resource_id:?} schema fingerprint does not match its declaration"
                            ))
                        }
                        Some(declared_generation) => Err(format!(
                            "mapped dataset resource {resource_id:?} generation {generation} does not match declared generation {declared_generation}"
                        )),
                        None => Err(format!(
                            "mapped dataset frame references undeclared resource {resource_id:?}"
                        )),
                    };
                    let (accepted, complete, error) = match outcome {
                        Ok(complete) => (true, complete, None),
                        Err(error) => {
                            self.load_error = Some(error.clone());
                            (false, false, Some(error))
                        }
                    };
                    if let Some(session) = &self.session
                        && let Err(send_error) = session.send(&HostMessage::ResourceFrameResult {
                            resource_id,
                            generation,
                            sequence,
                            byte_length,
                            complete,
                            accepted,
                            error,
                        })
                    {
                        self.load_error = Some(send_error.to_string());
                    }
                }
                Ok(PythonMessage::MeshFrame(frame)) => {
                    let resource_id = frame.resource_id.clone();
                    let generation = frame.generation;
                    let sequence = frame.sequence;
                    let byte_length = frame.payload.len();
                    let (accepted, complete, error) = match self.apply_mesh_frame_message(frame) {
                        Ok(complete) => (true, complete, None),
                        Err(error) => {
                            self.load_error = Some(error.clone());
                            (false, false, Some(error))
                        }
                    };
                    if let Some(session) = &self.session
                        && let Err(send_error) = session.send(&HostMessage::MeshFrameResult {
                            resource_id,
                            generation,
                            sequence,
                            byte_length,
                            complete,
                            accepted,
                            error,
                        })
                    {
                        self.load_error = Some(send_error.to_string());
                    }
                }
                Ok(PythonMessage::ResourceDescriptor(descriptor)) => {
                    if let Err(error) = self.session_state.apply_resource_descriptor(&descriptor) {
                        self.load_error = Some(error.to_string());
                    }
                }
                Ok(PythonMessage::DropResource {
                    resource_id,
                    generation,
                }) => {
                    if let Err(error) = self.session_state.drop_resource(&resource_id, generation) {
                        self.load_error = Some(error.to_string());
                    } else {
                        self.release_runtime_resource(&resource_id, generation);
                    }
                }
                Ok(PythonMessage::Effect {
                    request_id,
                    effect,
                    arguments,
                }) => self.handle_effect(request_id, effect, arguments, cx),
                Ok(PythonMessage::Command {
                    request_id,
                    command,
                    arguments,
                }) => self.handle_command(request_id, command, arguments, cx),
                Ok(PythonMessage::Acknowledged { request_id }) => {
                    self.clear_tick_request(&request_id);
                }
                Ok(PythonMessage::TickSchedule { interval }) => {
                    self.set_tick_interval(interval);
                }
                Ok(PythonMessage::Rejected(error)) => {
                    if let Some(request_id) = error.request_id.as_deref() {
                        self.clear_tick_request(request_id);
                    }
                    if !error
                        .request_id
                        .as_ref()
                        .is_some_and(|request_id| self.superseded_requests.remove(request_id))
                    {
                        self.load_error = Some(format!("{}: {}", error.code, error.message));
                    }
                }
                Ok(PythonMessage::Superseded(outcome)) => {
                    self.superseded_requests.insert(outcome.request_id);
                }
                Ok(PythonMessage::Error(error)) => {
                    if let Some(request_id) = error.request_id.as_deref() {
                        self.clear_tick_request(request_id);
                    }
                    self.load_error = Some(format!("{}: {}", error.code, error.message));
                }
                Err(error) => {
                    let diagnostics = self
                        .session
                        .as_ref()
                        .map(super::python::PythonSession::stderr_diagnostics)
                        .filter(|diagnostics| !diagnostics.is_empty());
                    if error == "Python process closed its session stream" {
                        self.shutdown_scene2d_runtime(
                            gpui_ui_kit::Scene2DLifecycleReason::Disconnected,
                        );
                        self.session = None;
                        if self.serve_stdio {
                            cx.quit();
                            return;
                        }
                    }
                    self.load_error = Some(match diagnostics {
                        Some(diagnostics) => {
                            format!("{error}\n\nPython diagnostics:\n{diagnostics}")
                        }
                        None => error,
                    });
                }
                _ => {}
            }
        }
        if budget_exhausted && let Some(session) = &self.session {
            session.reschedule_drain();
        }
        self.refresh_tick_task(cx);
    }

    fn apply_miniapp_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(app) = self.app.as_ref() else {
            return;
        };
        let Some(config) = app.miniapp.clone() else {
            return;
        };
        if self.applied_miniapp_shell.as_ref() == Some(&config) {
            return;
        }
        window.set_window_title(&config.title);
        window.resize(size(px(config.width), px(config.height)));
        self.presentation
            .set_window_size(config.width, config.height);
        if config.with_theme {
            let variant = python_theme_variant(&config.initial_theme).unwrap_or(ThemeVariant::Dark);
            cx.set_global(ThemeState::with_variant(variant));
            self.observed_miniapp_theme = Some(variant);
        }
        if config.with_i18n {
            let language = match config.initial_language.to_ascii_lowercase().as_str() {
                "french" => Language::French,
                "german" => Language::German,
                "spanish" => Language::Spanish,
                "japanese" => Language::Japanese,
                _ => Language::English,
            };
            let mut i18n = I18nState::new();
            i18n.set_language(language);
            cx.set_global(i18n);
            self.observed_miniapp_language = Some(language);
        }
        self.applied_miniapp_shell = Some(config);
    }

    fn observe_miniapp_shell_state(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.app.as_ref().and_then(|app| app.miniapp.as_ref()) else {
            return;
        };
        let sink = self
            .session
            .as_ref()
            .map(super::python::PythonSession::event_sink);
        if config.with_theme
            && let Some(theme) = cx
                .try_global::<ThemeState>()
                .map(|state| state.theme.variant)
            && self
                .observed_miniapp_theme
                .replace(theme)
                .is_some_and(|previous| previous != theme)
            && let Some(sink) = &sink
        {
            let _ = sink.dispatch(
                "miniapp",
                "theme_changed",
                Some("miniapp_theme_changed".into()),
                serde_json::json!({"theme": theme.name()}),
            );
        }
        if config.with_i18n
            && let Some(language) = cx.try_global::<I18nState>().map(|state| state.language)
            && self
                .observed_miniapp_language
                .replace(language)
                .is_some_and(|previous| previous != language)
            && let Some(sink) = &sink
        {
            let _ = sink.dispatch(
                "miniapp",
                "language_changed",
                Some("miniapp_language_changed".into()),
                serde_json::json!({"language": language.code()}),
            );
        }
    }
}

impl Drop for PythonIrShowcase {
    fn drop(&mut self) {
        self.shutdown_runtime_state();
        // Android activity recreation rebuilds the GPUI host in the
        // same process: park the embedded Python session so the next
        // host generation reattaches to it with app state intact
        // instead of shutting the interpreter session down.
        #[cfg(all(feature = "embedded", target_os = "android"))]
        if let Some(session) = self.session.take() {
            super::python::park_embedded_session(session);
        }
    }
}

impl PythonIrShowcase {
    fn shutdown_runtime_state(&mut self) {
        self.shutdown_scene2d_runtime(gpui_ui_kit::Scene2DLifecycleReason::Disconnected);
        for cancellation in self.profiler_subscriptions.values() {
            cancellation.store(true, Ordering::Release);
        }
        self.profiler_subscriptions.clear();
        self.audio_frames.clear();
        self.dataset_frames.clear();
        // Shutdown must release both decoded resources and the retained
        // MeshPlot cache/state that can otherwise keep GPU-facing owners
        // alive until the entity is finally dropped. Reuse the session-reset
        // path so explicit cleanup and Drop remain idempotent and consistent.
        self.reset_mesh_plot_runtime_state();
    }

    fn shutdown_scene2d_runtime(&mut self, reason: gpui_ui_kit::Scene2DLifecycleReason) {
        self.tick_task.take();
        self.tick_interval = None;
        self.tick_in_flight = None;
        self.tick_last_sent = None;
        if let Some(sink) = self.scene2d_sink() {
            for (id, state) in &self.scene2d_states {
                dispatch_scene2d_inputs(&sink, id, state.cancel_inputs(reason));
            }
        }
        self.scene2d_states.clear();
        self.scene2d_errors.clear();
        self.scene2d_event_sink = None;
    }
}

fn mesh_plot_operation_id(operation: &PatchOp) -> Option<&str> {
    match operation {
        PatchOp::ReplaceMeshGeometry { plot_id, .. }
        | PatchOp::ReplaceMeshField { plot_id, .. }
        | PatchOp::SetMeshPlotProp { plot_id, .. }
        | PatchOp::SetMeshPlotSelection { plot_id, .. }
        | PatchOp::ClearMeshPlotSelection { plot_id, .. }
        | PatchOp::SetMeshPlotCamera { plot_id, .. }
        | PatchOp::ResetMeshPlotCamera { plot_id, .. }
        | PatchOp::SetMeshPlotViewport { plot_id, .. }
        | PatchOp::ResetMeshPlotViewport { plot_id, .. } => Some(plot_id),
        _ => None,
    }
}

fn scene2d_native_scene(
    scene: &gpui_python_runtime::scene2d::Scene2DScene,
) -> Result<gpui_ui_kit::Scene2DScene, String> {
    gpui_python_runtime::scene2d::scene2d_to_ui_kit(scene)
}

fn clear_matching_tick_request(tick_in_flight: &mut Option<String>, request_id: &str) -> bool {
    if tick_in_flight.as_deref() == Some(request_id) {
        *tick_in_flight = None;
        true
    } else {
        false
    }
}

fn dispatch_scene2d_inputs(
    sink: &super::python::PythonEventSink,
    surface_id: &str,
    events: Vec<gpui_ui_kit::Scene2DInput>,
) {
    for event in events {
        if let Ok(event) = serde_json::to_value(event) {
            let _ = sink.dispatch(
                surface_id,
                "scene2d.event",
                Some("scene2d_event".into()),
                serde_json::json!({"type": "scene2d.event", "event": event}),
            );
        }
    }
}

impl Render for PythonIrShowcase {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.chrome_mode == HostChromeMode::ChromelessEmbedded {
            self.drain_session(cx);
            let theme = cx.theme();
            let ds = cx.design();
            if let Some(error) = self.load_error.clone() {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme.background)
                    .p(px(ds.spacing.card_padding))
                    .child(self.render_error(&error, &theme, &ds));
            }
            let viewport = window.viewport_size();
            self.scene2d_available_width = (viewport.width.as_f32() - 32.0).max(120.0);
            self.scene2d_available_height = (viewport.height.as_f32() - 64.0).max(120.0);
            let Some(app) = self.app.take() else {
                return div().size_full().bg(theme.background);
            };
            let selected_section = app
                .sections
                .iter()
                .find(|section| section.id == self.current_section)
                .or_else(|| app.sections.first());
            let content = match selected_section {
                Some(sec) => self.render_node(&sec.content, &theme, &ds, cx),
                None => div().into_any_element(),
            };
            self.app = Some(app);
            return div()
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h_0()
                .bg(theme.background)
                .text_color(theme.text_primary)
                .child(content)
                .children(self.render_effect_ui(&theme, &ds, cx));
        }
        self.start_dev_api(window, cx);
        self.observe_presentation(window, cx);
        self.observe_window_activation(window, cx);
        self.observe_window_close(window, cx);
        self.drain_session(cx);
        self.apply_miniapp_shell(window, cx);
        self.observe_miniapp_shell_state(cx);
        let theme = cx.theme();
        let ds = cx.design();

        if let Some(error) = self.load_error.clone() {
            let mut column = div()
                .flex()
                .flex_col()
                .gap(px(ds.spacing.control_gap))
                .child(self.render_error(&error, &theme, &ds));
            if !self.serve_stdio {
                column = column.child(
                    apply_native_accessibility(
                        div().id("python-session-restart"),
                        "Restart Python application",
                        &AriaProps::with_role(AriaRole::Button),
                    )
                    .focusable()
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .bg(theme.accent)
                    .text_color(theme.text_on_accent)
                    .cursor_pointer()
                    .child("Restart Python application")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.load_session(cx);
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.load_session(cx);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    })),
                );
            }
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.background)
                .p(px(ds.spacing.card_padding))
                .child(column);
        }

        if self.app.is_none() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.background)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(ds.spacing.control_gap))
                        .child(
                            div()
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded(px(12.0))
                                .bg(theme.accent),
                        )
                        .child(
                            div()
                                .text_size(px(ds.typography.small_size))
                                .text_color(theme.text_secondary)
                                .child("Loading Python app..."),
                        ),
                );
        }

        self.schedule_qa_pointer_event(window, cx);

        // Percentage sizes do not resolve against the window root, so the
        // content column would size to its content and never scroll. Mirror
        // MiniAppShell and pin the root to the explicit drawable area.
        let viewport = window.viewport_size();
        let reserves = {
            let app = self.app.as_ref().expect("checked app presence above");
            compute_scene2d_layout_reserves(
                self.chrome_mode,
                app,
                viewport.width.as_f32(),
                &ds,
            )
        };
        // Game boards can be wrapped in a titled card. Reserve the card's
        // vertical padding, title line, and spacing so short landscape windows
        // fit the entire board below the shell and card headings.
        let scene2d_card_chrome_reserve =
            ds.spacing.card_padding * 2.0 + ds.typography.small_size + ds.spacing.grid_unit;
        self.scene2d_available_height = (viewport.height.as_f32()
            - ds.spacing.section_gap * 3.0
            - reserves.navigation_reserve
            - reserves.section_heading_reserve
            - scene2d_card_chrome_reserve)
            .max(1.0);
        self.scene2d_available_width = (viewport.width.as_f32()
            - reserves.desktop_sidebar_reserve
            - ds.spacing.section_gap * 3.0)
            .max(1.0);
        let body = if !reserves.show_navigation {
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(self.render_content(&theme, &ds, cx))
                .into_any_element()
        } else if reserves.compact_navigation {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(self.render_compact_section_navigation(&theme, &ds, cx))
                .child(self.render_content(&theme, &ds, cx))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(self.render_sidebar(&theme, &ds, cx))
                .child(self.render_content(&theme, &ds, cx))
                .into_any_element()
        };
        div()
            .w(px(viewport.width.as_f32()))
            .h(px(viewport.height.as_f32()))
            .relative()
            .flex()
            .flex_col()
            .child(body)
            .children(self.render_effect_ui(&theme, &ds, cx))
    }
}

#[cfg(all(test, target_os = "macos", feature = "native-qa"))]
mod native_content_scroll_tests {
    use gpui::{
        AnyWindowHandle, AppContext, Context, HeadlessAppContext, InputEvent, InteractiveElement,
        IntoElement, Modifiers, MouseMoveEvent, ParentElement, Render, ScrollDelta, ScrollHandle,
        ScrollWheelEvent, StatefulInteractiveElement, Styled, TouchPhase, Window, div, point, px,
        size,
    };
    use gpui_macos::metal_renderer::MetalHeadlessRenderer;
    use std::sync::Arc;

    struct ScrollProbe {
        scroll: ScrollHandle,
    }

    impl Render for ScrollProbe {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let scroll_handle = self.scroll.clone();
            // Modifier-for-modifier mirror of the scroll container built by
            // PythonIrShowcase::render_content: bounded flex row child with a
            // tracked overflow-y handler plus a persist-only wheel listener.
            div().size_full().flex().flex_col().child(
                div().flex().flex_row().flex_1().min_h_0().child(
                    div()
                        .id("native-scroll-probe-content")
                        .flex_1()
                        .h_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&scroll_handle)
                        .on_scroll_wheel(move |event, window, _cx| {
                            let delta = event.delta.pixel_delta(window.line_height());
                            let next_y = scroll_handle.offset().y - delta.y;
                            let _ = (-next_y.as_f32()).max(0.0);
                        })
                        .child(div().w_full().h(px(2000.0))),
                ),
            )
        }
    }

    #[test]
    fn native_wheel_scroll_moves_tracked_content_offset() {
        if MetalHeadlessRenderer::try_new().is_none() {
            eprintln!("native scroll QA skipped: no compatible Metal device");
            return;
        }
        let text_system = Arc::new(gpui::NoopTextSystem::new());
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            Ok(Some(Box::new(MetalHeadlessRenderer::new())))
        });

        let scroll = ScrollHandle::new();
        let window = cx
            .open_window(size(px(600.0), px(400.0)), {
                let scroll = scroll.clone();
                move |_window, app| app.new(|_cx| ScrollProbe { scroll })
            })
            .expect("open native scroll probe window");
        let any_window: AnyWindowHandle = window.into();
        cx.update_window(any_window, |_, window, app| {
            let _ = window.draw(app);
        })
        .expect("initial native scroll probe draw");
        cx.update_window(any_window, |_, window, app| {
            window.dispatch_event(
                MouseMoveEvent {
                    position: point(px(300.0), px(200.0)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                app,
            );
        })
        .expect("dispatch native scroll probe hover");
        cx.run_until_parked();
        cx.update_window(any_window, |_, window, app| {
            window.dispatch_event(
                ScrollWheelEvent {
                    position: point(px(300.0), px(200.0)),
                    delta: ScrollDelta::Lines(point(0.0, -3.0)),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                }
                .to_platform_input(),
                app,
            );
        })
        .expect("dispatch native scroll probe wheel");
        cx.run_until_parked();

        let offset_y = scroll.offset().y;
        assert!(
            offset_y < px(0.0),
            "wheel over tracked content should scroll, offset.y={offset_y:?}",
        );
        cx.update_window(any_window, |_, window, _app| window.remove_window())
            .expect("close native scroll probe window");
        cx.run_until_parked();
    }
}

#[cfg(test)]
mod scene2d_tick_ack_tests {
    use super::*;
    use gpui_python_runtime::session::{DEFAULT_MAX_SESSION_MESSAGE_BYTES, parse_python_message};
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    #[::core::prelude::v1::test]
    fn live_surface_scan_reaches_sections_cards_and_nested_container_content() {
        let scene = |revision: u32| {
            serde_json::json!({
                "version": 1,
                "revision": revision,
                "view_box": {"x": 0.0, "y": 0.0, "width": 32.0, "height": 32.0},
                "nodes": [],
                "input": {"pointer": true, "continuous": false, "capture": true, "keyboard": true}
            })
        };
        let app: PythonAppIr = serde_json::from_value(serde_json::json!({
            "title": "Scene2D scan",
            "sections": [
                {"id": "first", "label": "First", "content": {"kind": "card", "children": [
                    {"kind": "scene2d", "id": "board", "scene": scene(1)},
                    {"kind": "dialog", "id": "dlg", "content": [
                        {"kind": "scene2d", "id": "controls", "scene": scene(1)}
                    ]},
                ]}},
                {"id": "second", "label": "Second", "content": {
                    "kind": "scene2d", "id": "inactive-board", "scene": scene(1)
                }},
            ]
        }))
        .expect("valid typed Scene2D app");
        let mut ids = HashSet::new();
        app.collect_scene2d_ids(&mut ids);
        assert_eq!(
            ids,
            HashSet::from(["board".into(), "controls".into(), "inactive-board".into()])
        );
        assert_eq!(
            app.scene2d_surface_ids_in_section("first"),
            vec!["board", "controls"]
        );
    }

    struct CapturedTickWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for CapturedTickWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .map_err(|_| std::io::Error::other("captured tick writer lock poisoned"))?
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[::core::prelude::v1::test]
    fn tick_ack_uses_the_event_id_written_to_the_child_pipe() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = super::super::python::test_event_sink(CapturedTickWriter(captured.clone()));
        let dispatched_id = sink
            .dispatch_with_id(
                "board",
                "scene2d.tick",
                Some("scene2d_tick".into()),
                serde_json::json!({
                    "type": "scene2d.tick",
                    "tick": {"surface_id": "board", "elapsed_ns": 16_666_667, "frame": 1}
                }),
            )
            .expect("dispatch tick to the background writer");

        let deadline = Instant::now() + Duration::from_secs(2);
        let event_line = loop {
            let bytes = captured.lock().expect("captured tick bytes lock").clone();
            if let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
                break bytes[..end].to_vec();
            }
            assert!(
                Instant::now() < deadline,
                "tick was not written to the child pipe"
            );
            std::thread::yield_now();
        };
        let event: Value = serde_json::from_slice(&event_line).expect("serialized host tick");
        let wire_id = event["id"].as_str().expect("wire event id");
        let sequence = event["sequence"].as_u64().expect("wire event sequence");
        assert_eq!(wire_id, dispatched_id);
        assert_eq!(wire_id, format!("event-{sequence:020}"));
        assert_eq!(event["event"], "scene2d.tick");

        let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
        showcase.tick_in_flight = Some(dispatched_id.clone());
        let unpadded_id = format!("event-{sequence}");
        assert!(
            !showcase.clear_tick_request(&unpadded_id),
            "an ACK for a different ID must not release the outstanding tick"
        );
        assert_eq!(
            showcase.tick_in_flight.as_deref(),
            Some(dispatched_id.as_str())
        );

        let child_ack = serde_json::json!({"type": "acknowledged", "request_id": wire_id});
        let ack_bytes = serde_json::to_vec(&child_ack).expect("serialize child ACK");
        let ack = parse_python_message(&ack_bytes, DEFAULT_MAX_SESSION_MESSAGE_BYTES)
            .expect("parse ACK using the child-to-host protocol parser");
        let PythonMessage::Acknowledged { request_id } = ack else {
            panic!("child reply should deserialize as an acknowledgement");
        };
        assert!(showcase.clear_tick_request(&request_id));
        assert!(
            showcase.tick_in_flight.is_none(),
            "ACK must clear the tick gate"
        );
        sink.close();
    }
}

#[cfg(test)]
mod bar_visible_range_tests {
    use super::PythonIrShowcase;

    #[::core::prelude::v1::test]
    fn full_domain_keeps_every_category() {
        assert_eq!(PythonIrShowcase::bar_visible_range(0.0, 5.0, 5), (0, 5));
    }

    #[::core::prelude::v1::test]
    fn zoomed_domain_selects_intersecting_slots() {
        assert_eq!(PythonIrShowcase::bar_visible_range(1.2, 3.7, 5), (1, 4));
    }

    #[::core::prelude::v1::test]
    fn out_of_range_domains_clamp_to_edges() {
        assert_eq!(PythonIrShowcase::bar_visible_range(-10.0, 100.0, 5), (0, 5));
        assert_eq!(PythonIrShowcase::bar_visible_range(3.5, 100.0, 5), (3, 5));
    }

    #[::core::prelude::v1::test]
    fn deep_zoom_keeps_a_single_category() {
        assert_eq!(PythonIrShowcase::bar_visible_range(2.4, 2.6, 5), (2, 3));
        assert_eq!(PythonIrShowcase::bar_visible_range(2.0, 2.0, 5), (2, 3));
    }

    #[::core::prelude::v1::test]
    fn empty_categories_select_nothing() {
        assert_eq!(PythonIrShowcase::bar_visible_range(0.0, 1.0, 0), (0, 0));
    }
}

#[cfg(test)]
mod profiler_telemetry_mode_tests {
    use super::PROFILER_TELEMETRY_MODE;

    #[::core::prelude::v1::test]
    fn telemetry_mode_matches_alloc_profiling_feature() {
        #[cfg(feature = "alloc-profiling")]
        {
            assert_eq!(PROFILER_TELEMETRY_MODE, "counting_allocator");
            let start = gpui_profiler::AllocSnapshot::now();
            let buf = std::hint::black_box(vec![0_u8; 4096]);
            let delta = gpui_profiler::AllocSnapshot::delta_since(start);
            assert!(delta.count >= 1 && delta.bytes >= 4096);
            std::hint::black_box(buf);
        }
        #[cfg(not(feature = "alloc-profiling"))]
        {
            assert_eq!(PROFILER_TELEMETRY_MODE, "zero");
            assert_eq!(
                gpui_profiler::AllocSnapshot::now(),
                gpui_profiler::AllocSnapshot::default()
            );
        }
    }
}
