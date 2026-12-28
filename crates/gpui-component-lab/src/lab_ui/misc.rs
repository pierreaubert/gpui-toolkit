use crate::{
    LivePreviewTokenReload, StoryPropValue, ThemePreset, UI_KIT_EXPORTED_COMPONENT_STORY_IDS,
};
use gpui::SharedString;
use gpui_px::{ColorScale, Colormap, TilingMethod, TreemapNode};
use gpui_showcase::showcase::ShowcaseSection;
use gpui_ui_kit::{
    AlertVariant, BadgeVariant, ButtonVariant, ConfirmDialogVariant, DesignSystem,
    IconButtonVariant, NotificationVariant, ProgressVariant, TabVariant, TagVariant, ToastVariant,
};
use serde_json::Value;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

/// Maximum entries retained in the thread-local [`LAB_ID_CACHE`].
pub(super) const LAB_ID_CACHE_MAX_ENTRIES: usize = 4_096;

/// Collision bucket storing `(segments, shared_id)` entries for one parts hash.
type LabIdBucket = Vec<(Box<[Box<str>]>, SharedString)>;

/// Bounded FIFO cache for lab id segments keyed by parts hash.
pub(super) struct BoundedLabIdCache {
    buckets: HashMap<u64, LabIdBucket>,
    order: VecDeque<u64>,
    entry_count: usize,
    max_entries: usize,
}

impl BoundedLabIdCache {
    pub(super) fn with_max_entries(max_entries: usize) -> Self {
        Self {
            buckets: HashMap::new(),
            order: VecDeque::new(),
            entry_count: 0,
            max_entries,
        }
    }

    pub(super) fn get(&self, key: u64, parts: &[&str]) -> Option<SharedString> {
        self.buckets.get(&key).and_then(|entries| {
            entries
                .iter()
                .find(|(cached_parts, _)| {
                    cached_parts.iter().map(Box::as_ref).eq(parts.iter().copied())
                })
                .map(|(_, cached)| cached.clone())
        })
    }

    pub(super) fn insert(&mut self, key: u64, parts: &[&str], value: SharedString) {
        if self.max_entries == 0 {
            return;
        }
        while self.entry_count >= self.max_entries {
            let Some(oldest_key) = self.order.pop_front() else {
                break;
            };
            let remove_bucket = if let Some(bucket) = self.buckets.get_mut(&oldest_key) {
                if !bucket.is_empty() {
                    bucket.remove(0);
                    self.entry_count = self.entry_count.saturating_sub(1);
                }
                bucket.is_empty()
            } else {
                false
            };
            if remove_bucket {
                self.buckets.remove(&oldest_key);
            }
        }
        let owned_parts: Box<[Box<str>]> = parts.iter().map(|part| (*part).into()).collect();
        self.buckets
            .entry(key)
            .or_default()
            .push((owned_parts, value));
        self.order.push_back(key);
        self.entry_count += 1;
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entry_count
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        self.buckets.clear();
        self.order.clear();
        self.entry_count = 0;
    }
}

type VecPairCache = Mutex<HashMap<usize, (Arc<[f64]>, Arc<[f64]>)>>;
type VecF64Cache = Mutex<HashMap<(usize, usize), Arc<[f64]>>>;

