use super::backend_compare::{
    BackendCompareCache, BackendCompareKey, BackendCompareResult, COMPARE_LOGICAL_H,
    COMPARE_LOGICAL_W, run_backend_compare,
};
use super::deep_link::coerce_prop_value;
use super::deep_link::encode_lab_deep_link;
use super::deep_link::parse_lab_deep_link;
use super::deep_link::prop_value_to_query_string;
use super::initial_lab_state::InitialLabState;
use super::lab_app_config::LabAppConfig;
use super::misc::MATRIX_PAGE_SIZE;
use super::misc::SIDEBAR_RENDER_WINDOW;
use super::misc::StoryPreviewKind;
use super::misc::alert_variant;
use super::misc::badge_variant;
use super::misc::boxplot_story_data;
use super::misc::button_variant;
use super::misc::clamp_f32;
use super::misc::color_scale;
use super::misc::confirm_dialog_variant;
use super::misc::design_for_theme_preset;
use super::misc::icon_button_variant;
use super::misc::lab_id;
use super::misc::live_reload_status;
use super::misc::matrix_cell_scope;
use super::misc::matrix_page_window;
use super::misc::notification_variant;
use super::misc::progress_variant;
use super::misc::prop_value_label;
use super::misc::scalar_field_data;
use super::misc::scatter_story_data;
use super::misc::showcase_section_for_story_id;
use super::misc::sidebar_window;
use super::misc::spectrum_axis_magnitudes;
use super::misc::spectrum_magnitudes;
use super::misc::story_preview_kind;
use super::misc::surface_colormap;
use super::misc::tab_variant;
use super::misc::tag_variant;
use super::misc::tiling_method;
use super::misc::toast_variant;
use super::misc::treemap_story_data;
use super::misc::ui_kit_exported_component_story_id;
use super::number::number_prop;
use super::number::number_step;
use super::preview_align::PreviewAlign;
use super::preview_align::apply_preview_builder_style;
use super::preview_layout_constraints::PreviewLayoutConstraints;
use super::preview_overflow::PreviewOverflow;
use super::preview_sizing::PreviewSizing;
use super::preview_surface::PreviewSurface;
use super::render::render_chart_error;
use super::render::{
    px_bar_theme, px_category_palette, px_line_theme, px_primary_hex, px_scatter_theme,
    px_secondary_hex, render_chart_result, theme_chart_hex,
};
use super::sample::sample_wizard_steps;
use super::sample::sample_workflow_graph;
use super::story::bool_prop;
use super::story::choice_prop;
use super::story::text_prop;
use super::story::{legacy_story_file_name, story_file_name};
use super::types::area_story_data;
use super::types::bar_story_data;
use super::types::line_story_data;
use crate::{
    ComponentStory, LivePreviewReload, MotionPreset, ResponsivePreviewMatrix, StoryDocument,
    StoryProp, StoryPropValue, StoryRegistry, StoryRendererRegistry, ThemePreset, ViewportPreset,
    builtin_story_renderers, latest_story_or_token_modified, load_story_documents,
    reload_live_preview_state, shared_builtin_story_registry_arc,
};
use anyhow::{Context as AnyhowContext, Result};
use d3rs::mesh::{
    ContourLevels, CoordinateAxis, RevolveSpec, ScalarAssociation, ScalarField, TriangleMesh,
};
use d3rs::render2d::VelloBackend;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, MouseButton, Pixels, Render, RenderImage,
    SharedString, Size, WeakEntity, Window, div, img, px, relative, wgpu_custom_draw_available,
};
use gpui_audio_kit::{
    AudioDesignTokens, AudioScale, HorizontalMeterTheme, LevelMeterElement, MeterColors,
    Potentiometer, PotentiometerSize, SpectrumAxisTheme, SpectrumElement, TickConfig,
    VerticalSlider, VerticalSliderSize, VolumeKnob, render_horizontal_meter_bar,
    render_level_meter_ticks, render_spectrum_db_axis, render_spectrum_frequency_axis,
    render_tick_row,
};
use gpui_miniapp::{MiniApp, MiniAppConfig};
use gpui_px::{
    BodePlot, CampbellDiagram, ColorScale, ContourPlotData, CsdWaterfallChart,
    DirectivitySonogram, GeoFeature, HierarchyInputNode, LegendPosition, MeshPlotPick,
    MeshPlotView, MultiTierOverlay, PlotInteractions, StrokeDashArray, WaveletDecayChart, area,
    bar, boxplot, chord, choropleth, contour, dendrogram, density_contour, donut, facet_grid,
    heatmap, hexbin, histogram, icicle, isoline, line, line3d, mesh_plot, network, pack, pie,
    polar, radar, ridgeline, sankey, scatter, scatter_geo, scatter3d, sunburst,
    surface_isometric, surface3d, tree, treemap, violin, voronoi,
};
use gpui_showcase::showcase::{Showcase, ShowcaseSection};
use gpui_ui_kit::qr::AnimatedQrCode;
use gpui_ui_kit::theme::ThemeExt;
use gpui_ui_kit::{
    AccessibilityExt, AccessibilityScope, Accordion, AccordionItem, Alert, AspectRatio,
    AspectRatioPreset, Avatar, AvatarGroup, AvatarShape, AvatarSize, AvatarStatus, Badge,
    BadgeDot, BadgeSize, BadgeVariant, BreadcrumbItem, Breadcrumbs, Button, ButtonSet,
    ButtonSetOption, ButtonSize, ButtonVariant, Card, Center, Checkbox, CheckboxSize,
    CircularProgress, Code, Color, ColorPickerView, Column, CommandItem, CommandPalette,
    ConfirmDialog, ContextMenu, DesignSystem, DesignSystemState, Dialog, DialogSize, Divider,
    DragItem, DragList, EmptyState, FocusDirection, FocusGroup, Grid, HStack, Heading, IconButton,
    IconButtonSize, ImageView, InlineAlert, Input, InputSize, KeyboardShortcutLabel,
    KeyboardShortcutSize, Link, LoadingDots, LoadingOverlay, Menu, MenuBar, MenuBarItem, MenuItem,
    Notification, NumberInput, NumberInputSize, PaneDivider, Popover, Port, PortDirection, Position,
    Progress, ProgressSize, QrCode, Resizable, ResizableHandle, SearchBar, SearchBarSize, Select,
    SelectOption, SelectSize, SettingsForm, SettingsRow, Sidebar, Slider, Spacer, Spinner,
    SpinnerSize, SplitDirection, SplitPane, StackSpacing, StatusBar, StepIndicator,
    StepIndicatorSize, StepItem, StepItemStatus, StepOrientation, StepStatus, TabItem, Table,
    Tabs, Tag, Text, TextSize, TextWeight, Toast, ToastContainer, ToastPosition, Toggle,
    ToggleSize, ToggleStyle, Toolbar, ToolbarItem, Tooltip, TreeNode, TreeView, VStack,
    VisuallyHidden, WithTooltip, Wizard, WizardHeader, WizardNavigation, WizardVariant,
    WorkflowCanvas, WorkflowNode, WorkflowNodeData,
};
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

type MeshGeometry = (Arc<[[f64; 3]]>, Arc<[[u32; 3]]>);

fn mesh_plot_square_mesh(id: &str, with_ids: bool) -> TriangleMesh {
    static POSITIONS: OnceLock<Arc<[[f64; 3]]>> = OnceLock::new();
    static TRIANGLES: OnceLock<Arc<[[u32; 3]]>> = OnceLock::new();
    static VERTEX_IDS: OnceLock<Arc<[u64]>> = OnceLock::new();
    static CELL_IDS: OnceLock<Arc<[u64]>> = OnceLock::new();
    TriangleMesh {
        id: id.into(),
        positions: POSITIONS
            .get_or_init(|| {
                Arc::from([
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0],
                ])
            })
            .clone(),
        triangles: TRIANGLES
            .get_or_init(|| Arc::from([[0, 1, 2], [0, 2, 3]]))
            .clone(),
        vertex_ids: with_ids.then(|| {
            VERTEX_IDS
                .get_or_init(|| Arc::from([100, 101, 102, 103]))
                .clone()
        }),
        cell_ids: with_ids.then(|| CELL_IDS.get_or_init(|| Arc::from([2000, 2001])).clone()),
    }
}

fn mesh_plot_square_vertex_field(id: &str) -> ScalarField {
    static VALUES: OnceLock<Arc<[f64]>> = OnceLock::new();
    ScalarField {
        id: id.into(),
        label: "Response".into(),
        unit: Some("dB".into()),
        values: VALUES
            .get_or_init(|| Arc::from([0.0, 1.0, 2.0, 0.5]))
            .clone(),
        association: ScalarAssociation::Vertex,
        valid: None,
    }
}

fn mesh_plot_square_cell_field(id: &str) -> ScalarField {
    static VALUES: OnceLock<Arc<[f64]>> = OnceLock::new();
    ScalarField {
        id: id.into(),
        label: "Cell response".into(),
        unit: Some("dB".into()),
        values: VALUES.get_or_init(|| Arc::from([0.25, 1.25])).clone(),
        association: ScalarAssociation::Cell,
        valid: None,
    }
}

fn mesh_plot_saddle_mesh(id: &str) -> TriangleMesh {
    static GEOMETRY: OnceLock<MeshGeometry> = OnceLock::new();
    let (positions, triangles) = GEOMETRY.get_or_init(|| {
        (
            Arc::from([
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.5, 0.5, 0.0],
            ]),
            Arc::from([[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]]),
        )
    });
    TriangleMesh {
        id: id.into(),
        positions: positions.clone(),
        triangles: triangles.clone(),
        vertex_ids: None,
        cell_ids: None,
    }
}

fn mesh_plot_saddle_field(id: &str) -> ScalarField {
    static VALUES: OnceLock<Arc<[f64]>> = OnceLock::new();
    ScalarField {
        id: id.into(),
        label: "Saddle".into(),
        unit: None,
        values: VALUES
            .get_or_init(|| Arc::from([-1.0, 1.0, -1.0, 1.0, 0.0]))
            .clone(),
        association: ScalarAssociation::Vertex,
        valid: None,
    }
}

fn mesh_plot_annulus_mesh(id: &str) -> TriangleMesh {
    static GEOMETRY: OnceLock<MeshGeometry> = OnceLock::new();
    let (positions, triangles) = GEOMETRY.get_or_init(|| {
        (
            Arc::from([
                [0.35, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 1.0],
                [0.35, 0.0, 1.0],
            ]),
            Arc::from([[0, 1, 2], [0, 2, 3]]),
        )
    });
    TriangleMesh {
        id: id.into(),
        // The X/Z plane is interpreted as radial/axial by the axisymmetric
        // stories. The inner radius stays positive so the revolve fixture is
        // an annulus rather than a degenerate disk.
        positions: positions.clone(),
        triangles: triangles.clone(),
        vertex_ids: None,
        cell_ids: None,
    }
}

fn mesh_plot_annulus_field(id: &str) -> ScalarField {
    static VALUES: OnceLock<Arc<[f64]>> = OnceLock::new();
    ScalarField {
        id: id.into(),
        label: "Radial response".into(),
        unit: Some("dB".into()),
        values: VALUES
            .get_or_init(|| Arc::from([0.1, 0.9, 1.4, 0.4]))
            .clone(),
        association: ScalarAssociation::Vertex,
        valid: None,
    }
}

fn mesh_plot_surface_mesh(id: &str) -> TriangleMesh {
    static GEOMETRY: OnceLock<MeshGeometry> = OnceLock::new();
    let (positions, triangles) = GEOMETRY.get_or_init(|| {
        (
            Arc::from([
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.35],
                [1.0, 1.0, 0.9],
                [0.0, 1.0, 0.25],
                [0.5, 0.5, 0.8],
            ]),
            Arc::from([[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]]),
        )
    });
    TriangleMesh {
        id: id.into(),
        positions: positions.clone(),
        triangles: triangles.clone(),
        vertex_ids: None,
        cell_ids: None,
    }
}

fn mesh_plot_surface_field(id: &str) -> ScalarField {
    static VALUES: OnceLock<Arc<[f64]>> = OnceLock::new();
    ScalarField {
        id: id.into(),
        label: "Surface response".into(),
        unit: Some("dB".into()),
        values: VALUES
            .get_or_init(|| Arc::from([0.0, 0.8, 1.6, 0.3, 1.1]))
            .clone(),
        association: ScalarAssociation::Vertex,
        valid: None,
    }
}

fn mesh_plot_large_mesh(id: &str) -> TriangleMesh {
    const GRID: usize = 128;
    static GEOMETRY: OnceLock<MeshGeometry> = OnceLock::new();
    let (positions, triangles) = GEOMETRY.get_or_init(|| {
        let vertex_count = (GRID + 1) * (GRID + 1);
        let mut positions = Vec::with_capacity(vertex_count);
        let mut triangles = Vec::with_capacity(GRID * GRID * 2);

        for y in 0..=GRID {
            let v = y as f64 / GRID as f64;
            for x in 0..=GRID {
                let u = x as f64 / GRID as f64;
                let dx = u - 0.5;
                let dy = v - 0.5;
                let z = 0.22 * (dx * 18.0).sin() * (dy * 18.0).cos()
                    + 0.12 * (dx * dx + dy * dy).sqrt().cos();
                positions.push([u, v, z]);
            }
        }

        for y in 0..GRID {
            for x in 0..GRID {
                let top_left = y * (GRID + 1) + x;
                let top_right = top_left + 1;
                let bottom_left = (y + 1) * (GRID + 1) + x;
                let bottom_right = bottom_left + 1;
                triangles.push([top_left as u32, top_right as u32, bottom_right as u32]);
                triangles.push([top_left as u32, bottom_right as u32, bottom_left as u32]);
            }
        }
        (positions.into(), triangles.into())
    });

    TriangleMesh {
        id: id.into(),
        positions: positions.clone(),
        triangles: triangles.clone(),
        vertex_ids: None,
        cell_ids: None,
    }
}

fn mesh_plot_large_field(id: &str) -> ScalarField {
    const GRID: usize = 128;
    static VALUES: OnceLock<Arc<[f64]>> = OnceLock::new();
    let values = VALUES.get_or_init(|| {
        let mut values = Vec::with_capacity((GRID + 1) * (GRID + 1));
        for y in 0..=GRID {
            let v = y as f64 / GRID as f64;
            for x in 0..=GRID {
                let u = x as f64 / GRID as f64;
                values.push((u * 14.0).sin() * (v * 11.0).cos());
            }
        }
        values.into()
    });

    ScalarField {
        id: id.into(),
        label: "Large mesh response".into(),
        unit: Some("a.u.".into()),
        values: values.clone(),
        association: ScalarAssociation::Vertex,
        valid: None,
    }
}

/// Launch the interactive GPUI component lab.
pub fn run_lab_app(config: LabAppConfig) -> Result<()> {
    let app_config = MiniAppConfig::new("gpui-component-lab")
        .size(1440.0, 920.0)
        .with_theme(true)
        .scrollable(false);
    MiniApp::run(app_config, move |cx| {
        let config = config.clone();
        cx.new(|cx| ComponentLab::new(config, cx))
    });
    Ok(())
}

/// Stateful preview entities retained while their story is selected.
///
/// These components own interaction or animation state internally. Recreating
/// them from the parent render path would reset that state on every unrelated
/// Component Lab redraw.
enum StatefulPreview {
    ColorPicker(Entity<ColorPickerView>),
    AnimatedQrCode(Entity<AnimatedQrCode>),
    WorkflowCanvas(Entity<WorkflowCanvas>),
    Showcase(Entity<Showcase>),
}

/// Interactive storybook/designer view.
pub struct ComponentLab {
    pub(super) registry: Arc<StoryRegistry>,
    pub(super) renderers: StoryRendererRegistry,
    pub(super) documents: BTreeMap<String, StoryDocument>,
    pub(super) story_ids: Vec<String>,
    pub(super) ui_showcases: BTreeMap<String, Entity<Showcase>>,
    stateful_preview: Option<StatefulPreview>,
    pub(super) selected_story_id: String,
    pub(super) selected_viewport_id: String,
    pub(super) selected_theme_id: String,
    pub(super) selected_motion_id: String,
    pub(super) matrix_mode: bool,
    pub(super) matrix_page: usize,
    pub(super) layout_constraints: PreviewLayoutConstraints,
    layout_state_dirty: bool,
    pub(super) save_status: Option<SharedString>,
    pub(super) live_status: Option<SharedString>,
    pub(super) live_preview: bool,
    pub(super) last_live_modified: SystemTime,
    pub(super) stories_dir: PathBuf,
    pub(super) token_paths: Vec<PathBuf>,
    pub(super) entity: Entity<Self>,
    pub(super) cached_matrix: ResponsivePreviewMatrix,
    story_revision: u64,
    backend_compare_revision: u64,
    pub(super) sidebar_labels: BTreeMap<String, SharedString>,
    pub(super) prop_strings: BTreeMap<(String, String), CachedPropStrings>,
    // Persistent child render entities to avoid rebuilding stable UI every frame.
    sidebar_entity: Entity<LabSidebar>,
    toolbar_entity: Entity<LabToolbar>,
    controls_panel_entity: Entity<LabControlsPanel>,
    preview_area_entity: Entity<LabPreviewArea>,
    // Allocation probe for tracking heap allocations during interactive events.
    alloc_probe: gpui_profiler::AllocProbe,
    show_alloc_overlay: bool,
    #[cfg(feature = "profiler")]
    alloc_contract_sampling: bool,
    last_render_alloc: gpui_profiler::AllocSnapshot,
    last_mouse_move_alloc: gpui_profiler::AllocSnapshot,
    pub(super) last_sample: Option<(&'static str, gpui_profiler::AllocSnapshot)>,
    last_window_size: Option<Size<Pixels>>,
    visual_capture_mode: bool,
    // Keyed asynchronous snapshot cache for the backend-compare story.
    // Interior mutability allows `render_backend_compare_story(&self, ...)` to
    // inspect cached results and deduplicate background spawns without
    // reentrantly borrowing the entity.
    backend_compare: RefCell<BackendCompareCache>,
}

/// Shared prop snapshot for one `render_exported_ui_kit_component_story` call,
/// computed once so each story-family renderer stays small.
struct ExportedStoryProps {
    label: SharedString,
    value: f64,
    disabled: bool,
    selected: bool,
    open: bool,
    variant_name: String,
}

/// Story families inside `render_exported_ui_kit_component_story`, split out
/// of the original 500-line matcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExportedStoryFamily {
    Feedback,
    Input,
    Display,
    Navigation,
    Unknown,
}

/// Pure family decision behind `render_exported_ui_kit_component_story`.
pub(super) fn exported_story_family(story_id: &str) -> ExportedStoryFamily {
    match story_id {
        "ui-kit.button-set"
        | "ui-kit.icon-button"
        | "ui-kit.alert"
        | "ui-kit.inline-alert"
        | "ui-kit.toast"
        | "ui-kit.toast-container"
        | "ui-kit.selectable-card-component" => ExportedStoryFamily::Feedback,
        "ui-kit.checkbox"
        | "ui-kit.color-picker"
        | "ui-kit.input"
        | "ui-kit.number-input"
        | "ui-kit.select"
        | "ui-kit.slider"
        | "ui-kit.toggle"
        | "ui-kit.date-range-input-component"
        | "ui-kit.time-input-component"
        | "ui-kit.date-time-input-component"
        | "ui-kit.file-input-component"
        | "ui-kit.tokenizer-component"
        | "ui-kit.field-component"
        | "ui-kit.field-status-component"
        | "ui-kit.calendar-component" => ExportedStoryFamily::Input,
        "ui-kit.avatar"
        | "ui-kit.avatar-group"
        | "ui-kit.badge"
        | "ui-kit.badge-dot"
        | "ui-kit.empty-state-component"
        | "ui-kit.image-view-component"
        | "ui-kit.keyboard-shortcut-label"
        | "ui-kit.progress-bar"
        | "ui-kit.circular-progress"
        | "ui-kit.qr-code-component"
        | "ui-kit.animated-qr-code"
        | "ui-kit.spinner"
        | "ui-kit.loading-dots"
        | "ui-kit.step-indicator-component"
        | "ui-kit.text-component"
        | "ui-kit.heading"
        | "ui-kit.code"
        | "ui-kit.link"
        | "ui-kit.search-bar-component"
        | "ui-kit.tooltip-component"
        | "ui-kit.with-tooltip"
        | "ui-kit.loading-overlay-component"
        | "ui-kit.pane-divider"
        | "ui-kit.settings-row"
        | "ui-kit.settings-form-component"
        | "ui-kit.sidebar-component"
        | "ui-kit.split-pane-component"
        | "ui-kit.vstack"
        | "ui-kit.hstack"
        | "ui-kit.spacer"
        | "ui-kit.divider"
        | "ui-kit.grid-component"
        | "ui-kit.center-component"
        | "ui-kit.aspect-ratio-component"
        | "ui-kit.resizable-component"
        | "ui-kit.visually-hidden-component"
        | "ui-kit.status-bar-component"
        | "ui-kit.app-shell-component"
        | "ui-kit.chat-component"
        | "ui-kit.markdown-component"
        | "ui-kit.blockquote-component"
        | "ui-kit.citation-component"
        | "ui-kit.timestamp-component"
        | "ui-kit.metadata-list-component"
        | "ui-kit.skeleton-component"
        | "ui-kit.list-component" => ExportedStoryFamily::Display,
        "ui-kit.accordion-component"
        | "ui-kit.breadcrumbs-component"
        | "ui-kit.top-nav-component"
        | "ui-kit.mobile-nav-component"
        | "ui-kit.carousel-component"
        | "ui-kit.menu-component"
        | "ui-kit.menu-bar"
        | "ui-kit.dialog-component"
        | "ui-kit.confirm-dialog-component"
        | "ui-kit.popover-component"
        | "ui-kit.context-menu-component"
        | "ui-kit.tabs-component"
        | "ui-kit.wizard-component"
        | "ui-kit.wizard-header"
        | "ui-kit.wizard-navigation"
        | "ui-kit.command-palette-component"
        | "ui-kit.drag-list-component"
        | "ui-kit.notification-component"
        | "ui-kit.tag-component"
        | "ui-kit.toolbar-component"
        | "ui-kit.tree-view-component"
        | "ui-kit.table-component"
        | "ui-kit.workflow-node"
        | "ui-kit.focus-group"
        | "ui-kit.workflow-port"
        | "ui-kit.workflow-canvas"
        | "ui-kit.showcase-component"
        | "ui-kit.lightbox-component"
        | "ui-kit.hover-card-component"
        | "ui-kit.layer-component"
        | "ui-kit.pagination-component" => ExportedStoryFamily::Navigation,
        _ => ExportedStoryFamily::Unknown,
    }
}

