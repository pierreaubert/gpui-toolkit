//! Rich, cached, virtualizable `MarkdownView` component supporting `CommonMark`, GFM,
//! syntax-highlighted code blocks, aligned tables, LaTeX math, `Scene2D` Mermaid diagrams,
//! interactive task lists, TOC navigation, `Lightbox` images, and $O(\text{tail})$ streaming.

use super::code_block::render_code_block;
use super::inline::{InlineLinkHandlers, InlineRunsView};
use super::math::render_display_math;
use super::mermaid::render_mermaid_block;
use super::parser::{
    MarkdownDocument, MdAlertKind, MdBlock, MdFootnote, MdListItem, TocEntry, hash_markdown_source,
};
use super::stream::MarkdownStreamBuffer;
use super::table::{estimate_text_block_height, render_gfm_table};
use super::{MarkdownSize, MarkdownTheme};
use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState, apply_native_accessibility,
};
use crate::checkbox::{Checkbox, CheckboxSize};
use crate::image_view::{ImageFit, ImageView, ImageViewTheme};
use crate::lightbox::Lightbox;
use crate::syntax::SyntaxTheme;
use crate::theme::{Theme, ThemeExt};
use gpui::prelude::{
    InteractiveElement, IntoElement, ParentElement, RenderOnce, StatefulInteractiveElement, Styled,
};
use gpui::{
    AnyElement, App, ClipboardItem, Div, ElementId, FontWeight, ListAlignment, ListState,
    MouseButton, ScrollHandle, SharedString, Stateful, Window, div, list, px,
};
use gpui_design::DesignSystem;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Custom renderer callback for fenced code blocks matching a registered language tag.
pub type CustomFenceRenderer =
    Rc<dyn Fn(&str, &MarkdownTheme, &mut Window, &mut App) -> AnyElement + 'static>;

/// Task list toggle callback receiving `(task_index, new_checked, window, cx)`.
pub type TaskToggleCallback = Rc<dyn Fn(usize, bool, &mut Window, &mut App) + 'static>;

/// Link click callback receiving `(url, window, cx)`.
pub type LinkClickCallback = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// Security policy governing which image sources `MarkdownView` is allowed to load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkdownImagePolicy {
    /// Block remote `http://` / `https://` URLs; allow local paths and `data:image/` URIs.
    #[default]
    BlockRemote,
    /// Allow only relative or local filesystem paths (no `http(s)://` or `data:` URIs).
    AllowLocalOnly,
    /// Allow remote `https://` / `http://`, `data:image/`, and local paths.
    AllowAll,
}

impl MarkdownImagePolicy {
    /// Returns true if `url` is permitted by this policy.
    pub fn allows(self, url: &str) -> bool {
        let trimmed = url.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return false;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("javascript:")
            || lower.starts_with("vbscript:")
            || lower.starts_with("data:text/html")
        {
            return false;
        }
        let is_remote = lower.starts_with("https://") || lower.starts_with("http://");
        let is_data_img = lower.starts_with("data:image/");
        let has_other_scheme =
            !is_remote && !is_data_img && lower.contains("://");

        if has_other_scheme {
            return false;
        }

        match self {
            Self::BlockRemote => !is_remote,
            Self::AllowLocalOnly => !is_remote && !is_data_img && !lower.starts_with("data:"),
            Self::AllowAll => true,
        }
    }
}

#[derive(Clone, Default)]
struct ActiveLightboxImage {
    src: SharedString,
    alt: SharedString,
    caption: Option<SharedString>,
}

#[derive(Clone, Default)]
struct SelectionState {
    anchor_block: Option<usize>,
    head_block: Option<usize>,
}

impl SelectionState {
    fn selected_range(&self, total_blocks: usize) -> Option<std::ops::Range<usize>> {
        let a = self.anchor_block?;
        let b = self.head_block.unwrap_or(a);
        let lo = a.min(b).min(total_blocks);
        let hi = (a.max(b) + 1).min(total_blocks);
        (lo < hi).then_some(lo..hi)
    }
}

#[derive(Clone)]
struct VirtualListTracker {
    list_state: ListState,
    last_item_count: usize,
    last_source_len: usize,
    user_scrolled_up: bool,
}

#[derive(Clone)]
struct RenderEnv {
    root_id: ElementId,
    size: MarkdownSize,
    theme: MarkdownTheme,
    syntax_theme: SyntaxTheme,
    global_theme: Arc<Theme>,
    design: Arc<DesignSystem>,
    code_line_numbers: bool,
    image_policy: MarkdownImagePolicy,
    on_toggle_task: Option<TaskToggleCallback>,
    link_handlers: InlineLinkHandlers,
    custom_fences: Rc<HashMap<String, CustomFenceRenderer>>,
    lightbox_state: gpui::Entity<Option<ActiveLightboxImage>>,
    selection_state: Option<gpui::Entity<SelectionState>>,
}