/// Locks a cache mutex, recovering the inner value when a previous
/// holder panicked instead of crashing the lab on a poisoned lock.
pub(super) fn lock_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn showcase_section_for_story_id(story_id: &str) -> Option<ShowcaseSection> {
    Some(match story_id {
        "ui-kit.buttons" => ShowcaseSection::Buttons,
        "ui-kit.text" => ShowcaseSection::Text,
        "ui-kit.badges" => ShowcaseSection::Badges,
        "ui-kit.avatars" => ShowcaseSection::Avatars,
        "ui-kit.form-controls" => ShowcaseSection::FormControls,
        "ui-kit.progress" => ShowcaseSection::Progress,
        "ui-kit.alerts" => ShowcaseSection::Alerts,
        "ui-kit.tabs" => ShowcaseSection::Tabs,
        "ui-kit.cards" => ShowcaseSection::Cards,
        "ui-kit.breadcrumbs" => ShowcaseSection::Breadcrumbs,
        "ui-kit.spinners" => ShowcaseSection::Spinners,
        "ui-kit.layout" => ShowcaseSection::Layout,
        "ui-kit.icon-buttons" => ShowcaseSection::IconButtons,
        "ui-kit.toasts" => ShowcaseSection::Toasts,
        "ui-kit.dialog" => ShowcaseSection::Dialog,
        "ui-kit.menu" => ShowcaseSection::Menu,
        "ui-kit.table" => ShowcaseSection::Table,
        "ui-kit.tooltips" => ShowcaseSection::Tooltips,
        "ui-kit.accordion" => ShowcaseSection::Accordion,
        "ui-kit.wizard" => ShowcaseSection::Wizard,
        "ui-kit.workflow" => ShowcaseSection::Workflow,
        "ui-kit.qr-code" => ShowcaseSection::QrCode,
        "ui-kit.context-menu" => ShowcaseSection::ContextMenu,
        "ui-kit.popover" => ShowcaseSection::Popover,
        "ui-kit.sidebar" => ShowcaseSection::Sidebar,
        "ui-kit.status-bar" => ShowcaseSection::StatusBar,
        "ui-kit.search-bar" => ShowcaseSection::SearchBar,
        "ui-kit.keyboard-shortcut" => ShowcaseSection::KeyboardShortcut,
        "ui-kit.empty-state" => ShowcaseSection::EmptyState,
        "ui-kit.confirm-dialog" => ShowcaseSection::ConfirmDialog,
        "ui-kit.split-pane" => ShowcaseSection::SplitPane,
        "ui-kit.image-view" => ShowcaseSection::ImageView,
        "ui-kit.settings-form" => ShowcaseSection::SettingsForm,
        "ui-kit.step-indicator" => ShowcaseSection::StepIndicator,
        "ui-kit.loading-overlay" => ShowcaseSection::LoadingOverlay,
        "ui-kit.tag" => ShowcaseSection::Tag,
        "ui-kit.toolbar" => ShowcaseSection::Toolbar,
        "ui-kit.notification" => ShowcaseSection::Notification,
        "ui-kit.tree-view" => ShowcaseSection::TreeView,
        "ui-kit.drag-list" => ShowcaseSection::DragList,
        "ui-kit.command-palette" => ShowcaseSection::CommandPalette,
        "ui-kit.accessibility" => ShowcaseSection::Accessibility,
        "ui-kit.app-shell" => ShowcaseSection::AppShell,
        "ui-kit.top-nav" => ShowcaseSection::TopNav,
        "ui-kit.mobile-nav" => ShowcaseSection::MobileNav,
        "ui-kit.date-range-input" => ShowcaseSection::DateRangeInput,
        "ui-kit.time-input" => ShowcaseSection::TimeInput,
        "ui-kit.date-time-input" => ShowcaseSection::DateTimeInput,
        "ui-kit.chat" => ShowcaseSection::Chat,
        "ui-kit.markdown" => ShowcaseSection::Markdown,
        "ui-kit.blockquote" => ShowcaseSection::Blockquote,
        "ui-kit.carousel" => ShowcaseSection::Carousel,
        "ui-kit.selectable-card" => ShowcaseSection::SelectableCard,
        "ui-kit.citation" => ShowcaseSection::Citation,
        "ui-kit.timestamp" => ShowcaseSection::Timestamp,
        "ui-kit.metadata-list" => ShowcaseSection::MetadataList,
        "ui-kit.file-input" => ShowcaseSection::FileInput,
        "ui-kit.tokenizer" => ShowcaseSection::Tokenizer,
        "ui-kit.field" => ShowcaseSection::Field,
        "ui-kit.field-status" => ShowcaseSection::FieldStatus,
        "ui-kit.skeleton" => ShowcaseSection::Skeleton,
        "ui-kit.lightbox" => ShowcaseSection::Lightbox,
        "ui-kit.hover-card" => ShowcaseSection::HoverCard,
        "ui-kit.layer" => ShowcaseSection::Layer,
        "ui-kit.calendar" => ShowcaseSection::Calendar,
        "ui-kit.pagination" => ShowcaseSection::Pagination,
        "ui-kit.list" => ShowcaseSection::List,
        _ => return None,
    })
}

