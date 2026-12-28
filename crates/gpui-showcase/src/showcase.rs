//! UI Kit Showcase (library module)
//!
//! A comprehensive demonstration of all gpui-ui-kit components with theme and i18n support.
//! This module exposes the Showcase component for embedding in other applications.

use gpui::{
    AppContext, Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, px, rgba,
};
use gpui_ui_kit::i18n::{I18nExt, TranslationKey};
use gpui_ui_kit::theme::ThemeExt;
use gpui_ui_kit::wizard::StepStatus;
use gpui_ui_kit::workflow::{WorkflowCanvas, WorkflowGraph};
use gpui_ui_kit::{
    AccessibilityExt, AccessibilityScope, AnimatedQrCode, CalendarDate, Divider, Heading,
    PaginationState, Scene2DState, Sidebar, SidebarSide, SortDirection, SortState, Text,
};
use std::collections::HashSet;
use std::sync::OnceLock;

fn cached_navigation_id(section: ShowcaseSection, mobile: bool) -> SharedString {
    static DESKTOP_IDS: OnceLock<Vec<SharedString>> = OnceLock::new();
    static MOBILE_IDS: OnceLock<Vec<SharedString>> = OnceLock::new();

    let ids = if mobile {
        MOBILE_IDS.get_or_init(|| {
            ShowcaseSection::all()
                .iter()
                .map(|section| SharedString::from(format!("mobile-nav-{section:?}")))
                .collect()
        })
    } else {
        DESKTOP_IDS.get_or_init(|| {
            ShowcaseSection::all()
                .iter()
                .map(|section| SharedString::from(format!("nav-{section:?}")))
                .collect()
        })
    };
    debug_assert_eq!(ShowcaseSection::all()[section.index()], section);
    ids[section.index()].clone()
}

/// Measures the allocation behavior of the warmed navigation render inputs.
#[cfg(feature = "profiler")]
#[doc(hidden)]
pub fn warmed_navigation_input_sample() -> gpui_profiler::AllocSnapshot {
    use std::hint::black_box;

    for section in ShowcaseSection::all() {
        black_box(cached_navigation_id(*section, false));
        black_box(cached_navigation_id(*section, true));
    }
    for group in ShowcaseGroup::all() {
        black_box(group.uppercase_label());
    }

    let mut probe = gpui_profiler::AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        for section in ShowcaseSection::all() {
            black_box(cached_navigation_id(*section, false));
            black_box(cached_navigation_id(*section, true));
        }
        for group in ShowcaseGroup::all() {
            black_box(group.uppercase_label());
        }
    }
    probe.sample("showcase-warmed-navigation-inputs-1000x")
}

/// Profiler-only interaction hooks used by the isolated allocation contract.
#[cfg(feature = "profiler")]
#[doc(hidden)]
pub mod allocation_contracts {
    use super::*;

    pub fn select_section(
        showcase: &mut Showcase,
        section: ShowcaseSection,
        cx: &mut Context<Showcase>,
    ) {
        showcase.select_section(section, cx);
    }

    pub fn type_input_character(
        showcase: &mut Showcase,
        window: &mut Window,
        cx: &mut Context<Showcase>,
    ) {
        showcase.input_editing = true;
        let Ok(keystroke) = gpui::Keystroke::parse("a") else {
            showcase.input_editing = false;
            return;
        };
        showcase.handle_key_down(
            &KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            },
            window,
            cx,
        );
    }
}

const SHOWCASE_COMPACT_BREAKPOINT: f32 = 600.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ShowcaseLayout {
    Compact,
    Wide,
}

fn showcase_layout_for_width(width: f32) -> ShowcaseLayout {
    if width < SHOWCASE_COMPACT_BREAKPOINT {
        ShowcaseLayout::Compact
    } else {
        ShowcaseLayout::Wide
    }
}

fn normalized_section_key(value: &str) -> String {
    value
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

#[cfg(target_os = "android")]
fn launch_intent_extra(name: &str) -> Option<String> {
    gpui_android::android::jni::launch_intent_string_extra(name)
}

pub(crate) fn initial_game_name() -> Option<String> {
    #[cfg(target_family = "wasm")]
    {
        None
    }
    #[cfg(all(not(target_family = "wasm"), target_os = "android"))]
    {
        launch_intent_extra("game").or_else(|| std::env::var("GPUI_GAMES_GAME").ok())
    }
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    {
        std::env::var("GPUI_GAMES_GAME").ok()
    }
}

fn initial_section() -> ShowcaseSection {
    #[cfg(target_family = "wasm")]
    let requested = gpui_miniapp::web_query_param("section");
    #[cfg(all(not(target_family = "wasm"), target_os = "android"))]
    let requested =
        launch_intent_extra("section").or_else(|| std::env::var("GPUI_SHOWCASE_SECTION").ok());
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    let requested = std::env::var("GPUI_SHOWCASE_SECTION").ok();

    if let Some(requested) = requested {
        let requested = normalized_section_key(&requested);
        if let Some(section) = ShowcaseSection::all()
            .iter()
            .copied()
            .find(|section| normalized_section_key(section.label()) == requested)
        {
            return section;
        }
        // Legacy tabbed view: open the requested game (or Zip) instead.
        if requested == "games" {
            return requested_game_section().unwrap_or(ShowcaseSection::Zip);
        }
    }

    // Launchers that pass only a game name open its section directly.
    if let Some(section) = requested_game_section() {
        return section;
    }

    ShowcaseSection::default()
}

/// Resolves `GPUI_GAMES_GAME` (or the mobile launch extra) to a section.
fn requested_game_section() -> Option<ShowcaseSection> {
    initial_game_name()
        .and_then(|name| sections::games::GameKind::from_name(&name))
        .map(sections::games::GameKind::section)
}

#[cfg(any(target_os = "ios", target_os = "tvos"))]
fn platform_safe_area_insets() -> (f32, f32, f32, f32) {
    gpui_ios::safe_area_insets()
}

#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
fn platform_safe_area_insets() -> (f32, f32, f32, f32) {
    (0.0, 0.0, 0.0, 0.0)
}

fn showcase_scroll_diag(message: impl FnOnce() -> String) {
    #[cfg(target_os = "ios")]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ENABLED.get_or_init(|| {
            cfg!(debug_assertions) && std::env::var_os("GPUI_SHOWCASE_SCROLL_DIAG").is_some()
        }) {
            return;
        }

        use std::io::Write;

        let message = message();
        eprintln!("{message}");
        let path = std::env::temp_dir().join("gpui-ios-input-diag.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{message}");
        }
    }

    #[cfg(not(target_os = "ios"))]
    let _ = message;
}