/// Estimate the rendered logical height in pixels of a single [`MdBlock`] using `gpui-pretext`.
pub fn estimate_block_height(block: &MdBlock, size: MarkdownSize, viewport_width: f32) -> f32 {
    let (font_px, line_h) = match size {
        MarkdownSize::Sm => (12.0_f32, 18.0_f32),
        MarkdownSize::Md => (14.0_f32, 21.0_f32),
        MarkdownSize::Lg => (16.0_f32, 25.0_f32),
    };
    match block {
        MdBlock::Heading { level, inline, .. } => {
            let scale = match level {
                1 => 1.65,
                2 => 1.40,
                3 => 1.20,
                _ => 1.05,
            };
            estimate_text_block_height(
                inline.as_str(),
                font_px * scale,
                line_h * scale,
                viewport_width,
            ) + if *level <= 2 { 14.0 } else { 6.0 }
        }
        MdBlock::Paragraph(inline) => {
            estimate_text_block_height(inline.as_str(), font_px, line_h, viewport_width)
        }
        MdBlock::CodeBlock { code, .. } => {
            let lines = code.split('\n').count().max(1) as f32;
            34.0 + lines * (font_px * 1.38) + 16.0
        }
        MdBlock::MathBlock { .. } => 64.0,
        MdBlock::Mermaid { diagram, .. } => match diagram.as_ref() {
            Ok(d) => d.estimated_height(),
            Err(_) => 110.0,
        },
        MdBlock::List { items, .. } => {
            let mut sum = 0.0_f32;
            for item in items {
                let inner: f32 = item
                    .blocks
                    .iter()
                    .map(|b| estimate_block_height(b, size, (viewport_width - 28.0).max(120.0)))
                    .sum();
                sum += inner.max(line_h) + 4.0;
            }
            sum.max(line_h)
        }
        MdBlock::BlockQuote(blocks) => {
            blocks
                .iter()
                .map(|b| estimate_block_height(b, size, (viewport_width - 24.0).max(120.0)))
                .sum::<f32>()
                + 12.0
        }
        MdBlock::Alert { blocks, .. } => {
            28.0 + blocks
                .iter()
                .map(|b| estimate_block_height(b, size, (viewport_width - 32.0).max(120.0)))
                .sum::<f32>()
                + 16.0
        }
        MdBlock::Table(tbl) => {
            let rows = tbl.rows.len() as f32 + 1.0;
            rows * (line_h + 14.0) + 12.0
        }
        MdBlock::Image { .. } => 236.0,
        MdBlock::HorizontalRule => 18.0,
        MdBlock::Details {
            open_by_default,
            blocks,
            ..
        } => {
            if *open_by_default {
                36.0 + blocks
                    .iter()
                    .map(|b| estimate_block_height(b, size, (viewport_width - 24.0).max(120.0)))
                    .sum::<f32>()
            } else {
                36.0
            }
        }
    }
}

/// Full-featured `CommonMark` + GFM + Math + Mermaid + Streaming Markdown viewer.
#[derive(IntoElement)]
pub struct MarkdownView {
    id: ElementId,
    source: SharedString,
    preparsed_doc: Option<Arc<MarkdownDocument>>,
    size: MarkdownSize,
    theme: Option<MarkdownTheme>,
    syntax_theme: Option<SyntaxTheme>,
    design: Option<Arc<DesignSystem>>,
    virtualized: bool,
    follow_tail: bool,
    selectable: bool,
    show_toc: bool,
    code_line_numbers: bool,
    image_policy: MarkdownImagePolicy,
    on_toggle_task: Option<TaskToggleCallback>,
    on_link_click: Option<LinkClickCallback>,
    custom_fences: HashMap<String, CustomFenceRenderer>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
}