pub(super) fn live_reload_status(
    story_count: usize,
    token_reports: &[LivePreviewTokenReload],
) -> String {
    if token_reports.is_empty() {
        return format!("Live reloaded {story_count} story document(s)");
    }

    let failed_tokens = token_reports
        .iter()
        .filter(|token| !token.report.passed)
        .count();
    if failed_tokens == 0 {
        let token_count = token_reports
            .iter()
            .map(|token| token.report.token_count)
            .sum::<usize>();
        format!(
            "Live reloaded {story_count} story document(s), {} token file(s), {token_count} token(s)",
            token_reports.len()
        )
    } else {
        format!(
            "Live reloaded {story_count} story document(s); {failed_tokens} token file(s) failed validation"
        )
    }
}

pub(super) fn ui_kit_exported_component_story_id(story_id: &str) -> bool {
    UI_KIT_EXPORTED_COMPONENT_STORY_IDS.contains(&story_id)
}

pub(super) fn icon_button_variant(value: &str) -> IconButtonVariant {
    match value {
        "outline" => IconButtonVariant::Outline,
        "primary" | "secondary" | "success" | "warning" | "error" | "info" => {
            IconButtonVariant::Filled
        }
        _ => IconButtonVariant::Ghost,
    }
}

pub(super) fn toast_variant(value: &str) -> ToastVariant {
    match value {
        "success" => ToastVariant::Success,
        "warning" => ToastVariant::Warning,
        "error" => ToastVariant::Error,
        _ => ToastVariant::Info,
    }
}

pub(super) fn notification_variant(value: &str) -> NotificationVariant {
    match value {
        "success" => NotificationVariant::Success,
        "warning" => NotificationVariant::Warning,
        "error" => NotificationVariant::Error,
        _ => NotificationVariant::Info,
    }
}

pub(super) fn tag_variant(value: &str) -> TagVariant {
    match value {
        "primary" | "info" => TagVariant::Primary,
        "success" => TagVariant::Success,
        "warning" => TagVariant::Warning,
        "error" => TagVariant::Error,
        "outline" | "ghost" | "secondary" => TagVariant::Outlined,
        _ => TagVariant::Default,
    }
}

pub(super) fn confirm_dialog_variant(value: &str) -> ConfirmDialogVariant {
    match value {
        "warning" => ConfirmDialogVariant::Warning,
        "error" => ConfirmDialogVariant::Destructive,
        _ => ConfirmDialogVariant::Default,
    }
}

fn scatter_story_data_inner(count: usize) -> (Vec<f64>, Vec<f64>) {
    let mut x = Vec::with_capacity(count);
    let mut y = Vec::with_capacity(count);
    for index in 0..count {
        let t = index as f64 / count.max(1) as f64;
        let cluster = (index % 3) as f64;
        x.push(t * 12.0 + cluster * 0.9);
        y.push((t * std::f64::consts::TAU * 1.8).sin() * 2.2 + cluster * 1.7 + t * 2.4);
    }
    (x, y)
}

pub(super) fn scatter_story_data(count: usize) -> (Arc<[f64]>, Arc<[f64]>) {
    static CACHE: OnceLock<VecPairCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = lock_recover(cache);
    guard
        .entry(count)
        .or_insert_with(|| {
            let (x, y) = scatter_story_data_inner(count);
            (x.into(), y.into())
        })
        .clone()
}