mod showcase_group;
mod showcase_section;
mod types;

pub mod sections;

use sections::render_audio_visuals::AudioVisuals;
use sections::render_thinking_orb::ThinkingOrbsLab;

pub use showcase_group::ShowcaseGroup;
pub use showcase_section::ShowcaseSection;
pub use types::User;

pub struct Showcase {
    // Button showcase click feedback (shown after first click so initial screenshots stay unchanged)
    pub last_button_clicked: Option<(SharedString, usize)>,
    pub button_selected_demo: bool,
    // Toggle states
    pub toggle_on: bool,
    pub toggle_lg: bool,
    pub checkbox_checked: bool,
    pub radio_selected: Option<SharedString>,
    // Slider value
    pub slider_value: f32,
    // Vertical slider value
    // Number input values
    pub number_value: f64,
    pub number_freq: f64,
    pub number_db: f64,
    // Number input editing state
    pub editing_number: Option<&'static str>,
    pub edit_text: String,
    pub text_selected: bool,
    // Text Input component states
    pub input_value: String,
    pub input_editing: bool,
    pub input_edit_text: String,
    pub input_selected: bool,
    // Select states
    pub select_value: Option<SharedString>,
    pub select_open: bool,
    pub select_highlighted: Option<usize>,
    // ButtonSet states
    pub buttonset_view_mode: SharedString,
    pub buttonset_alignment: SharedString,
    pub buttonset_toggle_lg: SharedString,
    pub buttonset_disabled_demo: SharedString,
    // Tabs state
    pub selected_tab: usize,
    // Carousel state
    pub carousel_index: usize,
    // Selectable card state
    pub selected_card: SharedString,
    // Calendar state
    pub calendar_year: i32,
    pub calendar_month: u8,
    pub calendar_selected: Option<CalendarDate>,
    // Pagination state
    pub pagination_page: usize,
    // List state
    pub selected_list_item: SharedString,
    // Accordion states
    pub accordion_vertical_single: Vec<SharedString>,
    pub accordion_vertical_multiple: Vec<SharedString>,
    pub accordion_horizontal_single: Vec<SharedString>,
    pub accordion_side_single: Vec<SharedString>,
    // Wizard state
    pub wizard_step: usize,
    pub wizard_statuses: Vec<StepStatus>,
    // Persistent workflow canvas entity; lazily created when Workflow is visited.
    pub workflow_canvas: Option<Entity<WorkflowCanvas>>,
    pub workflow_node_counter: usize,
    // Table states
    pub users: Vec<User>,
    pub selected_users: HashSet<usize>,
    pub sort_state: Option<SortState>,
    pub pagination: PaginationState,
    // Pane divider states
    pub pane_left_collapsed: bool,
    pub pane_left_width: f32,
    pub pane_dragging_left: bool,
    pub pane_drag_start_x: f32,
    pub pane_drag_start_width: f32,
    // Search bar state
    pub search_bar_value: SharedString,
    // Drag list state
    pub drag_vertical_items: Vec<SharedString>,
    pub drag_horizontal_items: Vec<SharedString>,
    // Settings/accessibility demo state
    pub settings_mute: bool,
    pub accessibility_terms: bool,
    pub accessibility_dark: bool,
    pub accessibility_volume: f32,
    #[cfg(target_os = "ios")]
    status_bar_style: Option<gpui_ios::StatusBarContentStyle>,
    // Retained native Scene2D showcase surface.
    pub scene2d_selected: usize,
    pub scene2d_state: Scene2DState,
    // Tooltip hover state
    pub tooltip_hovered: Option<&'static str>,
    // Popover open state
    pub popover_open: Option<&'static str>,
    // Animated QR codes
    pub animated_qr_tiny: Option<Entity<AnimatedQrCode>>,
    pub animated_qr_small: Option<Entity<AnimatedQrCode>>,
    // Current section for navigation
    pub current_section: ShowcaseSection,
    // Render only the selected section when embedded in another tool.
    pub embedded: bool,
    // Entity for updating self
    pub entity: Option<Entity<Self>>,
    // Persistent weak handle that stays usable without panicking after teardown.
    self_handle: ShowcaseHandle,
    // Focus handle for keyboard input
    pub focus_handle: FocusHandle,
    // Persistent child render entities to avoid rebuilding stable UI every frame.
    sidebar_entity: Entity<ShowcaseSidebar>,
    header_entity: Entity<ShowcaseHeader>,
    content_entity: Entity<ShowcaseContent>,
    audio_visuals_entity: Entity<AudioVisuals>,
    thinking_orbs_entity: Option<Entity<ThinkingOrbsLab>>,
    games_entity: Option<Entity<sections::games::GamesShowcase>>,
}

#[derive(Clone)]
pub(crate) struct ShowcaseHandle(WeakEntity<Showcase>);

impl ShowcaseHandle {
    pub(crate) fn update<C, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut Showcase, &mut Context<Showcase>) -> R,
    ) where
        C: AppContext,
    {
        let _ = self.0.update(cx, |showcase, cx| {
            let result = update(showcase, cx);
            // Entity updates alone do not invalidate a GPUI view. All section
            // callbacks route through this handle, so notify after mutation.
            cx.notify();
            result
        });
    }
}

