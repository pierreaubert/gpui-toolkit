use super::super::render::freq_spl_plot_margins;
use super::super::types::{
    ChartId, Colormap, ContourRenderMode, DirectivityPlane, LoadState, PlotSection,
};
use crate::api::Runtime;
use crate::api::{
    ContourPlotData, extract_cea2034_curves_original, fetch_available_speakers, fetch_contour_data,
    fetch_directivity_data, fetch_measurement_plot_data, is_auth_error, measurement_image_url,
    parse_plot,
};
use crate::auth::{ApiKey, delete_api_key, load_api_key, mask_key, save_api_key};
use crate::render::{
    render_generic_bars, render_generic_freq_chart, render_generic_polar, render_generic_subplots,
};
use crate::types::{GRAPH_CATALOG, GraphDef, GraphRenderer, PlotData};
use crate::api::{Curve, DirectivityData};
use d3rs::brush::{BrushSelection, BrushState};
use d3rs::color::D3Color;
use d3rs::gpu3d::{Surface3DState, SurfacePlotType};
use d3rs::scale::{LinearScale, LogScale};
use d3rs::zoom::ZoomState;
use gpui::prelude::*;
use gpui::{deferred, *};
use gpui_builder::{
    Axis, ContainerNode, LayoutNode, Sizing, SlotNode, solve, types::LayoutPreferences,
};
use gpui_design::DesignExt;
use gpui_ui_kit::theme::ThemeExt;
use gpui_ui_kit::{SelectOption, Spinner, SpinnerSize};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Expensive marching-squares output retained independently from GPUI element
/// construction. Elements are rebuilt on ordinary invalidations; contour
/// geometry only changes when the fetched data, render mode, or heatmap dimensions do.
#[derive(Clone)]
pub(super) struct ContourGeometryCache {
    pub(super) data_revision: u64,
    pub(super) mode: ContourRenderMode,
    pub(super) heatmap_dims: Option<(usize, usize)>,
    pub(super) contours: Option<Arc<[d3rs::contour::Contour]>>,
    pub(super) bands: Option<Arc<[d3rs::contour::ContourBand]>>,
    pub(super) heatmap: Option<Arc<d3rs::shape::HeatmapData>>,
}

/// Cached contour/band/heatmap geometry for the directivity-curves contour plot.
#[derive(Clone)]
pub(super) struct DirectivityGeometryCache {
    pub(super) data_revision: u64,
    pub(super) mode: ContourRenderMode,
    pub(super) spl_range: (f64, f64),
    pub(super) angle_range: (f64, f64),
    pub(super) contours: Option<Arc<[d3rs::contour::Contour]>>,
    pub(super) bands: Option<Arc<[d3rs::contour::ContourBand]>>,
    pub(super) heatmap: Option<Arc<d3rs::shape::HeatmapData>>,
}

/// Whether the API-key popup may appear in this host context.
///
/// The key is only for the spinorama demo. Native runs of this binary
/// are that demo. On wasm, the hosting page declares itself via
/// `data-demo="spinorama"` (see `index.html`); other demos declare a
/// different demo, and gallery captures pass `qa=1` — neither may be
/// blocked by the spinorama popup.
pub fn key_popup_allowed_here() -> bool {
    #[cfg(target_family = "wasm")]
    {
        if gpui_miniapp::web_query_param("qa").as_deref() == Some("1") {
            return false;
        }
        if let Some(demo) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
            .and_then(|el| el.get_attribute("data-demo"))
        {
            return demo == "spinorama";
        }
        true
    }
    #[cfg(not(target_family = "wasm"))]
    {
        std::env::var_os("SPINORAMA_NO_KEY_POPUP").is_none()
    }
}

/// Comparable fingerprint of the `Surface3DConfig` inputs owned by
/// `SpinoramaApp`, used to avoid calling `Surface3DElement::set_config`
/// (which unconditionally clears the 3D geometry cache) on unchanged orbit frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Surface3DConfigKey {
    pub(super) colormap: Colormap,
    pub(super) wireframe: bool,
    pub(super) background_rgb_bits: [u32; 3],
    pub(super) opacity_bits: u32,
    pub(super) isolines: bool,
    pub(super) show_grid: bool,
    pub(super) chart_only: bool,
    pub(super) azimuth_bits: u32,
    pub(super) elevation_bits: u32,
    pub(super) spherical: bool,
}

fn build_speaker_options(speakers: &[String]) -> Arc<[SelectOption]> {
    speakers
        .iter()
        .map(|speaker| {
            let shared: SharedString = speaker.clone().into();
            SelectOption::new(shared.clone(), shared)
        })
        .collect()
}

/// Main application state
pub struct SpinoramaApp {
    pub runtime: Arc<Runtime>,
    // Speaker list
    pub speakers: Vec<String>,
    pub(super) speaker_options_cache: Arc<[SelectOption]>,
    pub speakers_load_state: LoadState,
    // Version list for selected speaker
    pub versions: Vec<String>,
    pub versions_load_state: LoadState,
    // Selection state
    pub selected_speaker: Option<String>,
    pub selected_version: Option<String>,
    pub selected_measurement: String,
    // Data state
    pub cea2034_curves: HashMap<String, Curve>,
    pub directivity_data: Option<DirectivityData>,
    pub contour_data: Option<ContourPlotData>,
    pub(super) contour_data_revision: u64,
    pub(super) contour_geometry_cache: Rc<RefCell<Option<ContourGeometryCache>>>,
    pub(super) directivity_geometry_cache: Rc<RefCell<Option<DirectivityGeometryCache>>>,
    pub data_load_state: LoadState,
    // UI state
    pub current_section: PlotSection,
    pub speaker_dropdown_open: bool,
    pub version_dropdown_open: bool,
    pub section_dropdown_open: bool,
    pub hidden_cea2034_curves: HashSet<String>,
    pub hidden_directivity_curves: HashSet<String>,
    // Contour render mode for each plot (SPL Horizontal Contour, Directivity Contour)
    pub contour_mode_spl: ContourRenderMode,
    pub contour_mode_directivity: ContourRenderMode,
    // Colormap selection for contour plots
    pub contour_colormap: Colormap,
    // Zoom state for frequency/SPL plots (CEA2034, horizontal/vertical SPL)
    pub freq_spl_zoom: ZoomState,
    pub freq_spl_brush: BrushState,
    // Zoom state for SPL contour plot
    pub spl_contour_zoom: ZoomState,
    #[allow(dead_code)]
    pub spl_contour_brush: BrushState,
    // Zoom state for directivity contour plot
    pub directivity_contour_zoom: ZoomState,
    #[allow(dead_code)]
    pub directivity_contour_brush: BrushState,
    // Track which chart is currently being brushed (for event handling)
    pub active_brush_chart: Option<ChartId>,
    // Chart bounds for mouse position calculation (window-relative)
    // These are shared via Rc<RefCell> to allow capture in closures
    pub freq_spl_chart_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub spl_contour_chart_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub directivity_contour_chart_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,

    // Polar directivity plot state
    pub polar_selected_frequencies: Vec<f64>,
    pub polar_plane: DirectivityPlane,

    // 3D surface plot state
    pub surface_rotation_azimuth: f32,
    pub surface_rotation_elevation: f32,
    pub surface_state: Rc<RefCell<Surface3DState>>,
    pub(super) surface_element: Option<d3rs::gpu3d::Surface3DElement>,
    pub(super) sphere_element: Option<d3rs::gpu3d::Surface3DElement>,
    pub(super) surface_data_revision: u64,
    pub(super) sphere_data_revision: Option<(u64, usize)>,
    pub(super) surface_config_key: Option<Surface3DConfigKey>,
    pub(super) sphere_config_key: Option<Surface3DConfigKey>,
    pub surface_wireframe: bool,
    pub surface_isolines: bool,
    pub surface_opacity: f32,
    #[allow(dead_code)]
    pub surface_plot_type: SurfacePlotType,
    pub surface_show_grid: bool,
    pub sphere_freq_idx: usize,

    // Polar contour plot state
    pub polar_contour_freq_range: (f64, f64),

    // Layout: available content dimensions (updated each render)
    pub content_width: f32,
    pub content_height: f32,

    // Static image generation (headless capture): render only the chart
    // content, optionally with external title, trace colors and DI domain
    // taken from the source Plotly payload.
    // API-key gate: key held in memory, persisted only in the OS
    // credential store (native) — never on wasm.
    pub api_key: Option<ApiKey>,
    pub key_focus: FocusHandle,
    pub key_show_plain: bool,
    pub show_key_popup: bool,
    pub key_input: String,
    pub key_error: Option<String>,
    /// Picture mode: no key, only the public PNG result is shown.
    pub picture_mode: bool,
    /// Demo mode: no key, interactive JSON data from the 10-speaker demo
    /// API at `https://api.spinorama.org/demo/v1`.
    pub use_demo_api: bool,
    // Generic graph (all spinorama.org plots) state
    pub generic_plot: Option<PlotData>,
    pub generic_load_state: LoadState,
    pub selected_graph_index: usize,
    pub graph_dropdown_open: bool,
    pub hidden_generic_traces: HashSet<String>,

    pub chart_only: bool,
    pub title_override: Option<String>,
    pub trace_colors: HashMap<String, D3Color>,
    /// Per-curve marker shapes for the CEA2034 view (scan style).
    pub cea_marker_symbols: HashMap<String, d3rs::shape::SymbolType>,
    /// Per-curve marker sizes for the CEA2034 view (scan style).
    pub cea_marker_sizes: HashMap<String, f32>,
    /// Dense grid tick values (x hertz, y dB) for the CEA2034 view.
    pub cea_grid_tickvals: Option<(Vec<f64>, Vec<f64>)>,
    pub di_domain: (f64, f64),
    pub contour_plane_label: &'static str,
}

impl SpinoramaApp {
    pub(super) fn solve_shell_layout(
        &self,
        width: f32,
        height: f32,
        header_height: f32,
    ) -> (f32, f32, f32, f32) {
        let root_children: &[LayoutNode<'_>] = &[
            SlotNode::new("header", Sizing::Fixed(header_height)).into_node(),
            SlotNode::new("content", Sizing::flex(300.0)).into_node(),
        ];
        let root = ContainerNode::new("root", Axis::Vertical, Sizing::flex(0.0), root_children)
            .into_node();
        let prefs = LayoutPreferences::new(&[], &[]);
        let solved = solve(&root, width, height, &prefs);
        let header = solved.find("header").unwrap_or(&solved);
        let content = solved.find("content").unwrap_or(&solved);
        (header.width, header.height, content.width, content.height)
    }