fn scalar_field_data_inner(width: usize, height: usize) -> Vec<f64> {
    let mut z = Vec::with_capacity(width * height);
    for row in 0..height {
        let y = row as f64 / height.saturating_sub(1).max(1) as f64 * 4.0 - 2.0;
        for col in 0..width {
            let x = col as f64 / width.saturating_sub(1).max(1) as f64 * 4.0 - 2.0;
            let ridge = (x * 2.3).sin() * (y * 1.7).cos();
            let mound = (-(x * x + y * y) * 0.75).exp() * 1.4;
            z.push(ridge * 0.62 + mound - 0.45);
        }
    }
    z
}

pub(super) fn scalar_field_data(width: usize, height: usize) -> Arc<[f64]> {
    static CACHE: OnceLock<VecF64Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = lock_recover(cache);
    guard
        .entry((width, height))
        .or_insert_with(|| scalar_field_data_inner(width, height).into())
        .clone()
}

fn boxplot_story_data_inner(groups: usize) -> (Vec<f64>, Vec<f64>) {
    let samples_per_group = 18usize;
    let mut x = Vec::with_capacity(groups * samples_per_group);
    let mut y = Vec::with_capacity(groups * samples_per_group);
    for group in 0..groups {
        for sample in 0..samples_per_group {
            let t = sample as f64 / samples_per_group as f64;
            x.push(group as f64 + 1.0);
            y.push(
                group as f64 * 0.55
                    + (t * std::f64::consts::TAU).sin() * (0.7 + group as f64 * 0.05)
                    + (sample % 5) as f64 * 0.16,
            );
        }
    }
    (x, y)
}

pub(super) fn boxplot_story_data(groups: usize) -> (Arc<[f64]>, Arc<[f64]>) {
    static CACHE: OnceLock<VecPairCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = lock_recover(cache);
    guard
        .entry(groups)
        .or_insert_with(|| {
            let (x, y) = boxplot_story_data_inner(groups);
            (x.into(), y.into())
        })
        .clone()
}

fn spectrum_magnitudes_inner(bins: usize) -> Vec<f32> {
    (0..bins)
        .map(|index| {
            let t = index as f32 / bins.max(1) as f32;
            -80.0 + (t * std::f32::consts::TAU).sin().abs() * 78.0
        })
        .collect()
}

pub(super) fn spectrum_magnitudes(bins: usize) -> Arc<[f32]> {
    static CACHE: OnceLock<Mutex<HashMap<usize, Arc<[f32]>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = lock_recover(cache);
    guard
        .entry(bins)
        .or_insert_with(|| spectrum_magnitudes_inner(bins).into())
        .clone()
}

pub(super) fn spectrum_axis_magnitudes() -> Arc<[f32]> {
    static CACHE: OnceLock<Arc<[f32]>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            (0..72)
                .map(|index| {
                    let t = index as f32 / 71.0;
                    -86.0 + (t * std::f32::consts::TAU * 1.5).sin().abs() * 84.0
                })
                .collect::<Vec<_>>()
                .into()
        })
        .clone()
}

fn treemap_story_data_inner() -> TreemapNode {
    TreemapNode::new("gpui-toolkit", 0.0)
        .add_child(
            TreemapNode::new("UI Kit", 0.0)
                .add_child(TreemapNode::new("Controls", 32.0))
                .add_child(TreemapNode::new("Layout", 18.0))
                .add_child(TreemapNode::new("Feedback", 14.0)),
        )
        .add_child(
            TreemapNode::new("Charts", 0.0)
                .add_child(TreemapNode::new("1D", 22.0))
                .add_child(TreemapNode::new("2D", 28.0))
                .add_child(TreemapNode::new("Hierarchy", 12.0)),
        )
        .add_child(
            TreemapNode::new("Audio", 0.0)
                .add_child(TreemapNode::new("Controls", 24.0))
                .add_child(TreemapNode::new("Meters", 16.0)),
        )
}

thread_local! {
    static TREEMAP_CACHE: RefCell<Option<TreemapNode>> = const { RefCell::new(None) };
}