impl Showcase {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_section(initial_section(), false, cx)
    }

    pub fn embedded_section(section: ShowcaseSection, cx: &mut Context<Self>) -> Self {
        Self::with_section(section, true, cx)
    }

    fn with_section(
        current_section: ShowcaseSection,
        embedded: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let entity = cx.entity().clone();
        let parent = entity.downgrade();
        let self_handle = ShowcaseHandle(parent.clone());

        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();

        let sidebar_entity = cx.new(|cx| ShowcaseSidebar::new(parent.clone(), cx));
        let header_entity = cx.new(ShowcaseHeader::new);
        let content_entity = cx.new(|cx| ShowcaseContent::new(parent.clone(), cx));
        let audio_visuals_entity = cx.new(AudioVisuals::new);
        let scene2d_state = Scene2DState::new(sections::render_scene2d::demo_scene(12))
            .expect("the built-in Scene2D showcase is valid");

        let mut showcase = Self {
            last_button_clicked: None,
            button_selected_demo: true,
            toggle_on: true,
            toggle_lg: false,
            checkbox_checked: true,
            radio_selected: Some("radio-a".into()),
            slider_value: 0.5,
            number_value: 42.0,
            number_freq: 1000.0,
            number_db: -3.0,
            editing_number: None,
            edit_text: String::new(),
            text_selected: false,
            input_value: String::from("Hello World!"),
            input_editing: false,
            input_edit_text: String::new(),
            input_selected: false,
            select_value: Some("apple".into()),
            select_open: false,
            select_highlighted: None,
            buttonset_view_mode: "grid".into(),
            buttonset_alignment: "center".into(),
            buttonset_toggle_lg: "on".into(),
            buttonset_disabled_demo: "a".into(),
            selected_tab: 0,
            carousel_index: 0,
            selected_card: "pro".into(),
            calendar_year: 2026,
            calendar_month: 10,
            calendar_selected: CalendarDate::new(2026, 10, 7),
            pagination_page: 5,
            selected_list_item: "servers-a".into(),
            accordion_vertical_single: vec!["v-single-1".into()],
            accordion_vertical_multiple: vec!["v-multi-1".into(), "v-multi-2".into()],
            accordion_horizontal_single: vec!["h-single-1".into()],
            accordion_side_single: vec!["side-single-1".into(), "side-single-2".into()],
            wizard_step: 0,
            wizard_statuses: vec![
                StepStatus::Active,
                StepStatus::NotVisited,
                StepStatus::NotVisited,
                StepStatus::NotVisited,
                StepStatus::NotVisited,
            ],
            users: vec![
                User::new(1, "Alice Smith", "alice@example.com", "Admin"),
                User::new(2, "Bob Jones", "bob@example.com", "User"),
                User::new(3, "Charlie Brown", "charlie@example.com", "Editor"),
                User::new(4, "David Wilson", "david@example.com", "User"),
                User::new(5, "Eve Adams", "eve@example.com", "Admin"),
            ],
            selected_users: HashSet::new(),
            sort_state: Some(SortState {
                column_id: "name".into(),
                direction: SortDirection::Ascending,
            }),
            pagination: PaginationState {
                current_page: 0,
                page_size: 5,
                total_items: 5,
            },
            workflow_canvas: None,
            workflow_node_counter: 0,
            pane_left_collapsed: false,
            pane_left_width: 200.0,
            pane_dragging_left: false,
            pane_drag_start_x: 0.0,
            pane_drag_start_width: 0.0,
            search_bar_value: "Beethoven".into(),
            drag_vertical_items: vec![
                "eq".into(),
                "comp".into(),
                "limiter".into(),
                "upmixer".into(),
            ],
            drag_horizontal_items: vec!["Track 1".into(), "Track 2".into(), "Track 3".into()],
            settings_mute: false,
            accessibility_terms: true,
            accessibility_dark: true,
            accessibility_volume: 75.0,
            #[cfg(target_os = "ios")]
            status_bar_style: None,
            scene2d_selected: 12,
            scene2d_state,
            tooltip_hovered: None,
            popover_open: None,
            animated_qr_tiny: None,
            animated_qr_small: None,
            current_section,
            embedded,
            entity: Some(entity),
            self_handle,
            focus_handle: cx.focus_handle(),
            sidebar_entity,
            header_entity,
            content_entity,
            audio_visuals_entity,
            thinking_orbs_entity: None,
            games_entity: None,
        };
        showcase.sync_section_lifecycle(current_section, cx);
        showcase
    }

    pub fn ensure_workflow_canvas(&mut self, cx: &mut Context<Self>) -> Entity<WorkflowCanvas> {
        self.workflow_canvas
            .get_or_insert_with(|| cx.new(|cx| WorkflowCanvas::with_graph(WorkflowGraph::new(), cx)))
            .clone()
    }

    fn ensure_thinking_orbs(&mut self, cx: &mut Context<Self>) -> Entity<ThinkingOrbsLab> {
        self.thinking_orbs_entity
            .get_or_insert_with(|| cx.new(ThinkingOrbsLab::new))
            .clone()
    }

    fn ensure_games_entity(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<sections::games::GamesShowcase> {
        self.games_entity
            .get_or_insert_with(|| cx.new(sections::games::GamesShowcase::new))
            .clone()
    }

    fn ensure_animated_qr(&mut self, section: ShowcaseSection, cx: &mut Context<Self>) {
        if section != ShowcaseSection::QrCode || self.animated_qr_tiny.is_some() {
            return;
        }
        self.animated_qr_tiny =
            Some(cx.new(|cx| {
                AnimatedQrCode::new("https://example.com/animated-qr-demo", px(50.0), cx)
            }));
        self.animated_qr_small =
            Some(cx.new(|cx| {
                AnimatedQrCode::new("https://example.com/animated-qr-demo", px(80.0), cx)
            }));
    }

    /// Synchronize background timers and lazily initialized section entities
    /// for `section`.
    fn sync_section_lifecycle(&mut self, section: ShowcaseSection, cx: &mut Context<Self>) {
        if section == ShowcaseSection::QrCode {
            self.ensure_animated_qr(section, cx);
        } else {
            // AnimatedQrCode owns a 30 Hz timer. Releasing its entities while
            // the section is hidden prevents idle redraws across the app.
            self.animated_qr_tiny = None;
            self.animated_qr_small = None;
        }

        if section != ShowcaseSection::AudioVisuals {
            cx.clear_accessible_entity(self.audio_visuals_entity.entity_id());
        }

        if section == ShowcaseSection::ThinkingOrbs {
            let orbs = self.ensure_thinking_orbs(cx);
            orbs.update(cx, |lab, cx| lab.set_active(true, cx));
        } else if let Some(orbs) = &self.thinking_orbs_entity {
            orbs.update(cx, |lab, cx| lab.set_active(false, cx));
        }

        if section.is_game() {
            let games = self.ensure_games_entity(cx);
            games.update(cx, |games, cx| {
                games.set_active(true, cx);
                if let Some(game) = sections::games::game_kind_for_section(section) {
                    games.set_game(game, cx);
                }
            });
        } else if let Some(games) = &self.games_entity {
            games.update(cx, |games, cx| games.set_active(false, cx));
        }
    }

    /// Switch the visible section. Public so embedders and benchmarks can
    /// drive the showcase without going through navigation clicks.
    pub fn select_section(&mut self, section: ShowcaseSection, cx: &mut Context<Self>) {
        self.current_section = section;
        self.sync_section_lifecycle(section, cx);
        self.content_entity.update(cx, |content, cx| {
            content
                .scroll_handle
                .set_offset(gpui::Point::new(px(0.0), px(0.0)));
            cx.notify();
        });
        cx.notify();
    }

    fn notify_content(&self, cx: &mut Context<Self>) {
        self.content_entity.update(cx, |_content, cx| cx.notify());
    }

    pub(crate) fn weak_entity_handle(&self) -> ShowcaseHandle {
        self.self_handle.clone()
    }

    pub fn release_entity_handle(&mut self) {
        self.entity = None;
    }
}