    /// Scale factor for font sizes relative to 800px reference width.
    /// Clamped to [0.7, 1.2] so text stays readable at small sizes
    /// and doesn't get oversized on large displays.
    pub(super) fn font_scale(&self) -> f32 {
        (self.content_width / 800.0).clamp(0.7, 1.2)
    }

    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut app = Self::new_offline(cx);
        let offline = std::env::var_os("SPINORAMA_OFFLINE").is_some();
        if offline {
            return app;
        }
        // `?demo=1` / `SPINORAMA_USE_DEMO=1` starts in demo mode (no key,
        // 10 speakers, full interactive charts).
        if crate::api::demo_api_requested() {
            app.enter_demo_mode(cx);
            return app;
        }
        // Saved key (OS credential store / env) skips the popup; the
        // popup is shown again only when that key is rejected (401/403).
        app.api_key = load_api_key();
        if app.api_key.is_some() {
            app.load_speakers(cx);
        } else if key_popup_allowed_here() {
            app.show_key_popup = true;
        } else {
            // The key is only for the spinorama demo: embedded, gallery
            // (qa=1), or other-demo contexts never show the popup and go
            // straight to the public picture.
            app.picture_mode = true;
            app.load_speakers(cx);
        }
        app
    }

    /// The catalog graph currently selected in the generic sections.
    pub fn current_graph(&self) -> &'static GraphDef {
        &GRAPH_CATALOG[self.selected_graph_index.min(GRAPH_CATALOG.len() - 1)]
    }

    /// Measurement name whose public PNG is shown in picture mode.
    pub fn picture_measurement(&self) -> &'static str {
        if self.is_generic_section() {
            self.current_graph().measurement
        } else {
            match self.current_section {
                PlotSection::CEA2034 => "CEA2034",
                PlotSection::HorizontalSPL => "SPL Horizontal",
                PlotSection::VerticalSPL => "SPL Vertical",
                PlotSection::Contour
                | PlotSection::Surface3D
                | PlotSection::PolarContour => "SPL Horizontal Contour",
                PlotSection::PolarDirectivity => "SPL Horizontal Radar",
                PlotSection::SurfaceSphere => "SPL Horizontal Globe",
                _ => "CEA2034",
            }
        }
    }

    pub fn is_generic_section(&self) -> bool {
        matches!(
            self.current_section,
            PlotSection::FrequencyChart | PlotSection::PolarChart | PlotSection::BarChart
        )
    }

    fn api_key_string(&self) -> Option<String> {
        if self.use_demo_api {
            return None;
        }
        self.api_key.as_ref().map(|k| k.as_str().to_string())
    }

    /// Handles a 401/403: drops the rejected key and reopens the popup.
    pub(super) fn handle_auth_error(&mut self, cx: &mut Context<Self>) {
        self.api_key = None;
        let _ = delete_api_key();
        self.key_error = Some("That API key was rejected. Enter a valid key, try the demo, or continue without one.".into());
        self.show_key_popup = true;
        self.picture_mode = false;
        self.use_demo_api = false;
        cx.notify();
    }

    /// Validates and stores a key entered in the popup, then loads data.
    pub fn submit_api_key(&mut self, cx: &mut Context<Self>) {
        let Some(key) = ApiKey::new(self.key_input.clone()) else {
            self.key_error = Some("Enter an API key, try the demo, or continue without one.".into());
            cx.notify();
            return;
        };
        if let Err(e) = save_api_key(&key) {
            self.key_error = Some(e);
            cx.notify();
            return;
        }
        self.api_key = Some(key);
        self.key_input.clear();
        self.key_error = None;
        self.show_key_popup = false;
        self.picture_mode = false;
        self.use_demo_api = false;
        self.load_speakers(cx);
        cx.notify();
    }

    /// Enters demo mode: 10 speakers, interactive JSON data, no key.
    pub fn enter_demo_mode(&mut self, cx: &mut Context<Self>) {
        self.use_demo_api = true;
        self.api_key = None;
        self.show_key_popup = false;
        self.key_error = None;
        self.key_input.clear();
        self.picture_mode = false;
        self.cea2034_curves.clear();
        self.directivity_data = None;
        self.contour_data = None;
        self.generic_plot = None;
        self.data_load_state = LoadState::Idle;
        self.load_speakers(cx);
        cx.notify();
    }

    /// Leaves demo mode and reopens the key popup to choose full/picture.
    pub fn exit_demo_mode(&mut self, cx: &mut Context<Self>) {
        self.use_demo_api = false;
        self.show_key_popup = true;
        self.picture_mode = false;
        self.cea2034_curves.clear();
        self.directivity_data = None;
        self.contour_data = None;
        self.generic_plot = None;
        self.data_load_state = LoadState::Idle;
        self.speakers.clear();
        self.speaker_options_cache = Arc::from([]);
        self.versions.clear();
        self.selected_speaker = None;
        self.selected_version = None;
        self.speakers_load_state = LoadState::Idle;
        self.versions_load_state = LoadState::Idle;
        cx.notify();
    }

    /// Enters picture mode: public PNG results, no measurement data.
    pub fn continue_without_key(&mut self, cx: &mut Context<Self>) {
        self.show_key_popup = false;
        self.key_error = None;
        self.key_input.clear();
        self.use_demo_api = false;
        self.picture_mode = true;
        self.load_speakers(cx);
        cx.notify();
    }

    /// Handles keys while the API-key popup is open.
    ///
    /// Paste (Cmd/Ctrl+V) reads the GPUI clipboard directly, typing
    /// appends, Backspace deletes, Enter submits, Escape continues
    /// without a key. This deliberately avoids a nested text-input
    /// entity inside the overlay.
    pub fn handle_key_popup_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let paste_modifier = ks.modifiers.platform || ks.modifiers.control;
        match ks.key.as_str() {
            "v" if paste_modifier => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.key_input.push_str(text.trim());
                    self.key_error = None;
                }
            }
            "a" if paste_modifier => {}
            "c" if paste_modifier && self.key_show_plain => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    self.key_input.clone(),
                ));
            }
            "backspace" => {
                self.key_input.pop();
            }
            "enter" => self.submit_api_key(cx),
            "escape" => self.continue_without_key(cx),
            _ => {
                // Printable characters and pasted text arrive through
                // the platform text-input handler
                // (`replace_text_in_range`), not here — handling them in
                // both places would insert every character twice.
            }
        }
        cx.notify();
    }

    /// Reopens the key popup (header action / picture-mode banner).
    pub fn open_key_popup(&mut self, cx: &mut Context<Self>) {
        self.show_key_popup = true;
        cx.notify();
    }

    /// Forgets the stored key and returns to picture mode.
    pub fn forget_api_key(&mut self, cx: &mut Context<Self>) {
        self.api_key = None;
        let _ = delete_api_key();
        self.use_demo_api = false;
        self.picture_mode = true;
        self.show_key_popup = false;
        self.cea2034_curves.clear();
        self.directivity_data = None;
        self.contour_data = None;
        self.generic_plot = None;
        self.data_load_state = LoadState::Idle;
        self.load_speakers(cx);
        cx.notify();
    }

    /// Creates a viewer without starting network requests.
    pub fn new_offline(cx: &mut Context<Self>) -> Self {
        let runtime = Arc::new(Runtime::new());
        let key_focus = cx.focus_handle();

        Self {
            runtime,
            speakers: Vec::new(),
            speaker_options_cache: Arc::from([]),
            speakers_load_state: LoadState::Idle,
            versions: Vec::new(),
            versions_load_state: LoadState::Idle,
            selected_speaker: None,
            selected_version: None,
            selected_measurement: "CEA2034".to_string(),
            cea2034_curves: HashMap::new(),
            directivity_data: None,
            contour_data: None,
            contour_data_revision: 0,
            contour_geometry_cache: Rc::new(RefCell::new(None)),
            directivity_geometry_cache: Rc::new(RefCell::new(None)),
            data_load_state: LoadState::Idle,
            current_section: crate::spinorama_section::initial_section(),
            speaker_dropdown_open: false,
            version_dropdown_open: false,
            section_dropdown_open: false,
            hidden_cea2034_curves: HashSet::new(),
            hidden_directivity_curves: HashSet::new(),
            contour_mode_spl: ContourRenderMode::default(),
            contour_mode_directivity: ContourRenderMode::default(),
            contour_colormap: Colormap::default(),
            // Zoom for freq/SPL plots: X=20Hz-20kHz (log), Y=-40 to 10 dB (linear)
            freq_spl_zoom: ZoomState::new(20.0, 20000.0, -40.0, 10.0).with_log_x(true),
            freq_spl_brush: BrushState::new(),
            // Zoom for SPL contour: X=100Hz-20kHz (log), Y=-180 to 180 deg (linear)
            spl_contour_zoom: ZoomState::new(100.0, 20000.0, -180.0, 180.0).with_log_x(true),
            spl_contour_brush: BrushState::new(),
            // Zoom for directivity contour: same ranges
            directivity_contour_zoom: ZoomState::new(100.0, 20000.0, -180.0, 180.0)
                .with_log_x(true),
            directivity_contour_brush: BrushState::new(),
            active_brush_chart: None,
            // Initialize chart bounds as None - will be captured during render
            freq_spl_chart_bounds: Rc::new(RefCell::new(None)),
            spl_contour_chart_bounds: Rc::new(RefCell::new(None)),
            directivity_contour_chart_bounds: Rc::new(RefCell::new(None)),

            // Polar directivity plot state - default frequencies at octaves
            polar_selected_frequencies: vec![100.0, 1000.0, 10000.0],
            polar_plane: DirectivityPlane::default(),

            // 3D surface plot state
            surface_rotation_azimuth: 45.0,
            surface_rotation_elevation: 30.0,
            surface_state: Rc::new(RefCell::new(Surface3DState::new(3.5, 45.0, 30.0))),
            surface_element: None,
            sphere_element: None,
            surface_data_revision: u64::MAX,
            sphere_data_revision: None,
            surface_config_key: None,
            sphere_config_key: None,
            surface_wireframe: false,
            surface_isolines: false,
            surface_opacity: 1.0,
            surface_show_grid: true,

            // Polar contour frequency range (20Hz - 20kHz)
            surface_plot_type: SurfacePlotType::Cartesian,
            sphere_freq_idx: 0,
            polar_contour_freq_range: (20.0, 20000.0),
            content_width: 800.0,
            content_height: 600.0,
            api_key: None,
            key_focus,
            key_show_plain: false,
            show_key_popup: false,
            key_input: String::new(),
            key_error: None,
            picture_mode: false,
            use_demo_api: false,
            generic_plot: None,
            generic_load_state: LoadState::Idle,
            selected_graph_index: 0,
            graph_dropdown_open: false,
            hidden_generic_traces: HashSet::new(),
            chart_only: false,
            title_override: None,
            trace_colors: HashMap::new(),
            cea_marker_symbols: HashMap::new(),
            cea_marker_sizes: HashMap::new(),
            cea_grid_tickvals: None,
            di_domain: (-5.0, 45.0),
            contour_plane_label: "Horizontal",
        }
    }

    /// Replaces the contour data and invalidates cached contour geometry.
    #[cfg(all(target_os = "macos", feature = "capture-bench"))]
    pub fn set_contour_data(&mut self, data: ContourPlotData) {
        self.contour_data = Some(data);
        self.contour_data_revision = self.contour_data_revision.wrapping_add(1);
        self.contour_geometry_cache.borrow_mut().take();
        self.directivity_geometry_cache.borrow_mut().take();
    }

    pub(super) fn load_speakers(&mut self, cx: &mut Context<Self>) {
        // Unit tests must not spawn real network tasks on the
        // app's Tokio runtime from the GPUI test scheduler.
        #[cfg(test)]
        {
            let _ = cx;
            self.speakers_load_state = LoadState::Loaded;
        }
        #[cfg(not(test))]
        self.load_speakers_live(cx);
    }

    #[cfg(not(test))]
    fn load_speakers_live(&mut self, cx: &mut Context<Self>) {
        self.speakers_load_state = LoadState::Loading;
        let runtime = self.runtime.clone();
        let api_key = self.api_key_string();
        let use_demo = self.use_demo_api;

        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let result: Result<Vec<String>, String> = runtime
                .spawn(async move { fetch_available_speakers(api_key.as_deref(), use_demo).await })
                .await
                .map_err(|e| e.clone())
                .and_then(|r| r);

            match result {
                Ok(speakers) => {
                    let _ = this.update(cx, |app, cx| {
                        app.speakers = speakers;
                        app.speaker_options_cache = build_speaker_options(&app.speakers);
                        app.speakers_load_state = LoadState::Loaded;
                        // Auto-select first speaker and load its versions
                        if let Some(first_speaker) = app
                            .speakers
                            .iter()
                            .find(|s| s.as_str() == "KEF R3")
                            .or_else(|| app.speakers.first())
                            .cloned()
                        {
                            app.selected_speaker = Some(first_speaker);
                            app.load_versions(cx);
                        }
                        cx.notify();
                    });
                }
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        if is_auth_error(&e) && app.api_key.is_some() {
                            app.speakers_load_state = LoadState::Idle;
                            app.handle_auth_error(cx);
                            return;
                        }
                        app.speakers_load_state = LoadState::Error(e);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Loads the selected catalog graph for the generic sections.
    pub fn load_generic_data(&mut self, cx: &mut Context<Self>) {
        let Some(speaker) = self.selected_speaker.clone() else {
            return;
        };
        let Some(version) = self.selected_version.clone() else {
            return;
        };
        if self.picture_mode {
            self.generic_load_state = LoadState::Loaded;
            cx.notify();
            return;
        }
        let def = self.current_graph();
        let measurement = def.measurement;
        self.generic_load_state = LoadState::Loading;
        let runtime = self.runtime.clone();
        let api_key = self.api_key_string();
        let use_demo = self.use_demo_api;
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            // Fetch on the runtime (Send), apply state on the GPUI thread.
            enum Loaded {
                Plot(Box<PlotData>),
                Contour(ContourPlotData),
                Directivity(DirectivityData),
            }
            let result: Result<Loaded, String> = runtime
                .spawn({
                    let speaker = speaker.clone();
                    let version = version.clone();
                    let api_key = api_key.clone();
                    async move {
                        match def.renderer {
                            GraphRenderer::Contour | GraphRenderer::Surface3d => Ok(Loaded::Contour(
                                crate::api::fetch_contour_measurement(
                                    &speaker,
                                    &version,
                                    measurement,
                                    api_key.as_deref(),
                                    use_demo,
                                )
                                .await?,
                            )),
                            GraphRenderer::Sphere => Ok(Loaded::Directivity(
                                fetch_directivity_data(&speaker, &version, api_key.as_deref(), use_demo)
                                    .await?,
                            )),
                            _ => {
                                let raw = fetch_measurement_plot_data(
                                    &speaker,
                                    &version,
                                    measurement,
                                    api_key.as_deref(),
                                    use_demo,
                                )
                                .await?;
                                Ok(Loaded::Plot(Box::new(parse_plot(&raw)?)))
                            }
                        }
                    }
                })
                .await
                .map_err(|e| e.clone())
                .and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(Loaded::Plot(plot)) => app.generic_plot = Some(*plot),
                    Ok(Loaded::Contour(data)) => {
                        app.contour_data = Some(data);
                        app.contour_data_revision = app.contour_data_revision.wrapping_add(1);
                        app.contour_geometry_cache.borrow_mut().take();
                    }
                    Ok(Loaded::Directivity(data)) => {
                        app.directivity_data = Some(data);
                        app.contour_data_revision = app.contour_data_revision.wrapping_add(1);
                        app.directivity_geometry_cache.borrow_mut().take();
                    }
                    Err(e) => {
                        if is_auth_error(&e) && app.api_key.is_some() {
                            app.generic_load_state = LoadState::Idle;
                            app.handle_auth_error(cx);
                            return;
                        }
                        app.generic_load_state = LoadState::Error(e);
                        cx.notify();
                        return;
                    }
                }
                app.generic_load_state = LoadState::Loaded;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_versions(&mut self, cx: &mut Context<Self>) {
        let Some(speaker) = self.selected_speaker.clone() else {
            return;
        };

        self.versions_load_state = LoadState::Loading;
        self.versions.clear();
        self.selected_version = None;
        let runtime = self.runtime.clone();
        let api_key = self.api_key_string();
        let use_demo = self.use_demo_api;

        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let result: Result<Vec<String>, String> = runtime
                .spawn({
                    let speaker = speaker.clone();
                    let api_key = api_key.clone();
                    async move {
                        crate::api::fetch_versions(&speaker, api_key.as_deref(), use_demo).await
                    }
                })
                .await
                .map_err(|e| e.clone())
                .and_then(|r| r);

            match result {
                Ok(versions) => {
                    let _ = this.update(cx, |app, cx| {
                        if app.selected_speaker.as_ref() != Some(&speaker) {
                            return;
                        }
                        app.versions = versions;
                        app.versions_load_state = LoadState::Loaded;
                        // Auto-select first version and load speaker data
                        if let Some(first_version) = app.versions.first().cloned() {
                            app.selected_version = Some(first_version);
                            app.load_speaker_data(cx);
                        }
                        cx.notify();
                    });
                }
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        if app.selected_speaker.as_ref() != Some(&speaker) {
                            return;
                        }
                        if is_auth_error(&e) && app.api_key.is_some() {
                            app.versions_load_state = LoadState::Idle;
                            app.handle_auth_error(cx);
                            return;
                        }
                        app.versions_load_state = LoadState::Error(e);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn load_speaker_data(&mut self, cx: &mut Context<Self>) {
        let Some(speaker) = self.selected_speaker.clone() else {
            return;
        };
        let Some(version) = self.selected_version.clone() else {
            return;
        };

        if self.picture_mode {
            // Picture mode never requests measurement data.
            self.data_load_state = LoadState::Loaded;
            self.generic_load_state = LoadState::Loaded;
            cx.notify();
            return;
        }
        self.data_load_state = LoadState::Loading;
        let runtime = self.runtime.clone();
        let api_key = self.api_key_string();
        let use_demo = self.use_demo_api;
        let measurement = self.selected_measurement.clone();

        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            // Fetch CEA2034 data
            let cea2034_result: Result<HashMap<String, Curve>, String> = runtime
                .spawn({
                    let speaker = speaker.clone();
                    let version = version.clone();
                    let measurement = measurement.clone();
                    let api_key = api_key.clone();
                    async move {
                        let plot_data = fetch_measurement_plot_data(
                            &speaker,
                            &version,
                            &measurement,
                            api_key.as_deref(),
                            use_demo,
                        )
                        .await
                        .map_err(|e| e.clone())?;
                        extract_cea2034_curves_original(&plot_data, &measurement)
                            .map_err(|e| e.clone())
                    }
                })
                .await
                .map_err(|e| e.clone())
                .and_then(|r| r);

            // Fetch directivity data
            let directivity_result: Option<DirectivityData> = runtime
                .spawn({
                    let speaker = speaker.clone();
                    let version = version.clone();
                    let api_key = api_key.clone();
                    async move {
                        fetch_directivity_data(&speaker, &version, api_key.as_deref(), use_demo)
                            .await
                            .ok()
                    }
                })
                .await
                .ok()
                .flatten();

            // Fetch contour data (SPL Horizontal Contour)
            let contour_result: Option<ContourPlotData> = runtime
                .spawn({
                    let speaker = speaker.clone();
                    let version = version.clone();
                    let api_key = api_key.clone();
                    async move {
                        fetch_contour_data(&speaker, &version, "horizontal", api_key.as_deref(), use_demo)
                            .await
                            .ok()
                    }
                })
                .await
                .ok()
                .flatten();

            match cea2034_result {
                Ok(curves) => {
                    let _ = this.update(cx, |app, cx| {
                        if app.selected_speaker.as_ref() != Some(&speaker)
                            || app.selected_version.as_ref() != Some(&version)
                        {
                            return;
                        }
                        app.cea2034_curves = curves;
                        app.directivity_data = directivity_result;
                        app.contour_data = contour_result;
                        app.contour_data_revision = app.contour_data_revision.wrapping_add(1);
                        app.contour_geometry_cache.borrow_mut().take();
                        app.directivity_geometry_cache.borrow_mut().take();
                        app.data_load_state = LoadState::Loaded;
                        if app.is_generic_section() {
                            app.load_generic_data(cx);
                        }
                        cx.notify();
                    });
                }
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        if app.selected_speaker.as_ref() != Some(&speaker)
                            || app.selected_version.as_ref() != Some(&version)
                        {
                            return;
                        }
                        if is_auth_error(&e) && app.api_key.is_some() {
                            app.data_load_state = LoadState::Idle;
                            app.handle_auth_error(cx);
                            return;
                        }
                        app.data_load_state = LoadState::Error(e);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Returns the cached `SelectOption` list for `self.speakers`, rebuilding
    /// only when the underlying speaker list has changed.
    pub(super) fn speaker_options(&mut self) -> Arc<[SelectOption]> {
        let up_to_date = self.speaker_options_cache.len() == self.speakers.len()
            && self
                .speaker_options_cache
                .iter()
                .zip(self.speakers.iter())
                .all(|(opt, speaker)| opt.value.as_ref() == speaker.as_str());
        if !up_to_date {
            self.speaker_options_cache = build_speaker_options(&self.speakers);
        }
        Arc::clone(&self.speaker_options_cache)
    }

    pub fn render_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let speaker_dropdown_open = self.speaker_dropdown_open;
        let version_dropdown_open = self.version_dropdown_open;
        let section_dropdown_open = self.section_dropdown_open;

        // Only access/sync the ~1,200-entry cached speaker options when the
        // dropdown is actually open so closed frames do zero speaker work.
        let speaker_options = speaker_dropdown_open.then(|| self.speaker_options());

        let version_options: Vec<SelectOption> = if version_dropdown_open {
            self.versions
                .iter()
                .map(|v| SelectOption::new(v.clone(), v.clone()))
                .collect()
        } else {
            Vec::new()
        };

        let section_options: Vec<SelectOption> = if section_dropdown_open {
            PlotSection::all()
                .iter()
                .map(|s| SelectOption::new(s.label(), s.label()))
                .collect()
        } else {
            Vec::new()
        };

        let current_speaker = self.selected_speaker.clone();
        let current_version = self.selected_version.clone();
        let current_section = self.current_section.label();
        let is_loading_speakers = self.speakers_load_state == LoadState::Loading;
        let is_loading_versions = self.versions_load_state == LoadState::Loading;
        let is_loading_data = self.data_load_state == LoadState::Loading;
        let has_speaker = self.selected_speaker.is_some();

        let theme = cx.theme();
        let ds = cx.design();
        let narrow = self.content_width < 500.0;

        div()
            .w_full()
            .min_h(px(60.0))
            .bg(theme.surface)
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .px(px(ds.spacing.card_padding))
            .py(px(ds.spacing.control_padding_y))
            .gap(px(ds.spacing.section_gap))
            .when(narrow, |el| el.flex_col().items_start().gap(px(8.0)))
            // Speaker select
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ds.spacing.control_gap))
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .text_color(theme.text_secondary)
                            .child("Speaker:"),
                    )
                    .child(if is_loading_speakers {
                        div()
                            .id("speaker-loading")
                            .flex()
                            .items_center()
                            .gap(px(ds.spacing.control_gap))
                            .child(Spinner::new().size(SpinnerSize::Sm))
                            .child(
                                div()
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_muted)
                                    .child("Loading..."),
                            )
                    } else {
                        self.render_speaker_dropdown(
                            speaker_options,
                            current_speaker,
                            speaker_dropdown_open,
                            cx,
                        )
                    }),
            )
            // Version select (only show if speaker is selected)
            .when(has_speaker, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ds.spacing.control_gap))
                        .child(
                            div()
                                .text_size(px(ds.typography.small_size))
                                .text_color(theme.text_secondary)
                                .child("Version:"),
                        )
                        .child(if is_loading_versions {
                            div()
                                .id("version-loading")
                                .flex()
                                .items_center()
                                .gap(px(ds.spacing.control_gap))
                                .child(Spinner::new().size(SpinnerSize::Sm))
                                .child(
                                    div()
                                        .text_size(px(ds.typography.small_size))
                                        .text_color(theme.text_muted)
                                        .child("Loading..."),
                                )
                        } else {
                            self.render_version_dropdown(
                                version_options,
                                current_version,
                                version_dropdown_open,
                                cx,
                            )
                        }),
                )
            })
            // Plot type select
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ds.spacing.control_gap))
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .text_color(theme.text_secondary)
                            .child("Plot:"),
                    )
                    .child(self.render_section_dropdown(
                        section_options,
                        current_section,
                        section_dropdown_open,
                        cx,
                    )),
            )
            // API-key status / actions
            .child(
                div()
                    .id("header-api-key")
                    .ml_auto()
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y * 0.5))
                    .rounded(px(ds.corners.sm))
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .cursor_pointer()
                    .child(if self.use_demo_api {
                        "Demo data (10 speakers) — change"
                    } else if self.api_key.is_some() {
                        "API key ✓ — change"
                    } else if self.picture_mode {
                        "Picture mode — enter key"
                    } else {
                        "Enter API key"
                    })
                    .on_click(cx.listener(|this, _, _w, cx| this.open_key_popup(cx))),
            )
            .when(self.api_key.is_some(), |el| {
                el.child(
                    div()
                        .id("header-forget-key")
                        .px(px(ds.spacing.control_padding_x))
                        .py(px(ds.spacing.control_padding_y * 0.5))
                        .rounded(px(ds.corners.sm))
                        .text_size(px(ds.typography.small_size))
                        .text_color(theme.text_muted)
                        .cursor_pointer()
                        .child("Forget key")
                        .on_click(cx.listener(|this, _, _w, cx| this.forget_api_key(cx))),
                )
            })
            .when(self.use_demo_api, |el| {
                el.child(
                    div()
                        .id("header-exit-demo")
                        .px(px(ds.spacing.control_padding_x))
                        .py(px(ds.spacing.control_padding_y * 0.5))
                        .rounded(px(ds.corners.sm))
                        .text_size(px(ds.typography.small_size))
                        .text_color(theme.text_muted)
                        .cursor_pointer()
                        .child("Exit demo")
                        .on_click(cx.listener(|this, _, _w, cx| this.exit_demo_mode(cx))),
                )
            })
            // Loading indicator
            .when(is_loading_data, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ds.spacing.control_gap))
                        .ml_auto()
                        .child(Spinner::new().size(SpinnerSize::Sm))
                        .child(
                            div()
                                .text_size(px(ds.typography.small_size))
                                .text_color(theme.text_muted)
                                .child("Loading data..."),
                        ),
                )
            })
    }

    pub(super) fn render_speaker_dropdown(
        &mut self,
        options: Option<Arc<[SelectOption]>>,
        current: Option<String>,
        is_open: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let ds = cx.design();
        let entity = cx.entity().clone();
        let entity_for_toggle = cx.entity().clone();

        div()
            .relative()
            .id("speaker-dropdown-container")
            .child(
                div()
                    .id("speaker-select")
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .min_w(px(200.0))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(ds.corners.md))
                    .cursor_pointer()
                    .text_size(px(ds.typography.small_size))
                    .hover(|s| s.border_color(theme.accent))
                    .child(
                        div()
                            .text_color(if current.is_some() {
                                theme.text_primary
                            } else {
                                theme.text_muted
                            })
                            .child(
                                current
                                    .clone()
                                    .unwrap_or_else(|| "Select speaker...".into()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * 0.85))
                            .text_color(theme.text_secondary)
                            .child("▼"),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                        entity_for_toggle.update(cx, |this, cx| {
                            this.speaker_dropdown_open = !this.speaker_dropdown_open;
                            this.version_dropdown_open = false;
                            this.section_dropdown_open = false;
                            cx.notify();
                        });
                    }),
            )
            .when_some(options.filter(|_| is_open), |el, options| {
                el.child(
                    deferred(
                        div()
                            .id("speaker-dropdown")
                            .absolute()
                            .top_full()
                            .left_0()
                            .mt(px(ds.spacing.grid_unit))
                            .w(px(300.0))
                            .max_h(px(400.0))
                            .overflow_y_scroll()
                            .bg(theme.surface)
                            .border_1()
                            .border_color(theme.border)
                            .rounded(px(ds.corners.md))
                            .shadow_lg()
                            .py(px(ds.spacing.control_padding_y * 0.5))
                            .children(options.iter().enumerate().map(|(i, opt)| {
                                let is_selected = current.as_deref() == Some(opt.value.as_ref());
                                let value = opt.value.clone();
                                let entity = entity.clone();

                                div()
                                    .id(ElementId::NamedInteger("speaker-opt".into(), i as u64))
                                    .px(px(ds.spacing.control_padding_x))
                                    .py(px(ds.spacing.control_padding_y * 0.75))
                                    .cursor_pointer()
                                    .text_size(px(ds.typography.small_size))
                                    .when(is_selected, |el| {
                                        el.bg(theme.accent).text_color(theme.text_on_accent)
                                    })
                                    .when(!is_selected, |el| {
                                        el.text_color(theme.text_secondary)
                                            .hover(|s| s.bg(theme.surface_hover))
                                    })
                                    .child(opt.label.clone())
                                    .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.selected_speaker = Some(value.to_string());
                                            this.speaker_dropdown_open = false;
                                            // Clear previous data when changing speaker
                                            this.cea2034_curves.clear();
                                            this.directivity_data = None;
                                            this.contour_data = None;
                                            this.hidden_cea2034_curves.clear();
                                            this.hidden_directivity_curves.clear();
                                            this.data_load_state = LoadState::Idle;
                                            // Load versions for this speaker
                                            this.load_versions(cx);
                                        });
                                    })
                            })),
                    )
                    .with_priority(1),
                )
            })
    }

    pub(super) fn render_version_dropdown(
        &mut self,
        options: Vec<SelectOption>,
        current: Option<String>,
        is_open: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let ds = cx.design();
        let entity = cx.entity().clone();
        let entity_for_toggle = cx.entity().clone();

        div()
            .relative()
            .id("version-dropdown-container")
            .child(
                div()
                    .id("version-select")
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .min_w(px(120.0))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(ds.corners.md))
                    .cursor_pointer()
                    .text_size(px(ds.typography.small_size))
                    .hover(|s| s.border_color(theme.accent))
                    .child(
                        div()
                            .text_color(if current.is_some() {
                                theme.text_primary
                            } else {
                                theme.text_muted
                            })
                            .child(
                                current
                                    .clone()
                                    .unwrap_or_else(|| "Select version...".into()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * 0.85))
                            .text_color(theme.text_secondary)
                            .child("▼"),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                        entity_for_toggle.update(cx, |this, cx| {
                            this.version_dropdown_open = !this.version_dropdown_open;
                            this.speaker_dropdown_open = false;
                            this.section_dropdown_open = false;
                            cx.notify();
                        });
                    }),
            )
            .when(is_open, |el| {
                el.child(
                    deferred(
                        div()
                            .id("version-dropdown")
                            .absolute()
                            .top_full()
                            .left_0()
                            .mt(px(ds.spacing.grid_unit))
                            .w(px(150.0))
                            .max_h(px(300.0))
                            .overflow_y_scroll()
                            .bg(theme.surface)
                            .border_1()
                            .border_color(theme.border)
                            .rounded(px(ds.corners.md))
                            .shadow_lg()
                            .py(px(ds.spacing.control_padding_y * 0.5))
                            .children(options.into_iter().enumerate().map(|(i, opt)| {
                                let is_selected = current.as_ref() == Some(&opt.value.to_string());
                                let value = opt.value.to_string();
                                let entity = entity.clone();

                                div()
                                    .id(ElementId::NamedInteger("version-opt".into(), i as u64))
                                    .px(px(ds.spacing.control_padding_x))
                                    .py(px(6.0))
                                    .cursor_pointer()
                                    .text_size(px(ds.typography.small_size))
                                    .when(is_selected, |el| {
                                        el.bg(theme.accent).text_color(theme.text_on_accent)
                                    })
                                    .when(!is_selected, |el| {
                                        el.text_color(theme.text_secondary)
                                            .hover(|s| s.bg(theme.surface_hover))
                                    })
                                    .child(opt.label)
                                    .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.selected_version = Some(value.clone());
                                            this.hidden_cea2034_curves.clear();
                                            this.hidden_directivity_curves.clear();
                                            this.version_dropdown_open = false;
                                            // Load speaker data with the selected version
                                            this.load_speaker_data(cx);
                                        });
                                    })
                            })),
                    )
                    .with_priority(1),
                )
            })
    }

    pub(super) fn render_section_dropdown(
        &mut self,
        options: Vec<SelectOption>,
        current: &'static str,
        is_open: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let ds = cx.design();
        let entity = cx.entity().clone();
        let entity_for_toggle = cx.entity().clone();

        div()
            .relative()
            .id("section-dropdown-container")
            .child(
                div()
                    .id("section-select")
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .min_w(px(180.0))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(ds.corners.md))
                    .cursor_pointer()
                    .text_size(px(ds.typography.small_size))
                    .hover(|s| s.border_color(theme.accent))
                    .child(div().text_color(theme.text_primary).child(current))
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * 0.85))
                            .text_color(theme.text_secondary)
                            .child("▼"),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                        entity_for_toggle.update(cx, |this, cx| {
                            this.section_dropdown_open = !this.section_dropdown_open;
                            this.speaker_dropdown_open = false;
                            this.version_dropdown_open = false;
                            cx.notify();
                        });
                    }),
            )
            .when(is_open, |el| {
                el.child(
                    deferred(
                        div()
                            .id("section-dropdown")
                            .absolute()
                            .top_full()
                            .left_0()
                            .mt(px(ds.spacing.grid_unit))
                            .w(px(200.0))
                            .bg(theme.surface)
                            .border_1()
                            .border_color(theme.border)
                            .rounded(px(ds.corners.md))
                            .shadow_lg()
                            .py(px(ds.spacing.control_padding_y * 0.5))
                            .children(options.into_iter().enumerate().map(|(i, opt)| {
                                let is_selected = current == opt.value.as_ref();
                                let label_str = opt.label.to_string();
                                let entity = entity.clone();

                                div()
                                    .id(ElementId::NamedInteger("section-opt".into(), i as u64))
                                    .px(px(ds.spacing.control_padding_x))
                                    .py(px(6.0))
                                    .cursor_pointer()
                                    .text_size(px(ds.typography.small_size))
                                    .when(is_selected, |el| {
                                        el.bg(theme.accent).text_color(theme.text_on_accent)
                                    })
                                    .when(!is_selected, |el| {
                                        el.text_color(theme.text_secondary)
                                            .hover(|s| s.bg(theme.surface_hover))
                                    })
                                    .child(opt.label)
                                    .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                                        let section = PlotSection::all()
                                            .into_iter()
                                            .find(|s| s.label() == label_str)
                                            .unwrap_or_default();
                                        entity.update(cx, |this, cx| {
                                            this.current_section = section;
                                            this.section_dropdown_open = false;
                                            if this.is_generic_section()
                                                && this.selected_speaker.is_some()
                                                && this.selected_version.is_some()
                                            {
                                                this.load_generic_data(cx);
                                            }
                                            cx.notify();
                                        });
                                    })
                            })),
                    )
                    .with_priority(1),
                )
            })
    }

    /// Returns true for sections where the content should fill the viewport
    /// (no scroll, surface element expands to fit).
    pub(super) fn is_fill_section(&self) -> bool {
        self.data_load_state == LoadState::Loaded
            && matches!(
                self.current_section,
                PlotSection::Surface3D | PlotSection::SurfaceSphere
            )
    }

    pub fn render_content(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        if let LoadState::Error(ref error) = self.speakers_load_state {
            return self.render_error(error, cx).into_any_element();
        }
        if let LoadState::Error(ref error) = self.versions_load_state {
            return self.render_error(error, cx).into_any_element();
        }
        let content: Div = if self.picture_mode && !self.chart_only {
            self.render_picture(cx)
        } else if self.is_generic_section() && !self.chart_only {
            self.render_generic(cx)
        } else {
            match self.data_load_state {
                LoadState::Idle => self.render_welcome(cx),
                LoadState::Loading => self.render_loading(cx),
                LoadState::Error(ref e) => self.render_error(e, cx),
                LoadState::Loaded => match self.current_section {
                    PlotSection::CEA2034 => self.render_cea2034_plot(cx),
                    PlotSection::HorizontalSPL => self.render_directivity_plot("horizontal", cx),
                    PlotSection::VerticalSPL => self.render_directivity_plot("vertical", cx),
                    PlotSection::Contour => self.render_contour_plot(cx),
                    PlotSection::PolarDirectivity => self.render_polar_directivity_plot(cx),
                    PlotSection::Surface3D => self.render_surface_3d_plot(cx),
                    PlotSection::SurfaceSphere => self.render_sphere_plot(cx),
                    PlotSection::PolarContour => self.render_polar_contour_plot(cx),
                    PlotSection::FrequencyChart
                    | PlotSection::PolarChart
                    | PlotSection::BarChart => self.render_generic(cx),
                },
            }
        };

        let theme = cx.theme();
        let ds = cx.design();
        let fill = self.is_fill_section();

        let mut container = div()
            .id("content-scroll")
            .flex_1()
            .bg(theme.background)
            .p(px(ds.spacing.card_padding));

        if !fill {
            // Scrollable for 2D chart sections
            container = container.overflow_y_scroll();
        }

        container
            .child(content)
            // Close dropdowns when clicking on content area
            .on_click(cx.listener(|this, _, _window, _cx| {
                this.speaker_dropdown_open = false;
                this.version_dropdown_open = false;
                this.section_dropdown_open = false;
            }))
            .into_any_element()
    }

    /// Picture mode: the public PNG result, with no data access.
    pub fn render_picture(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        let s = self.font_scale();
        let title = format!(
            "{} — {}",
            self.picture_measurement(),
            self.selected_speaker.as_deref().unwrap_or("Select a speaker")
        );
        let image = match (
            self.selected_speaker.as_ref(),
            self.selected_version.as_ref(),
        ) {
            (Some(speaker), Some(version)) => {
                match measurement_image_url(speaker, version, self.picture_measurement(), self.use_demo_api) {
                    Ok(url) => div()
                        .flex_1()
                        .child(
                            img(url)
                                .w_full()
                                .object_fit(gpui::ObjectFit::Contain),
                        )
                        .into_any_element(),
                    Err(e) => div().child(e).into_any_element(),
                }
            }
            _ => div()
                .text_color(theme.text_secondary)
                .child("Select a speaker and version to see the result picture.")
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ds.spacing.control_gap))
                    .child(
                        div()
                            .text_size(px(ds.typography.base_size * s))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .id("picture-enter-key")
                            .debug_selector(|| "picture-enter-key".to_string())
                            .px(px(ds.spacing.control_padding_x))
                            .py(px(ds.spacing.control_padding_y * 0.5))
                            .rounded(px(ds.corners.sm))
                            .bg(theme.accent)
                            .text_color(theme.text_on_accent)
                            .cursor_pointer()
                            .child("Enter API key for interactive data")
                            .on_click(cx.listener(|this, _, _w, cx| this.open_key_popup(cx))),
                    ),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size * s))
                    .text_color(theme.text_secondary)
                    .child("Picture only — measurement data requires an API key."),
            )
            .child(image)
    }

    /// Generic graph view for every catalog entry.
    pub fn render_generic(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        let s = self.font_scale();
        let def = self.current_graph();
        let title = format!(
            "{} — {}",
            def.label,
            self.selected_speaker.as_deref().unwrap_or("Unknown")
        );
        let header = div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.control_gap))
            .child(
                div()
                    .text_size(px(ds.typography.large_size * s))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
            .child(self.render_graph_dropdown(cx));
        let body: Div = match self.generic_load_state {
            LoadState::Idle => self.render_welcome(cx),
            LoadState::Loading => self.render_loading(cx),
            LoadState::Error(ref e) => self.render_error(e, cx),
            LoadState::Loaded => {
                let w = self.content_width;
                let h = (w * 0.5).min(self.content_height * 0.62).max(240.0);
                let subplot_view = self
                    .generic_plot
                    .as_ref()
                    .filter(|plot| !plot.layout.subplots.is_empty())
                    .map(|plot| {
                        let sheet_h = if self.chart_only {
                            (w * 1.64).min(self.content_height * 0.94)
                        } else {
                            h
                        };
                        (
                            render_generic_subplots(
                                plot,
                                def,
                                &self.hidden_generic_traces,
                                w,
                                sheet_h,
                                &theme,
                            ),
                            plot.layout.title.clone(),
                        )
                    });
                if let Some((chart, plot_title)) = subplot_view {
                    let sheet = div()
                        .flex()
                        .flex_col()
                        .gap(px(ds.spacing.section_gap))
                        .child(chart)
                        .child(self.render_generic_legend(cx));
                    if self.chart_only {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(ds.spacing.section_gap * 1.5))
                            .child(
                                div()
                                    .text_size(px(ds.typography.large_size * s))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(
                                        self.title_override
                                            .clone()
                                            .unwrap_or_else(|| plot_title.unwrap_or_default()),
                                    ),
                            )
                            .child(sheet)
                    } else {
                        sheet
                    }
                } else {
                    match def.renderer {
                    GraphRenderer::Contour => self.render_contour_plot(cx),
                    GraphRenderer::Surface3d => self.render_surface_3d_plot(cx),
                    GraphRenderer::Sphere => self.render_sphere_plot(cx),
                    GraphRenderer::PolarChart => match self.generic_plot {
                        Some(ref plot) => {
                            // Headless pictures fill the frame; the
                            // interactive view keeps its compact size.
                            let size = if self.chart_only {
                                w.min(h * 1.05)
                            } else {
                                w.min(h * 1.4).min(620.0)
                            };
                            let plot_title = plot.layout.title.clone();
                            let chart = div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(ds.spacing.section_gap))
                                .child(render_generic_polar(
                                    plot,
                                    &self.hidden_generic_traces,
                                    size,
                                    &theme,
                                ))
                                .child(self.render_generic_legend(cx));
                            if self.chart_only {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(ds.spacing.section_gap * 1.5))
                                    .child(
                                        div()
                                            .text_size(px(ds.typography.large_size * s))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .child(
                                                self.title_override
                                                    .clone()
                                                    .unwrap_or_else(|| plot_title.unwrap_or_default()),
                                            ),
                                    )
                                    .child(chart)
                            } else {
                                chart
                            }
                        }
                        None => self.render_welcome(cx),
                    },
                    GraphRenderer::BarChart => match self.generic_plot {
                        Some(ref plot) => div()
                            .flex()
                            .flex_col()
                            .gap(px(ds.spacing.section_gap))
                            .child(render_generic_bars(
                                plot,
                                &self.hidden_generic_traces,
                                w,
                                h,
                                &theme,
                            ))
                            .child(self.render_generic_legend(cx)),
                        None => self.render_welcome(cx),
                    },
                    _ => match self.generic_plot.clone() {
                        Some(ref plot) => {
                            let chart = div()
                                .flex()
                                .flex_col()
                                .gap(px(ds.spacing.section_gap))
                                .child(render_generic_freq_chart(
                                    plot,
                                    def,
                                    &self.hidden_generic_traces,
                                    w,
                                    h,
                                    &theme,
                                ))
                                .child(self.render_generic_legend(cx));
                            if self.chart_only {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(ds.spacing.section_gap * 1.5))
                                    .child(
                                        div()
                                            .text_size(px(ds.typography.large_size * s))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .child(self.title_override.clone().unwrap_or_else(|| {
                                                plot.layout.title.clone().unwrap_or_default()
                                            })),
                                    )
                                    .child(chart)
                            } else {
                                chart
                            }
                        }
                        None => self.render_welcome(cx),
                    },
                    }
                }
            }
        };
        if self.chart_only {
            return body;
        }
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(header)
            .child(body)
    }

    /// Legend swatch: a plain line, or a line with the trace marker
    /// shape at its centre when the trace uses markers.
    pub(crate) fn legend_swatch(
        symbol: Option<d3rs::shape::SymbolType>,
        color: D3Color,
    ) -> AnyElement {
        let Some(symbol) = symbol else {
            return div().w(px(16.0)).h(px(3.0)).bg(color.to_rgba()).into_any_element();
        };
        let marker_scale = crate::utils::markers::scale(symbol);
        if symbol == d3rs::shape::SymbolType::Circle {
            let diameter = 9.0 * marker_scale as f32;
            return div()
                .flex()
                .items_center()
                .child(div().w(px(16.0)).h(px(3.0)).bg(color.to_rgba()))
                .child(
                    div()
                        .absolute()
                        .w(px(diameter))
                        .h(px(diameter))
                        .rounded(px(diameter / 2.0))
                        .bg(color.to_rgba()),
                )
                .relative()
                .into_any_element();
        }
        let fill = color.to_rgba();
        gpui::canvas(
            move |_b, _w, _c| {},
            move |bounds, (), window, _cx| {
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = bounds.origin.y.into();
                let cy = oy + 7.0;
                let mut line = gpui::PathBuilder::stroke(px(3.0));
                line.move_to(gpui::point(px(ox), px(cy)));
                line.line_to(gpui::point(px(ox + 28.0), px(cy)));
                if let Ok(path) = line.build() {
                    window.paint_path(path, fill);
                }
                let marker = d3rs::shape::Symbol::new(symbol, 81.0 * marker_scale.powi(2));
                let mut builder = gpui::PathBuilder::fill();
                let mut any = false;
                for cmd in marker
                    .generate_at(f64::from(ox + 14.0), f64::from(cy))
                    .commands()
                {
                    match *cmd {
                        d3rs::shape::PathCommand::MoveTo { x, y } => {
                            builder.move_to(gpui::point(px(x as f32), px(y as f32)));
                            any = true;
                        }
                        d3rs::shape::PathCommand::LineTo { x, y } => {
                            builder.line_to(gpui::point(px(x as f32), px(y as f32)));
                        }
                        d3rs::shape::PathCommand::ClosePath => builder.close(),
                        _ => {}
                    }
                }
                if any && let Ok(path) = builder.build() {
                    window.paint_path(path, fill);
                }
            },
        )
        .w(px(28.0))
        .h(px(14.0))
        .into_any_element()
    }

    pub fn render_generic_legend(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        let Some(plot) = self.generic_plot.clone() else {
            return div();
        };
        // Same look and feel as the CEA2034 legend (render_legend):
        // entries centred on a muted rounded band.
        let font_size = (12.0 * self.font_scale()).round();
        let row_height = (font_size * 1.25).ceil().max(18.0);
        div()
            .flex()
            .flex_wrap()
            .justify_center()
            .items_center()
            .gap(px(ds.spacing.section_gap))
            .p(px(ds.spacing.card_padding))
            .bg(theme.muted)
            .rounded(px(ds.corners.md))
            .children(plot.traces.iter().enumerate().filter_map(|(i, trace)| {
                if !trace.visible || !trace.show_legend || trace.name.is_empty() {
                    return None;
                }
                let hidden = self.hidden_generic_traces.contains(&trace.name);
                let name = trace.name.clone();
                let color = trace.fill_color.unwrap_or(trace.color);
                Some(
                    div()
                        .id(ElementId::NamedInteger("generic-legend".into(), i as u64))
                        .flex()
                        .h(px(row_height))
                        .items_center()
                        .gap(px(ds.spacing.control_gap))
                        .rounded(px(ds.corners.sm))
                        .cursor_pointer()
                        .when(hidden, |el| el.opacity(0.35))
                        .hover(|el| el.bg(theme.surface_hover))
                        .child(Self::legend_swatch(
                            trace.marker_symbol.filter(|_| {
                                matches!(
                                    trace.mode,
                                    crate::types::TraceMode::Markers
                                        | crate::types::TraceMode::LinesMarkers
                                )
                            }),
                            color,
                        ))
                        .child(
                            div()
                                .h(px(row_height))
                                .line_height(px(row_height))
                                .text_size(px(font_size))
                                .text_color(theme.text_primary)
                                .child(trace.name.clone()),
                        )
                        .on_click(cx.listener(move |this, _, _w, cx| {
                            if this.hidden_generic_traces.contains(&name) {
                                this.hidden_generic_traces.remove(&name);
                            } else {
                                this.hidden_generic_traces.insert(name.clone());
                            }
                            cx.notify();
                        })),
                )
            }))
    }

    pub fn render_graph_dropdown(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let ds = cx.design();
        let entity = cx.entity().clone();
        let current = self.current_graph().label;
        let open = self.graph_dropdown_open;
        div()
            .relative()
            .id("graph-dropdown-container")
            .child(
                div()
                    .id("graph-select")
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .min_w(px(260.0))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(ds.corners.md))
                    .cursor_pointer()
                    .text_size(px(ds.typography.small_size))
                    .child(div().text_color(theme.text_primary).child(current))
                    .child(div().text_color(theme.text_secondary).child("▼"))
                    .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                        entity.update(cx, |this, cx| {
                            this.graph_dropdown_open = !this.graph_dropdown_open;
                            cx.notify();
                        });
                    }),
            )
            .when(open, |el| {
                let entity = cx.entity().clone();
                el.child(
                    deferred(
                        div()
                            .id("graph-dropdown")
                            .absolute()
                            .top_full()
                            .left_0()
                            .mt(px(ds.spacing.grid_unit))
                            .w(px(340.0))
                            .max_h(px(400.0))
                            .overflow_y_scroll()
                            .bg(theme.surface)
                            .border_1()
                            .border_color(theme.border)
                            .rounded(px(ds.corners.md))
                            .shadow_lg()
                            .py(px(ds.spacing.control_padding_y * 0.5))
                            .children(GRAPH_CATALOG.iter().enumerate().map(|(i, g)| {
                                let selected = i == self.selected_graph_index;
                                let entity = entity.clone();
                                div()
                                    .id(ElementId::NamedInteger("graph-opt".into(), i as u64))
                                    .px(px(ds.spacing.control_padding_x))
                                    .py(px(6.0))
                                    .cursor_pointer()
                                    .text_size(px(ds.typography.small_size))
                                    .when(selected, |el| {
                                        el.bg(theme.accent).text_color(theme.text_on_accent)
                                    })
                                    .when(!selected, |el| {
                                        el.text_color(theme.text_secondary)
                                            .hover(|st| st.bg(theme.surface_hover))
                                    })
                                    .child(g.label)
                                    .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.selected_graph_index = i;
                                            this.graph_dropdown_open = false;
                                            this.hidden_generic_traces.clear();
                                            this.load_generic_data(cx);
                                            cx.notify();
                                        });
                                    })
                            })),
                    )
                    .with_priority(1),
                )
            })
    }

    /// Modal popup asking for the API key.
    pub fn render_key_popup(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let ds = cx.design();
        let key_error = self.key_error.clone();
        let key_len = self.key_input.chars().count();
        let masked: String = if self.key_show_plain {
            self.key_input.clone()
        } else {
            mask_key(&self.key_input)
        };
        div()
            .id("key-popup-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000088))
            // Swallow clicks so nothing behind the modal reacts.
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .id("key-popup")
                    .track_focus(&self.key_focus)
                    .focusable()
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _w, cx| {
                        this.handle_key_popup_key(event, cx);
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .w(px(440.0))
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.section_gap))
                    .p(px(ds.spacing.card_padding))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(ds.corners.lg))
                    .shadow_lg()
                    .child(
                        div()
                            .text_size(px(ds.typography.large_size))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child("Spinorama API key"),
                    )
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .text_color(theme.text_secondary)
                            .child("Full access needs an API key. Without one, try the demo (10 speakers, full interactive charts) or continue to the result picture only."),
                    )
                    // Self-managed masked field: click to focus, type or
                    // paste (Cmd/Ctrl+V). Display is `*` per character.
                    .child(KeyInputElement {
                        focus_handle: self.key_focus.clone(),
                        entity: cx.entity(),
                        child: div()
                            .id("key-field")
                            .debug_selector(|| "key-field".to_string())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(ds.spacing.control_gap))
                            .px(px(ds.spacing.control_padding_x))
                            .py(px(ds.spacing.control_padding_y))
                            .bg(theme.background)
                            .border_1()
                            .border_color(theme.accent)
                            .rounded(px(ds.corners.md))
                            .cursor_text()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    window.focus(&this.key_focus.clone(), cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(ds.typography.base_size))
                                    .text_color(if key_len == 0 {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if key_len == 0 {
                                        "Paste or type your API key…".to_string()
                                    } else {
                                        masked
                                    }),
                            )
                            .child(
                                div()
                                    .id("key-paste")
                                    .debug_selector(|| "key-paste".to_string())
                                    .flex_none()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(ds.corners.sm))
                                    .bg(theme.accent)
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_on_accent)
                                    .cursor_pointer()
                                    .child("Paste")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            cx.stop_propagation();
                                            if let Some(text) = cx
                                                .read_from_clipboard()
                                                .and_then(|item| item.text())
                                            {
                                                this.key_input.push_str(text.trim());
                                                this.key_error = None;
                                            }
                                            let focus = this.key_focus.clone();
                                            window.focus(&focus, cx);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("key-toggle-visibility")
                                    .debug_selector(|| "key-toggle-visibility".to_string())
                                    .flex_none()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(ds.corners.sm))
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_secondary)
                                    .cursor_pointer()
                                    .child(if self.key_show_plain { "Hide" } else { "Show" })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _w, cx| {
                                            this.key_show_plain = !this.key_show_plain;
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .text_color(theme.text_muted)
                            .child(if key_len == 0 {
                                "No key entered yet.".to_string()
                            } else {
                                format!("{key_len} characters entered.")
                            }),
                    )
                    .when_some(key_error, |el, error| {
                        el.child(
                            div()
                                .text_size(px(ds.typography.small_size))
                                .text_color(theme.error)
                                .child(error),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(ds.spacing.control_gap))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(ds.spacing.control_gap))
                                    .child(
                                        div()
                                            .id("key-submit")
                                            .debug_selector(|| "key-submit".to_string())
                                            .px(px(ds.spacing.control_padding_x))
                                            .py(px(ds.spacing.control_padding_y))
                                            .rounded(px(ds.corners.md))
                                            .bg(theme.accent)
                                            .text_color(theme.text_on_accent)
                                            .cursor_pointer()
                                            .child("Save and continue")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _w, cx| {
                                                    cx.stop_propagation();
                                                    this.submit_api_key(cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("key-skip")
                                            .debug_selector(|| "key-skip".to_string())
                                            .px(px(ds.spacing.control_padding_x))
                                            .py(px(ds.spacing.control_padding_y))
                                            .rounded(px(ds.corners.md))
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(theme.surface)
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .child("Continue without a key")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _w, cx| {
                                                    cx.stop_propagation();
                                                    this.continue_without_key(cx);
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("key-demo")
                                    .debug_selector(|| "key-demo".to_string())
                                    .w_full()
                                    .flex()
                                    .justify_center()
                                    .px(px(ds.spacing.control_padding_x))
                                    .py(px(ds.spacing.control_padding_y))
                                    .rounded(px(ds.corners.md))
                                    .border_1()
                                    .border_color(theme.accent)
                                    .bg(theme.surface)
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .child("Try demo (10 speakers, no key)")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _w, cx| {
                                            cx.stop_propagation();
                                            this.enter_demo_mode(cx);
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .text_color(theme.text_muted)
                            .child(if cfg!(target_family = "wasm") {
                                "On the web the key is kept in memory only for this session."
                            } else {
                                "The key is saved in your OS credential store, never in a file."
                            }),
                    ),
            )
    }

    pub(super) fn render_welcome(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .h_full()
            .gap(px(ds.spacing.section_gap))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Spinorama Viewer"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.base_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(400.0))
                    .text_center()
                    .child("Select a speaker from the dropdown above to view its frequency response measurements from spinorama.org."),
            )
    }

    /// Wrap a chart element with interactive mouse handlers for pan/drag and zoom
    pub fn wrap_freq_spl_chart_interactive(
        &self,
        chart: Div,
        chart_id: ChartId,
        chart_width: f32,
        chart_height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let entity = cx.entity().clone();
        let entity2 = entity.clone();
        let entity3 = entity.clone();
        let entity4 = entity.clone();

        // Get the chart bounds Rc for this chart type
        let chart_bounds = match chart_id {
            ChartId::FreqSpl => self.freq_spl_chart_bounds.clone(),
            ChartId::SplContour => self.spl_contour_chart_bounds.clone(),
            ChartId::DirectivityContour => self.directivity_contour_chart_bounds.clone(),
        };
        let chart_bounds_for_move = chart_bounds.clone();
        let chart_bounds_for_prepaint = chart_bounds.clone();

        let left_margin = freq_spl_plot_margins(chart_width, false).left_axis_width;

        // Track drag start position for pan
        let drag_start: Rc<RefCell<Option<(f32, f32)>>> = Rc::new(RefCell::new(None));
        let drag_start_down = drag_start.clone();
        let drag_start_move = drag_start.clone();
        let drag_start_up = drag_start.clone();

        // Helper to convert window position to chart-relative coordinates
        // using the stored chart bounds
        fn to_chart_coords(
            pos: Point<Pixels>,
            bounds: Option<&Bounds<Pixels>>,
            left_margin: f32,
            chart_width: f32,
            chart_height: f32,
        ) -> (f32, f32) {
            if let Some(b) = bounds {
                // Subtract wrapper origin to get element-relative coordinates
                let rel_x = f32::from(pos.x) - f32::from(b.origin.x) - left_margin;
                let rel_y = f32::from(pos.y) - f32::from(b.origin.y);
                (
                    rel_x.max(0.0).min(chart_width),
                    rel_y.max(0.0).min(chart_height),
                )
            } else {
                // Fallback: no bounds captured yet, use raw position with just X margin
                let chart_x = (f32::from(pos.x) - left_margin).max(0.0).min(chart_width);
                let chart_y = f32::from(pos.y).max(0.0).min(chart_height);
                (chart_x, chart_y)
            }
        }

        // Outer wrapper that captures bounds via on_children_prepainted
        div()
            .on_children_prepainted(move |children_bounds, _window, _cx| {
                // The first child is our inner interactive div - store its bounds
                if let Some(inner_bounds) = children_bounds.first() {
                    *chart_bounds_for_prepaint.borrow_mut() = Some(*inner_bounds);
                }
            })
            .child(
                // Inner div with mouse handlers and id
                div()
                    .id(match chart_id {
                        ChartId::FreqSpl => "freq-spl-chart",
                        ChartId::SplContour => "spl-contour-chart",
                        ChartId::DirectivityContour => "directivity-contour-chart",
                    })
                    .relative()
                    .cursor_grab()
                    .child(chart)
                    // Mouse down to start pan
                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                        let pos = event.position;
                        let bounds = chart_bounds.borrow();
                        let (chart_x, chart_y) = to_chart_coords(
                            pos,
                            bounds.as_ref(),
                            left_margin,
                            chart_width,
                            chart_height,
                        );

                        *drag_start_down.borrow_mut() = Some((chart_x, chart_y));

                        entity.update(cx, |this, _cx| {
                            this.active_brush_chart = Some(chart_id);
                        });
                    })
                    // Mouse move to pan during drag
                    .on_mouse_move(move |event, _window, cx| {
                        if let Some((start_x, start_y)) = *drag_start_move.borrow() {
                            let pos = event.position;
                            let bounds = chart_bounds_for_move.borrow();
                            let (chart_x, chart_y) = to_chart_coords(
                                pos,
                                bounds.as_ref(),
                                left_margin,
                                chart_width,
                                chart_height,
                            );

                            let dx = chart_x - start_x;
                            let dy = chart_y - start_y;

                            if dx.abs() > 1.0 || dy.abs() > 1.0 {
                                entity2.update(cx, |this, cx| {
                                    this.apply_pan(chart_id, dx, dy, chart_width, chart_height);
                                    cx.notify();
                                });
                                // Update drag start for continuous panning
                                *drag_start_move.borrow_mut() = Some((chart_x, chart_y));
                            }
                        }
                    })
                    // Mouse up to end pan
                    .on_mouse_up(MouseButton::Left, move |_event, _window, cx| {
                        *drag_start_up.borrow_mut() = None;
                        entity3.update(cx, |this, _cx| {
                            this.active_brush_chart = None;
                        });
                    })
                    // Double click to reset zoom
                    .on_click(move |event, _window, cx| {
                        // Check for double-click (click_count >= 2)
                        if event.click_count() >= 2 {
                            entity4.update(cx, |this, cx| {
                                match chart_id {
                                    ChartId::FreqSpl => this.freq_spl_zoom.reset(),
                                    ChartId::SplContour => this.spl_contour_zoom.reset(),
                                    ChartId::DirectivityContour => {
                                        this.directivity_contour_zoom.reset();
                                    }
                                }
                                cx.notify();
                            });
                        }
                    }),
            )
    }

    /// Convert pixel selection to domain coordinates and apply zoom
    #[allow(dead_code)]
    pub(super) fn apply_zoom_from_selection(
        &mut self,
        chart_id: ChartId,
        sel: BrushSelection,
        chart_width: f32,
        chart_height: f32,
    ) {
        let (zoom_state, is_log_x) = match chart_id {
            ChartId::FreqSpl => (&mut self.freq_spl_zoom, true),
            ChartId::SplContour => (&mut self.spl_contour_zoom, true),
            ChartId::DirectivityContour => (&mut self.directivity_contour_zoom, true),
        };

        // Get current domain for scale inversion
        let x_domain = zoom_state.x_domain();
        let y_domain = zoom_state.y_domain();

        // Y-axis uses inverted range: pixel 0 = top = domain max, pixel height = bottom = domain min
        // This matches screen coordinates where Y increases downward but domain values increase upward
        let y_scale = LinearScale::new()
            .domain(y_domain.0, y_domain.1)
            .range(f64::from(chart_height), 0.0);

        // Convert pixel coordinates to domain
        // The brush module now does direct inversion without Y-swap
        let (x0, x1, y0, y1) = if is_log_x {
            let x_scale = LogScale::new()
                .domain(x_domain.0, x_domain.1)
                .range(0.0, f64::from(chart_width));
            let domain_sel = sel.to_domain(&x_scale, &y_scale);
            (domain_sel.x0, domain_sel.x1, domain_sel.y0, domain_sel.y1)
        } else {
            let x_scale = LinearScale::new()
                .domain(x_domain.0, x_domain.1)
                .range(0.0, f64::from(chart_width));
            let domain_sel = sel.to_domain(&x_scale, &y_scale);
            (domain_sel.x0, domain_sel.x1, domain_sel.y0, domain_sel.y1)
        };

        // Ensure x0 < x1 and y0 < y1 for zoom_to
        let (x_min, x_max) = if x0 < x1 { (x0, x1) } else { (x1, x0) };
        let (y_min, y_max) = if y0 < y1 { (y0, y1) } else { (y1, y0) };

        // Apply zoom
        zoom_state.zoom_to(x_min, x_max, y_min, y_max);
    }

    /// Apply pan/drag by converting pixel delta to domain delta
    pub(super) fn apply_pan(
        &mut self,
        chart_id: ChartId,
        dx: f32,
        dy: f32,
        chart_width: f32,
        chart_height: f32,
    ) {
        let (zoom_state, is_log_x) = match chart_id {
            ChartId::FreqSpl => (&mut self.freq_spl_zoom, true),
            ChartId::SplContour => (&mut self.spl_contour_zoom, true),
            ChartId::DirectivityContour => (&mut self.directivity_contour_zoom, true),
        };

        let (x_min, x_max) = zoom_state.x_domain();
        let (y_min, y_max) = zoom_state.y_domain();

        // Convert pixel delta to domain delta
        let (new_x_min, new_x_max) = if is_log_x {
            // For log scale, pan in log space
            let log_min = x_min.ln();
            let log_max = x_max.ln();
            let log_range = log_max - log_min;
            let log_delta = -f64::from(dx) * log_range / f64::from(chart_width);
            ((log_min + log_delta).exp(), (log_max + log_delta).exp())
        } else {
            let x_range = x_max - x_min;
            let domain_dx = -f64::from(dx) * x_range / f64::from(chart_width);
            (x_min + domain_dx, x_max + domain_dx)
        };

        // Y is linear, and inverted (screen Y increases downward)
        let y_range = y_max - y_min;
        let domain_dy = f64::from(dy) * y_range / f64::from(chart_height);
        let new_y_min = y_min + domain_dy;
        let new_y_max = y_max + domain_dy;

        // Apply the pan by zooming to the new domain
        zoom_state.zoom_to(new_x_min, new_x_max, new_y_min, new_y_max);
    }

    pub(super) fn render_loading(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .h_full()
            .gap(px(ds.spacing.section_gap))
            .child(Spinner::new().size(SpinnerSize::Xl))
            .child(
                div()
                    .text_size(px(ds.typography.base_size))
                    .text_color(theme.text_secondary)
                    .child("Loading speaker data..."),
            )
    }

    pub(super) fn render_error(&self, error: &str, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .h_full()
            .gap(px(ds.spacing.section_gap))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.error)
                    .child("Error Loading Data"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.base_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(400.0))
                    .text_center()
                    .child(error.to_string()),
            )
    }
}