pub(super) fn treemap_story_data() -> TreemapNode {
    TREEMAP_CACHE.with(|cache| {
        if let Some(node) = cache.borrow().clone() {
            return node;
        }
        let node = treemap_story_data_inner();
        *cache.borrow_mut() = Some(node.clone());
        node
    })
}

thread_local! {
    static LAB_ID_CACHE: RefCell<BoundedLabIdCache> =
        RefCell::new(BoundedLabIdCache::with_max_entries(LAB_ID_CACHE_MAX_ENTRIES));
}

pub(super) fn lab_id_hash(parts: &[&str]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.len().hash(&mut hasher);
    for part in parts {
        part.hash(&mut hasher);
    }
    hasher.finish()
}

pub(super) fn lab_id(parts: &[&str]) -> SharedString {
    let key = lab_id_hash(parts);
    LAB_ID_CACHE.with(|cache| {
        if let Some(cached) = cache.borrow().get(key, parts) {
            return cached;
        }

        let mut s =
            String::with_capacity(parts.iter().map(|p| p.len()).sum::<usize>() + parts.len());
        s.push_str("lab");
        for part in parts {
            s.push('-');
            s.push_str(id_fragment(part).as_ref());
        }
        let shared = SharedString::new(s);
        cache.borrow_mut().insert(key, parts, shared.clone());
        shared
    })
}

#[cfg(test)]
pub(super) fn lab_id_cache_len() -> usize {
    LAB_ID_CACHE.with(|cache| cache.borrow().len())
}

#[cfg(test)]
pub(super) fn clear_lab_id_cache() {
    LAB_ID_CACHE.with(|cache| cache.borrow_mut().clear());
}

pub(super) fn id_fragment(value: &str) -> Cow<'_, str> {
    if value.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        Cow::Borrowed(value)
    } else {
        let mut encoded = String::with_capacity(value.len().saturating_mul(3));
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() {
                encoded.push(byte as char);
            } else {
                write!(&mut encoded, "~{byte:02x}").expect("write into String cannot fail");
            }
        }
        Cow::Owned(encoded)
    }
}

pub(super) fn layout_string(layout: &Value, key: &str) -> Option<String> {
    layout.get(key).and_then(Value::as_str).map(str::to_string)
}

static DESIGN_SYSTEM_CACHE: OnceLock<Mutex<HashMap<String, Arc<DesignSystem>>>> = OnceLock::new();
static NEUTRAL_DESIGN_SYSTEM: OnceLock<Arc<DesignSystem>> = OnceLock::new();

pub(super) fn design_for_theme_preset(theme: &ThemePreset) -> Arc<DesignSystem> {
    let cache = DESIGN_SYSTEM_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let locked = lock_recover(cache);
        if let Some(cached) = locked.get(&theme.design) {
            return cached.clone();
        }
    }

    let Some(parsed) = DesignSystem::from_language_id(&theme.design) else {
        return NEUTRAL_DESIGN_SYSTEM
            .get_or_init(|| Arc::new(DesignSystem::neutral()))
            .clone();
    };
    let design = Arc::new(parsed);
    lock_recover(cache).insert(theme.design.clone(), design.clone());
    design
}

#[cfg(test)]
pub(super) fn design_system_cache_contains(design_id: &str) -> bool {
    DESIGN_SYSTEM_CACHE
        .get()
        .is_some_and(|cache| lock_recover(cache).contains_key(design_id))
}

pub(super) fn clamp_f32(value: f64, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        (value as f32).clamp(min, max)
    } else {
        min
    }
}

static PROP_NUMBER_LABEL_CACHE: OnceLock<Mutex<HashMap<u64, SharedString>>> = OnceLock::new();
const PROP_NUMBER_LABEL_CACHE_LIMIT: usize = 2048;

/// Cached `"{value:.2}"` label for numeric props, keyed by the raw bits so
/// the per-frame prop panel does not reformat (and reallocate) unchanged
/// values on every render.
pub(super) fn prop_number_label(value: f64) -> SharedString {
    let key = value.to_bits();
    let cache = PROP_NUMBER_LABEL_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = lock_recover(cache).get(&key) {
        return hit.clone();
    }
    let label = SharedString::new(format!("{value:.2}"));
    let mut guard = lock_recover(cache);
    if guard.len() < PROP_NUMBER_LABEL_CACHE_LIMIT {
        guard.insert(key, label.clone());
    }
    label
}