impl MarkdownView {
    /// Create a cached rich Markdown view for `source`.
    pub fn new(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            preparsed_doc: None,
            size: MarkdownSize::default(),
            theme: None,
            syntax_theme: None,
            design: None,
            virtualized: false,
            follow_tail: false,
            selectable: true,
            show_toc: false,
            code_line_numbers: false,
            image_policy: MarkdownImagePolicy::default(),
            on_toggle_task: None,
            on_link_click: None,
            custom_fences: HashMap::new(),
            aria_label: None,
            aria_role: None,
        }
    }

    /// Create a `MarkdownView` from an already parsed [`Arc<MarkdownDocument>`] (zero parsing).
    pub fn from_document(id: impl Into<ElementId>, document: Arc<MarkdownDocument>) -> Self {
        let mut view = Self::new(id, SharedString::default());
        view.preparsed_doc = Some(document);
        view
    }

    /// Create a `MarkdownView` bound to a live [`MarkdownStreamBuffer`] with tail-following enabled.
    pub fn streaming(id: impl Into<ElementId>, buffer: &MarkdownStreamBuffer) -> Self {
        let doc = buffer.document();
        let mut view = Self::from_document(id, doc);
        view.follow_tail = true;
        view
    }

    /// Replace the Markdown source text.
    pub fn source(mut self, source: impl Into<SharedString>) -> Self {
        self.source = source.into();
        self.preparsed_doc = None;
        self
    }

    /// Set typographic prose size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: MarkdownSize) -> Self {
        self.size = size;
        self
    }

    /// Override [`MarkdownTheme`] colors and monospace font.
    pub fn theme(mut self, theme: MarkdownTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Override [`SyntaxTheme`] palette for fenced code blocks.
    pub fn syntax_theme(mut self, syntax_theme: SyntaxTheme) -> Self {
        self.syntax_theme = Some(syntax_theme);
        self
    }

    /// Override [`DesignSystem`] spacing and corner tokens.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Enable viewport block virtualization via `gpui::list` for long documents or chat streams.
    pub fn virtualized(mut self, virtualized: bool) -> Self {
        self.virtualized = virtualized;
        self
    }

    /// Automatically keep the viewport pinned to the tail during streaming until the user scrolls up.
    pub fn follow_tail(mut self, follow_tail: bool) -> Self {
        self.follow_tail = follow_tail;
        self
    }

    /// Enable block selection and `Cmd/Ctrl+C` clipboard copy support.
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Render an interactive Table of Contents jumping to `#slug` heading blocks.
    pub fn show_toc(mut self, show_toc: bool) -> Self {
        self.show_toc = show_toc;
        self
    }

    /// Show a 1-indexed line-number gutter inside fenced code blocks.
    pub fn code_line_numbers(mut self, show: bool) -> Self {
        self.code_line_numbers = show;
        self
    }

    /// Configure which image URLs are allowed to load (`BlockRemote`, `AllowLocalOnly`, `AllowAll`).
    pub fn image_policy(mut self, policy: MarkdownImagePolicy) -> Self {
        self.image_policy = policy;
        self
    }

    /// Register an interactive GFM task-list toggle handler `(task_index, checked, window, cx)`.
    pub fn on_toggle_task(
        mut self,
        handler: impl Fn(usize, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_task = Some(Rc::new(handler));
        self
    }

    /// Register a custom link click callback `(url, window, cx)`.
    pub fn on_link_click(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link_click = Some(Rc::new(handler));
        self
    }

    /// Plug in a custom renderer for fenced blocks matching `language` (case-insensitive).
    pub fn custom_fence_renderer(
        mut self,
        language: impl Into<SharedString>,
        renderer: impl Fn(&str, &MarkdownTheme, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let key = language.into().trim().to_ascii_lowercase();
        self.custom_fences.insert(key, Rc::new(renderer));
        self
    }

    /// Set an explicit accessible name for the root document container.
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the root ARIA role (defaults to [`AriaRole::Document`]).
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    fn resolve_document(&self, window: &mut Window, cx: &mut App) -> Arc<MarkdownDocument> {
        if let Some(doc) = &self.preparsed_doc {
            return doc.clone();
        }
        let source_hash = hash_markdown_source(&self.source);
        let source_len = self.source.len();
        let cache = window.use_keyed_state((self.id.clone(), "md-doc-cache"), cx, |_, _| {
            None::<(u64, usize, Arc<MarkdownDocument>)>
        });
        if let Some((cached_hash, cached_len, cached_doc)) = cache.read(cx).as_ref()
            && *cached_hash == source_hash
            && *cached_len == source_len
        {
            return cached_doc.clone();
        }
        let parsed = Arc::new(MarkdownDocument::parse(&self.source));
        cache.update(cx, |slot, _| {
            *slot = Some((source_hash, source_len, parsed.clone()));
        });
        parsed
    }
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let doc = self.resolve_document(window, cx);
        let global_theme = cx.theme();
        let theme = self
            .theme
            .clone()
            .unwrap_or_else(|| MarkdownTheme::from(global_theme.as_ref()));
        let syntax_theme = self
            .syntax_theme
            .clone()
            .unwrap_or_else(|| SyntaxTheme::from(global_theme.as_ref()));
        let design = crate::design::resolve_design(self.design.clone(), cx);

        let root_role = self.aria_role.unwrap_or(AriaRole::Document);
        let root_label = self
            .aria_label
            .clone()
            .unwrap_or_else(|| "Markdown document".into());
        let root_props = AriaProps::with_role(root_role);

        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: root_label.clone(),
            props: root_props.clone(),
        });

        let lightbox_state = window.use_keyed_state((self.id.clone(), "md-lightbox"), cx, |_, _| {
            None::<ActiveLightboxImage>
        });

        let selection_state = self.selectable.then(|| {
            window.use_keyed_state((self.id.clone(), "md-selection"), cx, |_, _| {
                SelectionState::default()
            })
        });

        let scroll_handle = window
            .use_keyed_state((self.id.clone(), "md-scroll-handle"), cx, |_, _| {
                ScrollHandle::new()
            })
            .read(cx)
            .clone();

        // Set up `#slug` TOC & anchor jump routing for both virtualized and non-virtualized modes.
        let virt_state_opt = self.virtualized.then(|| {
            let item_count = doc.blocks.len() + usize::from(!doc.footnotes.is_empty());
            let follow_tail = self.follow_tail;
            let source_len = doc.source_len;
            let state_entity = window.use_keyed_state(
                (self.id.clone(), "md-virt-list"),
                cx,
                |_, _| {
                    let align = if follow_tail {
                        ListAlignment::Bottom
                    } else {
                        ListAlignment::Top
                    };
                    VirtualListTracker {
                        list_state: ListState::new(item_count, align, px(240.0)),
                        last_item_count: item_count,
                        last_source_len: source_len,
                        user_scrolled_up: false,
                    }
                },
            );
            state_entity.update(cx, |tracker, _| {
                if tracker.last_item_count != item_count {
                    tracker
                        .list_state
                        .splice(tracker.last_item_count..tracker.last_item_count, 0);
                    if item_count < tracker.last_item_count {
                        tracker.list_state.reset(item_count);
                    } else {
                        let old = tracker.last_item_count;
                        // Re-sync tail block + newly appended blocks
                        let replace_from = old.saturating_sub(1);
                        tracker
                            .list_state
                            .splice(replace_from..old, item_count - replace_from);
                    }
                    tracker.last_item_count = item_count;
                } else if tracker.last_source_len != source_len && item_count > 0 {
                    // Active streaming tail block grew in height
                    tracker
                        .list_state
                        .splice((item_count - 1)..item_count, 1);
                }
                tracker.last_source_len = source_len;
                if follow_tail && !tracker.user_scrolled_up && item_count > 0 {
                    tracker.list_state.scroll_to_reveal_item(item_count - 1);
                }
            });
            state_entity
        });

        let toc_lookup: Rc<HashMap<String, usize>> = Rc::new(
            doc.toc
                .iter()
                .map(|e| (e.slug.to_string(), e.block_index))
                .collect(),
        );
        let jump_virt = virt_state_opt.clone();
        let jump_scroll = scroll_handle.clone();
        let jump_toc = toc_lookup.clone();
        let total_blocks = doc.blocks.len();
        let on_anchor_jump: Rc<dyn Fn(&str, &mut Window, &mut App)> =
            Rc::new(move |slug: &str, window: &mut Window, cx: &mut App| {
                let target_idx = if let Some(&idx) = jump_toc.get(slug) {
                    Some(idx)
                } else if slug.starts_with("fn-") {
                    Some(total_blocks)
                } else {
                    None
                };
                if let Some(idx) = target_idx {
                    if let Some(vs) = &jump_virt {
                        vs.read(cx).list_state.scroll_to_reveal_item(idx);
                    } else {
                        jump_scroll.scroll_to_item(idx);
                    }
                    window.refresh();
                }
            });

        let link_handlers = InlineLinkHandlers {
            on_link_click: self.on_link_click.clone(),
            on_anchor_jump: Some(on_anchor_jump.clone()),
            link_color: Some(global_theme.accent),
        };

        let env = RenderEnv {
            root_id: self.id.clone(),
            size: self.size,
            theme: theme.clone(),
            syntax_theme,
            global_theme: global_theme.clone(),
            design: design.clone(),
            code_line_numbers: self.code_line_numbers,
            image_policy: self.image_policy,
            on_toggle_task: self.on_toggle_task.clone(),
            link_handlers,
            custom_fences: Rc::new(self.custom_fences),
            lightbox_state: lightbox_state.clone(),
            selection_state: selection_state.clone(),
        };

        let mut root = div()
            .id(self.id.clone())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(design.spacing.control_gap));

        root = match self.size {
            MarkdownSize::Sm => root.text_xs(),
            MarkdownSize::Md => root.text_sm(),
            MarkdownSize::Lg => root.text_lg(),
        };

        // Keyboard Copy (`Cmd/Ctrl+C`) and Select-All (`Cmd/Ctrl+A`) when selectable
        if self.selectable {
            let focus_state = window.use_keyed_state(
                (self.id.clone(), "md-doc-focus"),
                cx,
                |_, cx| cx.focus_handle().tab_stop(false),
            );
            let doc_focus = focus_state.read(cx).clone();
            let doc_for_keys = doc.clone();
            let sel_for_keys = selection_state.clone();
            root = root
                .track_focus(&doc_focus)
                .on_key_down(move |event, window, cx| {
                    let cmd_or_ctrl =
                        event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                    if !cmd_or_ctrl {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "c" => {
                            let text_to_copy = sel_for_keys
                                .as_ref()
                                .and_then(|s| {
                                    s.read(cx).selected_range(doc_for_keys.blocks.len())
                                })
                                .map(|r| doc_for_keys.plain_text_for_blocks(r).to_string())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| doc_for_keys.plain_text.clone());
                            cx.write_to_clipboard(ClipboardItem::new_string(text_to_copy));
                            cx.stop_propagation();
                        }
                        "a" => {
                            if let Some(sel) = &sel_for_keys
                                && !doc_for_keys.blocks.is_empty()
                            {
                                sel.update(cx, |s, _| {
                                    s.anchor_block = Some(0);
                                    s.head_block = Some(doc_for_keys.blocks.len() - 1);
                                });
                                cx.stop_propagation();
                                window.refresh();
                            }
                        }
                        _ => {}
                    }
                });
        }

        // Optional interactive Table of Contents header card
        if self.show_toc && !doc.toc.is_empty() {
            root = root.child(render_toc_panel(
                &self.id,
                &doc.toc,
                &theme,
                global_theme.as_ref(),
                on_anchor_jump,
                cx,
            ));
        }

        // Body: virtualized `gpui::list` or direct flex column
        if let Some(virt_entity) = virt_state_opt {
            let list_state = virt_entity.read(cx).list_state.clone();
            let doc_for_list = doc.clone();
            let env_for_list = env.clone();
            let gap_px = design.spacing.control_gap;

            let mut list_wrapper = div()
                .id((self.id.clone(), "md-virt-container"))
                .w_full()
                .flex_1()
                .min_h(px(160.0));

            if self.follow_tail {
                let virt_for_wheel = virt_entity.clone();
                list_wrapper = list_wrapper.on_scroll_wheel(move |event, _window, cx| {
                    let dy = event.delta.pixel_delta(px(20.0)).y;
                    let dy_f32: f32 = dy.into();
                    virt_for_wheel.update(cx, |tracker, _| {
                        if dy_f32 > 1.0 {
                            tracker.user_scrolled_up = true;
                        } else if dy_f32 < -1.0 {
                            let top = tracker.list_state.logical_scroll_top();
                            if top.item_ix + 2 >= tracker.last_item_count {
                                tracker.user_scrolled_up = false;
                            }
                        }
                    });
                });
            }

            let list_el = list(list_state, move |ix, window, cx| {
                if ix < doc_for_list.blocks.len() {
                    let block = &doc_for_list.blocks[ix];
                    let est_h = estimate_block_height(block, env_for_list.size, 640.0);
                    let rendered = render_top_level_block(ix, block, &env_for_list, window, cx);
                    div()
                        .w_full()
                        .min_h(px(est_h.min(28.0)))
                        .pb(px(gap_px))
                        .child(rendered)
                        .into_any_element()
                } else {
                    render_footnotes_section(
                        &env_for_list.root_id,
                        &doc_for_list.footnotes,
                        &env_for_list,
                        window,
                        cx,
                    )
                    .into_any_element()
                }
            })
            .size_full();

            root = root.flex_1().child(list_wrapper.child(list_el));
        } else {
            let mut body = div()
                .id((self.id.clone(), "md-body"))
                .w_full()
                .min_w_0()
                .track_scroll(&scroll_handle)
                .flex()
                .flex_col()
                .gap(px(design.spacing.control_gap));

            for (ix, block) in doc.blocks.iter().enumerate() {
                body = body.child(render_top_level_block(ix, block, &env, window, cx));
            }
            if !doc.footnotes.is_empty() {
                body = body.child(render_footnotes_section(
                    &self.id,
                    &doc.footnotes,
                    &env,
                    window,
                    cx,
                ));
            }
            root = root.child(body);
        }

        // Click-to-zoom Lightbox overlay when an image is open
        if let Some(active_img) = lightbox_state.read(cx).clone() {
            let lb_state_close = lightbox_state.clone();
            let mut lb = Lightbox::new((self.id.clone(), "md-active-lightbox"), active_img.src)
                .alt(active_img.alt)
                .open(true)
                .on_close(move |window, cx| {
                    lb_state_close.update(cx, |slot, _| *slot = None);
                    window.refresh();
                });
            if let Some(cap) = active_img.caption {
                lb = lb.caption(cap);
            }
            root = root.child(lb);
        }

        apply_native_accessibility(root, root_label, &root_props)
    }
}