/// Element wrapper that registers the platform text-input handler for
/// the key field, so OS paste (Edit > Paste, Cmd/Ctrl+V delivered as
/// text input, IME) reaches [`SpinoramaApp::replace_text_in_range`]
/// instead of being swallowed by the platform.
struct KeyInputElement {
    child: gpui::AnyElement,
    focus_handle: FocusHandle,
    entity: Entity<SpinoramaApp>,
}

impl gpui::Element for KeyInputElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        window.set_focus_handle(&self.focus_handle, cx);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.entity.clone()),
            cx,
        );
        self.child.paint(window, cx);
    }
}

impl IntoElement for KeyInputElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

fn utf16_to_char_index(text: &str, utf16_index: usize) -> usize {
    let mut pos = 0usize;
    for (char_index, ch) in text.chars().enumerate() {
        if pos >= utf16_index {
            return char_index;
        }
        pos += ch.len_utf16();
    }
    text.chars().count()
}

impl EntityInputHandler for SpinoramaApp {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let start = utf16_to_char_index(&self.key_input, range.start);
        let end = utf16_to_char_index(&self.key_input, range.end).max(start);
        *adjusted_range = Some(
            self.key_input.chars().take(start).map(char::len_utf16).sum::<usize>()
                ..self.key_input.chars().take(end).map(char::len_utf16).sum::<usize>(),
        );
        let start_byte = self.key_input.char_indices().nth(start).map_or(self.key_input.len(), |(i, _)| i);
        let end_byte = self.key_input.char_indices().nth(end).map_or(self.key_input.len(), |(i, _)| i);
        Some(self.key_input[start_byte..end_byte].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let len: usize = self.key_input.chars().map(char::len_utf16).sum();
        Some(UTF16Selection {
            range: len..len,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.show_key_popup {
            return;
        }
        // Paste / IME text: a key never contains whitespace or newlines.
        let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if cleaned.is_empty() {
            cx.notify();
            return;
        }
        if let Some(range) = range {
            let start = utf16_to_char_index(&self.key_input, range.start);
            let end = utf16_to_char_index(&self.key_input, range.end).max(start);
            let start_byte = self.key_input.char_indices().nth(start).map_or(self.key_input.len(), |(i, _)| i);
            let end_byte = self.key_input.char_indices().nth(end).map_or(self.key_input.len(), |(i, _)| i);
            // A full-range replacement from the platform is a fresh paste
            // into an empty selection; appending is the expected result
            // when the reported range covers existing text the user did
            // not select in this simple field.
            if start == 0 && end == self.key_input.chars().count() && !self.key_input.is_empty() {
                self.key_input.push_str(&cleaned);
            } else {
                self.key_input.replace_range(start_byte..end_byte, &cleaned);
            }
        } else {
            self.key_input.push_str(&cleaned);
        }
        self.key_error = None;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_text_in_range(range, new_text, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.key_input.chars().map(char::len_utf16).sum())
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        self.show_key_popup
    }
}

impl Render for SpinoramaApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_family = "wasm")]
        if let Some(root) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        {
            let state = match self.data_load_state {
                LoadState::Loaded => match self.current_section {
                    PlotSection::CEA2034 => "loaded",
                    PlotSection::Contour | PlotSection::Surface3D | PlotSection::PolarContour
                        if self.contour_data.is_none() =>
                    {
                        "unavailable"
                    }
                    _ if self.directivity_data.is_none() => "unavailable",
                    _ => "loaded",
                },
                LoadState::Error(_) => "error",
                _ => "loading",
            };
            let _ = root.set_attribute("data-spinorama-state", state);
        }
        let theme = cx.theme();
        let ds = cx.design();
        if self.show_key_popup && !self.key_focus.is_focused(window) {
            window.focus(&self.key_focus, cx);
        }

        let bounds = window.bounds();
        let win_w: f32 = bounds.size.width.into();
        let win_h: f32 = bounds.size.height.into();
        let header_h = if self.chart_only {
            0.0_f32
        } else if win_w < 700.0 {
            180.0_f32
        } else {
            60.0_f32
        }
        .max(if self.chart_only {
            0.0
        } else {
            ds.typography.base_size
                + ds.spacing.control_padding_y * 2.0
                + ds.spacing.grid_unit * 2.0
        });
        let (header_w, header_h, content_w, content_h) =
            self.solve_shell_layout(win_w, win_h, header_h);
        let padding = ds.spacing.card_padding * 2.0;
        self.content_width = (content_w
            - padding
            - if win_w < 700.0 || self.chart_only {
                0.0
            } else {
                120.0
            })
        .max(200.0);
        self.content_height = (content_h - padding).max(300.0);

        div()
            .id("main-container")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme.background)
            .when(!self.chart_only, |el| {
                el.child(
                    div()
                        .id("layout-header-slot")
                        .w(px(header_w))
                        .h(px(header_h))
                        .flex()
                        .flex_col()
                        .child(self.render_header(cx)),
                )
            })
            .child(
                div()
                    .id("layout-content-slot")
                    .w(px(content_w))
                    .h(px(content_h))
                    .flex()
                    .flex_col()
                    .child(self.render_content(cx)),
            )
            .when(self.show_key_popup && !self.chart_only, |el| {
                el.child(self.render_key_popup(cx))
            })
    }
}