impl Render for Showcase {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current_section = self.current_section;
        let embedded = self.embedded;
        let compact = showcase_layout_for_width(window.viewport_size().width.as_f32())
            == ShowcaseLayout::Compact;
        let (safe_top, safe_left, safe_bottom, safe_right) = platform_safe_area_insets();

        // Sync child entity state only when it changes so stable subtrees are
        // not marked dirty on every frame.
        {
            let sidebar = self.sidebar_entity.read(cx);
            if sidebar.current_section != current_section
                || sidebar.embedded != embedded
                || sidebar.compact != compact
            {
                self.sidebar_entity.update(cx, |sidebar, _cx| {
                    sidebar.current_section = current_section;
                    sidebar.embedded = embedded;
                    sidebar.compact = compact;
                });
            }
        }

        let title: SharedString = cx.t(TranslationKey::AppTitle).into();
        let subtitle: SharedString = cx.t(TranslationKey::AppSubtitle).into();
        {
            let header = self.header_entity.read(cx);
            if header.title != title || header.subtitle != subtitle || header.compact != compact {
                self.header_entity.update(cx, |header, _cx| {
                    header.title = title;
                    header.subtitle = subtitle;
                    header.compact = compact;
                });
            }
        }

        let section_changed = self.content_entity.read(cx).current_section != current_section;
        if section_changed {
            self.sync_section_lifecycle(current_section, cx);
        }

        {
            let content = self.content_entity.read(cx);
            if content.current_section != current_section
                || content.embedded != embedded
                || content.compact != compact
            {
                self.content_entity.update(cx, |content, _cx| {
                    content.current_section = current_section;
                    content.embedded = embedded;
                    content.compact = compact;
                });
            }
        }

        // Get theme colors. Scope the borrow so the mutable `cx` calls below
        // do not conflict with the shared theme reference.
        let (bg_color, text_color) = {
            let theme = cx.theme();
            (theme.background, theme.text_secondary)
        };
        #[cfg(target_os = "ios")]
        {
            let luminance = bg_color.r * 0.2126 + bg_color.g * 0.7152 + bg_color.b * 0.0722;
            let style = if luminance < 0.52 {
                gpui_ios::StatusBarContentStyle::Light
            } else {
                gpui_ios::StatusBarContentStyle::Dark
            };
            if self.status_bar_style != Some(style) {
                gpui_ios::ios::set_status_bar_style(style);
                self.status_bar_style = Some(style);
            }
        }

        if embedded {
            return AccessibilityScope::new(
                cx.entity_id(),
                div()
                    .id("showcase-embedded-root")
                    .size_full()
                    .bg(bg_color)
                    .text_color(text_color)
                    .overflow_y_scroll()
                    .p_3()
                    .child(self.content_entity.clone()),
            )
            .into_any_element();
        }

        let root = div()
            .id("showcase-root")
            .track_focus(&self.focus_handle)
            .w_full()
            .h_full()
            .bg(bg_color)
            .text_color(text_color)
            .flex()
            .pt(px(safe_top))
            .pr(px(safe_right))
            .pb(px(safe_bottom))
            .pl(px(safe_left))
            .on_key_down(cx.listener(Self::handle_key_down));

        let content = div()
            .flex_1()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.header_entity.clone())
            // These views own their layout-defining styles: the sidebar has a
            // fixed width and the header derives its height from padding and
            // contents. `AnyView::cached` only uses the supplied refinement
            // during layout, so caching them with partial styles collapses
            // their slots while their descendants still paint.
            .child(self.content_entity.clone());

        let tree = if compact {
            root.flex_col()
                .child(self.sidebar_entity.clone())
                .child(content)
        } else {
            root.child(self.sidebar_entity.clone()).child(content)
        };
        AccessibilityScope::new(cx.entity_id(), tree).into_any_element()
    }
}