pub(super) fn prop_value_label(value: &StoryPropValue) -> SharedString {
    match value {
        StoryPropValue::Bool(value) => SharedString::new(value.to_string()),
        StoryPropValue::Number(value) => prop_number_label(*value),
        StoryPropValue::Text(value)
        | StoryPropValue::Choice(value)
        | StoryPropValue::Color(value) => value.clone(),
    }
}

/// Maximum story rows rendered in the sidebar per frame. The registry can
/// hold hundreds of stories; rendering all of them every frame is the
/// dominant per-frame allocation in the lab, so the list renders a window
/// centered on the selection plus a position footer.
pub(super) const SIDEBAR_RENDER_WINDOW: usize = 200;

/// Window `[start, end)` of story indices to render, centered on the
/// selected row when the registry exceeds `window` rows.
pub(super) fn sidebar_window(selected: usize, total: usize, window: usize) -> (usize, usize) {
    if total <= window || window == 0 {
        return (0, total);
    }
    let selected = selected.min(total.saturating_sub(1));
    let half = window / 2;
    let start = selected.saturating_sub(half).min(total - window);
    (start, start + window)
}

/// Maximum live preview cells rendered per page in Matrix mode.
///
/// The full responsive matrix crosses 4 viewports × 9 themes (36 cells), while
/// only a compact 3×3 window fits comfortably on screen. Paginating matrix
/// rendering avoids constructing and rasterizing off-page live previews every
/// frame while preserving navigation across all matrix cells.
pub(super) const MATRIX_PAGE_SIZE: usize = 9;

/// Returns `(start, end, clamped_page, total_pages)` for a paginated matrix
/// view over `total` cells.
pub(super) fn matrix_page_window(
    page: usize,
    total: usize,
    page_size: usize,
) -> (usize, usize, usize, usize) {
    if total == 0 {
        return (0, 0, 0, 0);
    }
    if page_size == 0 || total <= page_size {
        return (0, total, 0, 1);
    }
    let total_pages = total.div_ceil(page_size);
    let clamped_page = page.min(total_pages - 1);
    let start = clamped_page * page_size;
    let end = (start + page_size).min(total);
    (start, end, clamped_page, total_pages)
}

/// Static scope labels for the standard 36 matrix cells to avoid per-frame
/// `format!("matrix-{index}")` allocations.
const MATRIX_CELL_SCOPES: [&str; 36] = [
    "matrix-0",
    "matrix-1",
    "matrix-2",
    "matrix-3",
    "matrix-4",
    "matrix-5",
    "matrix-6",
    "matrix-7",
    "matrix-8",
    "matrix-9",
    "matrix-10",
    "matrix-11",
    "matrix-12",
    "matrix-13",
    "matrix-14",
    "matrix-15",
    "matrix-16",
    "matrix-17",
    "matrix-18",
    "matrix-19",
    "matrix-20",
    "matrix-21",
    "matrix-22",
    "matrix-23",
    "matrix-24",
    "matrix-25",
    "matrix-26",
    "matrix-27",
    "matrix-28",
    "matrix-29",
    "matrix-30",
    "matrix-31",
    "matrix-32",
    "matrix-33",
    "matrix-34",
    "matrix-35",
];

pub(super) fn matrix_cell_scope(index: usize) -> Cow<'static, str> {
    MATRIX_CELL_SCOPES
        .get(index)
        .copied()
        .map_or_else(|| Cow::Owned(format!("matrix-{index}")), Cow::Borrowed)
}