fn render_toc_panel(
    root_id: &ElementId,
    toc: &[TocEntry],
    theme: &MarkdownTheme,
    global_theme: &Theme,
    on_anchor_jump: Rc<dyn Fn(&str, &mut Window, &mut App)>,
    cx: &mut App,
) -> Stateful<Div> {
    let toc_id = ElementId::from((root_id.clone(), "md-toc"));
    cx.register_accessible(AccessibilityNode {
        element_id: toc_id.clone(),
        label: "Table of contents".into(),
        props: AriaProps::with_role(AriaRole::Navigation),
    });

    let mut nav = div()
        .id(toc_id)
        .w_full()
        .px_3()
        .py_2()
        .rounded(px(6.0))
        .border_1()
        .border_color(global_theme.border)
        .bg(theme.code_background)
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.heading)
                .child("Table of Contents"),
        );

    for (idx, entry) in toc.iter().enumerate() {
        let indent_px = f32::from(entry.level.saturating_sub(1)) * 12.0;
        let slug = entry.slug.to_string();
        let jump = on_anchor_jump.clone();
        let item_id = ElementId::from((root_id.clone(), format!("toc-item-{idx}")));
        nav = nav.child(
            apply_native_accessibility(
                div()
                    .id(item_id)
                    .pl(px(indent_px))
                    .text_xs()
                    .text_color(global_theme.accent)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        jump(&slug, window, cx);
                    })
                    .child(entry.title.clone()),
                entry.title.clone(),
                &AriaProps::with_role(AriaRole::Link),
            ),
        );
    }

    apply_native_accessibility(
        nav,
        "Table of contents",
        &AriaProps::with_role(AriaRole::Navigation),
    )
}