impl Showcase {
    /// Build the element for the currently selected section.
    fn render_section_content(
        &mut self,
        section: ShowcaseSection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.ensure_animated_qr(section, cx);
        let entity = self.weak_entity_handle();
        let toggle_on = self.toggle_on;
        let checkbox_checked = self.checkbox_checked;
        let radio_selected = self.radio_selected.clone();
        let slider_value = self.slider_value;

        match section {
            ShowcaseSection::Buttons => self.render_buttons_section(cx).into_any_element(),
            ShowcaseSection::Text => self.render_text_section(cx).into_any_element(),
            ShowcaseSection::Badges => self.render_badges_section(cx).into_any_element(),
            ShowcaseSection::Avatars => self.render_avatars_section(cx).into_any_element(),
            ShowcaseSection::FormControls => self
                .render_form_controls_section(
                    toggle_on,
                    self.toggle_lg,
                    checkbox_checked,
                    radio_selected,
                    slider_value,
                    self.number_value,
                    self.number_freq,
                    self.number_db,
                    self.editing_number,
                    self.edit_text.clone(),
                    self.text_selected,
                    self.input_value.clone(),
                    self.input_editing,
                    self.input_edit_text.clone(),
                    self.input_selected,
                    self.buttonset_view_mode.clone(),
                    self.buttonset_alignment.clone(),
                    entity.clone(),
                    cx,
                )
                .into_any_element(),
            ShowcaseSection::Progress => self.render_progress_section(cx).into_any_element(),
            ShowcaseSection::Alerts => self.render_alerts_section(cx).into_any_element(),
            ShowcaseSection::Tabs => self.render_tabs_section(cx).into_any_element(),
            ShowcaseSection::Cards => self.render_card_section(cx).into_any_element(),
            ShowcaseSection::Breadcrumbs => self.render_breadcrumbs_section(cx).into_any_element(),
            ShowcaseSection::Spinners => self.render_spinners_section(cx).into_any_element(),
            ShowcaseSection::Layout => self.render_layout_section(cx).into_any_element(),
            ShowcaseSection::IconButtons => self.render_icon_buttons_section(cx).into_any_element(),
            ShowcaseSection::Toasts => self.render_toasts_section(cx).into_any_element(),
            ShowcaseSection::Dialog => self.render_dialog_section(cx).into_any_element(),
            ShowcaseSection::Menu => self.render_menu_section(cx).into_any_element(),
            ShowcaseSection::Table => self.render_table_section(cx).into_any_element(),
            ShowcaseSection::Tooltips => self.render_tooltip_section(cx).into_any_element(),
            ShowcaseSection::Accordion => self.render_accordion_section(cx).into_any_element(),
            ShowcaseSection::Wizard => self.render_wizard_section(cx).into_any_element(),
            ShowcaseSection::Workflow => self.render_workflow_section(cx).into_any_element(),
            ShowcaseSection::Scene2d => self.render_scene2d_section(cx).into_any_element(),
            ShowcaseSection::Zip
            | ShowcaseSection::Queens
            | ShowcaseSection::Sudoku
            | ShowcaseSection::Tetris
            | ShowcaseSection::Chess
            | ShowcaseSection::Othello => {
                let games = self.ensure_games_entity(cx);
                games.update(cx, |games, cx| {
                    games.set_active(true, cx);
                    if let Some(game) = sections::games::game_kind_for_section(section) {
                        games.set_game(game, cx);
                    }
                });
                games.into_any_element()
            }
            ShowcaseSection::QrCode => self.render_qr_section(cx).into_any_element(),
            ShowcaseSection::ContextMenu => self.render_context_menu_section(cx).into_any_element(),
            ShowcaseSection::Popover => self.render_popover_section(cx).into_any_element(),
            ShowcaseSection::Sidebar => self.render_sidebar_section(cx).into_any_element(),
            ShowcaseSection::StatusBar => self.render_status_bar_section(cx).into_any_element(),
            ShowcaseSection::SearchBar => self.render_search_bar_section(cx).into_any_element(),
            ShowcaseSection::KeyboardShortcut => {
                self.render_keyboard_shortcut_section(cx).into_any_element()
            }
            ShowcaseSection::EmptyState => self.render_empty_state_section(cx).into_any_element(),
            ShowcaseSection::ConfirmDialog => {
                self.render_confirm_dialog_section(cx).into_any_element()
            }
            ShowcaseSection::SplitPane => self.render_split_pane_section(cx).into_any_element(),
            ShowcaseSection::ImageView => self.render_image_view_section(cx).into_any_element(),
            ShowcaseSection::SettingsForm => {
                self.render_settings_form_section(cx).into_any_element()
            }
            ShowcaseSection::StepIndicator => {
                self.render_step_indicator_section(cx).into_any_element()
            }
            ShowcaseSection::LoadingOverlay => {
                self.render_loading_overlay_section(cx).into_any_element()
            }
            ShowcaseSection::Tag => self.render_tag_section(cx).into_any_element(),
            ShowcaseSection::Toolbar => self.render_toolbar_section(cx).into_any_element(),
            ShowcaseSection::Notification => {
                self.render_notification_section(cx).into_any_element()
            }
            ShowcaseSection::TreeView => self.render_tree_view_section(cx).into_any_element(),
            ShowcaseSection::DragList => self.render_drag_list_section(cx).into_any_element(),
            ShowcaseSection::CommandPalette => {
                self.render_command_palette_section(cx).into_any_element()
            }
            ShowcaseSection::Accessibility => {
                self.render_accessibility_section(cx).into_any_element()
            }
            ShowcaseSection::AppShell => self.render_app_shell_section(cx).into_any_element(),
            ShowcaseSection::TopNav => self.render_top_nav_section(cx).into_any_element(),
            ShowcaseSection::MobileNav => self.render_mobile_nav_section(cx).into_any_element(),
            ShowcaseSection::DateRangeInput => {
                self.render_date_range_input_section(cx).into_any_element()
            }
            ShowcaseSection::TimeInput => self.render_time_input_section(cx).into_any_element(),
            ShowcaseSection::DateTimeInput => {
                self.render_date_time_input_section(cx).into_any_element()
            }
            ShowcaseSection::Chat => self.render_chat_section(cx).into_any_element(),
            ShowcaseSection::Markdown => self.render_markdown_section(cx).into_any_element(),
            ShowcaseSection::Blockquote => self.render_blockquote_section(cx).into_any_element(),
            ShowcaseSection::Carousel => self.render_carousel_section(cx).into_any_element(),
            ShowcaseSection::SelectableCard => {
                self.render_selectable_card_section(cx).into_any_element()
            }
            ShowcaseSection::Citation => self.render_citation_section(cx).into_any_element(),
            ShowcaseSection::Timestamp => self.render_timestamp_section(cx).into_any_element(),
            ShowcaseSection::MetadataList => {
                self.render_metadata_list_section(cx).into_any_element()
            }
            ShowcaseSection::FileInput => self.render_file_input_section(cx).into_any_element(),
            ShowcaseSection::Tokenizer => self.render_tokenizer_section(cx).into_any_element(),
            ShowcaseSection::Field => self.render_field_section(cx).into_any_element(),
            ShowcaseSection::FieldStatus => self.render_field_status_section(cx).into_any_element(),
            ShowcaseSection::Skeleton => self.render_skeleton_section(cx).into_any_element(),
            ShowcaseSection::Lightbox => self.render_lightbox_section(cx).into_any_element(),
            ShowcaseSection::HoverCard => self.render_hover_card_section(cx).into_any_element(),
            ShowcaseSection::Layer => self.render_layer_section(cx).into_any_element(),
            ShowcaseSection::Calendar => self.render_calendar_section(cx).into_any_element(),
            ShowcaseSection::Pagination => self.render_pagination_section(cx).into_any_element(),
            ShowcaseSection::List => self.render_list_section(cx).into_any_element(),
            // These section roots determine their size from their rendered
            // children. A default cached refinement reserves no layout space,
            // making the entire demo invisible while it still paints.
            ShowcaseSection::AudioVisuals => self.audio_visuals_entity.clone().into_any_element(),
            ShowcaseSection::ThinkingOrbs => {
                let orbs = self.ensure_thinking_orbs(cx);
                orbs.update(cx, |lab, cx| lab.set_active(true, cx));
                orbs.into_any_element()
            }
        }
    }
}