/// Pure dispatch decision behind `ComponentLab::render_story_preview`,
/// extracted so every branch (including the fallbacks) is unit-testable
/// without a GPUI context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoryPreviewKind {
    Button,
    Form,
    Status,
    Navigation,
    Feedback,
    Card,
    ExportedUiKit,
    Showcase,
    Potentiometer,
    VerticalSlider,
    VolumeKnob,
    Meter,
    HorizontalMeter,
    Spectrum,
    SpectrumAxis,
    BackendCompare,
    Line,
    Bar,
    Scatter,
    Area,
    Heatmap,
    Contour,
    Isoline,
    Pie,
    Donut,
    Boxplot,
    Treemap,
    Surface3d,
    MeshPlot,
    Histogram,
    Violin,
    Ridgeline,
    Hexbin,
    DensityContour,
    Voronoi,
    Sankey,
    Chord,
    Network,
    Sunburst,
    Icicle,
    Pack,
    Tree,
    Dendrogram,
    Polar,
    Radar,
    Choropleth,
    ScatterGeo,
    Line3d,
    Scatter3d,
    SurfaceIsometric,
    FacetGrid,
    BodePlot,
    CsdWaterfall,
    WaveletDecay,
    CampbellDiagram,
    DirectivitySonogram,
    MultiTierOverlay,
    RendererFallback,
    Missing,
}

pub(super) fn story_preview_kind(
    story_id: &str,
    is_exported_ui_kit: bool,
    has_showcase: bool,
    has_renderer: bool,
) -> StoryPreviewKind {
    match story_id {
        "ui-kit.button" => StoryPreviewKind::Button,
        "ui-kit.form" => StoryPreviewKind::Form,
        "ui-kit.status" => StoryPreviewKind::Status,
        "ui-kit.navigation" => StoryPreviewKind::Navigation,
        "ui-kit.feedback" => StoryPreviewKind::Feedback,
        "ui-kit.card" => StoryPreviewKind::Card,
        _ if is_exported_ui_kit => StoryPreviewKind::ExportedUiKit,
        _ if has_showcase => StoryPreviewKind::Showcase,
        "audio-kit.potentiometer" => StoryPreviewKind::Potentiometer,
        "audio-kit.vertical-slider" => StoryPreviewKind::VerticalSlider,
        "audio-kit.volume-knob" => StoryPreviewKind::VolumeKnob,
        "audio-kit.meter" => StoryPreviewKind::Meter,
        "audio-kit.horizontal-meter" => StoryPreviewKind::HorizontalMeter,
        "audio-kit.spectrum" => StoryPreviewKind::Spectrum,
        "audio-kit.spectrum-axis" => StoryPreviewKind::SpectrumAxis,
        "audio-kit.backend-compare" => StoryPreviewKind::BackendCompare,
        "px.line" => StoryPreviewKind::Line,
        "px.bar" => StoryPreviewKind::Bar,
        "px.scatter" => StoryPreviewKind::Scatter,
        "px.area" => StoryPreviewKind::Area,
        "px.heatmap" => StoryPreviewKind::Heatmap,
        "px.contour" => StoryPreviewKind::Contour,
        "px.isoline" => StoryPreviewKind::Isoline,
        "px.pie" => StoryPreviewKind::Pie,
        "px.donut" => StoryPreviewKind::Donut,
        "px.boxplot" => StoryPreviewKind::Boxplot,
        "px.treemap" => StoryPreviewKind::Treemap,
        "px.surface3d" => StoryPreviewKind::Surface3d,
        "px.mesh_plot" => StoryPreviewKind::MeshPlot,
        _ if story_id.starts_with("px.mesh_plot.") => StoryPreviewKind::MeshPlot,
        "px.histogram" => StoryPreviewKind::Histogram,
        "px.violin" => StoryPreviewKind::Violin,
        "px.ridgeline" => StoryPreviewKind::Ridgeline,
        "px.hexbin" => StoryPreviewKind::Hexbin,
        "px.density_contour" => StoryPreviewKind::DensityContour,
        "px.voronoi" => StoryPreviewKind::Voronoi,
        "px.sankey" => StoryPreviewKind::Sankey,
        "px.chord" => StoryPreviewKind::Chord,
        "px.network" => StoryPreviewKind::Network,
        "px.sunburst" => StoryPreviewKind::Sunburst,
        "px.icicle" => StoryPreviewKind::Icicle,
        "px.pack" => StoryPreviewKind::Pack,
        "px.tree" => StoryPreviewKind::Tree,
        "px.dendrogram" => StoryPreviewKind::Dendrogram,
        "px.polar" => StoryPreviewKind::Polar,
        "px.radar" => StoryPreviewKind::Radar,
        "px.choropleth" => StoryPreviewKind::Choropleth,
        "px.scatter_geo" => StoryPreviewKind::ScatterGeo,
        "px.line3d" => StoryPreviewKind::Line3d,
        "px.scatter3d" => StoryPreviewKind::Scatter3d,
        "px.surface_isometric" => StoryPreviewKind::SurfaceIsometric,
        "px.facet_grid" => StoryPreviewKind::FacetGrid,
        "px.bode_plot" => StoryPreviewKind::BodePlot,
        "px.csd_waterfall" => StoryPreviewKind::CsdWaterfall,
        "px.wavelet_decay" => StoryPreviewKind::WaveletDecay,
        "px.campbell_diagram" => StoryPreviewKind::CampbellDiagram,
        "px.directivity_sonogram" => StoryPreviewKind::DirectivitySonogram,
        "px.multi_tier_overlay" => StoryPreviewKind::MultiTierOverlay,
        _ if has_renderer => StoryPreviewKind::RendererFallback,
        _ => StoryPreviewKind::Missing,
    }
}