fn render_top_level_block(
    block_idx: usize,
    block: &MdBlock,
    env: &RenderEnv,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let block_id = ElementId::from((env.root_id.clone(), format!("blk-{block_idx}")));
    let inner = render_md_block(block_id.clone(), block, env, window, cx);

    let Some(sel_entity) = &env.selection_state else {
        return inner;
    };

    let is_selected = sel_entity
        .read(cx)
        .selected_range(usize::MAX)
        .is_some_and(|r| r.contains(&block_idx));

    let sel_for_click = sel_entity.clone();
    let wrapper_id = ElementId::from((env.root_id.clone(), format!("sel-wrap-{block_idx}")));
    let mut wrapper = div()
        .id(wrapper_id)
        .w_full()
        .min_w_0()
        .rounded(px(4.0))
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if event.modifiers.shift {
                sel_for_click.update(cx, |s, _| {
                    if s.anchor_block.is_none() {
                        s.anchor_block = Some(block_idx);
                    }
                    s.head_block = Some(block_idx);
                });
                window.refresh();
            } else {
                sel_for_click.update(cx, |s, _| {
                    if s.anchor_block != Some(block_idx) || s.head_block != Some(block_idx) {
                        s.anchor_block = Some(block_idx);
                        s.head_block = None;
                    }
                });
            }
        });

    if is_selected && sel_entity.read(cx).head_block.is_some() {
        wrapper = wrapper.bg(env.global_theme.accent_muted);
    }

    wrapper.child(inner)
}