impl Showcase {
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Handle keys when editing text input
        if self.input_editing {
            match event.keystroke.key.as_str() {
                "enter" => {
                    self.input_value = self.input_edit_text.clone();
                    self.input_editing = false;
                    self.input_edit_text.clear();
                    self.input_selected = false;
                    self.notify_content(cx);
                }
                "escape" => {
                    self.input_editing = false;
                    self.input_edit_text.clear();
                    self.input_selected = false;
                    self.notify_content(cx);
                }
                "backspace" => {
                    if self.input_selected {
                        self.input_edit_text.clear();
                        self.input_selected = false;
                    } else {
                        self.input_edit_text.pop();
                    }
                    self.notify_content(cx);
                }
                key if key.len() == 1 => {
                    let Some(ch) = key.chars().next() else {
                        return;
                    };
                    if self.input_selected {
                        self.input_edit_text.clear();
                        self.input_selected = false;
                    }
                    self.input_edit_text.push(ch);
                    self.notify_content(cx);
                }
                _ => {}
            }
        }
        // Handle keys when editing a number input
        else if let Some(editing_id) = self.editing_number {
            match event.keystroke.key.as_str() {
                "enter" => {
                    if let Ok(value) = self.edit_text.parse::<f64>() {
                        match editing_id {
                            "basic" => self.number_value = value.clamp(0.0, 100.0),
                            "freq" => self.number_freq = value.clamp(20.0, 20000.0),
                            "db" => self.number_db = value.clamp(-12.0, 12.0),
                            _ => {}
                        }
                    }
                    self.editing_number = None;
                    self.edit_text.clear();
                    self.text_selected = false;
                    self.notify_content(cx);
                }
                "escape" => {
                    self.editing_number = None;
                    self.edit_text.clear();
                    self.text_selected = false;
                    self.notify_content(cx);
                }
                "backspace" => {
                    if self.text_selected {
                        self.edit_text.clear();
                        self.text_selected = false;
                    } else {
                        self.edit_text.pop();
                    }
                    self.notify_content(cx);
                }
                key if key.len() == 1 => {
                    let Some(ch) = key.chars().next() else {
                        return;
                    };
                    if ch.is_ascii_digit() || ch == '.' || ch == '-' {
                        if self.text_selected {
                            self.edit_text.clear();
                            self.text_selected = false;
                        }
                        self.edit_text.push(ch);
                        self.notify_content(cx);
                    }
                }
                _ => {}
            }
        }
    }
}

impl Showcase {
    pub fn section_header(&self, title: impl Into<SharedString>) -> impl IntoElement {
        Heading::h2(title)
    }
}

// ---------------------------------------------------------------------------
// Persistent child render entities
// ---------------------------------------------------------------------------

/// Persistent navigation sidebar for the showcase.
///
/// Only re-renders when the selected section or embedded mode changes.
struct ShowcaseSidebar {
    current_section: ShowcaseSection,
    embedded: bool,
    compact: bool,
    parent: WeakEntity<Showcase>,
    scroll_handle: ScrollHandle,
}

impl ShowcaseSidebar {
    fn new(parent: WeakEntity<Showcase>, cx: &mut Context<Self>) -> Self {
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        Self {
            current_section: ShowcaseSection::default(),
            embedded: false,
            compact: false,
            parent,
            scroll_handle: ScrollHandle::new(),
        }
    }
}