/// Registry-static strings for one story prop, cached so prop editors do not
/// rebuild `SharedString`s on every frame. The key is
/// `(story_id, prop_name)`.
#[derive(Clone, Default)]
pub(super) struct CachedPropStrings {
    pub(super) story_id: SharedString,
    pub(super) name: SharedString,
    pub(super) label: SharedString,
    options: Vec<(String, SharedString)>,
}

impl CachedPropStrings {
    pub(super) fn option_label(&self, option: &str) -> SharedString {
        self.options
            .iter()
            .find(|(value, _)| value == option)
            .map_or_else(|| option.into(), |(_, label)| label.clone())
    }
}

/// Map the shared `backend` story choice onto a vello raster backend.
fn vello_backend_prop(choice: &str) -> VelloBackend {
    match choice {
        "cpu" => VelloBackend::Cpu,
        "gpu" => VelloBackend::Wgpu,
        "metal" => VelloBackend::Metal,
        _ => VelloBackend::Auto,
    }
}

/// One-line caption naming the effective raster backend.
fn backend_caption(choice: &str) -> String {
    let metal = cfg!(target_os = "macos");
    match choice {
        "cpu" => "backend: CPU (forced vello_cpu rasterization)".to_string(),
        "gpu" if metal => {
            "backend: GPU forced — wgpu draws never dispatch on Metal (blank card)".to_string()
        }
        "gpu" => "backend: GPU forced (wgpu custom draw)".to_string(),
        "metal" if metal => "backend: Metal (GPU raster, drawable blit)".to_string(),
        "metal" => "backend: Metal forced — macOS only (CPU fallback here)".to_string(),
        _ if metal => "backend: auto → Metal (GPU raster, drawable blit)".to_string(),
        _ if wgpu_custom_draw_available() => {
            "backend: auto → GPU (wgpu custom draws available)".to_string()
        }
        _ => "backend: auto → CPU (no custom-draw support on this renderer)".to_string(),
    }
}