fn render_md_block(
    id: ElementId,
    block: &MdBlock,
    env: &RenderEnv,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    match block {
        MdBlock::Heading {
            level,
            slug,
            inline,
        } => {
            let props = AriaProps::with_role(AriaRole::Heading).level(*level);
            cx.register_accessible(AccessibilityNode {
                element_id: id.clone(),
                label: inline.text.clone(),
                props: props.clone(),
            });

            let inline_id = ElementId::from((id.clone(), format!("h-in-{slug}")));
            let mut heading = div()
                .id(id)
                .w_full()
                .min_w_0()
                .font_weight(FontWeight::BOLD)
                .text_color(if *level == 6 {
                    env.theme.quote
                } else {
                    env.theme.heading
                });

            heading = match level {
                1 => heading
                    .text_2xl()
                    .pb_1()
                    .border_b_1()
                    .border_color(env.global_theme.border),
                2 => heading
                    .text_xl()
                    .pb_1()
                    .border_b_1()
                    .border_color(env.global_theme.border),
                3 => heading.text_lg(),
                4 => heading.text_base(),
                5 => heading.text_sm(),
                _ => heading.text_xs(),
            };

            apply_native_accessibility(
                heading.child(InlineRunsView::new(
                    inline_id,
                    inline.clone(),
                    env.theme.clone(),
                    env.link_handlers.clone(),
                )),
                inline.text.clone(),
                &props,
            )
        }
        MdBlock::Paragraph(inline) => {
            let inline_id = ElementId::from((id.clone(), "p-in"));
            div()
                .id(id)
                .w_full()
                .min_w_0()
                .text_color(env.theme.body)
                .child(InlineRunsView::new(
                    inline_id,
                    inline.clone(),
                    env.theme.clone(),
                    env.link_handlers.clone(),
                ))
        }
        MdBlock::CodeBlock {
            info,
            language,
            code,
        } => {
            if let Some(raw_info) = info.as_ref() {
                let first_tok = raw_info
                    .trim()
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if let Some(custom_fn) = env.custom_fences.get(&first_tok) {
                    return div()
                        .id(id)
                        .w_full()
                        .min_w_0()
                        .child(custom_fn(code.as_ref(), &env.theme, window, cx));
                }
            }

            render_code_block(
                id,
                info.as_ref(),
                *language,
                code,
                env.code_line_numbers,
                &env.theme,
                &env.syntax_theme,
                env.global_theme.border,
                window,
                cx,
            )
        }
        MdBlock::MathBlock { latex, ast } => {
            render_display_math(id, latex, ast, &env.theme, cx)
        }
        MdBlock::Mermaid { source, diagram } => {
            if let Some(custom_fn) = env.custom_fences.get("mermaid") {
                return div()
                    .id(id)
                    .w_full()
                    .min_w_0()
                    .child(custom_fn(source.as_ref(), &env.theme, window, cx));
            }
            render_mermaid_block(
                id,
                source,
                diagram,
                &env.theme,
                env.global_theme.accent,
                env.global_theme.border,
                window,
                cx,
            )
        }
        MdBlock::List {
            ordered,
            start,
            items,
        } => render_list_block(id, *ordered, *start, items, env, window, cx),
        MdBlock::BlockQuote(blocks) => {
            let mut col = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(env.design.spacing.control_gap * 0.75))
                .text_color(env.theme.quote);
            for (idx, child) in blocks.iter().enumerate() {
                let child_id = ElementId::from((id.clone(), format!("bq-{idx}")));
                col = col.child(render_md_block(child_id, child, env, window, cx));
            }
            div()
                .id(id)
                .w_full()
                .min_w_0()
                .flex()
                .gap(px(env.design.spacing.control_gap))
                .child(
                    div()
                        .w(px(3.0))
                        .rounded(px(2.0))
                        .bg(env.theme.quote),
                )
                .child(col)
        }
        MdBlock::Alert { kind, blocks } => {
            render_alert_block(id, *kind, blocks, env, window, cx)
        }
        MdBlock::Table(table) => render_gfm_table(
            id,
            table,
            &env.theme,
            env.global_theme.surface,
            env.global_theme.muted,
            env.global_theme.border,
            &env.link_handlers,
            cx,
        ),
        MdBlock::Image { url, alt, title } => {
            render_image_block(id, url, alt, title.as_ref(), env, cx)
        }
        MdBlock::HorizontalRule => {
            cx.register_accessible(AccessibilityNode {
                element_id: id.clone(),
                label: "Horizontal rule".into(),
                props: AriaProps::with_role(AriaRole::Separator),
            });
            div()
                .id(id)
                .w_full()
                .py_1()
                .child(div().w_full().h(px(1.0)).bg(env.global_theme.border))
        }
        MdBlock::Details {
            summary,
            open_by_default,
            blocks,
        } => render_details_block(id, summary, *open_by_default, blocks, env, window, cx),
    }
}