#[cfg(test)]
mod key_popup_tests {
    use super::SpinoramaApp;
    use gpui::{ClipboardItem, Modifiers, MouseButton, TestAppContext, VisualTestContext};

    fn open_popup(cx: &mut TestAppContext) -> gpui::WindowHandle<SpinoramaApp> {
        cx.set_global(gpui_ui_kit::theme::ThemeState::new());
        cx.set_global(gpui_design::DesignSystemState::new());
        cx.add_window(|_window, cx| {
            let mut app = SpinoramaApp::new_offline(cx);
            app.show_key_popup = true;
            app
        })
    }

    #[gpui::test]
    async fn continue_without_key_button_is_clickable(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let bounds = cx.debug_bounds("key-skip").expect("continue button laid out");
        let center = bounds.center();
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let (popup, picture) = window
            .update(&mut cx, |app, _window, _cx| {
                (app.show_key_popup, app.picture_mode)
            })
            .expect("read app");
        assert!(!popup, "popup should close after Continue without a key");
        assert!(picture, "picture mode should be enabled");
    }

    #[gpui::test]
    async fn pasting_a_key_fills_the_masked_field(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.write_to_clipboard(ClipboardItem::new_string("test-key-123".to_string()));
        cx.simulate_keystrokes("cmd-v");
        cx.run_until_parked();
        let key = window
            .update(&mut cx, |app, _window, _cx| app.key_input.clone())
            .expect("read app");
        assert_eq!(key, "test-key-123");
    }