pub(super) fn button_variant(value: &str) -> ButtonVariant {
    match value {
        "secondary" => ButtonVariant::Secondary,
        "destructive" => ButtonVariant::Destructive,
        "ghost" => ButtonVariant::Ghost,
        "outline" => ButtonVariant::Outline,
        _ => ButtonVariant::Primary,
    }
}

pub(super) fn badge_variant(value: &str) -> BadgeVariant {
    match value {
        "primary" => BadgeVariant::Primary,
        "success" => BadgeVariant::Success,
        "warning" => BadgeVariant::Warning,
        "error" => BadgeVariant::Error,
        "info" => BadgeVariant::Info,
        _ => BadgeVariant::Default,
    }
}

pub(super) fn progress_variant(value: &str) -> ProgressVariant {
    match value {
        "success" => ProgressVariant::Success,
        "warning" => ProgressVariant::Warning,
        "error" => ProgressVariant::Error,
        _ => ProgressVariant::Default,
    }
}

pub(super) fn alert_variant(value: &str) -> AlertVariant {
    match value {
        "success" => AlertVariant::Success,
        "warning" => AlertVariant::Warning,
        "error" => AlertVariant::Error,
        _ => AlertVariant::Info,
    }
}

pub(super) fn tab_variant(value: &str) -> TabVariant {
    match value {
        "enclosed" => TabVariant::Enclosed,
        "pills" => TabVariant::Pills,
        "vertical_card" => TabVariant::VerticalCard,
        _ => TabVariant::Underline,
    }
}

pub(super) fn color_scale(value: &str) -> ColorScale {
    match value {
        "plasma" => ColorScale::Plasma,
        "inferno" => ColorScale::Inferno,
        "heat" => ColorScale::Heat,
        "coolwarm" => ColorScale::Coolwarm,
        "greys" => ColorScale::Greys,
        _ => ColorScale::Viridis,
    }
}

pub(super) fn surface_colormap(value: &str) -> Colormap {
    match value {
        "plasma" => Colormap::Plasma,
        "inferno" => Colormap::Inferno,
        "turbo" => Colormap::Turbo,
        "coolwarm" => Colormap::CoolWarm,
        _ => Colormap::Viridis,
    }
}

pub(super) fn tiling_method(value: &str) -> TilingMethod {
    match value {
        "binary" => TilingMethod::Binary,
        "slice" => TilingMethod::Slice,
        "dice" => TilingMethod::Dice,
        _ => TilingMethod::Squarify,
    }
}