fn render_list_block(
    id: ElementId,
    ordered: bool,
    start: u64,
    items: &[MdListItem],
    env: &RenderEnv,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let mut list_col = div()
        .id(id.clone())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1();

    for (idx, item) in items.iter().enumerate() {
        let item_id = ElementId::from((id.clone(), format!("li-{idx}")));
        let marker = if let Some(checked) = item.checked {
            let cb_id = ElementId::from((item_id.clone(), "task-cb"));
            let cb_size = match env.size {
                MarkdownSize::Sm => CheckboxSize::Sm,
                MarkdownSize::Md => CheckboxSize::Sm,
                MarkdownSize::Lg => CheckboxSize::Md,
            };
            let mut cb = Checkbox::new(cb_id)
                .checked(checked)
                .size(cb_size)
                .aria_label(format!("Task {}", item.task_index.unwrap_or(idx) + 1));
            if let (Some(task_idx), Some(handler)) = (item.task_index, env.on_toggle_task.clone()) {
                cb = cb.on_change(move |new_checked, window, cx| {
                    handler(task_idx, new_checked, window, cx);
                });
            } else {
                cb = cb.disabled(true);
            }
            div().pt_0p5().child(cb).into_any_element()
        } else if ordered {
            div()
                .min_w(px(20.0))
                .text_right()
                .text_color(env.theme.quote)
                .child(format!("{}.", start + idx as u64))
                .into_any_element()
        } else {
            div()
                .min_w(px(14.0))
                .text_center()
                .text_color(env.theme.quote)
                .child("•")
                .into_any_element()
        };

        let mut content_col = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .text_color(env.theme.body);
        for (b_idx, child) in item.blocks.iter().enumerate() {
            let child_id = ElementId::from((item_id.clone(), format!("b-{b_idx}")));
            content_col = content_col.child(render_md_block(child_id, child, env, window, cx));
        }

        list_col = list_col.child(
            div()
                .id(item_id)
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .gap_2()
                .child(marker)
                .child(content_col),
        );
    }

    list_col
}

fn render_alert_block(
    id: ElementId,
    kind: MdAlertKind,
    blocks: &[MdBlock],
    env: &RenderEnv,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let (accent_color, bg_color) = match kind {
        MdAlertKind::Note => (env.global_theme.info, env.global_theme.alert_info_bg),
        MdAlertKind::Tip => (env.global_theme.success, env.global_theme.alert_success_bg),
        MdAlertKind::Important => (env.global_theme.accent, env.global_theme.accent_muted),
        MdAlertKind::Warning => (env.global_theme.warning, env.global_theme.alert_warning_bg),
        MdAlertKind::Caution => (env.global_theme.error, env.global_theme.alert_error_bg),
    };

    let props = AriaProps::with_role(AriaRole::Alert);
    cx.register_accessible(AccessibilityNode {
        element_id: id.clone(),
        label: kind.title().into(),
        props: props.clone(),
    });

    let mut content = div()
        .flex_1()
        .min_w_0()
        .py_2()
        .pr_3()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(accent_color)
                .child(kind.icon())
                .child(kind.title()),
        );

    for (idx, child) in blocks.iter().enumerate() {
        let child_id = ElementId::from((id.clone(), format!("al-{idx}")));
        content = content.child(render_md_block(child_id, child, env, window, cx));
    }

    apply_native_accessibility(
        div()
            .id(id)
            .w_full()
            .min_w_0()
            .rounded(px(6.0))
            .bg(bg_color)
            .overflow_hidden()
            .flex()
            .gap_3()
            .child(div().w(px(4.0)).bg(accent_color))
            .child(content),
        kind.title(),
        &props,
    )
}