    fn backup_key() -> Option<crate::auth::ApiKey> {
        crate::auth::load_api_key()
    }
    fn restore_key(prior: Option<&crate::auth::ApiKey>) {
        match prior {
            Some(k) => {
                let _ = crate::auth::save_api_key(k);
            }
            None => {
                let _ = crate::auth::delete_api_key();
            }
        }
    }
    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} laid out"));
        let center = bounds.center();
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn save_and_continue_click_stores_key_and_unlocks(cx: &mut TestAppContext) {
        let prior = backup_key();
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(&mut cx, |app, _w, _cx| {
                app.key_input = "test-key-123".to_string();
            })
            .expect("preset key");
        cx.run_until_parked();
        click(&mut cx, "key-submit");
        let (popup, picture, has_key) = window
            .update(&mut cx, |app, _w, _cx| {
                (app.show_key_popup, app.picture_mode, app.api_key.is_some())
            })
            .expect("read app");
        assert!(!popup && !picture && has_key);
        restore_key(prior.as_ref());
    }

    #[gpui::test]
    async fn enter_submits_the_key(cx: &mut TestAppContext) {
        let prior = backup_key();
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(&mut cx, |app, _w, _cx| {
                app.key_input = "enter-key-9".to_string();
            })
            .expect("preset key");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let (popup, has_key) = window
            .update(&mut cx, |app, _w, _cx| {
                (app.show_key_popup, app.api_key.is_some())
            })
            .expect("read app");
        assert!(!popup && has_key);
        restore_key(prior.as_ref());
    }

    #[gpui::test]
    async fn escape_continues_without_a_key(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        let (popup, picture) = window
            .update(&mut cx, |app, _w, _cx| (app.show_key_popup, app.picture_mode))
            .expect("read app");
        assert!(!popup && picture);
    }

    #[gpui::test]
    async fn show_hide_toggle_flips_plain_visibility(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(&mut cx, |app, _w, _cx| {
                app.key_input = "visible-key".to_string();
            })
            .expect("preset key");
        cx.run_until_parked();
        click(&mut cx, "key-toggle-visibility");
        let plain = window
            .update(&mut cx, |app, _w, _cx| app.key_show_plain)
            .expect("read app");
        assert!(plain, "Show should reveal the key");
        click(&mut cx, "key-toggle-visibility");
        let plain = window
            .update(&mut cx, |app, _w, _cx| app.key_show_plain)
            .expect("read app");
        assert!(!plain, "Hide should mask the key again");
    }

    #[gpui::test]
    async fn ctrl_v_pastes_like_cmd_v(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.write_to_clipboard(ClipboardItem::new_string("ctrl-pasted".to_string()));
        cx.simulate_keystrokes("ctrl-v");
        cx.run_until_parked();
        let key = window
            .update(&mut cx, |app, _w, _cx| app.key_input.clone())
            .expect("read app");
        assert_eq!(key, "ctrl-pasted");
    }

    #[gpui::test]
    async fn picture_mode_shows_picture_banner_not_data(cx: &mut TestAppContext) {
        cx.set_global(gpui_ui_kit::theme::ThemeState::new());
        cx.set_global(gpui_design::DesignSystemState::new());
        let window = cx.add_window(|_window, cx| {
            let mut app = SpinoramaApp::new_offline(cx);
            app.picture_mode = true;
            app.selected_speaker = Some("KEF R3".to_string());
            app.selected_version = Some("asr".to_string());
            app
        });
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("picture-enter-key").is_some(),
            "picture mode banner should be rendered"
        );
        let url = crate::api::measurement_image_url("KEF R3", "asr", "CEA2034", false)
            .expect("image url");
        assert!(url.contains("measurement_format=png"), "{url}");
        assert!(
            crate::api::measurement_image_url("KEF R3", "asr", "CEA2034", true).is_err(),
            "demo API serves JSON only"
        );
    }

    #[gpui::test]
    async fn demo_button_enters_demo_mode_without_key(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("key-demo").is_some(),
            "demo button should be laid out"
        );
        click(&mut cx, "key-demo");
        let (popup, picture, demo, has_key) = window
            .update(&mut cx, |app, _w, _cx| {
                (
                    app.show_key_popup,
                    app.picture_mode,
                    app.use_demo_api,
                    app.api_key.is_some(),
                )
            })
            .expect("read app");
        assert!(!popup && !picture && demo && !has_key);
    }

    #[gpui::test]
    async fn demo_base_url_points_at_demo_api(cx: &mut TestAppContext) {
        let _ = cx;
        assert_eq!(
            crate::api::DEMO_API_BASE_URL,
            "https://api.spinorama.org/demo/v1"
        );
        assert_eq!(
            crate::api::FULL_API_BASE_URL,
            "https://api.spinorama.org/v1"
        );
        // Without an explicit `SPINORAMA_API_BASE` override the flag
        // selects between the two public bases.
        if std::env::var(crate::api::ENV_API_BASE_URL).is_err() {
            assert_eq!(
                crate::api::api_base_url(true).expect("demo base"),
                crate::api::DEMO_API_BASE_URL
            );
            assert_eq!(
                crate::api::api_base_url(false).expect("full base"),
                crate::api::FULL_API_BASE_URL
            );
        }
    }

    #[gpui::test]
    async fn many_frames_stay_responsive_while_typing(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let started = web_time::Instant::now();
        for _ in 0..24 {
            cx.simulate_keystrokes("x");
            cx.run_until_parked();
        }
        let elapsed = started.elapsed();
        let key = window
            .update(&mut cx, |app, _w, _cx| app.key_input.clone())
            .expect("read app");
        assert_eq!(key.chars().count(), 24);
        assert!(elapsed.as_secs() < 10, "24 frames took {elapsed:?}");
    }

    #[gpui::test]
    async fn platform_text_input_pastes_into_the_field(cx: &mut TestAppContext) {
        // This is the OS paste / IME path (Edit > Paste, system Cmd+V),
        // not a synthetic key-down: it only works when an input handler
        // is registered for the focused field.
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.simulate_input("platform-pasted-key");
        cx.run_until_parked();
        let key = window
            .update(&mut cx, |app, _w, _cx| app.key_input.clone())
            .expect("read app");
        assert_eq!(key, "platform-pasted-key");
    }

    #[gpui::test]
    async fn paste_button_reads_the_clipboard(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.write_to_clipboard(ClipboardItem::new_string("button-pasted".to_string()));
        click(&mut cx, "key-paste");
        let key = window
            .update(&mut cx, |app, _w, _cx| app.key_input.clone())
            .expect("read app");
        assert_eq!(key, "button-pasted");
    }

    #[gpui::test]
    async fn copy_writes_plain_key_to_clipboard(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(&mut cx, |app, _w, _cx| {
                app.key_input = "copy-me-1".to_string();
                app.key_show_plain = true;
            })
            .expect("preset key");
        cx.run_until_parked();
        cx.simulate_keystrokes("cmd-c");
        cx.run_until_parked();
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert_eq!(copied, "copy-me-1");
    }

    #[gpui::test]
    async fn typing_and_backspace_edit_the_key(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.simulate_keystrokes("a b c backspace");
        cx.run_until_parked();
        let key = window
            .update(&mut cx, |app, _window, _cx| app.key_input.clone())
            .expect("read app");
        assert_eq!(key, "ab");
    }

    #[gpui::test]
    async fn speaker_options_cache_reuses_arc_until_speakers_change(cx: &mut TestAppContext) {
        let window = open_popup(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(&mut cx, |app, _window, _cx| {
                app.speakers = vec!["KEF R3".to_string(), "Genelec 8341A".to_string()];
                let first = app.speaker_options();
                let second = app.speaker_options();
                assert!(
                    std::sync::Arc::ptr_eq(&first, &second),
                    "unchanged speakers list must reuse the cached Arc<[SelectOption]>"
                );
                assert_eq!(first.len(), 2);
                assert_eq!(first[0].value.as_ref(), "KEF R3");

                app.speakers.push("Revel F208".to_string());
                let third = app.speaker_options();
                assert!(
                    !std::sync::Arc::ptr_eq(&first, &third),
                    "mutated speakers list must refresh the cached options"
                );
                assert_eq!(third.len(), 3);
                assert_eq!(third[2].label.as_ref(), "Revel F208");
            })
            .expect("check speaker options cache");
    }
}