impl Render for ShowcaseSidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let current_section = self.current_section;
        let text_color = theme.text_secondary;
        let accent_color = theme.accent;
        let text_muted_color = theme.text_muted;
        let surface_hover_color = theme.surface_hover;
        let border_color = theme.border;

        if self.compact {
            let mut nav_items = div()
                .id("showcase-mobile-nav")
                .w_full()
                .flex()
                .flex_none()
                .gap_1()
                .p_2()
                .overflow_x_scroll();

            for group in ShowcaseGroup::all() {
                for section in group.sections() {
                    let section = *section;
                    let is_active = section == current_section;
                    let parent = self.parent.clone();

                    let mut item = div()
                        .id(cached_navigation_id(section, true))
                        .flex_none()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .cursor_pointer()
                        .text_sm()
                        .whitespace_nowrap();

                    if is_active {
                        item = item
                            .bg(accent_color)
                            .text_color(rgba(0xffffffff))
                            .font_weight(FontWeight::SEMIBOLD);
                    } else {
                        item = item
                            .text_color(text_color)
                            .hover(move |style| style.bg(surface_hover_color));
                    }

                    // Tap (click) selects; a drag resolves as a touch pan in
                    // GPUI's gesture recognizer so touch scrolling coexists
                    // with section selection.
                    nav_items = nav_items.child(item.child(section.label()).on_click(
                        move |_event, window, cx| {
                            if let Some(parent) = parent.upgrade() {
                                parent.update(cx, |this, cx| {
                                    this.select_section(section, cx);
                                });
                                // Keyboard play starts as soon as a game opens.
                                if section.is_game() {
                                    let board = parent.update(cx, |this, cx| {
                                        this.games_entity.as_ref().and_then(|games| {
                                            games.update(cx, |games, _cx| {
                                                games.surface_state_for_section(section)
                                            })
                                        })
                                    });
                                    if let Some(state) = board {
                                        state.focus(window, cx);
                                    }
                                }
                            }
                        },
                    ));
                }
            }

            return AccessibilityScope::new(
                cx.entity_id(),
                div()
                    .flex_none()
                    .border_b_1()
                    .border_color(border_color)
                    .child(nav_items),
            )
            .into_any_element();
        }

        let mut nav_items = div().flex().flex_col().py_4().gap_1();

        for group in ShowcaseGroup::all() {
            nav_items = nav_items.child(
                div()
                    .px_4()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(text_muted_color)
                    .child(group.uppercase_label()),
            );

            for section in group.sections() {
                let section = *section;
                let is_active = section == current_section;
                let parent = self.parent.clone();

                let mut item = div()
                    .id(cached_navigation_id(section, false))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py(px(5.0))
                    .mx_2()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm();

                if is_active {
                    item = item
                        .bg(accent_color)
                        .text_color(rgba(0xffffffff))
                        .font_weight(FontWeight::SEMIBOLD);
                } else {
                    item = item
                        .text_color(text_color)
                        .hover(move |s| s.bg(surface_hover_color));
                }

                item = item.child(div().child(section.label())).on_mouse_down(
                    MouseButton::Left,
                    move |_event, window, cx| {
                        if let Some(parent) = parent.upgrade() {
                            parent.update(cx, |this, cx| {
                                this.select_section(section, cx);
                            });
                            // Keyboard play starts as soon as a game opens.
                            if section.is_game() {
                                let board = parent.update(cx, |this, cx| {
                                    this.games_entity.as_ref().and_then(|games| {
                                        games.update(cx, |games, _cx| {
                                            games.surface_state_for_section(section)
                                        })
                                    })
                                });
                                if let Some(state) = board {
                                    state.focus(window, cx);
                                }
                            }
                        }
                    },
                );

                nav_items = nav_items.child(item);
            }

            nav_items = nav_items.child(div().mx_4().my_1().h(px(1.0)).bg(border_color));
        }

        let scroll_handle = self.scroll_handle.clone();
        let log_handle = scroll_handle.clone();

        AccessibilityScope::new(
            cx.entity_id(),
            Sidebar::new("showcase-nav")
                .side(SidebarSide::Left)
                .width(px(220.0))
                .track_scroll(&scroll_handle)
                .on_scroll_wheel(move |event, window, _cx| {
                    let delta = event.delta.pixel_delta(window.line_height());
                    let offset = log_handle.offset();
                    let max = log_handle.max_offset();
                    showcase_scroll_diag(|| format!(
                        "showcase sidebar scroll delta=({:.2},{:.2}) offset=({:.2},{:.2}) max=({:.2},{:.2}) phase={:?}",
                        delta.x.as_f32(),
                        delta.y.as_f32(),
                        offset.x.as_f32(),
                        offset.y.as_f32(),
                        max.x.as_f32(),
                        max.y.as_f32(),
                        event.touch_phase
                    ));
                })
                .content(nav_items),
        )
        .into_any_element()
    }
}

/// Persistent header for the showcase.
///
/// Only re-renders when the translated title/subtitle changes (essentially
/// never after the first frame).
struct ShowcaseHeader {
    title: SharedString,
    subtitle: SharedString,
    compact: bool,
}

impl ShowcaseHeader {
    fn new(cx: &mut Context<Self>) -> Self {
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        Self {
            title: SharedString::default(),
            subtitle: SharedString::default(),
            compact: false,
        }
    }
}

impl Render for ShowcaseHeader {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = div().flex_shrink_0().flex().flex_col().gap_2();

        let header = if self.compact {
            header.p_4().pb_0().child(Heading::h2(self.title.clone()))
        } else {
            header.p_8().pb_0().child(Heading::h1(self.title.clone()))
        };

        AccessibilityScope::new(
            cx.entity_id(),
            header
                .child(Text::new(self.subtitle.clone()))
                .child(Divider::new().build()),
        )
    }
}