fn render_image_block(
    id: ElementId,
    url: &SharedString,
    alt: &SharedString,
    title: Option<&SharedString>,
    env: &RenderEnv,
    cx: &mut App,
) -> Stateful<Div> {
    let label = if alt.is_empty() {
        SharedString::from("Markdown image")
    } else {
        alt.clone()
    };
    let props = AriaProps::with_role(AriaRole::Img);
    cx.register_accessible(AccessibilityNode {
        element_id: id.clone(),
        label: label.clone(),
        props: props.clone(),
    });

    if !env.image_policy.allows(url.as_ref()) {
        return apply_native_accessibility(
            div()
                .id(id)
                .px_3()
                .py_2()
                .rounded(px(6.0))
                .border_1()
                .border_color(env.global_theme.border)
                .bg(env.theme.code_background)
                .text_xs()
                .text_color(env.theme.quote)
                .child(format!("🖼 Image blocked by policy: {label}")),
            label,
            &props,
        );
    }

    let img_theme = ImageViewTheme::from(env.global_theme.as_ref());
    let lb_state = env.lightbox_state.clone();
    let lb_src = url.clone();
    let lb_alt = label.clone();
    let lb_cap = title.cloned().or_else(|| (!alt.is_empty()).then(|| alt.clone()));
    let view_id = ElementId::from((id.clone(), "img-view"));

    let image_el = ImageView::new(view_id)
        .src(url.clone())
        .alt(label.clone())
        .height(px(220.0))
        .fit(ImageFit::Contain)
        .rounded(px(6.0))
        .show_border(true)
        .on_click(move |window, cx| {
            lb_state.update(cx, |slot, _| {
                *slot = Some(ActiveLightboxImage {
                    src: lb_src.clone(),
                    alt: lb_alt.clone(),
                    caption: lb_cap.clone(),
                });
            });
            window.refresh();
        })
        .build_with_theme(&img_theme);

    let mut figure = div().id(id).w_full().flex().flex_col().gap_1().child(image_el);
    if let Some(caption) = title {
        figure = figure.child(
            div()
                .text_xs()
                .text_color(env.theme.quote)
                .child(caption.clone()),
        );
    }

    apply_native_accessibility(figure, label, &props)
}

fn render_details_block(
    id: ElementId,
    summary: &super::inline::InlineRuns,
    open_by_default: bool,
    blocks: &[MdBlock],
    env: &RenderEnv,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let open_state = window.use_keyed_state((id.clone(), "details-open"), cx, |_, _| {
        open_by_default
    });
    let is_open = *open_state.read(cx);

    let props = AriaProps::with_role(AriaRole::Group).state(AriaState::Expanded(is_open));
    let summary_label = if summary.is_empty() {
        SharedString::from("Details")
    } else {
        summary.text.clone()
    };
    cx.register_accessible(AccessibilityNode {
        element_id: id.clone(),
        label: summary_label.clone(),
        props: props.clone(),
    });

    let toggle_state = open_state.clone();
    let summary_id = ElementId::from((id.clone(), "details-summary"));
    let summary_in_id = ElementId::from((id.clone(), "details-summary-in"));

    let header = div()
        .id(summary_id)
        .w_full()
        .px_3()
        .py_2()
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .font_weight(FontWeight::MEDIUM)
        .text_color(env.theme.heading)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            toggle_state.update(cx, |open, _| *open = !*open);
            window.refresh();
        })
        .child(div().text_xs().child(if is_open { "▾" } else { "▸" }))
        .child(InlineRunsView::new(
            summary_in_id,
            summary.clone(),
            env.theme.clone(),
            env.link_handlers.clone(),
        ));

    let mut card = div()
        .id(id.clone())
        .w_full()
        .min_w_0()
        .rounded(px(6.0))
        .border_1()
        .border_color(env.global_theme.border)
        .bg(env.theme.code_background)
        .flex()
        .flex_col()
        .child(header);

    if is_open && !blocks.is_empty() {
        let mut body = div()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(env.global_theme.border)
            .flex()
            .flex_col()
            .gap_2();
        for (idx, child) in blocks.iter().enumerate() {
            let child_id = ElementId::from((id.clone(), format!("det-{idx}")));
            body = body.child(render_md_block(child_id, child, env, window, cx));
        }
        card = card.child(body);
    }

    apply_native_accessibility(card, summary_label, &props)
}

fn render_footnotes_section(
    root_id: &ElementId,
    footnotes: &[MdFootnote],
    env: &RenderEnv,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let sec_id = ElementId::from((root_id.clone(), "md-footnotes"));
    let mut section = div()
        .id(sec_id)
        .w_full()
        .pt_3()
        .mt_2()
        .border_t_1()
        .border_color(env.global_theme.border)
        .flex()
        .flex_col()
        .gap_1p5()
        .text_xs()
        .text_color(env.theme.quote);

    for (idx, fn_def) in footnotes.iter().enumerate() {
        let row_id = ElementId::from((root_id.clone(), format!("fn-row-{idx}")));
        let mut content = div().flex_1().min_w_0().flex().flex_col().gap_1();
        for (b_idx, block) in fn_def.blocks.iter().enumerate() {
            let b_id = ElementId::from((row_id.clone(), format!("b-{b_idx}")));
            content = content.child(render_md_block(b_id, block, env, window, cx));
        }
        section = section.child(
            div()
                .id(row_id)
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(env.theme.heading)
                        .child(format!("[{}]", fn_def.number)),
                )
                .child(content),
        );
    }

    section
}