impl ComponentLab {
    pub(super) fn new(config: LabAppConfig, cx: &mut Context<Self>) -> Self {
        let registry = shared_builtin_story_registry_arc();
        let renderers = builtin_story_renderers().expect("builtin story renderers");
        let mut documents: BTreeMap<String, StoryDocument> = BTreeMap::new();

        if let Ok(loaded_docs) = load_story_documents(&config.stories_dir) {
            for doc in loaded_docs {
                documents.insert(doc.story.id.clone(), doc);
            }
        }

        let story_ids: Vec<String> = registry.stories().map(|story| story.id.clone()).collect();
        let visual_capture = config.visual_capture.clone();
        let selected_story_id = visual_capture
            .as_ref()
            .map(|capture| capture.story_id.clone())
            .filter(|story_id| {
                documents.contains_key(story_id) || registry.story(story_id).is_some()
            })
            .or_else(|| story_ids.first().cloned())
            .unwrap_or_default();
        if !documents.contains_key(&selected_story_id)
            && let Some(story) = registry.story(&selected_story_id)
        {
            documents.insert(
                selected_story_id.clone(),
                StoryDocument::new(story.clone()),
            );
        }
        // A showcase owns a full component-demo tree. Retain only the selected one at
        // startup; subsequent showcase stories are initialized on first selection.
        let ui_showcases = build_ui_showcase_entities(std::slice::from_ref(&selected_story_id), cx);
        let selected_document = documents
            .get(&selected_story_id)
            .expect("selected story exists");
        let initial_state = InitialLabState::from_document(selected_document);

        let last_live_modified =
            latest_story_or_token_modified(&config.stories_dir, &config.token_paths)
                .unwrap_or(SystemTime::UNIX_EPOCH);
        let cached_matrix =
            ResponsivePreviewMatrix::for_story(&documents.get(&selected_story_id).unwrap().story);
        let sidebar_labels = Self::build_sidebar_labels_for(&registry, &documents, &story_ids);
        let prop_strings = Self::build_prop_strings_for(&registry, &documents, &story_ids);

        let entity = cx.entity().clone();
        let entity_id = entity.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        let parent = entity.downgrade();
        let sidebar_entity = cx.new(|cx| LabSidebar::new(parent.clone(), cx));
        let toolbar_entity = cx.new(|cx| LabToolbar::new(parent.clone(), cx));
        let controls_panel_entity = cx.new(|cx| LabControlsPanel::new(parent.clone(), cx));
        let preview_area_entity = cx.new(|cx| LabPreviewArea::new(parent.clone(), cx));

        let mut lab = Self {
            registry,
            renderers,
            documents,
            story_ids,
            ui_showcases,
            stateful_preview: None,
            selected_story_id,
            selected_viewport_id: initial_state.viewport_id,
            selected_theme_id: initial_state.theme_id,
            selected_motion_id: initial_state.motion_id,
            matrix_mode: initial_state.matrix_mode,
            matrix_page: 0,
            layout_constraints: initial_state.layout_constraints,
            layout_state_dirty: false,
            save_status: None,
            live_status: config.watch.then(|| "Live preview enabled".into()),
            live_preview: config.watch,
            last_live_modified,
            stories_dir: config.stories_dir,
            token_paths: config.token_paths,
            entity,
            cached_matrix,
            story_revision: 0,
            backend_compare_revision: 0,
            sidebar_labels,
            prop_strings,
            sidebar_entity,
            toolbar_entity,
            controls_panel_entity,
            preview_area_entity,
            alloc_probe: gpui_profiler::AllocProbe::new(),
            show_alloc_overlay: config.show_alloc_overlay,
            #[cfg(feature = "profiler")]
            alloc_contract_sampling: false,
            last_render_alloc: gpui_profiler::AllocSnapshot::default(),
            last_mouse_move_alloc: gpui_profiler::AllocSnapshot::default(),
            last_sample: None,
            last_window_size: None,
            visual_capture_mode: visual_capture.is_some(),
            backend_compare: RefCell::new(BackendCompareCache::default()),
        };
        lab.refresh_stateful_preview(cx);
        if let Some(capture) = visual_capture {
            lab.select_story(capture.story_id, cx);
            lab.set_viewport(capture.viewport_id, cx);
            lab.set_theme(capture.theme_id, cx);
            lab.set_motion(
                if capture.reduced_motion {
                    "reduced"
                } else {
                    "system"
                },
                cx,
            );
            lab.matrix_mode = false;
        }
        if lab.live_preview {
            lab.start_live_preview(cx);
        }
        lab.sync_global_design(cx);
        lab
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn build_prop_strings(
        documents: &BTreeMap<String, StoryDocument>,
    ) -> BTreeMap<(String, String), CachedPropStrings> {
        let mut map = BTreeMap::new();
        for doc in documents.values() {
            Self::insert_story_prop_strings(&mut map, &doc.story);
        }
        map
    }

    pub(super) fn build_prop_strings_for(
        registry: &StoryRegistry,
        documents: &BTreeMap<String, StoryDocument>,
        story_ids: &[String],
    ) -> BTreeMap<(String, String), CachedPropStrings> {
        let mut map = BTreeMap::new();
        for story_id in story_ids {
            if let Some(story) = documents
                .get(story_id)
                .map(|doc| &doc.story)
                .or_else(|| registry.story(story_id))
            {
                Self::insert_story_prop_strings(&mut map, story);
            }
        }
        map
    }

    fn insert_story_prop_strings(
        map: &mut BTreeMap<(String, String), CachedPropStrings>,
        story: &ComponentStory,
    ) {
        for prop in &story.props {
            map.insert(
                (story.id.clone(), prop.name.clone()),
                CachedPropStrings {
                    story_id: SharedString::new(story.id.clone()),
                    name: SharedString::new(prop.name.clone()),
                    label: SharedString::new(prop.label.clone()),
                    options: prop
                        .options
                        .iter()
                        .map(|option| (option.clone(), SharedString::new(option.clone())))
                        .collect(),
                },
            );
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn build_sidebar_labels(
        documents: &BTreeMap<String, StoryDocument>,
        story_ids: &[String],
    ) -> BTreeMap<String, SharedString> {
        story_ids
            .iter()
            .filter_map(|story_id| {
                documents.get(story_id).map(|doc| {
                    let label = SharedString::new(format!(
                        "{} / {}",
                        doc.story.crate_name, doc.story.title
                    ));
                    (story_id.clone(), label)
                })
            })
            .collect()
    }

    pub(super) fn build_sidebar_labels_for(
        registry: &StoryRegistry,
        documents: &BTreeMap<String, StoryDocument>,
        story_ids: &[String],
    ) -> BTreeMap<String, SharedString> {
        story_ids
            .iter()
            .filter_map(|story_id| {
                documents
                    .get(story_id)
                    .map(|doc| &doc.story)
                    .or_else(|| registry.story(story_id))
                    .map(|story| {
                        let label =
                            SharedString::new(format!("{} / {}", story.crate_name, story.title));
                        (story_id.clone(), label)
                    })
            })
            .collect()
    }

    fn has_story(&self, story_id: &str) -> bool {
        self.documents.contains_key(story_id) || self.registry.story(story_id).is_some()
    }

    fn ensure_document(&mut self, story_id: &str) -> Option<&mut StoryDocument> {
        if !self.documents.contains_key(story_id) {
            let story = self.registry.story(story_id)?.clone();
            self.documents
                .insert(story_id.to_owned(), StoryDocument::new(story));
        }
        self.documents.get_mut(story_id)
    }

    fn rebuild_derived_state(&mut self) {
        self.cached_matrix = ResponsivePreviewMatrix::for_story(
            &self.documents.get(&self.selected_story_id).unwrap().story,
        );
        let (_, _, clamped_page, _) =
            matrix_page_window(self.matrix_page, self.cached_matrix.cells.len(), MATRIX_PAGE_SIZE);
        self.matrix_page = clamped_page;
    }

    fn rebuild_sidebar_labels(&mut self) {
        self.sidebar_labels =
            Self::build_sidebar_labels_for(&self.registry, &self.documents, &self.story_ids);
        self.prop_strings =
            Self::build_prop_strings_for(&self.registry, &self.documents, &self.story_ids);
    }

    pub(super) fn start_live_preview(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                let Ok((stories_dir, token_paths, last_seen)) = this.update(cx, |lab, _cx| {
                    (
                        lab.stories_dir.clone(),
                        lab.token_paths.clone(),
                        lab.last_live_modified,
                    )
                }) else {
                    break;
                };

                let (reload, error_latest) = cx
                    .background_executor()
                    .spawn(async move {
                        let reload =
                            reload_live_preview_state(&stories_dir, &token_paths, last_seen);
                        let error_latest = reload.as_ref().err().and_then(|_| {
                            latest_story_or_token_modified(&stories_dir, &token_paths).ok()
                        });
                        (reload, error_latest)
                    })
                    .await;

                if this
                    .update(cx, |lab, cx| {
                        lab.apply_live_preview_result(reload, error_latest, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_live_preview_result(
        &mut self,
        reload: Result<Option<LivePreviewReload>>,
        error_latest: Option<SystemTime>,
        cx: &mut Context<Self>,
    ) {
        match reload {
            Ok(Some(reload)) => {
                self.apply_live_reload(reload, cx);
                cx.notify();
            }
            Ok(None) => {}
            Err(err) => {
                if let Some(latest) = error_latest {
                    self.last_live_modified = latest;
                }
                self.live_status = Some(format!("Live reload failed: {err}").into());
                cx.notify();
            }
        }
    }

    pub(super) fn apply_live_reload(&mut self, reload: LivePreviewReload, cx: &mut Context<Self>) {
        let selected_reloaded = reload
            .story_documents
            .iter()
            .any(|doc| doc.story.id == self.selected_story_id);
        let story_count = reload.story_documents.len();

        for doc in reload.story_documents {
            self.documents.insert(doc.story.id.clone(), doc);
        }
        self.rebuild_derived_state();
        self.rebuild_sidebar_labels();

        if selected_reloaded {
            self.restore_selected_document_state();
            self.refresh_stateful_preview(cx);
            self.sync_global_design(cx);
        }

        self.last_live_modified = reload.latest_modified;
        self.live_status = Some(live_reload_status(story_count, &reload.token_reports).into());
    }

    pub(super) fn selected_document(&self) -> &StoryDocument {
        self.documents
            .get(&self.selected_story_id)
            .expect("selected story document")
    }

    /// Restores the persisted presentation state for the selected document.
    ///
    /// A document replacement (live or manual reload) must also replace the
    /// in-memory state derived from its `layout` object. Otherwise the next
    /// save can overwrite the freshly reloaded layout, and retained preview
    /// entities can continue rendering a stale story revision.
    fn restore_selected_document_state(&mut self) {
        let Some(document) = self.documents.get(&self.selected_story_id) else {
            return;
        };
        let state = InitialLabState::from_document(document);
        self.selected_viewport_id = state.viewport_id;
        self.selected_theme_id = state.theme_id;
        self.selected_motion_id = state.motion_id;
        self.matrix_mode = state.matrix_mode;
        self.layout_constraints = state.layout_constraints;
        self.layout_state_dirty = false;
        self.story_revision = self.story_revision.wrapping_add(1);
        self.backend_compare_revision = self.backend_compare_revision.wrapping_add(1);
    }

    pub(super) fn selected_story(&self) -> &ComponentStory {
        &self.selected_document().story
    }

    pub(super) fn selected_viewport(&self) -> &ViewportPreset {
        self.selected_story()
            .viewports
            .iter()
            .find(|viewport| viewport.id == self.selected_viewport_id)
            .or_else(|| self.selected_story().viewports.first())
            .unwrap_or_else(|| {
                static FALLBACK: std::sync::OnceLock<ViewportPreset> = std::sync::OnceLock::new();
                FALLBACK.get_or_init(|| ViewportPreset::new("desktop", "Desktop", 1280.0, 800.0))
            })
    }

    pub(super) fn selected_theme_preset(&self) -> &ThemePreset {
        self.selected_story()
            .themes
            .iter()
            .find(|theme| theme.id == self.selected_theme_id)
            .or_else(|| self.selected_story().themes.first())
            .unwrap_or_else(|| {
                static FALLBACK: std::sync::OnceLock<ThemePreset> = std::sync::OnceLock::new();
                FALLBACK.get_or_init(|| ThemePreset::new("neutral", "Neutral", "neutral", false))
            })
    }

    pub(super) fn selected_motion_preset(&self) -> &MotionPreset {
        self.selected_story()
            .motions
            .iter()
            .find(|motion| motion.id == self.selected_motion_id)
            .or_else(|| self.selected_story().motions.first())
            .unwrap_or_else(|| {
                static FALLBACK: std::sync::OnceLock<MotionPreset> = std::sync::OnceLock::new();
                FALLBACK.get_or_init(|| MotionPreset::new("system", "System", false))
            })
    }

    pub(super) fn select_story(&mut self, story_id: String, cx: &mut Context<Self>) {
        self.sync_layout_state();
        if self.ensure_document(&story_id).is_some() {
            if story_id != "audio-kit.backend-compare" {
                self.backend_compare.borrow_mut().cancel_pending();
            }
            let state = InitialLabState::from_document(&self.documents[&story_id]);
            self.ensure_ui_showcase(&story_id, cx);
            self.selected_story_id = story_id;
            self.selected_viewport_id = state.viewport_id;
            self.selected_theme_id = state.theme_id;
            self.selected_motion_id = state.motion_id;
            self.matrix_mode = state.matrix_mode;
            self.matrix_page = 0;
            self.layout_constraints = state.layout_constraints;
            self.save_status = None;
            self.rebuild_derived_state();
            self.refresh_stateful_preview(cx);
            cx.notify();
            self.sync_global_design(cx);
        }
    }

    /// Shareable deep link (`?story=...&prop.<name>=...`) for the selection.
    pub fn deep_link_for_selection(&self) -> String {
        let story = self.selected_story();
        let rendered: Vec<(String, String)> = story
            .props
            .iter()
            .map(|prop| (prop.name.clone(), prop_value_to_query_string(&prop.value)))
            .collect();
        let refs: Vec<(&str, &str)> = rendered
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        encode_lab_deep_link(story.id.as_str(), &refs)
    }

    /// Applies a [`parse_lab_deep_link`] query: selects the story when known
    /// and coerces listed props to the story's declared prop types.
    /// Returns `false` when the query carries no known story.
    pub fn apply_deep_link(&mut self, query: &str, cx: &mut Context<Self>) -> bool {
        let Some(link) = parse_lab_deep_link(query) else {
            return false;
        };
        if !self.has_story(&link.story_id) {
            return false;
        }
        self.select_story(link.story_id.clone(), cx);
        let coerced: Vec<(String, StoryPropValue)> = link
            .props
            .iter()
            .filter_map(|(name, raw)| {
                self.documents
                    .get(&link.story_id)?
                    .story
                    .props
                    .iter()
                    .find(|prop| prop.name == *name)
                    .map(|prop| (name.clone(), coerce_prop_value(&prop.value, raw)))
            })
            .collect();
        for (name, value) in coerced {
            self.set_prop(link.story_id.as_str(), &name, value, cx);
        }
        true
    }

    fn ensure_ui_showcase(&mut self, story_id: &str, cx: &mut Context<Self>) {
        let section = showcase_section_for_story_id(story_id);
        let stale_showcases: Vec<_> = self
            .ui_showcases
            .iter()
            .filter(|(existing_story_id, _)| existing_story_id.as_str() != story_id)
            .map(|(_, showcase)| showcase.clone())
            .collect();
        for showcase in stale_showcases {
            showcase.update(cx, |showcase, _cx| showcase.release_entity_handle());
        }
        self.ui_showcases
            .retain(|existing_story_id, _| existing_story_id.as_str() == story_id);

        if let Some(section) = section
            && !self.ui_showcases.contains_key(story_id)
        {
            let showcase = cx.new(|cx| Showcase::embedded_section(section, cx));
            self.ui_showcases.insert(story_id.to_owned(), showcase);
        }
    }

    /// Creates the one stateful preview needed by the selected story.
    ///
    /// Keeping the cache to a single selected-story entity bounds memory use
    /// while preserving picker input, workflow canvas state, and animation
    /// progress across ordinary parent redraws.
    fn refresh_stateful_preview(&mut self, cx: &mut Context<Self>) {
        self.stateful_preview = match self.selected_story_id.as_str() {
            "ui-kit.color-picker" => {
                let label = text_prop(self.selected_story(), "label", "Color");
                let picker = cx.new(|_| ColorPickerView::new(label, Color::from_hex(0x3b82f6)));
                let picker_id = picker.entity_id();
                cx.observe_release(&picker, move |_, _, cx| {
                    cx.clear_accessible_entity(picker_id);
                })
                .detach();
                Some(StatefulPreview::ColorPicker(picker))
            }
            "ui-kit.animated-qr-code" => {
                let qr = cx.new(|cx| AnimatedQrCode::new("https://sotf.dev/lab", px(48.0), cx));
                let qr_id = qr.entity_id();
                cx.observe_release(&qr, move |_, _, cx| {
                    cx.clear_accessible_entity(qr_id);
                })
                .detach();
                Some(StatefulPreview::AnimatedQrCode(qr))
            }
            "ui-kit.workflow-canvas" => {
                let label = text_prop(self.selected_story(), "label", "Workflow");
                let canvas = cx.new(|cx| WorkflowCanvas::with_graph(sample_workflow_graph(label), cx));
                let canvas_id = canvas.entity_id();
                cx.observe_release(&canvas, move |_, _, cx| {
                    cx.clear_accessible_entity(canvas_id);
                })
                .detach();
                Some(StatefulPreview::WorkflowCanvas(canvas))
            }
            "ui-kit.showcase-component" => {
                Some(StatefulPreview::Showcase(cx.new(|cx| {
                    Showcase::embedded_section(ShowcaseSection::Buttons, cx)
                })))
            }
            _ => None,
        };
    }

    fn retained_stateful_preview(&self, story_id: &str, interactive: bool) -> Option<AnyElement> {
        if !interactive || story_id != self.selected_story_id {
            return None;
        }

        match (story_id, self.stateful_preview.as_ref()) {
            ("ui-kit.color-picker", Some(StatefulPreview::ColorPicker(entity))) => {
                Some(entity.clone().into_any_element())
            }
            ("ui-kit.animated-qr-code", Some(StatefulPreview::AnimatedQrCode(entity))) => {
                Some(entity.clone().into_any_element())
            }
            ("ui-kit.workflow-canvas", Some(StatefulPreview::WorkflowCanvas(entity))) => {
                Some(entity.clone().into_any_element())
            }
            ("ui-kit.showcase-component", Some(StatefulPreview::Showcase(entity))) => {
                Some(entity.clone().into_any_element())
            }
            _ => None,
        }
    }

    #[cfg(all(test, feature = "visual-capture"))]
    pub(super) fn retained_stateful_preview_id(&self) -> Option<u64> {
        self.stateful_preview.as_ref().map(|preview| match preview {
            StatefulPreview::ColorPicker(entity) => entity.entity_id().as_u64(),
            StatefulPreview::AnimatedQrCode(entity) => entity.entity_id().as_u64(),
            StatefulPreview::WorkflowCanvas(entity) => entity.entity_id().as_u64(),
            StatefulPreview::Showcase(entity) => entity.entity_id().as_u64(),
        })
    }

    pub(super) fn set_prop(
        &mut self,
        story_id: &str,
        prop_name: &str,
        value: StoryPropValue,
        cx: &mut Context<Self>,
    ) {
        if self.set_prop_without_notify(story_id, prop_name, value) {
            if story_id == self.selected_story_id {
                self.refresh_stateful_preview(cx);
            }
            cx.notify();
        }
    }

    /// Applies a prop mutation without scheduling a render. This is reserved
    /// for the allocation contract, which samples the mutation separately
    /// from the following render.
    pub(super) fn set_prop_without_notify(
        &mut self,
        story_id: &str,
        prop_name: &str,
        value: StoryPropValue,
    ) -> bool {
        if let Some(doc) = self.ensure_document(story_id) {
            let value_changed = doc
                .story
                .props
                .iter()
                .find(|prop| prop.name == prop_name)
                .is_some_and(|prop| prop.value != value);
            if doc.set_prop_value(prop_name, value).is_ok() {
                self.record_sample("prop-change");
                self.save_status = Some("Unsaved changes".into());
                self.story_revision = self.story_revision.wrapping_add(1);
                if story_id == "audio-kit.backend-compare" && value_changed {
                    self.backend_compare_revision = self.backend_compare_revision.wrapping_add(1);
                }
                return true;
            }
        }
        false
    }

    /// Returns whether the in-UI allocation overlay is enabled.
    pub const fn is_alloc_overlay_enabled(&self) -> bool {
        self.show_alloc_overlay
    }

    /// Enables or disables the in-UI allocation overlay and its sampling.
    pub fn set_alloc_overlay(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.show_alloc_overlay == enabled {
            return;
        }
        self.show_alloc_overlay = enabled;
        if enabled {
            self.alloc_probe.reset();
        } else {
            self.last_render_alloc = gpui_profiler::AllocSnapshot::default();
            self.last_mouse_move_alloc = gpui_profiler::AllocSnapshot::default();
            self.last_sample = None;
        }
        cx.notify();
    }

    /// Toggles the in-UI allocation overlay.
    pub fn toggle_alloc_overlay(&mut self, cx: &mut Context<Self>) {
        self.set_alloc_overlay(!self.show_alloc_overlay, cx);
    }

    #[cfg(feature = "profiler")]
    pub(super) fn enable_allocation_contract_sampling(&mut self) {
        self.alloc_contract_sampling = true;
        self.alloc_probe.reset();
    }

    /// Returns `true` when allocation sampling should collect stats.
    fn alloc_sampling_enabled(&self) -> bool {
        #[cfg(feature = "profiler")]
        if self.alloc_contract_sampling {
            return true;
        }
        self.show_alloc_overlay
    }

    /// Sample allocations and remember the result as the most recent sample
    /// when the allocation overlay (or contract harness) is enabled.
    fn record_sample(&mut self, label: &'static str) -> gpui_profiler::AllocSnapshot {
        if !self.alloc_sampling_enabled() {
            return gpui_profiler::AllocSnapshot::default();
        }
        let delta = self.alloc_probe.sample(label);
        self.last_sample = Some((label, delta));
        delta
    }

    /// Begins a fresh allocation interval after a scheduled render has
    /// settled. The visual allocation contract measures state mutation and
    /// rendering independently.
    #[cfg(feature = "profiler")]
    pub(super) fn reset_allocation_delta(&mut self) {
        self.record_sample("post-render-reset");
    }

    #[cfg(feature = "profiler")]
    pub(super) fn last_allocation_sample(
        &self,
    ) -> Option<(&'static str, gpui_profiler::AllocSnapshot)> {
        self.last_sample
    }

    #[cfg(feature = "profiler")]
    pub(super) fn last_render_allocation_sample(&self) -> gpui_profiler::AllocSnapshot {
        self.last_render_alloc
    }

    pub(super) fn set_viewport(&mut self, viewport_id: impl Into<String>, cx: &mut Context<Self>) {
        self.selected_viewport_id = viewport_id.into();
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_theme(&mut self, theme_id: impl Into<String>, cx: &mut Context<Self>) {
        self.selected_theme_id = theme_id.into();
        self.mark_layout_state_dirty(cx);
        self.sync_global_design(cx);
    }

    /// Publish the selected theme's design language as the app-global design
    /// system so embedded showcases and components without an explicit
    /// override follow the Design selector (mirrors `MiniApp` design switching).
    /// Preview stories with an explicit `.design()` are unaffected, as are
    /// matrix cells, which carry their own per-cell theme.
    fn sync_global_design(&self, cx: &mut App) {
        let design = design_for_theme_preset(self.selected_theme_preset());
        if cx
            .try_global::<DesignSystemState>()
            .is_some_and(|state| state.system.language == design.language)
        {
            return;
        }
        cx.set_global(DesignSystemState { system: design });
        cx.refresh_windows();
    }

    pub(super) fn set_motion(&mut self, motion_id: impl Into<String>, cx: &mut Context<Self>) {
        self.selected_motion_id = motion_id.into();
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_sizing(&mut self, sizing: PreviewSizing, cx: &mut Context<Self>) {
        self.layout_constraints.sizing = sizing;
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_min_width(&mut self, width: f64, cx: &mut Context<Self>) {
        self.layout_constraints.min_width = clamp_f32(width, 160.0, 1600.0);
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_min_height(&mut self, height: f64, cx: &mut Context<Self>) {
        self.layout_constraints.min_height = clamp_f32(height, 120.0, 1200.0);
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_aspect_ratio(&mut self, aspect_ratio: f64, cx: &mut Context<Self>) {
        self.layout_constraints.aspect_ratio = clamp_f32(aspect_ratio, 0.5, 3.0);
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_padding(&mut self, padding: f64, cx: &mut Context<Self>) {
        self.layout_constraints.padding = clamp_f32(padding, 0.0, 80.0);
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_horizontal_align(
        &mut self,
        align: PreviewAlign,
        cx: &mut Context<Self>,
    ) {
        self.layout_constraints.horizontal_align = align;
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_vertical_align(
        &mut self,
        align: PreviewAlign,
        cx: &mut Context<Self>,
    ) {
        self.layout_constraints.vertical_align = align;
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_overflow(
        &mut self,
        overflow: PreviewOverflow,
        cx: &mut Context<Self>,
    ) {
        self.layout_constraints.overflow = overflow;
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_surface(&mut self, surface: PreviewSurface, cx: &mut Context<Self>) {
        self.layout_constraints.surface = surface;
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_gap(&mut self, gap: f64, cx: &mut Context<Self>) {
        self.layout_constraints.gap = clamp_f32(gap, 0.0, 80.0);
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_layout_border(&mut self, border: bool, cx: &mut Context<Self>) {
        self.layout_constraints.border = border;
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn toggle_matrix(&mut self, cx: &mut Context<Self>) {
        self.matrix_mode = !self.matrix_mode;
        if self.matrix_mode {
            // Land on the page containing the currently selected viewport/theme cell.
            let selected_cell_index = self
                .cached_matrix
                .cells
                .iter()
                .position(|cell| {
                    cell.viewport.id == self.selected_viewport_id
                        && cell.theme.id == self.selected_theme_id
                })
                .unwrap_or(0);
            self.matrix_page = selected_cell_index / MATRIX_PAGE_SIZE;
        }
        self.mark_layout_state_dirty(cx);
    }

    pub(super) fn set_matrix_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let (_, _, clamped_page, _) =
            matrix_page_window(page, self.cached_matrix.cells.len(), MATRIX_PAGE_SIZE);
        if self.matrix_page != clamped_page {
            self.matrix_page = clamped_page;
            cx.notify();
        }
    }

    pub(super) fn next_matrix_page(&mut self, cx: &mut Context<Self>) {
        self.set_matrix_page(self.matrix_page.saturating_add(1), cx);
    }

    pub(super) fn prev_matrix_page(&mut self, cx: &mut Context<Self>) {
        self.set_matrix_page(self.matrix_page.saturating_sub(1), cx);
    }

    fn mark_layout_state_dirty(&mut self, cx: &mut Context<Self>) {
        self.layout_state_dirty = true;
        self.save_status = Some("Unsaved changes".into());
        cx.notify();
    }

    pub(super) fn sync_layout_state(&mut self) {
        if !self.layout_state_dirty {
            return;
        }

        if let Some(doc) = self.documents.get_mut(&self.selected_story_id) {
            doc.layout = json!({
                "viewport": self.selected_viewport_id,
                "theme": self.selected_theme_id,
                "motion": self.selected_motion_id,
                "matrix": self.matrix_mode,
                "constraints": self.layout_constraints.as_json(),
                "builder": self.layout_constraints.builder_json(),
            });
        }
        self.save_status = Some("Unsaved changes".into());
        self.layout_state_dirty = false;
    }

    pub(super) fn save_selected(&mut self) {
        self.sync_layout_state();
        let result = self.try_save_selected();
        self.save_status = Some(match result {
            Ok(path) => format!("Saved {}", path.display()).into(),
            Err(err) => format!("Save failed: {err}").into(),
        });
    }

    pub(super) fn try_save_selected(&self) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.stories_dir)
            .with_context(|| format!("create {}", self.stories_dir.display()))?;
        let path = self
            .stories_dir
            .join(story_file_name(&self.selected_story_id));
        let legacy_path = self
            .stories_dir
            .join(legacy_story_file_name(&self.selected_story_id));
        if path != legacy_path && !path.exists() && legacy_path.exists() {
            let legacy_document = StoryDocument::load_story_json(&legacy_path)?;
            if legacy_document.story.id == self.selected_story_id {
                std::fs::rename(&legacy_path, &path).with_context(|| {
                    format!(
                        "migrate legacy story file {} to {}",
                        legacy_path.display(),
                        path.display()
                    )
                })?;
            }
        }
        self.selected_document().save_story_json(&path)?;
        Ok(path)
    }

    pub(super) fn reload_documents(&mut self, cx: &mut Context<Self>) {
        match load_story_documents(&self.stories_dir) {
            Ok(docs) => {
                let selected_reloaded = docs
                    .iter()
                    .any(|doc| doc.story.id == self.selected_story_id);
                for doc in docs {
                    self.documents.insert(doc.story.id.clone(), doc);
                }
                self.rebuild_derived_state();
                self.rebuild_sidebar_labels();
                if selected_reloaded {
                    self.restore_selected_document_state();
                    self.refresh_stateful_preview(cx);
                    self.sync_global_design(cx);
                }
                self.save_status = Some("Reloaded story JSON".into());
            }
            Err(err) => {
                self.save_status = Some(format!("Reload failed: {err}").into());
            }
        }
        cx.notify();
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let mut list = div().flex().flex_col().gap_1();

        // Window the list around the selection so a large registry does not
        // rebuild every row (and its click closures) on each frame.
        let selected_index = self
            .story_ids
            .iter()
            .position(|story_id| *story_id == self.selected_story_id)
            .unwrap_or(0);
        let (window_start, window_end) =
            sidebar_window(selected_index, self.story_ids.len(), SIDEBAR_RENDER_WINDOW);

        for story_id in &self.story_ids[window_start..window_end] {
            let selected = *story_id == self.selected_story_id;
            let story_id_for_click = story_id.clone();
            let label = self
                .sidebar_labels
                .get(story_id)
                .cloned()
                .unwrap_or_else(|| SharedString::new(story_id.clone()));
            let entity = self.entity.clone();
            list = list.child(
                Button::new(lab_id(&["story", story_id]), label)
                    .variant(if selected {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .full_width(true)
                    .on_click(move |_window, cx| {
                        entity.update(cx, |this, cx| {
                            this.select_story(story_id_for_click.clone(), cx);
                        });
                    }),
            );
        }

        if window_end - window_start < self.story_ids.len() {
            list = list.child(
                Text::new(format!(
                    "Showing {}-{} of {} stories",
                    window_start + 1,
                    window_end,
                    self.story_ids.len()
                ))
                .muted(true),
            );
        }

        div()
            .w(px(300.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .bg(theme.surface)
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Heading::h3("Component Lab"))
                    .child(Text::new(format!("{} stories", self.registry.len())).muted(true)),
            )
            .child(
                div()
                    .id(lab_id(&["story-list"]))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(list),
            )
            .child(self.render_token_status(cx))
            .into_any_element()
    }

    pub(super) fn render_token_status(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let token_label = if self.token_paths.is_empty() {
            "No token JSON watched".to_string()
        } else {
            format!("Watching {} token file(s)", self.token_paths.len())
        };
        let live_label = if self.live_preview {
            "Live preview on"
        } else {
            "Live preview off"
        };
        div()
            .mt_auto()
            .p_3()
            .rounded_md()
            .bg(theme.surface_hover)
            .border_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                Text::new(live_label)
                    .size(TextSize::Xs)
                    .color(theme.text_secondary),
            )
            .child(Text::new(token_label).size(TextSize::Xs).muted(true))
            .when_some(self.live_status.clone(), |el, status| {
                el.child(
                    Text::new(status)
                        .size(TextSize::Xs)
                        .color(theme.text_secondary),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let entity = self.entity.clone();
        let story = self.selected_story();
        let viewport = self.selected_viewport();
        let theme_preset = self.selected_theme_preset();

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .pb_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Heading::h2(story.title.clone()))
                    .child(
                        Text::new(format!(
                            "{} | {} x {} | {}",
                            story.crate_name,
                            viewport.width.round(),
                            viewport.height.round(),
                            theme_preset.label
                        ))
                        .size(TextSize::Sm)
                        .color(theme.text_secondary),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(
                            "lab-toggle-matrix",
                            if self.matrix_mode {
                                "Preview"
                            } else {
                                "Matrix"
                            },
                        )
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .on_click(move |_window, cx| {
                            entity.update(cx, ComponentLab::toggle_matrix);
                        }),
                    )
                    .child({
                        let entity = self.entity.clone();
                        Button::new("lab-reload", "Reload")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(move |_window, cx| {
                                entity.update(cx, ComponentLab::reload_documents);
                            })
                    })
                    .child({
                        let entity = self.entity.clone();
                        Button::new("lab-save", "Save")
                            .variant(ButtonVariant::Primary)
                            .size(ButtonSize::Sm)
                            .on_click(move |_window, cx| {
                                entity.update(cx, |this, _| this.save_selected());
                            })
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_controls_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let story = self.selected_story();

        let mut props = div().flex().flex_col().gap_3();
        for prop in &story.props {
            props = props.child(self.render_prop_editor(story, prop, cx));
        }

        div()
            .w(px(340.0))
            .h_full()
            .id(lab_id(&["controls-panel"]))
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_5()
            .p_4()
            .bg(theme.surface)
            .border_l_1()
            .border_color(theme.border)
            .child(self.render_story_metadata(story, cx))
            .child(self.render_story_renderer(story, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Heading::h3("Props"))
                    .child(
                        Text::new(story.description.clone())
                            .size(TextSize::Sm)
                            .muted(true),
                    ),
            )
            .child(props)
            .child(self.render_layout_controls(cx))
            .when_some(self.save_status.clone(), |el, status| {
                el.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(theme.surface_hover)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            Text::new(status)
                                .size(TextSize::Xs)
                                .color(theme.text_secondary),
                        ),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_story_renderer(
        &self,
        story: &ComponentStory,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let mut rows = div().flex().flex_col().gap_2();

        if let Some(renderer) = self.renderers.renderer(&story.id) {
            for (label, value) in [
                ("Kind", renderer.kind.label().to_string()),
                ("Interactive", renderer.interactive.to_string()),
                ("Matrix", renderer.matrix_preview.to_string()),
            ] {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(Text::new(label).size(TextSize::Xs).color(theme.text_muted))
                        .child(
                            Text::new(value)
                                .size(TextSize::Xs)
                                .weight(TextWeight::Medium)
                                .color(theme.text_secondary),
                        ),
                );
            }
        } else {
            rows = rows.child(
                Text::new("No interactive renderer registered")
                    .size(TextSize::Xs)
                    .color(theme.text_secondary),
            );
        }

        div()
            .p_3()
            .rounded_md()
            .bg(theme.surface_hover)
            .border_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap_2()
            .child(Heading::h3("Renderer"))
            .child(rows)
            .into_any_element()
    }

    pub(super) fn render_story_metadata(
        &self,
        story: &ComponentStory,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let mut rows = div().flex().flex_col().gap_2();
        for item in &story.metadata {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        Text::new(item.label.clone())
                            .size(TextSize::Xs)
                            .color(theme.text_muted),
                    )
                    .child(
                        Text::new(item.value.clone())
                            .size(TextSize::Xs)
                            .weight(TextWeight::Medium)
                            .color(theme.text_secondary),
                    ),
            );
        }

        div()
            .p_3()
            .rounded_md()
            .bg(theme.surface_hover)
            .border_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap_2()
            .child(Heading::h3("Metadata"))
            .child(rows)
            .into_any_element()
    }

    pub(super) fn render_prop_editor(
        &self,
        story: &ComponentStory,
        prop: &StoryProp,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let cached = self
            .prop_strings
            .get(&(story.id.clone(), prop.name.clone()))
            .cloned()
            .unwrap_or_else(|| CachedPropStrings {
                story_id: SharedString::new(story.id.clone()),
                name: SharedString::new(prop.name.clone()),
                label: SharedString::new(prop.label.clone()),
                options: prop
                    .options
                    .iter()
                    .map(|option| (option.clone(), SharedString::new(option.clone())))
                    .collect(),
            });
        let story_id = cached.story_id.clone();
        let prop_name = cached.name.clone();
        let prop_label = cached.label.clone();
        let entity = self.entity.clone();

        let control = match &prop.value {
            StoryPropValue::Bool(value) => {
                let story_id = story_id.clone();
                let prop_name = prop_name.clone();
                Toggle::new(lab_id(&["prop-bool", &story.id, &prop.name]))
                    .checked(*value)
                    .label(if *value { "On" } else { "Off" })
                    .size(ToggleSize::Sm)
                    .style(ToggleStyle::Sliding)
                    .on_change(move |checked, _window, cx| {
                        entity.update(cx, |this, cx| {
                            this.set_prop(
                                story_id.as_str(),
                                prop_name.as_str(),
                                StoryPropValue::Bool(checked),
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            }
            StoryPropValue::Number(value) => {
                let story_id = story_id.clone();
                let prop_name = prop_name.clone();
                NumberInput::new(lab_id(&["prop-number", &story.id, &prop.name]))
                    .value(*value)
                    .step(number_step(&prop.name))
                    .decimals(2)
                    .width(150.0)
                    .size(NumberInputSize::Sm)
                    .on_change(move |number, _window, cx| {
                        entity.update(cx, |this, cx| {
                            this.set_prop(
                                story_id.as_str(),
                                prop_name.as_str(),
                                StoryPropValue::Number(number),
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            }
            StoryPropValue::Text(value) | StoryPropValue::Color(value) => {
                let current_value = value.clone();
                let is_color = matches!(prop.value, StoryPropValue::Color(_));
                let story_id = story_id.clone();
                let prop_name = prop_name.clone();
                Input::new(lab_id(&["prop-text", &story.id, &prop.name]))
                    .value(current_value)
                    .size(InputSize::Sm)
                    .placeholder(prop_label)
                    .on_text_change(move |text, _window, cx| {
                        entity.update(cx, |this, cx| {
                            let value = if is_color {
                                StoryPropValue::Color(SharedString::new(text))
                            } else {
                                StoryPropValue::Text(SharedString::new(text))
                            };
                            this.set_prop(story_id.as_str(), prop_name.as_str(), value, cx);
                        });
                    })
                    .into_any_element()
            }
            StoryPropValue::Choice(value) => {
                let mut row = div().flex().flex_wrap().gap_1();
                for option in &prop.options {
                    let option_label = cached.option_label(option);
                    let story_id = story_id.clone();
                    let prop_name = prop_name.clone();
                    let entity = self.entity.clone();
                    row = row.child(
                        Button::new(
                            lab_id(&["prop-choice", &story.id, &prop.name, option]),
                            option_label.clone(),
                        )
                        .variant(if option == value {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .size(ButtonSize::Xs)
                        .on_click(move |_window, cx| {
                            entity.update(cx, |this, cx| {
                                this.set_prop(
                                    story_id.as_str(),
                                    prop_name.as_str(),
                                    StoryPropValue::Choice(option_label.clone()),
                                    cx,
                                );
                            });
                        }),
                    );
                }
                row.into_any_element()
            }
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Text::new(prop.label.clone())
                            .size(TextSize::Sm)
                            .weight(TextWeight::Medium),
                    )
                    .child(
                        Text::new(prop_value_label(&prop.value))
                            .size(TextSize::Xs)
                            .color(theme.text_muted),
                    ),
            )
            .child(control)
            .into_any_element()
    }

    pub(super) fn render_layout_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let story = self.selected_story();

        let mut viewport_row = div().flex().flex_wrap().gap_1();
        for viewport in &story.viewports {
            let viewport_id = viewport.id.clone();
            let entity = self.entity.clone();
            viewport_row = viewport_row.child(
                Button::new(lab_id(&["viewport", &viewport.id]), viewport.label.clone())
                    .variant(if viewport.id == self.selected_viewport_id {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Xs)
                    .on_click(move |_window, cx| {
                        entity.update(cx, |this, cx| this.set_viewport(viewport_id.clone(), cx));
                    }),
            );
        }

        let mut theme_row = div().flex().flex_wrap().gap_1();
        for theme_preset in &story.themes {
            let theme_id = theme_preset.id.clone();
            let entity = self.entity.clone();
            theme_row = theme_row.child(
                Button::new(
                    lab_id(&["theme", &theme_preset.id]),
                    theme_preset.label.clone(),
                )
                .variant(if theme_preset.id == self.selected_theme_id {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .size(ButtonSize::Xs)
                .on_click(move |_window, cx| {
                    entity.update(cx, |this, cx| this.set_theme(theme_id.clone(), cx));
                }),
            );
        }

        let mut motion_row = div().flex().flex_wrap().gap_1();
        for motion in &story.motions {
            let motion_id = motion.id.clone();
            let entity = self.entity.clone();
            motion_row = motion_row.child(
                Button::new(lab_id(&["motion", &motion.id]), motion.label.clone())
                    .variant(if motion.id == self.selected_motion_id {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Xs)
                    .on_click(move |_window, cx| {
                        entity.update(cx, |this, cx| this.set_motion(motion_id.clone(), cx));
                    }),
            );
        }

        let mut sizing_row = div().flex().flex_wrap().gap_1();
        for sizing in PreviewSizing::ALL {
            let entity = self.entity.clone();
            sizing_row = sizing_row.child(
                Button::new(lab_id(&["layout-sizing", sizing.as_str()]), sizing.label())
                    .variant(if sizing == self.layout_constraints.sizing {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Xs)
                    .on_click(move |_window, cx| {
                        entity.update(cx, |this, cx| this.set_layout_sizing(sizing, cx));
                    }),
            );
        }

        let mut horizontal_align_row = div().flex().flex_wrap().gap_1();
        for align in PreviewAlign::ALL {
            let entity = self.entity.clone();
            horizontal_align_row = horizontal_align_row.child(
                Button::new(lab_id(&["layout-h-align", align.as_str()]), align.label())
                    .variant(if align == self.layout_constraints.horizontal_align {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Xs)
                    .on_click(move |_window, cx| {
                        entity.update(cx, |this, cx| this.set_layout_horizontal_align(align, cx));
                    }),
            );
        }

        let mut vertical_align_row = div().flex().flex_wrap().gap_1();
        for align in PreviewAlign::ALL {
            let entity = self.entity.clone();
            vertical_align_row = vertical_align_row.child(
                Button::new(lab_id(&["layout-v-align", align.as_str()]), align.label())
                    .variant(if align == self.layout_constraints.vertical_align {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Xs)
                    .on_click(move |_window, cx| {
                        entity.update(cx, |this, cx| this.set_layout_vertical_align(align, cx));
                    }),
            );
        }

        let mut overflow_row = div().flex().flex_wrap().gap_1();
        for overflow in PreviewOverflow::ALL {
            let entity = self.entity.clone();
            overflow_row = overflow_row.child(
                Button::new(
                    lab_id(&["layout-overflow", overflow.as_str()]),
                    overflow.label(),
                )
                .variant(if overflow == self.layout_constraints.overflow {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .size(ButtonSize::Xs)
                .on_click(move |_window, cx| {
                    entity.update(cx, |this, cx| this.set_layout_overflow(overflow, cx));
                }),
            );
        }

        let mut surface_row = div().flex().flex_wrap().gap_1();
        for surface in PreviewSurface::ALL {
            let entity = self.entity.clone();
            surface_row = surface_row.child(
                Button::new(
                    lab_id(&["layout-surface", surface.as_str()]),
                    surface.label(),
                )
                .variant(if surface == self.layout_constraints.surface {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .size(ButtonSize::Xs)
                .on_click(move |_window, cx| {
                    entity.update(cx, |this, cx| this.set_layout_surface(surface, cx));
                }),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt_4()
            .border_t_1()
            .border_color(theme.border)
            .child(Heading::h3("Layout"))
            .child(
                Text::new("Viewport")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(viewport_row)
            .child(
                Text::new("Design")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(theme_row)
            .child(
                Text::new("Motion")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(motion_row)
            .child(
                Text::new("Sizing")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(sizing_row)
            .child(
                Text::new("Horizontal Align")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(horizontal_align_row)
            .child(
                Text::new("Vertical Align")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(vertical_align_row)
            .child(
                Text::new("Overflow")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(overflow_row)
            .child(
                Text::new("Surface")
                    .size(TextSize::Sm)
                    .weight(TextWeight::Medium),
            )
            .child(surface_row)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        NumberInput::new("layout-min-width")
                            .label("Min W")
                            .value(f64::from(self.layout_constraints.min_width))
                            .range(160.0, 1600.0)
                            .step(20.0)
                            .decimals(0)
                            .unit("px")
                            .width(104.0)
                            .size(NumberInputSize::Sm)
                            .on_change({
                                let entity = self.entity.clone();
                                move |value, _window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.set_layout_min_width(value, cx);
                                    });
                                }
                            }),
                    )
                    .child(
                        NumberInput::new("layout-min-height")
                            .label("Min H")
                            .value(f64::from(self.layout_constraints.min_height))
                            .range(120.0, 1200.0)
                            .step(20.0)
                            .decimals(0)
                            .unit("px")
                            .width(104.0)
                            .size(NumberInputSize::Sm)
                            .on_change({
                                let entity = self.entity.clone();
                                move |value, _window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.set_layout_min_height(value, cx);
                                    });
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        NumberInput::new("layout-aspect-ratio")
                            .label("Ratio")
                            .value(f64::from(self.layout_constraints.aspect_ratio))
                            .range(0.5, 3.0)
                            .step(0.1)
                            .decimals(2)
                            .width(104.0)
                            .size(NumberInputSize::Sm)
                            .on_change({
                                let entity = self.entity.clone();
                                move |value, _window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.set_layout_aspect_ratio(value, cx);
                                    });
                                }
                            }),
                    )
                    .child(
                        NumberInput::new("layout-padding")
                            .label("Padding")
                            .value(f64::from(self.layout_constraints.padding))
                            .range(0.0, 80.0)
                            .step(4.0)
                            .decimals(0)
                            .unit("px")
                            .width(104.0)
                            .size(NumberInputSize::Sm)
                            .on_change({
                                let entity = self.entity.clone();
                                move |value, _window, cx| {
                                    entity
                                        .update(cx, |this, cx| this.set_layout_padding(value, cx));
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        NumberInput::new("layout-gap")
                            .label("Gap")
                            .value(f64::from(self.layout_constraints.gap))
                            .range(0.0, 80.0)
                            .step(4.0)
                            .decimals(0)
                            .unit("px")
                            .width(104.0)
                            .size(NumberInputSize::Sm)
                            .on_change({
                                let entity = self.entity.clone();
                                move |value, _window, cx| {
                                    entity.update(cx, |this, cx| this.set_layout_gap(value, cx));
                                }
                            }),
                    )
                    .child(
                        Toggle::new("layout-border")
                            .checked(self.layout_constraints.border)
                            .label("Border")
                            .size(ToggleSize::Sm)
                            .on_change({
                                let entity = self.entity.clone();
                                move |checked, _window, cx| {
                                    entity
                                        .update(cx, |this, cx| this.set_layout_border(checked, cx));
                                }
                            }),
                    ),
            )
            .child(
                Toggle::new("matrix-mode")
                    .checked(self.matrix_mode)
                    .label("Responsive matrix")
                    .size(ToggleSize::Sm)
                    .on_change({
                        let entity = self.entity.clone();
                        move |_checked, _window, cx| {
                            entity.update(cx, ComponentLab::toggle_matrix);
                        }
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_preview_area(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.matrix_mode {
            self.render_matrix(cx)
        } else {
            self.render_single_preview(cx)
        }
    }

    pub(super) fn render_single_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let story = self.selected_story();
        let viewport = self.selected_viewport();
        let theme_preset = self.selected_theme_preset();
        let motion_preset = self.selected_motion_preset();
        let preview_design = design_for_theme_preset(theme_preset);
        let constraints = self.layout_constraints;
        let (frame_width, frame_height) = constraints.frame_dimensions(viewport);
        let scope = story.id.as_str();

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .w(px(frame_width))
                    .h(px(frame_height))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .rounded_md()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .py_2()
                            .bg(theme.surface)
                            .border_b_1()
                            .border_color(theme.border)
                            .child(
                                Text::new(format!("{} preview", viewport.label)).size(TextSize::Xs),
                            )
                            .child(
                                Text::new(format!(
                                    "{} / {} / {}",
                                    theme_preset.label,
                                    motion_preset.label,
                                    constraints.sizing.label()
                                ))
                                .size(TextSize::Xs)
                                .muted(true),
                            ),
                    )
                    .child(
                        apply_preview_builder_style(
                            div()
                                .id("lab-preview-builder-surface")
                                .flex_1()
                                .flex()
                                .gap(px(constraints.gap)),
                            constraints,
                            theme,
                        )
                        .p(px(constraints.padding))
                        .child(self.render_story_preview(
                            story,
                            scope,
                            true,
                            preview_design,
                            cx,
                        )),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_matrix(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let story = self.selected_story();
        let motion_preset = self.selected_motion_preset();
        let matrix = &self.cached_matrix;
        let (start, end, current_page, total_pages) =
            matrix_page_window(self.matrix_page, matrix.cells.len(), MATRIX_PAGE_SIZE);

        let mut grid = div().flex().flex_wrap().gap_3().items_start();
        for (offset, cell) in matrix.cells[start..end].iter().enumerate() {
            let index = start + offset;
            let scope = matrix_cell_scope(index);
            let preview_design = design_for_theme_preset(&cell.theme);
            grid = grid.child(
                div()
                    .w(px(260.0))
                    .h(px(210.0))
                    .flex()
                    .flex_col()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .rounded_md()
                    .overflow_hidden()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .bg(theme.surface)
                            .border_b_1()
                            .border_color(theme.border)
                            .child(
                                Text::new(format!(
                                    "{} / {} x {}",
                                    cell.viewport.label,
                                    cell.viewport.width.round(),
                                    cell.viewport.height.round()
                                ))
                                .size(TextSize::Xs),
                            )
                            .child(
                                Text::new(cell.theme.label.clone())
                                    .size(TextSize::Xs)
                                    .muted(true),
                            )
                            .child(
                                Text::new(motion_preset.label.clone())
                                    .size(TextSize::Xs)
                                    .muted(true),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .p_3()
                            .child(self.render_story_preview(
                                story,
                                scope.as_ref(),
                                false,
                                preview_design,
                                cx,
                            )),
                    ),
            );
        }

        let mut container = div().size_full().flex().flex_col().gap_4().p_6();
        if total_pages > 1 {
            let entity_prev = self.entity.clone();
            let entity_next = self.entity.clone();
            container = container.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        Text::new(format!(
                            "Showing {}-{} of {} matrix cells (page {} / {})",
                            start + 1,
                            end,
                            matrix.cells.len(),
                            current_page + 1,
                            total_pages,
                        ))
                        .size(TextSize::Xs)
                        .muted(true),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("lab-matrix-prev", "Prev")
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .disabled(current_page == 0)
                                    .on_click(move |_window, cx| {
                                        entity_prev.update(cx, ComponentLab::prev_matrix_page);
                                    }),
                            )
                            .child(
                                Button::new("lab-matrix-next", "Next")
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .disabled(current_page + 1 >= total_pages)
                                    .on_click(move |_window, cx| {
                                        entity_next.update(cx, ComponentLab::next_matrix_page);
                                    }),
                            ),
                    ),
            );
        }

        container
            .child(
                div()
                    .id(lab_id(&["matrix-grid"]))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(grid),
            )
            .into_any_element()
    }

    pub(super) fn render_story_preview(
        &self,
        story: &ComponentStory,
        scope: &str,
        interactive: bool,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = story_preview_kind(
            story.id.as_str(),
            ui_kit_exported_component_story_id(story.id.as_str()),
            self.ui_showcases.contains_key(story.id.as_str()),
            self.renderers.contains(story.id.as_str()),
        );
        match kind {
            StoryPreviewKind::Button => {
                self.render_button_story(story, scope, interactive, design, cx)
            }
            StoryPreviewKind::Form => self.render_form_story(story, scope, interactive, design, cx),
            StoryPreviewKind::Status => self.render_status_story(story, scope, design, cx),
            StoryPreviewKind::Navigation => self.render_navigation_story(story, scope, design, cx),
            StoryPreviewKind::Feedback => self.render_feedback_story(story, scope, design, cx),
            StoryPreviewKind::Card => self.render_card_story(story, scope, design, cx),
            StoryPreviewKind::ExportedUiKit => {
                self.render_exported_ui_kit_component_story(story, scope, interactive, design, cx)
            }
            StoryPreviewKind::Showcase => self.render_ui_kit_showcase_story(story, scope, cx),
            StoryPreviewKind::Potentiometer => {
                self.render_potentiometer_story(story, scope, interactive, design, cx)
            }
            StoryPreviewKind::VerticalSlider => {
                self.render_vertical_slider_story(story, scope, interactive, design, cx)
            }
            StoryPreviewKind::VolumeKnob => {
                self.render_volume_knob_story(story, scope, interactive, design, cx)
            }
            StoryPreviewKind::Meter => self.render_meter_story(story, scope, design, cx),
            StoryPreviewKind::HorizontalMeter => {
                self.render_horizontal_meter_story(story, scope, design, cx)
            }
            StoryPreviewKind::Spectrum => self.render_spectrum_story(story, scope, design, cx),
            StoryPreviewKind::SpectrumAxis => {
                self.render_spectrum_axis_story(story, scope, design, cx)
            }
            StoryPreviewKind::BackendCompare => {
                self.render_backend_compare_story(story, scope, design, cx)
            }
            StoryPreviewKind::Line => self.render_line_chart_story(story, scope, design, cx),
            StoryPreviewKind::Bar => self.render_bar_chart_story(story, scope, design, cx),
            StoryPreviewKind::Scatter => self.render_scatter_chart_story(story, scope, design, cx),
            StoryPreviewKind::Area => self.render_area_chart_story(story, scope, design, cx),
            StoryPreviewKind::Heatmap => self.render_heatmap_chart_story(story, scope, design, cx),
            StoryPreviewKind::Contour => self.render_contour_chart_story(story, scope, design, cx),
            StoryPreviewKind::Isoline => self.render_isoline_chart_story(story, scope, design, cx),
            StoryPreviewKind::Pie => self.render_pie_chart_story(story, scope, design, cx),
            StoryPreviewKind::Donut => self.render_donut_chart_story(story, scope, design, cx),
            StoryPreviewKind::Boxplot => self.render_boxplot_chart_story(story, scope, design, cx),
            StoryPreviewKind::Treemap => self.render_treemap_chart_story(story, scope, design, cx),
            StoryPreviewKind::Surface3d => {
                self.render_surface3d_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::MeshPlot => self.render_mesh_plot_story(story, scope, design, cx),
            StoryPreviewKind::Histogram => {
                self.render_histogram_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::Violin => self.render_violin_chart_story(story, scope, design, cx),
            StoryPreviewKind::Ridgeline => {
                self.render_ridgeline_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::Hexbin => self.render_hexbin_chart_story(story, scope, design, cx),
            StoryPreviewKind::DensityContour => {
                self.render_density_contour_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::Voronoi => self.render_voronoi_chart_story(story, scope, design, cx),
            StoryPreviewKind::Sankey => self.render_sankey_chart_story(story, scope, design, cx),
            StoryPreviewKind::Chord => self.render_chord_chart_story(story, scope, design, cx),
            StoryPreviewKind::Network => self.render_network_chart_story(story, scope, design, cx),
            StoryPreviewKind::Sunburst => {
                self.render_sunburst_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::Icicle => self.render_icicle_chart_story(story, scope, design, cx),
            StoryPreviewKind::Pack => self.render_pack_chart_story(story, scope, design, cx),
            StoryPreviewKind::Tree => self.render_tree_chart_story(story, scope, design, cx),
            StoryPreviewKind::Dendrogram => {
                self.render_dendrogram_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::Polar => self.render_polar_chart_story(story, scope, design, cx),
            StoryPreviewKind::Radar => self.render_radar_chart_story(story, scope, design, cx),
            StoryPreviewKind::Choropleth => {
                self.render_choropleth_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::ScatterGeo => {
                self.render_scatter_geo_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::Line3d => self.render_line3d_chart_story(story, scope, design, cx),
            StoryPreviewKind::Scatter3d => {
                self.render_scatter3d_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::SurfaceIsometric => {
                self.render_surface_isometric_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::FacetGrid => {
                self.render_facet_grid_chart_story(story, scope, design, cx)
            }
            StoryPreviewKind::BodePlot => self.render_bode_plot_chart_story(story, scope, cx),
            StoryPreviewKind::CsdWaterfall => {
                self.render_csd_waterfall_chart_story(story, scope, cx)
            }
            StoryPreviewKind::WaveletDecay => {
                self.render_wavelet_decay_chart_story(story, scope, cx)
            }
            StoryPreviewKind::CampbellDiagram => {
                self.render_campbell_diagram_chart_story(story, scope, cx)
            }
            StoryPreviewKind::DirectivitySonogram => {
                self.render_directivity_sonogram_chart_story(story, scope, cx)
            }
            StoryPreviewKind::MultiTierOverlay => {
                self.render_multi_tier_overlay_chart_story(story, scope, cx)
            }
            StoryPreviewKind::RendererFallback => div()
                .child(
                    Text::new("Renderer metadata exists, but no preview handler is wired")
                        .muted(true),
                )
                .into_any_element(),
            StoryPreviewKind::Missing => div()
                .child(Text::new("No renderer registered").muted(true))
                .into_any_element(),
        }
    }

    pub(super) fn render_exported_ui_kit_component_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        interactive: bool,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let props = ExportedStoryProps {
            label: text_prop(story, "label", story.title.as_str()),
            value: number_prop(story, "value", 0.64).clamp(0.0, 1.0),
            disabled: bool_prop(story, "disabled", false),
            selected: bool_prop(story, "selected", true),
            open: bool_prop(story, "open", true),
            variant_name: choice_prop(story, "variant", "default").to_string(),
        };
        let story_id = story.id.as_str();
        let element = match exported_story_family(story_id) {
            ExportedStoryFamily::Feedback => {
                Self::render_exported_feedback_story(story_id, &props, scope, &design)
            }
            ExportedStoryFamily::Input => self.render_exported_input_story(
                story_id,
                &props,
                scope,
                design.clone(),
                interactive,
                cx,
            ),
            ExportedStoryFamily::Display => self.render_exported_display_story(
                story_id,
                &props,
                scope,
                design.clone(),
                interactive,
                cx,
            ),
            ExportedStoryFamily::Navigation => self.render_exported_navigation_story(
                story_id,
                &props,
                scope,
                design,
                interactive,
                cx,
            ),
            ExportedStoryFamily::Unknown => div()
                .child(Text::new("No exported component renderer registered").muted(true))
                .into_any_element(),
        };

        div()
            .max_w_full()
            .flex()
            .items_center()
            .justify_center()
            .child(element)
            .into_any_element()
    }

    fn render_exported_feedback_story(
        story_id: &str,
        props: &ExportedStoryProps,
        scope: &str,
        design: &Arc<DesignSystem>,
    ) -> AnyElement {
        let label = props.label.clone();
        let disabled = props.disabled;
        let selected = props.selected;
        let open = props.open;
        let variant_name = props.variant_name.clone();
        let scoped = |name: &str| lab_id(&[name, scope]);
        match story_id {
            "ui-kit.button-set" => ButtonSet::new(scoped("button-set"))
                .options(vec![
                    ButtonSetOption::new("mix", "Mix"),
                    ButtonSetOption::new("edit", "Edit"),
                    ButtonSetOption::new("ship", "Ship"),
                ])
                .selected("edit")
                .disabled(disabled)
                .design(design.clone())
                .into_any_element(),
            "ui-kit.icon-button" => IconButton::new(scoped("icon-button"), "✦")
                .variant(icon_button_variant(&variant_name))
                .size(IconButtonSize::Lg)
                .selected(selected)
                .disabled(disabled)
                .design(design.clone())
                .aria_label(label)
                .into_any_element(),
            "ui-kit.alert" => Alert::new(scoped("alert"), label)
                .title("Alert")
                .variant(alert_variant(&variant_name))
                .closeable(open)
                .design(design.clone())
                .into_any_element(),
            "ui-kit.inline-alert" => InlineAlert::new(label)
                .variant(alert_variant(&variant_name))
                .design(design.clone())
                .into_any_element(),
            "ui-kit.toast" => Toast::new(scoped("toast"), label)
                .title("Toast")
                .variant(toast_variant(&variant_name))
                .closeable(open)
                .design(design.clone())
                .into_any_element(),
            "ui-kit.toast-container" => div()
                .relative()
                .w(px(360.0))
                .h(px(160.0))
                .child(
                    ToastContainer::new(ToastPosition::TopRight)
                        .design(design.clone())
                        .toast(Toast::new(scoped("toast-container-item"), label).title("Toast")),
                )
                .into_any_element(),
            _ => div()
                .child(Text::new("No exported component renderer registered").muted(true))
                .into_any_element(),
        }
    }

    fn render_exported_input_story(
        &self,
        story_id: &str,
        props: &ExportedStoryProps,
        scope: &str,
        design: Arc<DesignSystem>,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = props.label.clone();
        let value = props.value;
        let disabled = props.disabled;
        let selected = props.selected;
        let open = props.open;
        let scoped = |name: &str| lab_id(&[name, scope]);
        match story_id {
            "ui-kit.checkbox" => Checkbox::new(scoped("checkbox"))
                .label(label)
                .checked(selected)
                .disabled(disabled)
                .size(CheckboxSize::Md)
                .design(design)
                .into_any_element(),
            "ui-kit.color-picker" => self
                .retained_stateful_preview(story_id, interactive)
                .unwrap_or_else(|| {
                    cx.new(|_| ColorPickerView::new(label, Color::from_hex(0x3b82f6)))
                        .into_any_element()
                }),
            "ui-kit.input" => Input::new(scoped("input"))
                .label("Label")
                .value(label)
                .placeholder("Type text")
                .size(InputSize::Md)
                .disabled(disabled)
                .into_any_element(),
            "ui-kit.number-input" => NumberInput::new(scoped("number-input"))
                .label("Value")
                .value(value)
                .width(160.0)
                .size(NumberInputSize::Md)
                .disabled(disabled)
                .into_any_element(),
            "ui-kit.select" => Select::new(scoped("select"))
                .label("Mode")
                .options(vec![
                    SelectOption::new("design", "Design"),
                    SelectOption::new("build", "Build"),
                    SelectOption::new("verify", "Verify"),
                ])
                .selected("build")
                .placeholder("Choose")
                .size(SelectSize::Md)
                .disabled(disabled)
                .is_open(open)
                .into_any_element(),
            "ui-kit.slider" => Slider::new(scoped("slider"))
                .label(label)
                .range(0.0, 1.0)
                .value(value as f32)
                .show_value(true)
                .width(260.0)
                .disabled(disabled)
                .design(design)
                .into_any_element(),
            "ui-kit.toggle" => Toggle::new(scoped("toggle"))
                .label(label)
                .checked(selected)
                .disabled(disabled)
                .size(ToggleSize::Md)
                .style(ToggleStyle::Sliding)
                .into_any_element(),
            _ => div()
                .child(Text::new("No exported component renderer registered").muted(true))
                .into_any_element(),
        }
    }

    fn render_exported_display_story(
        &self,
        story_id: &str,
        props: &ExportedStoryProps,
        scope: &str,
        design: Arc<DesignSystem>,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = props.label.clone();
        let value = props.value;
        let selected = props.selected;
        let variant_name = props.variant_name.clone();
        let scoped = |name: &str| lab_id(&[name, scope]);
        match story_id {
            "ui-kit.avatar" => Avatar::new()
                .name(label)
                .size(AvatarSize::Lg)
                .shape(AvatarShape::Circle)
                .status(AvatarStatus::Online)
                .into_any_element(),
            "ui-kit.avatar-group" => AvatarGroup::new()
                .avatars(vec![
                    Avatar::new().name("Ada Lovelace"),
                    Avatar::new().name("Grace Hopper"),
                    Avatar::new().name("Katherine Johnson"),
                ])
                .max_display(3)
                .size(AvatarSize::Md)
                .into_any_element(),
            "ui-kit.badge" => Badge::new(label)
                .variant(badge_variant(&variant_name))
                .size(BadgeSize::Lg)
                .rounded(true)
                .design(design.clone())
                .into_any_element(),
            "ui-kit.badge-dot" => BadgeDot::new()
                .variant(badge_variant(&variant_name))
                .size(px(12.0))
                .into_any_element(),
            "ui-kit.empty-state-component" => EmptyState::new(label)
                .description("No matching items")
                .action(Button::new(scoped("empty-action"), "Create").design(design.clone()))
                .into_any_element(),
            "ui-kit.image-view-component" => ImageView::new(scoped("image-view"))
                .size(px(160.0))
                .placeholder_icon("image")
                .into_any_element(),
            "ui-kit.keyboard-shortcut-label" => KeyboardShortcutLabel::new("⌘ K")
                .size(KeyboardShortcutSize::Md)
                .into_any_element(),
            "ui-kit.progress-bar" => Progress::new(value as f32)
                .variant(progress_variant(&variant_name))
                .size(ProgressSize::Lg)
                .show_label(true)
                .design(design.clone())
                .into_any_element(),
            "ui-kit.circular-progress" => CircularProgress::new(value as f32)
                .variant(progress_variant(&variant_name))
                .size(px(64.0))
                .show_label(true)
                .design(design.clone())
                .into_any_element(),
            "ui-kit.qr-code-component" => QrCode::new("https://sotf.dev")
                .size(px(128.0))
                .into_any_element(),
            "ui-kit.animated-qr-code" => self
                .retained_stateful_preview(story_id, interactive)
                .unwrap_or_else(|| {
                    cx.new(|cx| AnimatedQrCode::new("https://sotf.dev/lab", px(48.0), cx))
                        .into_any_element()
                }),
            "ui-kit.spinner" => Spinner::new()
                .size(SpinnerSize::Lg)
                .label(label)
                .into_any_element(),
            "ui-kit.loading-dots" => LoadingDots::new().size(SpinnerSize::Lg).into_any_element(),
            "ui-kit.step-indicator-component" => StepIndicator::new(
                scoped("step-indicator"),
                vec![
                    StepItem::new("Props").status(StepItemStatus::Completed),
                    StepItem::new("Preview").status(StepItemStatus::Active),
                    StepItem::new("Ship").status(StepItemStatus::NotVisited),
                ],
            )
            .orientation(StepOrientation::Horizontal)
            .size(StepIndicatorSize::Md)
            .into_any_element(),
            "ui-kit.text-component" => Text::new(label).size(TextSize::Lg).into_any_element(),
            "ui-kit.heading" => Heading::new(label).level(2).into_any_element(),
            "ui-kit.code" => Code::new("ComponentStory::new(...)").into_any_element(),
            "ui-kit.link" => Link::new(scoped("link"), label)
                .href("https://sotf.dev")
                .external(true)
                .into_any_element(),
            "ui-kit.search-bar-component" => SearchBar::new(scoped("search-bar"))
                .value(label)
                .placeholder("Search stories")
                .size(SearchBarSize::Md)
                .show_clear(true)
                .into_any_element(),
            "ui-kit.tooltip-component" => Tooltip::new(label).into_any_element(),
            "ui-kit.with-tooltip" => WithTooltip::new(
                Button::new(scoped("with-tooltip-button"), "Hover target").design(design.clone()),
                label,
            )
            .into_any_element(),
            "ui-kit.loading-overlay-component" => div()
                .relative()
                .w(px(300.0))
                .h(px(180.0))
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .rounded_md()
                .child(LoadingOverlay::new(scoped("loading-overlay")).message(label))
                .into_any_element(),
            "ui-kit.pane-divider" => div()
                .h(px(120.0))
                .child(
                    PaneDivider::vertical(
                        scoped("pane-divider"),
                        gpui_ui_kit::CollapseDirection::Left,
                    )
                    .label(label),
                )
                .into_any_element(),
            "ui-kit.settings-row" => {
                let row = SettingsRow::new(label)
                    .description("A reusable settings row")
                    .control(Toggle::new(scoped("settings-row-toggle")).checked(selected));
                SettingsForm::new(scoped("settings-row-form"))
                    .row(row)
                    .into_any_element()
            }
            "ui-kit.settings-form-component" => SettingsForm::new(scoped("settings-form"))
                .section("Audio")
                .row(
                    SettingsRow::new(label)
                        .description("Design-token aware setting")
                        .control(Toggle::new(scoped("settings-form-toggle")).checked(selected)),
                )
                .into_any_element(),
            "ui-kit.sidebar-component" => Sidebar::new(scoped("sidebar"))
                .content(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(Heading::h3(label))
                        .child(Text::new("Sidebar content").muted(true)),
                )
                .design(design)
                .into_any_element(),
            "ui-kit.split-pane-component" => div()
                .w(px(420.0))
                .h(px(180.0))
                .child(
                    SplitPane::new(scoped("split-pane"))
                        .direction(SplitDirection::Horizontal)
                        .first(div().p_3().child("Left"))
                        .second(div().p_3().child("Right"))
                        .design(design),
                )
                .into_any_element(),
            "ui-kit.vstack" => VStack::new()
                .child(Text::new(label.clone()))
                .child(Button::new(scoped("vstack-button"), "Action").design(design.clone()))
                .design(design.clone())
                .into_any_element(),
            "ui-kit.hstack" => HStack::new()
                .child(Text::new(label.clone()))
                .child(
                    Badge::new("Live")
                        .variant(BadgeVariant::Success)
                        .design(design.clone()),
                )
                .design(design.clone())
                .into_any_element(),
            "ui-kit.spacer" => HStack::new()
                .child(Text::new("Start"))
                .child(Spacer::new())
                .child(Text::new("End"))
                .design(design.clone())
                .into_any_element(),
            "ui-kit.divider" => VStack::new()
                .child(Text::new("Above"))
                .child(Divider::new())
                .child(Text::new("Below"))
                .into_any_element(),
            "ui-kit.grid-component" => Grid::new(scoped("grid"))
                .columns(2)
                .gap(StackSpacing::Sm)
                .children([
                    Text::new(label.clone()),
                    Text::new("Cell B"),
                    Text::new("Cell C"),
                    Text::new("Cell D"),
                ])
                .design(design.clone())
                .into_any_element(),
            "ui-kit.center-component" => Center::new(scoped("center"))
                .max_width(px(280.0))
                .child(Text::new(label))
                .design(design.clone())
                .into_any_element(),
            "ui-kit.aspect-ratio-component" => AspectRatio::new(scoped("aspect-ratio"))
                .preset(AspectRatioPreset::Widescreen)
                .child(Text::new("16 : 9"))
                .design(design.clone())
                .into_any_element(),
            "ui-kit.resizable-component" => Resizable::new(scoped("resizable"))
                .handle(ResizableHandle::Corner)
                .width(px(320.0))
                .height(px(120.0))
                .min_width(px(160.0))
                .min_height(px(80.0))
                .design(design.clone())
                .child(Text::new("Drag my corner"))
                .into_any_element(),
            "ui-kit.visually-hidden-component" => VisuallyHidden::new(scoped("visually-hidden"))
                .focusable(true)
                .aria_label("Skip to preview")
                .child(Text::new("Skip to preview"))
                .design(design.clone())
                .into_any_element(),
            "ui-kit.status-bar-component" => StatusBar::new(scoped("status-bar"))
                .left(Text::new(label))
                .center(Badge::new("Ready").variant(BadgeVariant::Success))
                .right(Text::new("42ms"))
                .into_any_element(),
            _ => div()
                .child(Text::new("No exported component renderer registered").muted(true))
                .into_any_element(),
        }
    }

    fn render_exported_navigation_story(
        &self,
        story_id: &str,
        props: &ExportedStoryProps,
        scope: &str,
        design: Arc<DesignSystem>,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = props.label.clone();
        let value = props.value;
        let disabled = props.disabled;
        let selected = props.selected;
        let open = props.open;
        let variant_name = props.variant_name.clone();
        let scoped = |name: &str| lab_id(&[name, scope]);
        match story_id {
            "ui-kit.accordion-component" => Accordion::new()
                .aria_label("Accordion showcase")
                .items(vec![
                    AccordionItem::new("one", label).content(Text::new("Expanded content")),
                    AccordionItem::new("two", "Details").content(Text::new("Second panel")),
                ])
                .into_any_element(),
            "ui-kit.breadcrumbs-component" => Breadcrumbs::new()
                .items(vec![
                    BreadcrumbItem::new("home", "Home"),
                    BreadcrumbItem::new("lab", "Lab"),
                    BreadcrumbItem::new("story", label),
                ])
                .into_any_element(),
            "ui-kit.menu-component" => Menu::new(
                scoped("menu"),
                vec![
                    MenuItem::new("copy", "Copy"),
                    MenuItem::new("paste", "Paste").disabled(disabled),
                ],
            )
            .into_any_element(),
            "ui-kit.menu-bar" => MenuBar::new(vec![
                MenuBarItem::new("file", "File").with_items(vec![
                    MenuItem::new("new", "New"),
                    MenuItem::new("save", "Save"),
                ]),
                MenuBarItem::new("view", "View")
                    .with_items(vec![MenuItem::new("matrix", "Matrix")]),
            ])
            .into_any_element(),
            "ui-kit.dialog-component" => Dialog::new(scoped("dialog"))
                .title(label)
                .size(DialogSize::Md)
                .content(Text::new("Dialog content"))
                .into_any_element(),
            "ui-kit.confirm-dialog-component" => ConfirmDialog::new(scoped("confirm-dialog"))
                .title(label)
                .message("This action can be reviewed before it runs.")
                .variant(confirm_dialog_variant(&variant_name))
                .into_any_element(),
            "ui-kit.popover-component" => Popover::new(scoped("popover"))
                .content(div().p_3().child(label))
                .width(px(220.0))
                .into_any_element(),
            "ui-kit.context-menu-component" => ContextMenu::new(
                scoped("context-menu"),
                vec![
                    MenuItem::new("inspect", "Inspect"),
                    MenuItem::new("copy", "Copy"),
                ],
            )
            .into_any_element(),
            "ui-kit.tabs-component" => Tabs::new(scoped("tabs-component"))
                .tabs(vec![
                    TabItem::new("props", "Props"),
                    TabItem::new("preview", "Preview").badge("2"),
                    TabItem::new("qa", "QA"),
                ])
                .selected_index(1)
                .variant(tab_variant(&variant_name))
                .design(design.clone())
                .into_any_element(),
            "ui-kit.wizard-component" => Wizard::new("ui-kit.wizard-component")
                .steps(sample_wizard_steps())
                .variant(WizardVariant::Horizontal)
                .into_any_element(),
            "ui-kit.wizard-header" => WizardHeader::new()
                .title(label)
                .steps(sample_wizard_steps())
                .step_statuses(vec![
                    StepStatus::Completed,
                    StepStatus::Active,
                    StepStatus::NotVisited,
                ])
                .current_step(1)
                .into_any_element(),
            "ui-kit.wizard-navigation" => WizardNavigation::new(1, 3)
                .progress(value as f32)
                .status_message(label)
                .show_cancel(true)
                .into_any_element(),
            "ui-kit.command-palette-component" => CommandPalette::new(
                scoped("command-palette"),
                vec![
                    CommandItem::new("open", "Open Story").shortcut("⌘O"),
                    CommandItem::new("save", "Save Story").shortcut("⌘S"),
                    CommandItem::new("qa", "Run Conformance").category("QA"),
                ],
            )
            .query("story")
            .selected_index(0)
            .into_any_element(),
            "ui-kit.drag-list-component" => DragList::new(
                scoped("drag-list"),
                vec![
                    DragItem::new("one", Text::new("Props")),
                    DragItem::new("two", Text::new("Preview")),
                    DragItem::new("three", Text::new("QA")),
                ],
            )
            .into_any_element(),
            "ui-kit.notification-component" => Notification::new(scoped("notification"), label)
                .description("Conformance report passed")
                .variant(notification_variant(&variant_name))
                .dismissible(open)
                .into_any_element(),
            "ui-kit.tag-component" => Tag::new(scoped("tag"), label)
                .variant(tag_variant(&variant_name))
                .removable(open)
                .into_any_element(),
            "ui-kit.toolbar-component" => Toolbar::new(scoped("toolbar"))
                .item(ToolbarItem::button(scoped("toolbar-save"), "Save").active(selected))
                .separator()
                .item(ToolbarItem::button(scoped("toolbar-run"), "Run").disabled(disabled))
                .design(design)
                .into_any_element(),
            "ui-kit.tree-view-component" => {
                let mut expanded = HashSet::new();
                expanded.insert(SharedString::from("root"));
                TreeView::new(
                    scoped("tree-view"),
                    vec![TreeNode::new("root", label).children(vec![
                        TreeNode::new("child-props", "Props").leaf(true),
                        TreeNode::new("child-renderer", "Renderer").leaf(true),
                    ])],
                )
                .expanded(expanded)
                .selected("child-renderer")
                .into_any_element()
            }
            "ui-kit.table-component" => {
                let rows = vec![
                    ("Button".to_string(), "interactive".to_string()),
                    ("Chart".to_string(), "responsive".to_string()),
                ];
                Table::new(scoped("table"), rows)
                    .columns(vec![
                        Column::new("component", "Component").cell_render(
                            |row: &(String, String), _, _, _| Text::new(row.0.clone()),
                        ),
                        Column::new("status", "Status").cell_render(
                            |row: &(String, String), _, _, _| Badge::new(row.1.clone()),
                        ),
                    ])
                    .design(design)
                    .into_any_element()
            }
            "ui-kit.workflow-node" => WorkflowNode::new(
                scoped("workflow-node"),
                WorkflowNodeData::new(label, Position::new(0.0, 0.0)).with_ports(2, 1),
            )
            .selected(selected)
            .into_any_element(),
            "ui-kit.focus-group" => FocusGroup::new(scoped("focus-group"))
                .direction(FocusDirection::Horizontal)
                .wraparound(open)
                .child(Button::new(scoped("focus-first"), label.clone()).disabled(disabled))
                .child(Button::new(scoped("focus-second"), "Second"))
                .child(Input::new(scoped("focus-input")).placeholder("Focusable input"))
                .into_any_element(),
            "ui-kit.workflow-port" => HStack::new()
                .child(
                    Port::new(scoped("workflow-port-in"), PortDirection::Input, 0)
                        .connected(selected),
                )
                .child(Text::new(label.clone()).size(TextSize::Sm))
                .child(
                    Port::new(scoped("workflow-port-out"), PortDirection::Output, 0)
                        .connected(open)
                        .valid_target(Some(!disabled)),
                )
                .into_any_element(),
            "ui-kit.workflow-canvas" => div()
                .w(px(420.0))
                .h(px(260.0))
                .border_1()
                .border_color(theme.border)
                .rounded_md()
                .overflow_hidden()
                .child(
                    self.retained_stateful_preview(story_id, interactive)
                        .unwrap_or_else(|| {
                            cx.new(|cx| {
                                WorkflowCanvas::with_graph(sample_workflow_graph(label), cx)
                            })
                            .into_any_element()
                        }),
                )
                .into_any_element(),
            "ui-kit.showcase-component" => div()
                .id(scoped("showcase-component"))
                .w(px(420.0))
                .max_h(px(300.0))
                .overflow_y_scroll()
                .child(
                    self.retained_stateful_preview(story_id, interactive)
                        .unwrap_or_else(|| {
                            cx.new(|cx| Showcase::embedded_section(ShowcaseSection::Buttons, cx))
                                .into_any_element()
                        }),
                )
                .into_any_element(),
            _ => div()
                .child(Text::new("No exported component renderer registered").muted(true))
                .into_any_element(),
        }
    }

    pub(super) fn render_button_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        interactive: bool,
        design: Arc<DesignSystem>,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = text_prop(story, "label", "Save");
        let variant = button_variant(&choice_prop(story, "variant", "primary"));
        let disabled = bool_prop(story, "disabled", false);
        let entity = self.entity.clone();
        let mut button = Button::new(lab_id(&["preview-button", scope]), label)
            .variant(variant)
            .size(ButtonSize::Lg)
            .design(design)
            .disabled(disabled);
        if interactive {
            button = button.on_click(move |_window, cx| {
                entity.update(cx, |this, _| {
                    this.save_status = Some("Preview button clicked".into());
                });
            });
        }
        div().child(button).into_any_element()
    }

    pub(super) fn render_form_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        interactive: bool,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = text_prop(story, "label", "Gain");
        let value = number_prop(story, "value", 0.5).clamp(0.0, 1.0);
        let story_id = story.id.clone();
        let entity = self.entity.clone();

        let mut slider = Slider::new(lab_id(&["form-slider", scope]))
            .label(label.clone())
            .range(0.0, 1.0)
            .value(value as f32)
            .show_value(true)
            .design(design)
            .width(220.0);
        if interactive {
            slider = slider.on_change(move |new_value, _window, cx| {
                entity.update(cx, |this, cx| {
                    this.set_prop(
                        &story_id,
                        "value",
                        StoryPropValue::Number(f64::from(new_value)),
                        cx,
                    );
                });
            });
        }

        div()
            .w(px(320.0))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(
                Input::new(lab_id(&["form-input", scope]))
                    .value(label.clone())
                    .label("Label")
                    .readonly(true),
            )
            .child(slider)
            .child(
                Toggle::new(lab_id(&["form-toggle", scope]))
                    .checked(value > 0.5)
                    .label("Above midpoint")
                    .disabled(true),
            )
            .into_any_element()
    }

    pub(super) fn render_status_story(
        &self,
        story: &ComponentStory,
        _scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = text_prop(story, "label", "Ready");
        let variant = badge_variant(&choice_prop(story, "variant", "success"));
        let progress_variant = progress_variant(&choice_prop(story, "variant", "success"));
        let value = number_prop(story, "value", 0.72).clamp(0.0, 1.0) as f32;

        div()
            .w(px(360.0))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Text::new("Build Status").size(TextSize::Sm))
                    .child(
                        Badge::new(label)
                            .variant(variant)
                            .size(BadgeSize::Lg)
                            .rounded(true)
                            .design(design.clone()),
                    ),
            )
            .child(
                Progress::new(value)
                    .variant(progress_variant)
                    .size(ProgressSize::Lg)
                    .show_label(true)
                    .aria_label("Story progress")
                    .design(design),
            )
            .into_any_element()
    }

    pub(super) fn render_navigation_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let selected = number_prop(story, "selected", 1.0).round().clamp(0.0, 2.0) as usize;
        let variant = tab_variant(&choice_prop(story, "variant", "pills"));
        let tabs = Tabs::new(lab_id(&["preview-tabs", scope]))
            .tabs(vec![
                TabItem::new("overview", "Overview"),
                TabItem::new("tokens", "Tokens").badge("4"),
                TabItem::new("motion", "Motion"),
            ])
            .selected_index(selected)
            .variant(variant)
            .design(design)
            .aria_label("Component lab navigation");

        div()
            .w(px(420.0))
            .p_4()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(tabs)
            .into_any_element()
    }

    pub(super) fn render_feedback_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let variant = alert_variant(&choice_prop(story, "variant", "info"));
        let message = text_prop(story, "message", "Design tokens validated");
        Alert::new(lab_id(&["preview-alert", scope]), message)
            .title("Conformance")
            .variant(variant)
            .closeable(false)
            .design(design)
            .into_any_element()
    }

    pub(super) fn render_card_story(
        &self,
        story: &ComponentStory,
        _scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = text_prop(story, "title", "Preview");
        let content = text_prop(story, "content", "Responsive component composition");
        let theme = cx.theme();

        Card::new()
            .design(design.clone())
            .header(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Heading::new(title).level(3))
                    .child(
                        Badge::new("Lab")
                            .variant(BadgeVariant::Info)
                            .rounded(true)
                            .design(design),
                    ),
            )
            .content(
                div()
                    .w(px(360.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(Text::new(content).size(TextSize::Sm).muted(true))
                    .child(
                        div()
                            .h(px(8.0))
                            .rounded_full()
                            .bg(theme.accent_muted)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(0.62))
                                    .rounded_full()
                                    .bg(theme.accent),
                            ),
                    ),
            )
            .footer(
                Text::new("Theme-aware slots")
                    .size(TextSize::Xs)
                    .muted(true),
            )
            .into_any_element()
    }

    pub(super) fn render_ui_kit_showcase_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        if scope.starts_with("matrix-") {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap_2()
                .p_4()
                .child(
                    Badge::new("Showcase")
                        .variant(BadgeVariant::Info)
                        .rounded(true),
                )
                .child(Text::new(story.title.clone()).size(TextSize::Sm))
                .child(
                    Text::new(story.description.clone())
                        .size(TextSize::Xs)
                        .color(theme.text_secondary),
                )
                .into_any_element();
        }

        self.ui_showcases.get(&story.id).cloned().map_or_else(
            || {
                div()
                    .child(Text::new("Showcase section unavailable").muted(true))
                    .into_any_element()
            },
            |showcase| {
                div()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .child(showcase)
                    .into_any_element()
            },
        )
    }

    pub(super) fn render_potentiometer_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        interactive: bool,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = text_prop(story, "label", "Frequency");
        let value = number_prop(story, "value", 1000.0).clamp(20.0, 20_000.0);
        let scale = if choice_prop(story, "scale", "logarithmic") == "logarithmic" {
            AudioScale::Logarithmic
        } else {
            AudioScale::Linear
        };
        let story_id = story.id.clone();
        let entity = self.entity.clone();
        let backend_choice = choice_prop(story, "backend", "auto");

        let mut knob = Potentiometer::new(lab_id(&["preview-pot", scope]))
            .label(label)
            .value(value)
            .min(20.0)
            .max(20_000.0)
            .unit("Hz")
            .scale(scale)
            .design(design)
            .vello_backend(vello_backend_prop(backend_choice.as_str()))
            .size(PotentiometerSize::Lg);
        if interactive {
            knob = knob.on_change(move |new_value, _window, cx| {
                entity.update(cx, |this, cx| {
                    this.set_prop(&story_id, "value", StoryPropValue::Number(new_value), cx);
                });
            });
        }

        div()
            .p_6()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(knob)
            .child(
                Text::new(backend_caption(backend_choice.as_str()))
                    .size(TextSize::Xs)
                    .color(theme.text_muted),
            )
            .into_any_element()
    }

    pub(super) fn render_vertical_slider_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        interactive: bool,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = text_prop(story, "label", "Gain");
        let min = number_prop(story, "min", -60.0);
        let max = number_prop(story, "max", 6.0).max(min + 0.001);
        let value = number_prop(story, "value", -6.0).clamp(min, max);
        let peak = number_prop(story, "peak", -1.5).clamp(min, max);
        let scale = if choice_prop(story, "scale", "linear") == "logarithmic" {
            AudioScale::Logarithmic
        } else {
            AudioScale::Linear
        };
        let story_id = story.id.clone();
        let entity = self.entity.clone();

        let mut slider = VerticalSlider::new(lab_id(&["preview-vertical-slider", scope]))
            .label(label)
            .value(value)
            .min(min)
            .max(max)
            .unit("dB")
            .peak(Some(peak))
            .scale(scale)
            .size(VerticalSliderSize::Lg)
            .height(170.0)
            .selected(interactive)
            .design(design);

        if bool_prop(story, "ticks", true) {
            slider = slider.with_ticks();
        }

        if interactive {
            slider = slider.on_change(move |new_value, _window, cx| {
                entity.update(cx, |this, cx| {
                    this.set_prop(&story_id, "value", StoryPropValue::Number(new_value), cx);
                });
            });
        }

        div()
            .min_w(px(140.0))
            .h(px(260.0))
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(slider)
            .into_any_element()
    }

    pub(super) fn render_volume_knob_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        interactive: bool,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = text_prop(story, "label", "Output");
        let value = number_prop(story, "value", 0.72).clamp(0.0, 1.0) as f32;
        let muted = bool_prop(story, "muted", false);
        let story_id = story.id.clone();
        let mute_story_id = story.id.clone();
        let entity = self.entity.clone();
        let mute_entity = self.entity.clone();
        let backend_choice = choice_prop(story, "backend", "auto");

        let mut knob = VolumeKnob::new()
            .id(lab_id(&["preview-volume-knob", scope]))
            .label(label)
            .value(value)
            .muted(muted)
            .design(design)
            .vello_backend(vello_backend_prop(backend_choice.as_str()))
            .size(px(if scope.starts_with("matrix-") {
                52.0
            } else {
                72.0
            }))
            .accent_color(theme.accent)
            .bg_color(theme.background)
            .text_color(theme.text_primary)
            .muted_color(theme.text_muted);

        if interactive {
            knob = knob
                .on_change(move |new_value, _window, cx| {
                    entity.update(cx, |this, cx| {
                        this.set_prop(
                            &story_id,
                            "value",
                            StoryPropValue::Number(f64::from(new_value)),
                            cx,
                        );
                    });
                })
                .on_mute_toggle(move |new_muted, _window, cx| {
                    mute_entity.update(cx, |this, cx| {
                        this.set_prop(&mute_story_id, "muted", StoryPropValue::Bool(new_muted), cx);
                    });
                });
        }

        div()
            .min_w(px(150.0))
            .h(px(170.0))
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(knob)
            .child(
                Text::new(backend_caption(backend_choice.as_str()))
                    .size(TextSize::Xs)
                    .color(theme.text_muted),
            )
            .into_any_element()
    }

    pub(super) fn render_meter_story(
        &self,
        story: &ComponentStory,
        _scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let level_db = number_prop(story, "level_db", -12.0);
        let peak_db = number_prop(story, "peak_db", -3.0);
        let backend_choice = choice_prop(story, "backend", "auto");
        let backend = vello_backend_prop(backend_choice.as_str());
        // Same card language as the vertical slider story: title, value
        // badge, and a dB tick column beside the bar. Bar colors follow the
        // active theme instead of the hardcoded meter defaults.
        let meter_colors = MeterColors {
            background: theme.background,
            green: theme.success,
            yellow: theme.warning,
            red: theme.error,
            peak: theme.text_primary,
            text: theme.text_secondary,
            ..MeterColors::default()
        };

        div()
            .min_w(px(140.0))
            .h(px(260.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .p_5()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(Text::new("Level").size(TextSize::Sm))
            .child(
                div()
                    .rounded_sm()
                    .px_2()
                    .py(px(2.0))
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        Text::new(format!("{level_db:.1} dB"))
                            .size(TextSize::Sm)
                            .color(theme.text_primary),
                    ),
            )
            .child(
                div()
                    .h(px(150.0))
                    .flex()
                    .items_stretch()
                    .gap_1()
                    .child(
                        LevelMeterElement::new(level_db, "L")
                            .peak(peak_db)
                            .width(px(24.0))
                            .colors(meter_colors)
                            .design(design)
                            .vello_backend(backend),
                    )
                    .child(render_level_meter_ticks(theme.border, theme.text_muted)),
            )
            .child(
                Text::new(backend_caption(backend_choice.as_str()))
                    .size(TextSize::Xs)
                    .color(theme.text_muted),
            )
            .into_any_element()
    }

    pub(super) fn render_horizontal_meter_story(
        &self,
        story: &ComponentStory,
        _scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let kind = choice_prop(story, "kind", "lufs");
        let label = text_prop(story, "label", "LUFS");
        let raw_value = number_prop(story, "value", -18.0);
        let mut tick_config = match kind.as_str() {
            "stereo_width" => TickConfig::stereo_width(),
            "peak_spread" => TickConfig::peak_spread(),
            _ => TickConfig::lufs(),
        };
        tick_config.tick_color = theme.border_hover;
        let value = raw_value.clamp(tick_config.min, tick_config.max);
        let mut meter_theme = HorizontalMeterTheme {
            color_normal: theme.success,
            color_warning: theme.warning,
            color_critical: theme.error,
            color_info: theme.info,
            color_background: theme.background,
            color_border: theme.border,
            color_text: theme.text_secondary,
            ..HorizontalMeterTheme::default()
        };
        meter_theme.apply_design_tokens(&AudioDesignTokens::from(design.as_ref()));
        // The story prop wins over the design default for the gradient mode.
        meter_theme.use_gradient = bool_prop(story, "gradient", true);

        div()
            .w(px(430.0))
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(render_horizontal_meter_bar(
                label,
                value,
                &tick_config,
                meter_theme.clone(),
            ))
            .child(render_tick_row(
                &tick_config,
                meter_theme.label_width,
                meter_theme.value_width,
            ))
            .into_any_element()
    }

    pub(super) fn render_spectrum_story(
        &self,
        story: &ComponentStory,
        _scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let bins = number_prop(story, "bins", 64.0).clamp(8.0, 128.0).round() as usize;
        let magnitudes = spectrum_magnitudes(bins);
        let backend_choice = choice_prop(story, "backend", "auto");

        div()
            .w(px(360.0))
            .p_4()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(
                SpectrumElement::new(magnitudes)
                    .height(px(150.0))
                    .design(design)
                    .vello_backend(vello_backend_prop(backend_choice.as_str())),
            )
            .child(
                Text::new(backend_caption(backend_choice.as_str()))
                    .size(TextSize::Xs)
                    .color(theme.text_muted),
            )
            .into_any_element()
    }

    fn finish_backend_compare(
        &mut self,
        key: BackendCompareKey,
        generation: u64,
        result: BackendCompareResult,
        cx: &mut Context<Self>,
    ) {
        if self
            .backend_compare
            .borrow_mut()
            .finish_snapshot(key, generation, result)
        {
            cx.notify();
        }
    }

    pub(super) fn render_backend_compare_story(
        &self,
        story: &ComponentStory,
        _scope: &str,
        _design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let preset = choice_prop(story, "preset", "knob");
        let scale: f32 = if choice_prop(story, "scale", "2x") == "1x" {
            1.0
        } else {
            2.0
        };
        // Snapshots invoke offscreen GPU rasterization, readback, and pixel
        // swizzling, so never run them synchronously inside `render()`. Look
        // up the cache keyed by `(story_id, preset, props_revision, size, scale)`
        // and offload misses to the background executor.
        let key = BackendCompareKey::new(
            &story.id,
            &preset,
            self.backend_compare_revision,
            COMPARE_LOGICAL_W,
            COMPARE_LOGICAL_H,
            scale,
        );
        let (cached, spawn_generation) = {
            let mut cache = self.backend_compare.borrow_mut();
            let cached = cache.result_for(&key);
            let spawn_generation = if cached.is_none() {
                cache.request_snapshot(key.clone())
            } else {
                None
            };
            (cached, spawn_generation)
        };
        if let Some(generation) = spawn_generation {
            let preset_for_task = preset.clone();
            let key_for_task = key;
            cx.spawn(async move |this: WeakEntity<Self>, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { run_backend_compare(&preset_for_task, scale) })
                    .await;
                let _ = this.update(cx, |lab, cx| {
                    lab.finish_backend_compare(key_for_task, generation, result, cx);
                });
            })
            .detach();
        }

        let surface = theme.surface;
        let background = theme.background;
        let border = theme.border;
        let primary = theme.text_primary;
        let muted = theme.text_muted;
        let cell = |label: &'static str, image: Option<Arc<RenderImage>>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(Text::new(label).size(TextSize::Xs).color(muted))
                .child(
                    div()
                        .w(px(COMPARE_LOGICAL_W))
                        .h(px(COMPARE_LOGICAL_H))
                        .overflow_hidden()
                        .bg(background)
                        .border_1()
                        .border_color(border)
                        .rounded_sm()
                        .children(image.map(img)),
                )
                .into_any_element()
        };
        let status: AnyElement = match cached.as_ref() {
            Some(result) => match (&result.stats, &result.gpu_error) {
                (Some(stats), _) => Text::new(format!(
                    "mean|Δ| {:.2} · max|Δ| {} · over tol 8: {:.2}% · cpu {:.1} ms · gpu {:.1} ms",
                    stats.mean_abs,
                    stats.max_abs,
                    stats.frac_over_tol * 100.0,
                    result.cpu_ms,
                    result.gpu_ms,
                ))
                .size(TextSize::Sm)
                .color(primary)
                .into_any_element(),
                (None, Some(err)) => Text::new(format!("GPU snapshot failed: {err}"))
                    .size(TextSize::Sm)
                    .color(primary)
                    .into_any_element(),
                (None, None) => Text::new("capturing CPU/GPU snapshots…")
                    .size(TextSize::Sm)
                    .color(muted)
                    .into_any_element(),
            },
            None => Text::new("capturing CPU/GPU snapshots…")
                .size(TextSize::Sm)
                .color(muted)
                .into_any_element(),
        };
        let (cpu_image, gpu_image, diff_image) = match cached {
            Some(result) => (Some(result.cpu), result.gpu, result.diff),
            None => (None, None, None),
        };
        let phys_w = (COMPARE_LOGICAL_W * scale).ceil();
        let phys_h = (COMPARE_LOGICAL_H * scale).ceil();

        div()
            .w(px(640.0))
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(surface)
            .border_1()
            .border_color(border)
            .rounded_md()
            .child(
                Text::new("Backend compare")
                    .size(TextSize::Sm)
                    .color(primary),
            )
            .child(
                Text::new(format!(
                    "scene {preset} · logical {COMPARE_LOGICAL_W:.0}x{COMPARE_LOGICAL_H:.0} · physical {phys_w:.0}x{phys_h:.0} @ {scale:.0}x"
                ))
                .size(TextSize::Xs)
                .color(muted),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(cell("CPU (vello_cpu)", cpu_image))
                    .child(cell("GPU (offscreen vello)", gpu_image))
                    .child(cell("Diff ×4 (tol 8)", diff_image)),
            )
            .child(status)
            .into_any_element()
    }

    pub(super) fn render_spectrum_axis_story(
        &self,
        story: &ComponentStory,
        _scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let min_freq = number_prop(story, "min_freq", 20.0).clamp(1.0, 96_000.0) as f32;
        let max_freq = number_prop(story, "max_freq", 20_000.0)
            .clamp(f64::from(min_freq) + 1.0, 192_000.0) as f32;
        let mut axis_theme = SpectrumAxisTheme {
            text_color: theme.text_secondary,
            tick_color: theme.border,
            ..SpectrumAxisTheme::default()
        };
        axis_theme.apply_design(&design);
        let db_axis_width = axis_theme.db_axis_width;
        let magnitudes = spectrum_axis_magnitudes();

        div()
            .w(px(460.0))
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(
                div()
                    .h(px(170.0))
                    .flex()
                    .gap_1()
                    .child(render_spectrum_db_axis(axis_theme.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .rounded_sm()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                SpectrumElement::new(magnitudes)
                                    .frequency_range(min_freq, max_freq)
                                    .height(px(170.0))
                                    .design(design),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(div().w(px(db_axis_width)))
                    .child(render_spectrum_frequency_axis(
                        min_freq, max_freq, axis_theme,
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_line_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let compact = scope.starts_with("matrix-");
        let (min_width, min_height) = self.chart_minimum(scope);
        let data = line_story_data(&choice_prop(story, "series", "sine"));

        let mut chart = line(&data.x, &data.y)
            .title(data.title)
            .x_label(data.x_label)
            .y_label(data.y_label)
            .label(data.primary_label)
            .color(px_primary_hex(&theme))
            .stroke_width(if compact { 2.0 } else { 2.5 })
            .show_points(!compact)
            .x_scale(data.x_scale)
            .theme(px_line_theme(&theme))
            .design(design)
            .legend_position(if compact {
                LegendPosition::Hidden
            } else {
                LegendPosition::Bottom
            });

        if let Some((min, max)) = data.y_range {
            chart = chart.y_range(min, max);
        }

        if let Some(extra) = data.comparison_y {
            chart = chart
                .add_series(
                    &extra,
                    Some(data.comparison_label),
                    px_secondary_hex(&theme),
                    1.75,
                    0.9,
                )
                .series_dash_array(StrokeDashArray::Dashed);
        }

        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        match chart.build() {
            Ok(chart) => div()
                .w_full()
                .h_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(chart)
                .into_any_element(),
            Err(err) => render_chart_error(err, theme),
        }
    }

    pub(super) fn render_bar_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let compact = scope.starts_with("matrix-");
        let (min_width, min_height) = self.chart_minimum(scope);
        let bar_count = number_prop(story, "bars", 8.0).round().clamp(3.0, 12.0) as usize;
        let data = bar_story_data(bar_count);

        let mut chart = bar(&data.categories, &data.values)
            .title("Category Mix")
            .label("Current")
            .color(px_primary_hex(&theme))
            .bar_gap(if compact { 2.0 } else { 4.0 })
            .border_radius(if compact { 2.0 } else { 4.0 })
            .add_series(
                &data.comparison_values,
                Some("Target"),
                px_secondary_hex(&theme),
                0.76,
            )
            .theme(px_bar_theme(&theme))
            .design(design)
            .legend_position(if compact {
                LegendPosition::Hidden
            } else {
                LegendPosition::Bottom
            });

        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        match chart.build() {
            Ok(chart) => div()
                .w_full()
                .h_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(chart)
                .into_any_element(),
            Err(err) => render_chart_error(err, theme),
        }
    }

    pub(super) fn render_scatter_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let compact = scope.starts_with("matrix-");
        let (min_width, min_height) = self.chart_minimum(scope);
        let count = number_prop(story, "points", 48.0).round().clamp(12.0, 96.0) as usize;
        let (x, y) = scatter_story_data(count);

        let mut chart = scatter(&x, &y)
            .title("Correlation")
            .color(px_primary_hex(&theme))
            .point_radius(if compact { 3.0 } else { 4.5 })
            .opacity(0.78)
            .theme(px_scatter_theme(&theme))
            .design(design);

        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_area_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let data = area_story_data(&choice_prop(story, "series", "envelope"));

        let mut chart = area(&data.x, &data.y)
            .title(data.title)
            .color(theme_chart_hex(theme.success))
            .opacity(0.58)
            .design(design);
        if let Some(y0) = data.y0 {
            chart = chart.y0(&y0);
        }
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_heatmap_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let size = number_prop(story, "size", 18.0).round().clamp(8.0, 32.0) as usize;
        let z = scalar_field_data(size, size);
        let mut chart = heatmap(&z, size, size)
            .title("Response Field")
            .color_scale(color_scale(&choice_prop(story, "scale", "viridis")))
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_mesh_plot_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (min_width, min_height) = self.chart_minimum(scope);
        let story_id = story.id.as_str();
        let (mesh, field, view, mode, title, selection, color_scale) = match story_id {
            "px.mesh_plot.mesh_only" => (
                mesh_plot_square_mesh("component-lab-mesh-only", false),
                None,
                MeshPlotView::Planar {
                    horizontal: CoordinateAxis::X,
                    vertical: CoordinateAxis::Y,
                },
                gpui_px::MeshRenderMode::Mesh,
                "Mesh only",
                None,
                ColorScale::Greys,
            ),
            "px.mesh_plot.smooth_fill" => (
                mesh_plot_square_mesh("component-lab-smooth-fill", false),
                Some(mesh_plot_square_vertex_field("component-lab-smooth-field")),
                MeshPlotView::Planar {
                    horizontal: CoordinateAxis::X,
                    vertical: CoordinateAxis::Y,
                },
                gpui_px::MeshRenderMode::ScalarFill {
                    interpolation: gpui_px::FieldInterpolation::Smooth,
                },
                "Smooth scalar fill",
                None,
                ColorScale::Viridis,
            ),
            "px.mesh_plot.flat_fill" => (
                mesh_plot_square_mesh("component-lab-flat-fill", false),
                Some(mesh_plot_square_cell_field("component-lab-flat-field")),
                MeshPlotView::Planar {
                    horizontal: CoordinateAxis::X,
                    vertical: CoordinateAxis::Y,
                },
                gpui_px::MeshRenderMode::ScalarFill {
                    interpolation: gpui_px::FieldInterpolation::Flat,
                },
                "Flat cell fill",
                None,
                ColorScale::Plasma,
            ),
            "px.mesh_plot.filled_contours" => (
                mesh_plot_saddle_mesh("component-lab-filled-contours"),
                Some(mesh_plot_saddle_field("component-lab-contour-field")),
                MeshPlotView::Planar {
                    horizontal: CoordinateAxis::X,
                    vertical: CoordinateAxis::Y,
                },
                gpui_px::MeshRenderMode::FilledContours {
                    levels: ContourLevels::Count(6),
                },
                "Filled contours",
                None,
                ColorScale::Coolwarm,
            ),
            "px.mesh_plot.isolines" => (
                mesh_plot_saddle_mesh("component-lab-isolines"),
                Some(mesh_plot_saddle_field("component-lab-isoline-field")),
                MeshPlotView::Planar {
                    horizontal: CoordinateAxis::X,
                    vertical: CoordinateAxis::Y,
                },
                gpui_px::MeshRenderMode::Isolines {
                    levels: ContourLevels::Count(6),
                },
                "Isolines",
                None,
                ColorScale::Coolwarm,
            ),
            "px.mesh_plot.combined" => (
                mesh_plot_saddle_mesh("component-lab-combined"),
                Some(mesh_plot_saddle_field("component-lab-combined-field")),
                MeshPlotView::Planar {
                    horizontal: CoordinateAxis::X,
                    vertical: CoordinateAxis::Y,
                },
                gpui_px::MeshRenderMode::FillAndIsolines {
                    levels: ContourLevels::Count(6),
                },
                "Combined scalar mesh",
                None,
                ColorScale::Viridis,
            ),
            "px.mesh_plot.axisymmetric_section" => (
                mesh_plot_annulus_mesh("component-lab-axisymmetric-section"),
                Some(mesh_plot_annulus_field("component-lab-axisymmetric-field")),
                MeshPlotView::AxisymmetricSection {
                    radial: CoordinateAxis::X,
                    axial: CoordinateAxis::Z,
                },
                gpui_px::MeshRenderMode::ScalarFill {
                    interpolation: gpui_px::FieldInterpolation::Smooth,
                },
                "Axisymmetric r-z section",
                None,
                ColorScale::Viridis,
            ),
            "px.mesh_plot.revolve" => (
                mesh_plot_annulus_mesh("component-lab-revolve-profile"),
                Some(mesh_plot_annulus_field("component-lab-revolve-field")),
                MeshPlotView::AxisymmetricRevolve(RevolveSpec {
                    radial: CoordinateAxis::X,
                    axial: CoordinateAxis::Z,
                    start_angle: 0.0,
                    sweep_angle: std::f64::consts::TAU,
                    segments: 12,
                    end_caps: false,
                }),
                gpui_px::MeshRenderMode::ScalarFill {
                    interpolation: gpui_px::FieldInterpolation::Smooth,
                },
                "Axisymmetric revolve",
                None,
                ColorScale::Plasma,
            ),
            "px.mesh_plot.surface3d" => (
                mesh_plot_surface_mesh("component-lab-surface3d"),
                Some(mesh_plot_surface_field("component-lab-surface-field")),
                MeshPlotView::Surface3d,
                gpui_px::MeshRenderMode::ScalarFill {
                    interpolation: gpui_px::FieldInterpolation::Smooth,
                },
                "Unstructured surface 3D",
                None,
                ColorScale::Viridis,
            ),
            "px.mesh_plot.large_mesh" => (
                mesh_plot_large_mesh("component-lab-large-mesh"),
                Some(mesh_plot_large_field("component-lab-large-field")),
                MeshPlotView::Surface3d,
                gpui_px::MeshRenderMode::ScalarFill {
                    interpolation: gpui_px::FieldInterpolation::Smooth,
                },
                "Large unstructured surface 3D",
                None,
                ColorScale::Viridis,
            ),
            "px.mesh_plot.picking" => {
                let mesh = mesh_plot_square_mesh("component-lab-picking-mesh", true);
                let field = mesh_plot_square_vertex_field("component-lab-picking-field");
                (
                    mesh,
                    Some(field),
                    MeshPlotView::Planar {
                        horizontal: CoordinateAxis::X,
                        vertical: CoordinateAxis::Y,
                    },
                    gpui_px::MeshRenderMode::ScalarFill {
                        interpolation: gpui_px::FieldInterpolation::Smooth,
                    },
                    "Mesh picking",
                    Some(MeshPlotPick {
                        plot_id: "component-lab-picking".into(),
                        mesh_id: "component-lab-picking-mesh".into(),
                        cell_index: 1,
                        cell_id: Some(2001),
                        nearest_vertex_index: Some(2),
                        vertex_id: Some(102),
                        world_position: [0.72, 0.72, 0.0],
                        displayed_value: Some(1.35),
                        field_id: Some("component-lab-picking-field".into()),
                    }),
                    ColorScale::Viridis,
                )
            }
            _ => {
                let mode = match choice_prop(story, "mode", "combined").as_ref() {
                    "mesh" => gpui_px::MeshRenderMode::Mesh,
                    "smooth_fill" => gpui_px::MeshRenderMode::ScalarFill {
                        interpolation: gpui_px::FieldInterpolation::Smooth,
                    },
                    "flat_fill" => gpui_px::MeshRenderMode::ScalarFill {
                        interpolation: gpui_px::FieldInterpolation::Flat,
                    },
                    "filled_contours" => gpui_px::MeshRenderMode::FilledContours {
                        levels: ContourLevels::Count(6),
                    },
                    "isolines" => gpui_px::MeshRenderMode::Isolines {
                        levels: ContourLevels::Count(6),
                    },
                    _ => gpui_px::MeshRenderMode::FillAndIsolines {
                        levels: ContourLevels::Count(6),
                    },
                };
                (
                    mesh_plot_square_mesh("component-lab-mesh", false),
                    Some(mesh_plot_square_vertex_field("component-lab-field")),
                    MeshPlotView::Planar {
                        horizontal: CoordinateAxis::X,
                        vertical: CoordinateAxis::Y,
                    },
                    mode,
                    "Mesh plot",
                    None,
                    ColorScale::Viridis,
                )
            }
        };

        let mut chart = mesh_plot(mesh)
            .view(view)
            .mode(mode)
            .color_scale(color_scale)
            .title(title)
            .design(design)
            .interactions(PlotInteractions::inspect_and_navigate())
            .wireframe(if bool_prop(story, "wireframe", true) {
                gpui_px::Wireframe::overlay()
            } else {
                gpui_px::Wireframe::hidden()
            });
        if let Some(field) = field {
            chart = chart.field(field);
        }
        if let Some(selection) = selection {
            chart = chart.selection(selection);
        }
        chart = if bool_prop(story, "fill", true) {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_contour_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let size = number_prop(story, "size", 24.0).round().clamp(12.0, 40.0) as usize;
        let z = scalar_field_data(size, size);
        let mut chart = contour(&z, size, size)
            .title("Density Bands")
            .thresholds(vec![-0.8, -0.4, 0.0, 0.4, 0.8])
            .color_scale(ColorScale::Plasma)
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_isoline_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let size = number_prop(story, "size", 24.0).round().clamp(12.0, 40.0) as usize;
        let z = scalar_field_data(size, size);
        let mut chart = isoline(&z, size, size)
            .title("Level Curves")
            .levels(vec![-0.6, -0.2, 0.2, 0.6])
            .color(theme_chart_hex(theme.text_secondary))
            .stroke_width(1.5)
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_pie_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_pie_like_chart_story(story, scope, design, cx, bool_prop(story, "donut", false))
    }

    pub(super) fn render_donut_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_pie_like_chart_story(story, scope, design, cx, true)
    }

    pub(super) fn render_pie_like_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
        donut_chart: bool,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let count = number_prop(story, "slices", 5.0).round().clamp(3.0, 8.0) as usize;
        let labels = (0..count)
            .map(|index| format!("S{}", index + 1))
            .collect::<Vec<_>>();
        let values = (0..count)
            .map(|index| 12.0 + (index as f64 * 1.7).sin().abs() * 36.0 + index as f64 * 4.0)
            .collect::<Vec<_>>();
        let mut chart = if donut_chart {
            donut(&values)
        } else {
            pie(&values)
        }
        .labels(&labels)
        .title(if donut_chart { "Share" } else { "Mix" })
        .colors(&px_category_palette(&theme))
        .design(design);

        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_boxplot_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let groups = number_prop(story, "groups", 5.0).round().clamp(3.0, 8.0) as usize;
        let (x, y) = boxplot_story_data(groups);
        let mut chart = boxplot(&x, &y)
            .title("Distribution")
            .bins(groups)
            .box_color(px_primary_hex(&theme))
            .median_color(px_secondary_hex(&theme))
            .design(design);

        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_treemap_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let root = treemap_story_data();
        let mut chart = treemap(&root)
            .title("Toolkit Surface")
            .tiling_method(tiling_method(&choice_prop(story, "tiling", "squarify")))
            .padding(2.0)
            .design(design);

        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_surface3d_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let size = number_prop(story, "size", 22.0).round().clamp(8.0, 34.0) as usize;
        let z = scalar_field_data(size, size);
        let mut chart = surface3d(&z, size, size)
            .title("Surface Response")
            .colormap(surface_colormap(&choice_prop(story, "colormap", "viridis")))
            .wireframe(bool_prop(story, "wireframe", false))
            .design(design);

        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };

        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_histogram_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let values: Vec<f64> = (0..48)
            .map(|i| ((f64::from(i) * 0.37).sin() + (f64::from(i) * 0.13).cos()) * 10.0)
            .collect();
        let mut chart = histogram(&values)
            .title("Distribution Histogram")
            .color(px_primary_hex(&theme))
            .bins(10)
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_violin_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let categories = ["Low", "Mid", "High"];
        let groups = vec![
            (0..24).map(|i| (f64::from(i) * 0.4).sin() * 2.0 + 3.0).collect(),
            (0..24).map(|i| (f64::from(i) * 0.3).cos() * 2.5 + 5.0).collect(),
            (0..24).map(|i| (f64::from(i) * 0.5).sin() * 1.8 + 7.0).collect(),
        ];
        let mut chart = violin(&categories, &groups)
            .title("Group Density")
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_ridgeline_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let labels = ["Band A", "Band B", "Band C"];
        let series = vec![
            (0..24).map(|i| (f64::from(i) * 0.35).sin() * 1.5 + 2.0).collect(),
            (0..24).map(|i| (f64::from(i) * 0.42).cos() * 1.8 + 4.5).collect(),
            (0..24).map(|i| (f64::from(i) * 0.28).sin() * 2.0 + 6.5).collect(),
        ];
        let mut chart = ridgeline(&labels, &series)
            .title("Ridgeline Density")
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_hexbin_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let (x, y) = scatter_story_data(64);
        let mut chart = hexbin(&x, &y)
            .title("Hexbin Density")
            .radius(0.9)
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_density_contour_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let (x, y) = scatter_story_data(48);
        let mut chart = density_contour(&x, &y)
            .title("Density Contours")
            .thresholds(6)
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_voronoi_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let (x, y) = scatter_story_data(18);
        let mut chart = voronoi(&x, &y)
            .title("Voronoi Tessellation")
            .show_delaunay(true)
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_sankey_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let nodes = ["Source", "Stage A", "Stage B", "Output"];
        let links = [(0, 1, 24.0), (0, 2, 16.0), (1, 3, 20.0), (2, 3, 14.0)];
        let mut chart = sankey(&nodes, &links)
            .title("Signal Flow")
            .colors(&px_category_palette(&theme))
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_chord_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let labels = ["L", "R", "C", "LFE"];
        let matrix = vec![
            vec![0.0, 8.0, 5.0, 2.0],
            vec![8.0, 0.0, 5.0, 2.0],
            vec![5.0, 5.0, 0.0, 3.0],
            vec![2.0, 2.0, 3.0, 0.0],
        ];
        let mut chart = chord(&labels, &matrix)
            .title("Channel Coupling")
            .colors(&px_category_palette(&theme))
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_network_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let nodes = ["In", "EQ", "Comp", "Limiter", "Out"];
        let edges = [(0, 1), (1, 2), (2, 3), (3, 4), (1, 3)];
        let mut chart = network(&nodes, &edges)
            .title("Routing Graph")
            .colors(&px_category_palette(&theme))
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    fn sample_hierarchy_root() -> HierarchyInputNode {
        HierarchyInputNode::branch(
            "Workspace",
            [
                HierarchyInputNode::branch(
                    "UI",
                    [
                        HierarchyInputNode::new("Button", 18.0),
                        HierarchyInputNode::new("Slider", 14.0),
                    ],
                ),
                HierarchyInputNode::branch(
                    "Charts",
                    [
                        HierarchyInputNode::new("Line", 20.0),
                        HierarchyInputNode::new("Mesh", 24.0),
                    ],
                ),
            ],
        )
    }

    pub(super) fn render_sunburst_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let root = Self::sample_hierarchy_root();
        let mut chart = sunburst(&root).title("Sunburst").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_icicle_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let root = Self::sample_hierarchy_root();
        let mut chart = icicle(&root).title("Icicle").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_pack_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let root = Self::sample_hierarchy_root();
        let mut chart = pack(&root).title("Circle Pack").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_tree_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let root = Self::sample_hierarchy_root();
        let mut chart = tree(&root).title("Tree").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_dendrogram_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let root = Self::sample_hierarchy_root();
        let mut chart = dendrogram(&root).title("Dendrogram").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_polar_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let angles: Vec<f64> = (0..37).map(|i| f64::from(i) * 10.0).collect();
        let radii: Vec<f64> = angles
            .iter()
            .map(|deg| 0.55 + 0.45 * deg.to_radians().cos())
            .collect();
        let mut chart = polar(&angles, &radii).title("Cardioid Polar").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_radar_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let axes = ["Bass", "Mids", "Presence", "Brilliance", "Air"];
        let values = [0.85, 0.72, 0.9, 0.68, 0.76];
        let mut chart = radar(&axes, &values).title("Tonal Balance").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_choropleth_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let features = vec![
            GeoFeature::polygon(
                "West",
                vec![
                    (-120.0, 20.0),
                    (-60.0, 20.0),
                    (-60.0, 55.0),
                    (-120.0, 55.0),
                    (-120.0, 20.0),
                ],
            ),
            GeoFeature::polygon(
                "East",
                vec![
                    (-10.0, 35.0),
                    (40.0, 35.0),
                    (40.0, 62.0),
                    (-10.0, 62.0),
                    (-10.0, 35.0),
                ],
            ),
        ];
        let values = [0.42, 0.84];
        let mut chart = choropleth(&features, &values)
            .title("Regional Coverage")
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_scatter_geo_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let lons = [-122.4, -74.0, 2.35, 139.69, 151.2];
        let lats = [37.77, 40.71, 48.85, 35.68, -33.86];
        let mut chart = scatter_geo(&lons, &lats)
            .title("Listening Rooms")
            .color(px_primary_hex(&theme))
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_line3d_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let (x, y, z): (Vec<f64>, Vec<f64>, Vec<f64>) = (0..48)
            .map(|i| {
                let t = f64::from(i) * 0.25;
                (t.cos(), t.sin(), t * 0.1)
            })
            .fold((Vec::new(), Vec::new(), Vec::new()), |mut acc, p| {
                acc.0.push(p.0);
                acc.1.push(p.1);
                acc.2.push(p.2);
                acc
            });
        let mut chart = line3d(&x, &y, &z).title("3D Helix").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_scatter3d_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let (x, y) = scatter_story_data(36);
        let z: Vec<f64> = x
            .iter()
            .zip(y.iter())
            .map(|(xv, yv)| (xv * 0.4).sin() + (yv * 0.3).cos())
            .collect();
        let mut chart = scatter3d(&x, &y, &z).title("3D Point Cloud").design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_surface_isometric_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let size = 16usize;
        let z = scalar_field_data(size, size);
        let mut chart = surface_isometric(&z, size, size)
            .title("Isometric Surface")
            .design(design);
        chart = if fill {
            chart
                .fill()
                .min_size(min_width, min_height)
                .aspect_ratio(self.layout_constraints.aspect_ratio)
        } else {
            chart.size(min_width, min_height)
        };
        render_chart_result(chart.build(), theme)
    }

    pub(super) fn render_facet_grid_chart_story(
        &self,
        story: &ComponentStory,
        scope: &str,
        design: Arc<DesignSystem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fill = bool_prop(story, "fill", true);
        let (min_width, min_height) = self.chart_minimum(scope);
        let (x, y) = scatter_story_data(24);
        let hist_a = match histogram(&x).title("X").build() {
            Ok(c) => c,
            Err(err) => return render_chart_error(err, theme),
        };
        let hist_b = match histogram(&y).title("Y").build() {
            Ok(c) => c,
            Err(err) => return render_chart_error(err, theme),
        };
        let mut grid = facet_grid(1, 2)
            .title("Facet Grid")
            .col_labels(&["X Dist", "Y Dist"])
            .design(design)
            .push(hist_a)
            .push(hist_b)
            .size(min_width, min_height);
        if fill {
            grid = grid.fill();
        }
        render_chart_result(grid.build(), theme)
    }

    pub(super) fn render_bode_plot_chart_story(
        &self,
        _story: &ComponentStory,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (min_width, min_height) = self.chart_minimum(scope);
        let freqs: Vec<f64> = (0..32)
            .map(|i| 20.0 * (1000.0_f64).powf(f64::from(i) / 31.0))
            .collect();
        let mags: Vec<f64> = freqs
            .iter()
            .map(|&f| -3.0 * (1.0 + (f / 2000.0).powi(2)).log10())
            .collect();
        let phases: Vec<f64> = freqs.iter().map(|&f| -(f / 2000.0).atan()).collect();
        let plot = BodePlot::new("Bode Response", freqs, mags, &phases);
        render_chart_result(
            plot.build(min_width.max(320.0), min_height.max(280.0)),
            theme,
        )
    }

    pub(super) fn render_csd_waterfall_chart_story(
        &self,
        _story: &ComponentStory,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (min_width, min_height) = self.chart_minimum(scope);
        let freqs: Vec<f64> = (0..24)
            .map(|i| 100.0 * (100.0_f64).powf(f64::from(i) / 23.0))
            .collect();
        let slice_times_ms = vec![0.0, 1.5, 3.0, 4.5];
        let slices_db = slice_times_ms
            .iter()
            .map(|&t| {
                freqs
                    .iter()
                    .map(|&f| -t * 4.5 - (f / 1000.0).ln().abs() * 3.0)
                    .collect()
            })
            .collect();
        let chart = CsdWaterfallChart {
            frequencies_hz: freqs,
            slice_times_ms,
            slices_db,
            title: "CSD Waterfall".into(),
            cursor: None,
        };
        render_chart_result(chart.build(min_width, min_height), theme)
    }

    pub(super) fn render_wavelet_decay_chart_story(
        &self,
        _story: &ComponentStory,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (min_width, min_height) = self.chart_minimum(scope);
        let times_ms: Vec<f64> = (0..12).map(|i| f64::from(i) * 2.0).collect();
        let frequencies_hz: Vec<f64> = (0..10)
            .map(|i| 50.0 * (200.0_f64).powf(f64::from(i) / 9.0))
            .collect();
        let mut mags_db = Vec::with_capacity(times_ms.len() * frequencies_hz.len());
        for &f in &frequencies_hz {
            for &t in &times_ms {
                mags_db.push(-t * 1.4 - (f / 400.0).ln().abs() * 4.0);
            }
        }
        let chart = WaveletDecayChart {
            times_ms,
            frequencies_hz,
            mags_db,
            title: "Wavelet Decay".into(),
        };
        render_chart_result(chart.build(min_width, min_height), theme)
    }

    pub(super) fn render_campbell_diagram_chart_story(
        &self,
        _story: &ComponentStory,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (min_width, min_height) = self.chart_minimum(scope);
        let rpms: Vec<f64> = (0..12).map(|i| 600.0 + f64::from(i) * 300.0).collect();
        let frequencies_hz: Vec<f64> = (0..12).map(|i| 20.0 + f64::from(i) * 40.0).collect();
        let mut mags_db = Vec::with_capacity(rpms.len() * frequencies_hz.len());
        for &f in &frequencies_hz {
            for &r in &rpms {
                let order_f = CampbellDiagram::order_frequency_hz(2.0, r);
                mags_db.push(-((f - order_f).abs() * 0.15).min(40.0));
            }
        }
        let chart = CampbellDiagram {
            rpms,
            frequencies_hz,
            mags_db,
            order_lines: vec![1.0, 2.0, 4.0],
            title: "Campbell Diagram".into(),
            cursor: None,
        };
        render_chart_result(chart.build(min_width, min_height), theme)
    }

    pub(super) fn render_directivity_sonogram_chart_story(
        &self,
        _story: &ComponentStory,
        scope: &str,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let (min_width, min_height) = self.chart_minimum(scope);
        let freq: Vec<f64> = (0..12)
            .map(|i| 100.0 * (100.0_f64).powf(f64::from(i) / 11.0))
            .collect();
        let angles: Vec<f64> = (-9..=9).map(|i| f64::from(i) * 10.0).collect();
        let mut spl = Vec::with_capacity(freq.len() * angles.len());
        for &angle in &angles {
            for &f in &freq {
                let beam = (angle.abs() / 45.0) * (f / 1000.0).max(0.2);
                spl.push(-beam * 6.0);
            }
        }
        let data = ContourPlotData {
            freq_count: freq.len(),
            angle_count: angles.len(),
            freq,
            angles,
            spl,
        };
        let sonogram = DirectivitySonogram::new(data, min_width, min_height);
        div()
            .w_full()
            .h_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .child(sonogram.render())
            .into_any_element()
    }

    pub(super) fn render_multi_tier_overlay_chart_story(
        &self,
        _story: &ComponentStory,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (min_width, min_height) = self.chart_minimum(scope);
        let freqs: Vec<f64> = (0..24)
            .map(|i| 20.0 * (1000.0_f64).powf(f64::from(i) / 23.0))
            .collect();
        let ref_spl: Vec<f64> = freqs
            .iter()
            .map(|&f| 85.0 - 0.8 * (f / 1000.0).ln().abs())
            .collect();
        let tier_s: Vec<f64> = ref_spl.iter().map(|v| v + 0.4).collect();
        let tier_r: Vec<f64> = ref_spl.iter().map(|v| v - 0.6).collect();
        let overlay = MultiTierOverlay {
            frequencies_hz: freqs,
            tiers: vec![
                ("Tier S".into(), px_primary_hex(&theme), tier_s),
                ("Tier R".into(), px_secondary_hex(&theme), tier_r),
            ],
            reference_spl_db: ref_spl,
            reference_label: "Measured".into(),
            tolerance_db: 1.5,
            title: "Multi-Tier Overlay".into(),
            cursor: None,
        };
        render_chart_result(overlay.build(min_width.max(320.0), min_height.max(220.0)), theme)
    }

    pub(super) fn chart_minimum(&self, scope: &str) -> (f32, f32) {
        if scope.starts_with("matrix-") {
            (220.0, 145.0)
        } else {
            (
                self.layout_constraints.min_width,
                self.layout_constraints.min_height,
            )
        }
    }

    #[cfg(all(feature = "visual-capture", target_os = "macos"))]
    pub(super) fn release_visual_capture_resources(&mut self, cx: &mut Context<Self>) {
        for showcase in self.ui_showcases.values() {
            showcase.update(cx, |showcase, _cx| {
                showcase.release_entity_handle();
            });
        }
        self.ui_showcases.clear();
    }
}

fn build_ui_showcase_entities(
    story_ids: &[String],
    cx: &mut Context<ComponentLab>,
) -> BTreeMap<String, Entity<Showcase>> {
    let mut showcases = BTreeMap::new();
    for story_id in story_ids {
        if let Some(section) = showcase_section_for_story_id(story_id) {
            let showcase = cx.new(|cx| Showcase::embedded_section(section, cx));
            showcases.insert(story_id.clone(), showcase);
        }
    }
    showcases
}

impl ComponentLab {
    /// Small in-UI overlay showing the last measured allocation deltas.
    pub(super) fn render_alloc_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let render_ok = self.last_render_alloc.count == 0;
        let mouse_ok = self.last_mouse_move_alloc.count == 0;
        let last_ok = self.last_sample.as_ref().is_none_or(|(_, s)| s.count == 0);

        div()
            .id("alloc-overlay")
            .absolute()
            .top_4()
            .right_4()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(if render_ok && mouse_ok && last_ok {
                theme.surface
            } else {
                theme.error
            })
            .text_color(if render_ok && mouse_ok && last_ok {
                theme.text_primary
            } else {
                theme.text_on_accent
            })
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                Text::new(format!(
                    "render: {} bytes / {} allocs",
                    self.last_render_alloc.bytes, self.last_render_alloc.count
                ))
                .size(TextSize::Xs),
            )
            .child(
                Text::new(format!(
                    "mouse: {} bytes / {} allocs",
                    self.last_mouse_move_alloc.bytes, self.last_mouse_move_alloc.count
                ))
                .size(TextSize::Xs),
            )
            .when_some(self.last_sample.as_ref(), |el, (label, snapshot)| {
                el.child(
                    Text::new(format!(
                        "last ({label}): {} bytes / {} allocs",
                        snapshot.bytes, snapshot.count
                    ))
                    .size(TextSize::Xs),
                )
            })
            .into_any_element()
    }
}

impl Render for ComponentLab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for stale in self.backend_compare.borrow_mut().drain_stale_images() {
            let _ = window.drop_image(stale);
        }
        let theme = cx.theme();
        let sampling_enabled = self.alloc_sampling_enabled();

        // Detect window resize and sample allocations triggered by it only
        // when allocation sampling is active.
        let current_size = window.bounds().size;
        let resized = self
            .last_window_size
            .is_some_and(|last| last != current_size);
        self.last_window_size = Some(current_size);
        if resized && sampling_enabled {
            self.record_sample("resize");
        }

        if self.visual_capture_mode {
            let story = self.selected_story();
            let design = design_for_theme_preset(self.selected_theme_preset());
            let constraints = self.layout_constraints;
            let result = AccessibilityScope::new(
                cx.entity_id(),
                div()
                    .id("gpui-component-lab-visual-capture")
                    .size_full()
                    .flex()
                    .bg(theme.background)
                    .text_color(theme.text_primary)
                    .child(
                        apply_preview_builder_style(
                            div()
                                .id("gpui-component-lab-visual-capture-surface")
                                .size_full()
                                .flex()
                                .gap(px(constraints.gap)),
                            constraints,
                            theme,
                        )
                        .p(px(constraints.padding))
                        .child(self.render_story_preview(
                            story,
                            "visual-capture",
                            false,
                            design,
                            cx,
                        )),
                    ),
            )
            .into_any_element();
            if sampling_enabled {
                self.last_render_alloc = self.record_sample("visual-capture-render");
            }
            return result;
        }

        // Sync child entity state only when it changes so stable subtrees are
        // not marked dirty on every frame.
        {
            let sidebar = self.sidebar_entity.read(cx);
            if sidebar.selected_story_id != self.selected_story_id
                || sidebar.live_status != self.live_status
                || sidebar.registry_len != self.registry.len()
            {
                let live_status = self.live_status.clone();
                self.sidebar_entity.update(cx, |sidebar, _cx| {
                    sidebar
                        .selected_story_id
                        .clone_from(&self.selected_story_id);
                    sidebar.live_status = live_status;
                    sidebar.registry_len = self.registry.len();
                });
            }
        }

        {
            let toolbar = self.toolbar_entity.read(cx);
            let story = self.selected_story();
            let viewport = self.selected_viewport();
            let theme_preset = self.selected_theme_preset();
            if toolbar.story_id != story.id
                || toolbar.viewport_id != viewport.id.as_ref()
                || toolbar.theme_id != theme_preset.id.as_ref()
                || toolbar.matrix_mode != self.matrix_mode
            {
                self.toolbar_entity.update(cx, |toolbar, _cx| {
                    toolbar.story_id.clone_from(&story.id);
                    toolbar.viewport_id = viewport.id.to_string();
                    toolbar.theme_id = theme_preset.id.to_string();
                    toolbar.matrix_mode = self.matrix_mode;
                });
            }
        }

        {
            let controls = self.controls_panel_entity.read(cx);
            let story_id = self.selected_story().id.as_str();
            let constraints = self.layout_constraints;
            if controls.story_id != story_id
                || controls.story_revision != self.story_revision
                || controls.layout_constraints != constraints
                || controls.save_status != self.save_status
            {
                let story_id = story_id.to_owned();
                let story_revision = self.story_revision;
                let save_status = self.save_status.clone();
                self.controls_panel_entity.update(cx, |controls, _cx| {
                    controls.story_id = story_id;
                    controls.story_revision = story_revision;
                    controls.layout_constraints = constraints;
                    controls.save_status = save_status;
                });
            }
        }

        {
            let preview = self.preview_area_entity.read(cx);
            let story_id = self.selected_story().id.as_str();
            let viewport_id = self.selected_viewport().id.as_ref();
            let theme_id = self.selected_theme_preset().id.as_ref();
            let motion_id = self.selected_motion_preset().id.as_ref();
            let constraints = self.layout_constraints;
            let backend_compare_generation = self.backend_compare.borrow().completed_generation();
            if preview.story_id != story_id
                || preview.viewport_id != viewport_id
                || preview.theme_id != theme_id
                || preview.motion_id != motion_id
                || preview.story_revision != self.story_revision
                || preview.layout_constraints != constraints
                || preview.matrix_mode != self.matrix_mode
                || preview.matrix_page != self.matrix_page
                || preview.backend_compare_generation != backend_compare_generation
            {
                let story_id = story_id.to_owned();
                let viewport_id = viewport_id.to_owned();
                let theme_id = theme_id.to_owned();
                let motion_id = motion_id.to_owned();
                let story_revision = self.story_revision;
                let matrix_page = self.matrix_page;
                self.preview_area_entity.update(cx, |preview, _cx| {
                    preview.story_id = story_id;
                    preview.viewport_id = viewport_id;
                    preview.theme_id = theme_id;
                    preview.motion_id = motion_id;
                    preview.story_revision = story_revision;
                    preview.layout_constraints = constraints;
                    preview.matrix_mode = self.matrix_mode;
                    preview.matrix_page = matrix_page;
                    preview.backend_compare_generation = backend_compare_generation;
                });
            }
        }

        let result = div()
            .id("gpui-component-lab-root")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text_primary)
            .flex()
            .when(cfg!(feature = "profiler") && sampling_enabled, |el| {
                let entity = self.entity.clone();
                el.on_mouse_move({
                    let entity = entity.clone();
                    move |_event, _window, cx| {
                        entity.update(cx, |this, _cx| {
                            this.last_mouse_move_alloc = this.record_sample("mouse-move");
                        });
                    }
                })
                .on_mouse_down(MouseButton::Left, {
                    let entity = entity.clone();
                    move |_event, _window, cx| {
                        entity.update(cx, |this, _cx| {
                            this.record_sample("mouse-down");
                        });
                    }
                })
                .on_mouse_up(MouseButton::Left, {
                    let entity = entity.clone();
                    move |_event, _window, cx| {
                        entity.update(cx, |this, _cx| {
                            this.record_sample("mouse-up");
                        });
                    }
                })
                .on_scroll_wheel({
                    let entity = entity.clone();
                    move |_event, _window, cx| {
                        entity.update(cx, |this, _cx| {
                            this.record_sample("scroll");
                        });
                    }
                })
            })
            .child(self.sidebar_entity.clone())
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .p_5()
                    .child(self.toolbar_entity.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(self.preview_area_entity.clone()),
                            )
                            .child(self.controls_panel_entity.clone()),
                    ),
            );

        if sampling_enabled {
            self.last_render_alloc = self.record_sample("render");
        }
        let result = if self.show_alloc_overlay {
            result.child(self.render_alloc_overlay(cx)).into_any_element()
        } else {
            result.into_any_element()
        };
        AccessibilityScope::new(cx.entity_id(), result).into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Persistent child render entities
// ---------------------------------------------------------------------------

/// Persistent sidebar for the component lab.
///
/// Only re-renders when the selected story or live-reload status changes.
struct LabSidebar {
    selected_story_id: String,
    live_status: Option<SharedString>,
    registry_len: usize,
    parent: WeakEntity<ComponentLab>,
}

impl LabSidebar {
    fn new(parent: WeakEntity<ComponentLab>, cx: &mut Context<Self>) -> Self {
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        Self {
            selected_story_id: String::new(),
            live_status: None,
            registry_len: 0,
            parent,
        }
    }
}

impl Render for LabSidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let body = match self
            .parent
            .update(cx, |parent, cx| parent.render_sidebar(cx))
        {
            Ok(element) => element,
            Err(_) => div().into_any_element(),
        };
        AccessibilityScope::new(entity_id, body)
    }
}

/// Persistent toolbar for the component lab.
///
/// Only re-renders when the active story, viewport, theme or matrix mode
/// changes.
struct LabToolbar {
    story_id: String,
    viewport_id: String,
    theme_id: String,
    matrix_mode: bool,
    parent: WeakEntity<ComponentLab>,
}

impl LabToolbar {
    fn new(parent: WeakEntity<ComponentLab>, cx: &mut Context<Self>) -> Self {
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        Self {
            story_id: String::new(),
            viewport_id: String::new(),
            theme_id: String::new(),
            matrix_mode: false,
            parent,
        }
    }
}

impl Render for LabToolbar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let body = match self
            .parent
            .update(cx, |parent, cx| parent.render_toolbar(cx))
        {
            Ok(element) => element,
            Err(_) => div().into_any_element(),
        };
        AccessibilityScope::new(entity_id, body)
    }
}

/// Persistent controls panel for the component lab.
///
/// Only re-renders when the active story, layout constraints or save status
/// changes.
struct LabControlsPanel {
    story_id: String,
    story_revision: u64,
    layout_constraints: PreviewLayoutConstraints,
    save_status: Option<SharedString>,
    parent: WeakEntity<ComponentLab>,
}

impl LabControlsPanel {
    fn new(parent: WeakEntity<ComponentLab>, cx: &mut Context<Self>) -> Self {
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        Self {
            story_id: String::new(),
            story_revision: 0,
            layout_constraints: PreviewLayoutConstraints::default(),
            save_status: None,
            parent,
        }
    }
}

impl Render for LabControlsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let body = match self
            .parent
            .update(cx, |parent, cx| parent.render_controls_panel(cx))
        {
            Ok(element) => element,
            Err(_) => div().into_any_element(),
        };
        AccessibilityScope::new(entity_id, body)
    }
}

/// Persistent preview area for the component lab.
///
/// Only re-renders when the active story, viewport, theme, motion, layout
/// constraints or matrix mode changes.
struct LabPreviewArea {
    story_id: String,
    viewport_id: String,
    theme_id: String,
    motion_id: String,
    story_revision: u64,
    layout_constraints: PreviewLayoutConstraints,
    matrix_mode: bool,
    matrix_page: usize,
    backend_compare_generation: u64,
    parent: WeakEntity<ComponentLab>,
}

impl LabPreviewArea {
    fn new(parent: WeakEntity<ComponentLab>, cx: &mut Context<Self>) -> Self {
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        Self {
            story_id: String::new(),
            viewport_id: String::new(),
            theme_id: String::new(),
            motion_id: String::new(),
            story_revision: 0,
            layout_constraints: PreviewLayoutConstraints::default(),
            matrix_mode: false,
            matrix_page: 0,
            backend_compare_generation: 0,
            parent,
        }
    }
}

impl Render for LabPreviewArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let body = match self
            .parent
            .update(cx, |parent, cx| parent.render_preview_area(cx))
        {
            Ok(element) => element,
            Err(_) => div().into_any_element(),
        };
        AccessibilityScope::new(entity_id, body)
    }
}