/// Persistent main content area for the showcase.
///
/// The section element itself is still built by the parent because the section
/// renderers need access to the full Showcase state and a `Context<Showcase>`.
/// Keeping this area as a stable child entity means the scrollable container
/// and group info are not rebuilt every frame; only the inner section element
/// is reconstructed when the active section changes.
struct ShowcaseContent {
    current_section: ShowcaseSection,
    embedded: bool,
    compact: bool,
    parent: WeakEntity<Showcase>,
    scroll_handle: ScrollHandle,
}

impl ShowcaseContent {
    fn new(parent: WeakEntity<Showcase>, cx: &mut Context<Self>) -> Self {
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(entity_id);
        })
        .detach();
        Self {
            current_section: ShowcaseSection::default(),
            embedded: false,
            compact: false,
            parent,
            scroll_handle: ScrollHandle::new(),
        }
    }
}

impl Render for ShowcaseContent {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let section = self.current_section;
        let embedded = self.embedded;
        let compact = self.compact;

        let body = match self.parent.update(cx, |parent, cx| {
            let section_content = parent
                .render_section_content(section, cx)
                .into_any_element();

            if embedded {
                return div()
                    .id("showcase-embedded-root")
                    .size_full()
                    .child(section_content);
            }

            let current_group = section.group();
            let theme = cx.theme();

            let group_info = div()
                .mb_4()
                .p_4()
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .rounded(px(6.0))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_muted)
                        .child(current_group.label()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_muted)
                        .child(current_group.description()),
                );

            let scroll_handle = self.scroll_handle.clone();
            let log_handle = scroll_handle.clone();

            let content = div()
                .id("content-scroll")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .track_scroll(&scroll_handle)
                .on_scroll_wheel(move |event, window, _cx| {
                    let delta = event.delta.pixel_delta(window.line_height());
                    let offset = log_handle.offset();
                    let max = log_handle.max_offset();
                    let children = log_handle.children_count();
                    let first = log_handle.bounds_for_item(0);
                    let last = children
                        .checked_sub(1)
                        .and_then(|ix| log_handle.bounds_for_item(ix));
                    let first_bottom = first.map_or(0.0, |bounds| bounds.bottom().as_f32());
                    let last_bottom = last.map_or(0.0, |bounds| bounds.bottom().as_f32());
                    showcase_scroll_diag(|| format!(
                        "showcase content scroll delta=({:.2},{:.2}) offset=({:.2},{:.2}) max=({:.2},{:.2}) children={} first_bottom={:.2} last_bottom={:.2} phase={:?}",
                        delta.x.as_f32(),
                        delta.y.as_f32(),
                        offset.x.as_f32(),
                        offset.y.as_f32(),
                        max.x.as_f32(),
                        max.y.as_f32(),
                        children,
                        first_bottom,
                        last_bottom,
                        event.touch_phase
                    ));
                });

            let content = if compact {
                content.p_4()
            } else {
                content.p_8().pt_4()
            };
            let content = content.child(group_info.flex_shrink_0());
            let section_content = div().w_full().flex_shrink_0().child(section_content);
            content.child(section_content)
        }) {
            Ok(element) => element.into_any_element(),
            Err(_) => div().into_any_element(),
        };
        AccessibilityScope::new(entity_id, body)
    }
}

#[cfg(test)]
mod responsive_tests {
    use super::*;

    #[test]
    fn showcase_uses_compact_layout_below_breakpoint() {
        assert_eq!(showcase_layout_for_width(375.0), ShowcaseLayout::Compact);
        assert_eq!(showcase_layout_for_width(599.0), ShowcaseLayout::Compact);
    }

    #[test]
    fn showcase_uses_wide_layout_at_breakpoint_and_above() {
        assert_eq!(showcase_layout_for_width(600.0), ShowcaseLayout::Wide);
        assert_eq!(showcase_layout_for_width(1_440.0), ShowcaseLayout::Wide);
    }

    #[test]
    fn non_mobile_platforms_have_no_synthetic_safe_area() {
        #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
        assert_eq!(platform_safe_area_insets(), (0.0, 0.0, 0.0, 0.0));
    }

    #[gpui::test]
    fn heavy_sections_are_lazily_constructed_and_orbs_pause_when_hidden(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui_ui_kit::theme::{ThemeState, ThemeVariant};

        cx.update(|app| {
            app.set_global(ThemeState::with_variant(ThemeVariant::Dark));
        });
        let showcase = cx.new(|cx| Showcase::embedded_section(ShowcaseSection::Buttons, cx));
        showcase.update(cx, |showcase, cx| {
            assert!(
                showcase.workflow_canvas.is_none(),
                "workflow canvas should stay uninitialized until Workflow is visited"
            );
            assert!(
                showcase.thinking_orbs_entity.is_none(),
                "thinking orbs should stay uninitialized until ThinkingOrbs is visited"
            );
            assert!(
                showcase.games_entity.is_none(),
                "games showcase should stay uninitialized until a game section is visited"
            );

            showcase.select_section(ShowcaseSection::ThinkingOrbs, cx);
            let orbs = showcase
                .thinking_orbs_entity
                .as_ref()
                .expect("thinking orbs created on visit");
            assert!(orbs.read(cx).is_active());

            showcase.select_section(ShowcaseSection::Buttons, cx);
            let orbs = showcase
                .thinking_orbs_entity
                .as_ref()
                .expect("thinking orbs retained after visit");
            assert!(
                !orbs.read(cx).is_active(),
                "thinking orbs must pause when hidden"
            );

            showcase.select_section(ShowcaseSection::ThinkingOrbs, cx);
            let orbs = showcase
                .thinking_orbs_entity
                .as_ref()
                .expect("thinking orbs retained");
            assert!(
                orbs.read(cx).is_active(),
                "thinking orbs must resume when re-selected"
            );

            let _ = showcase.ensure_workflow_canvas(cx);
            assert!(showcase.workflow_canvas.is_some());

            showcase.select_section(ShowcaseSection::Chess, cx);
            assert!(showcase.games_entity.is_some());
        });
    }
}
