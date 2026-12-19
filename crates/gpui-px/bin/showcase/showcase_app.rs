use super::chart_section::ChartSection;
use super::color_scale_type::ColorScaleType;
use super::color_scale_type::is_color_scale_type;
use super::generate::generate_bar_data;
use super::generate::generate_boxplot_data;
use super::generate::generate_grid_data;
use super::generate::generate_line_data;
use super::generate::generate_scatter_data;
use gpui::*;
use gpui_builder::{
    Axis, ContainerNode, LayoutNode, Sizing, SlotNode, SolvedNode, solve, types::LayoutPreferences,
};
use gpui_design::{DesignExt, DesignSystem};
use gpui_px::interaction::{InteractiveChart, InteractiveChartConfig, InteractiveChartState};
use gpui_px::*;
use gpui_ui_kit::theme::{Theme, ThemeExt};

pub(super) struct ShowcaseApp {
    pub(super) current_section: ChartSection,
    // Demo data
    pub(super) scatter_x: Vec<f64>,
    pub(super) scatter_y: Vec<f64>,
    pub(super) line_x: Vec<f64>,
    pub(super) line_y: Vec<f64>,
    pub(super) bar_categories: Vec<String>,
    pub(super) bar_values: Vec<f64>,
    pub(super) boxplot_x: Vec<f64>,
    pub(super) boxplot_y: Vec<f64>,
    pub(super) heatmap_z: Vec<f64>,
    pub(super) heatmap_size: usize,
    pub(super) contour_z: Vec<f64>,
    pub(super) contour_size: usize,
    // Interactive state
    pub(super) heatmap_color_scale: ColorScale,
    pub(super) contour_color_scale: ColorScale,
    // Interactive chart states for pan/zoom
    pub(super) scatter_chart_state: InteractiveChartState,
    pub(super) line_chart_state: InteractiveChartState,
}

impl ShowcaseApp {
    fn section_key(value: &str) -> String {
        value
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|character| character.to_ascii_lowercase())
            .collect()
    }

    /// Optional initial-section override for browser capture, matched
    /// case-insensitively against `ChartSection::label()` or its slug.
    fn initial_section() -> ChartSection {
        #[cfg(target_family = "wasm")]
        let requested = gpui_miniapp::web_query_param("section");
        #[cfg(not(target_family = "wasm"))]
        let requested = std::env::var("PX_SHOWCASE_SECTION").ok();

        requested
            .and_then(|name| {
                ChartSection::all()
                    .iter()
                    .copied()
                    .find(|s| Self::section_key(s.label()) == Self::section_key(name.trim()))
            })
            .unwrap_or_default()
    }

    /// Resolve the deterministic renderer override used by screenshot and
    /// browser captures. Use ?renderer=auto|cpu|legacy on WASM or
    /// `PX_SHOWCASE_RENDERER` on native; ordinary constructors remain Vello by
    /// default when no override is supplied.
    fn renderer_selection(
        &self,
    ) -> (
        d3rs::render2d::Renderer2D,
        d3rs::render2d::VelloBackend,
        &'static str,
    ) {
        let requested = {
            #[cfg(target_family = "wasm")]
            {
                gpui_miniapp::web_query_param("renderer")
            }
            #[cfg(not(target_family = "wasm"))]
            {
                std::env::var("PX_SHOWCASE_RENDERER").ok()
            }
        };
        renderer_selection_for(requested.as_deref())
    }

    pub(super) fn new(_cx: &mut Context<Self>) -> Self {
        let (scatter_x, scatter_y) = generate_scatter_data();
        let (line_x, line_y) = generate_line_data();
        let (bar_categories, bar_values) = generate_bar_data();
        let (boxplot_x, boxplot_y) = generate_boxplot_data();
        let heatmap_size = 30;
        let heatmap_z = generate_grid_data(heatmap_size);
        let contour_size = 50;
        let contour_z = generate_grid_data(contour_size);

        // Create interactive chart states with appropriate domains
        let config = InteractiveChartConfig::new()
            .with_left_margin(50.0)
            .with_top_margin(30.0);

        // Calculate actual data ranges for scatter chart (with padding)
        let scatter_x_min = scatter_x.iter().copied().fold(f64::INFINITY, f64::min);
        let scatter_x_max = scatter_x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let scatter_y_min = scatter_y.iter().copied().fold(f64::INFINITY, f64::min);
        let scatter_y_max = scatter_y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let scatter_x_pad = (scatter_x_max - scatter_x_min) * 0.05;
        let scatter_y_pad = (scatter_y_max - scatter_y_min) * 0.05;

        // Calculate actual data ranges for line chart (with padding)
        let line_x_min = line_x.iter().copied().fold(f64::INFINITY, f64::min);
        let line_x_max = line_x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let line_y_min = line_y.iter().copied().fold(f64::INFINITY, f64::min);
        let line_y_max = line_y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let line_x_pad = (line_x_max - line_x_min) * 0.05;
        let line_y_pad = (line_y_max - line_y_min) * 0.05;

        Self {
            current_section: Self::initial_section(),
            scatter_x: scatter_x.clone(),
            scatter_y: scatter_y.clone(),
            line_x: line_x.clone(),
            line_y: line_y.clone(),
            bar_categories,
            bar_values,
            boxplot_x,
            boxplot_y,
            heatmap_z,
            heatmap_size,
            contour_z,
            contour_size,
            heatmap_color_scale: ColorScale::Viridis,
            contour_color_scale: ColorScale::Viridis,
            // Interactive chart states - domains based on actual data ranges
            scatter_chart_state: InteractiveChartState::new(
                scatter_x_min - scatter_x_pad,
                scatter_x_max + scatter_x_pad,
                scatter_y_min - scatter_y_pad,
                scatter_y_max + scatter_y_pad,
            )
            .with_size(600.0, 400.0)
            .with_config(config.clone()),
            line_chart_state: InteractiveChartState::new(
                line_x_min - line_x_pad,
                line_x_max + line_x_pad,
                line_y_min - line_y_pad,
                line_y_max + line_y_pad,
            )
            .with_size(600.0, 400.0)
            .with_config(config),
        }
    }

    pub(super) fn solve_layout(&self, w: f32, h: f32) -> SolvedNode<'static> {
        const CONTENT_CHILDREN: [LayoutNode<'static>; 2] = [
            LayoutNode::Slot(SlotNode {
                id: "sidebar",
                sizing: Sizing::fractional(0.18, 120.0),
                priority: 1.0,
                collapsible: false,
                display_tiers: &[],
                collapse_label: None,
            }),
            LayoutNode::Slot(SlotNode {
                id: "content",
                sizing: Sizing::flex(200.0),
                priority: 1.0,
                collapsible: false,
                display_tiers: &[],
                collapse_label: None,
            }),
        ];

        let root = LayoutNode::Container(ContainerNode {
            id: "root",
            axis: Axis::Horizontal,
            auto_axis: Some(1.0),
            sizing: Sizing::flex(0.0),
            children: &CONTENT_CHILDREN,
            divider_size: 0.0,
        });

        let prefs = LayoutPreferences::new(&[], &[]);

        solve(&root, w, h, &prefs)
    }

    pub(super) fn render_sidebar(
        &mut self,
        sidebar_width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = self.current_section;
        let theme = cx.theme();
        let ds = cx.design();

        div()
            .w(px(sidebar_width))
            .h_full()
            .bg(theme.surface)
            .border_r_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .p(px(ds.spacing.card_padding))
            .gap(px(ds.spacing.control_gap))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .mb(px(ds.spacing.section_gap))
                    .child("gpui-px"),
            )
            .children(ChartSection::all().iter().map(|&section| {
                let is_selected = section == current;
                let bg = if is_selected {
                    theme.accent
                } else {
                    theme.surface
                };
                let hover_bg = if is_selected {
                    theme.accent
                } else {
                    theme.surface_hover
                };

                div()
                    .id(ElementId::Name(section.label().into()))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y))
                    .rounded(px(ds.corners.md))
                    .cursor_pointer()
                    .bg(bg)
                    .hover(move |s| s.bg(hover_bg))
                    .text_color(theme.text_primary)
                    .child(section.label())
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.current_section = section;
                        cx.notify();
                    }))
            }))
    }

    pub(super) fn render_content(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let ds = cx.design();

        let content: Div = match self.current_section {
            ChartSection::Overview => self.render_overview(&theme, &ds),
            ChartSection::Scatter => self.render_scatter_demo(&theme, &ds),
            ChartSection::Line => self.render_line_demo(&theme, &ds),
            ChartSection::Bar => self.render_bar_demo(&theme, &ds),
            ChartSection::BoxPlot => self.render_boxplot_demo(&theme, &ds),
            ChartSection::LogScales => self.render_logscales_demo(&theme, &ds),
            ChartSection::Heatmap => self.render_heatmap_demo(&theme, &ds, cx),
            ChartSection::Contour => self.render_contour_demo(&theme, &ds, cx),
            ChartSection::Isoline => self.render_isoline_demo(&theme, &ds),
            ChartSection::Treemap => self.render_treemap_demo(&theme, &ds),
            ChartSection::Gallery => self.render_gallery(&theme, &ds),
            #[cfg(feature = "vello")]
            ChartSection::ScatterVello => self.render_scatter_vello_demo(&theme, &ds),
        };
        let renderer_label = format!("Renderer: {}", self.renderer_selection().2);

        div()
            .id("content-scroll")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .bg(theme.background)
            .p(px(ds.spacing.section_gap * 2.0))
            .child(
                div()
                    .id("renderer-metadata")
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_muted)
                    .mb(px(ds.spacing.grid_unit))
                    .child(renderer_label),
            )
            .child(content)
    }

    // ========================================================================
    // Overview Section
    // ========================================================================

    pub(super) fn render_overview(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Welcome to gpui-px"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.base_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("gpui-px is a high-level Plotly Express-style charting API built on top of d3rs. Create beautiful charts in just a few lines of code."),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Chart Types"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.control_gap))
                    .ml(px(ds.spacing.card_padding))
                    .child(self.feature_item("Scatter", "Individual data points with x,y coordinates", theme, ds))
                    .child(self.feature_item("Line", "Time series and trends with connected points", theme, ds))
                    .child(self.feature_item("Bar", "Categorical data comparisons", theme, ds))
                    .child(self.feature_item("Heatmap", "2D scalar fields with color scales", theme, ds))
                    .child(self.feature_item("Contour", "Filled bands between thresholds", theme, ds))
                    .child(self.feature_item("Isoline", "Unfilled contour lines at specific levels", theme, ds))
                    .child(self.feature_item("Treemap", "Hierarchical data as nested rectangles", theme, ds)),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap * 1.5))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Quick Example"),
            )
            .child(self.code_block(
                "// Create a scatter plot in 3 lines\nlet chart = scatter(&x, &y)\n    .title(\"My Chart\")\n    .build()?;",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap * 1.5))
                    .p(px(ds.spacing.card_padding))
                    .bg(theme.surface)
                    .rounded(px(ds.corners.md))
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child("Use the sidebar to explore each chart type"),
                    ),
            )
    }

    pub(super) fn feature_item(
        &self,
        title: &str,
        desc: &str,
        theme: &Theme,
        ds: &DesignSystem,
    ) -> Div {
        div()
            .flex()
            .gap(px(ds.spacing.control_gap))
            .child(
                div()
                    .text_color(theme.accent)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{title}:")),
            )
            .child(
                div()
                    .text_color(theme.text_secondary)
                    .child(desc.to_string()),
            )
    }

    pub(super) fn code_block(&self, code: &str, theme: &Theme, ds: &DesignSystem) -> Div {
        div()
            .p(px(ds.spacing.card_padding))
            .bg(theme.surface)
            .rounded(px(ds.corners.md))
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .font_family("Monaco")
                    .text_color(theme.text_primary)
                    .whitespace_nowrap()
                    .child(code.to_string()),
            )
    }

    // ========================================================================
    // Scatter Section
    // ========================================================================

    pub(super) fn render_scatter_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        // Get zoom state
        let is_zoomed = self.scatter_chart_state.is_zoomed();
        let (selected_renderer, selected_backend, selected_label) = self.renderer_selection();

        let mut chart_builder = scatter(&self.scatter_x, &self.scatter_y)
            .title(format!(
                "Spiral Pattern{}",
                if is_zoomed { " (zoomed)" } else { "" }
            ))
            .color(0x1f77b4)
            .point_radius(5.0)
            .size(600.0, 400.0);
        chart_builder = if selected_renderer.is_vello() {
            chart_builder.raster_backend(selected_backend)
        } else {
            chart_builder.renderer_2d(selected_renderer)
        };

        // Only set explicit ranges when zoomed
        if is_zoomed {
            let (x_min, x_max) = self.scatter_chart_state.x_domain();
            let (y_min, y_max) = self.scatter_chart_state.y_domain();
            chart_builder = chart_builder.x_range(x_min, x_max).y_range(y_min, y_max);
        }

        let chart = chart_builder.build().unwrap();

        let interactive_chart =
            InteractiveChart::new("scatter-chart", chart, self.scatter_chart_state.clone()).build();

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                .child(format!("Scatter Plot · {selected_label}")),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Displays individual data points with x,y coordinates. Ideal for exploring correlations, identifying clusters, and spotting outliers."),
            )
            .child(interactive_chart)
            .child(
                div()
                    .text_size(px(ds.typography.small_size * 0.85))
                    .text_color(theme.text_muted)
                    .child("Drag to pan • Scroll to zoom • Double-click to reset"),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "scatter(&x, &y)\n    .title(\"My Scatter\")\n    .color(0x1f77b4)\n    .point_radius(5.0)\n    .size(600.0, 400.0)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Features"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Automatic axis scaling with padding"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Custom colors via 0xRRGGBB hex values"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Adjustable point radius and opacity"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Title rendering at top of chart")),
            )
    }

    // ========================================================================
    // Scatter (vello) Section
    // ========================================================================

    #[cfg(feature = "vello")]
    pub(super) fn render_scatter_vello_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        let (selected_renderer, selected_backend, selected_label) = self.renderer_selection();
        // 100k deterministic points (no RNG): a dense sine sweep.
        let x: Vec<f64> = (0..100_000).map(|i| f64::from(i) * 0.001).collect();
        let y: Vec<f64> = (0..100_000).map(|i| (f64::from(i) * 0.013).sin()).collect();

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                .child(format!("Scatter Plot ({selected_label})")),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child(format!("Renderer-selected scatter path ({selected_label}); Auto uses zero-copy WGPU custom draw when available and vello_cpu fallback elsewhere.")),
            )
            .child(
                scatter(&x, &y)
                    .title("Sine Sweep - 100k points (vello)")
                    .color(0x1f77b4)
                    .point_radius(5.0)
                    .size(600.0, 400.0)
                        .raster_backend(selected_backend)
                        .renderer_2d(selected_renderer)
                    .build()
                    .unwrap(),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "scatter(&x, &y)\n    .title(\"Sine Sweep\")\n    .color(0x1f77b4)\n    .point_radius(5.0)\n    .raster_backend(d3rs::vello2d::RasterBackend::Auto)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Features"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• vello GPU rasterization via WgpuCustomDraw (zero-copy)"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• vello_cpu fallback via paint_image on non-wgpu renderers"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• 100k points batched into a single fill/stroke per series"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Scene rebuilt at paint bounds for crisp resize")),
            )
    }

    // ========================================================================
    // Line Section
    // ========================================================================

    pub(super) fn render_line_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        // Get zoom state
        let is_zoomed = self.line_chart_state.is_zoomed();

        let mut chart_builder = line(&self.line_x, &self.line_y)
            .title(format!(
                "Sine Wave{}",
                if is_zoomed { " (zoomed)" } else { "" }
            ))
            .color(0xff7f0e)
            .stroke_width(2.0)
            .size(600.0, 400.0);

        // Only set explicit ranges when zoomed
        if is_zoomed {
            let (x_min, x_max) = self.line_chart_state.x_domain();
            let (y_min, y_max) = self.line_chart_state.y_domain();
            chart_builder = chart_builder.x_range(x_min, x_max).y_range(y_min, y_max);
        }

        let chart = chart_builder.build().unwrap();

        let interactive_chart =
            InteractiveChart::new("line-chart", chart, self.line_chart_state.clone()).build();

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Line Chart"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Connects data points with lines to show trends over continuous domains. Perfect for time series, measurements, and sequential data."),
            )
            .child(interactive_chart)
            .child(
                div()
                    .text_size(px(ds.typography.small_size * 0.85))
                    .text_color(theme.text_muted)
                    .child("Drag to pan • Scroll to zoom • Double-click to reset"),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "line(&x, &y)\n    .title(\"Sine Wave\")\n    .color(0xff7f0e)\n    .stroke_width(2.0)\n    .size(600.0, 400.0)\n    .build()?",
                theme,
                ds,
            ))
            // Dash patterns demo
            .child(
                div()
                    .mt(px(ds.spacing.section_gap * 1.5))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Stroke Dash Patterns"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Lines can use dotted, dashed, dash-dot, or custom stroke patterns. Useful for reference lines, thresholds, and distinguishing series."),
            )
            .child({
                let dash_x: Vec<f64> = (0..80).map(|i| f64::from(i) * 0.1).collect();
                let y_wave: Vec<f64> = dash_x.iter().map(|&x| (x * 1.5).sin() * 30.0 + 50.0).collect();
                let small_w = 280.0;
                let small_h = 200.0;

                div().flex().flex_wrap().gap(px(ds.spacing.section_gap))
                    .child(
                        line(&dash_x, &y_wave)
                            .title("Solid (default)")
                            .color(0x1f77b4)
                            .stroke_width(2.0)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    )
                    .child(
                        line(&dash_x, &y_wave)
                            .title("Dashed")
                            .color(0xff7f0e)
                            .stroke_width(2.0)
                            .dash_array(StrokeDashArray::Dashed)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    )
                    .child(
                        line(&dash_x, &y_wave)
                            .title("Dotted")
                            .color(0x2ca02c)
                            .stroke_width(2.0)
                            .dash_array(StrokeDashArray::Dotted)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    )
                    .child(
                        line(&dash_x, &y_wave)
                            .title("Dash-Dot")
                            .color(0xd62728)
                            .stroke_width(2.0)
                            .dash_array(StrokeDashArray::DashDot)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    )
                    .child(
                        line(&dash_x, &y_wave)
                            .title("Custom [10, 4, 2, 4]")
                            .color(0x9467bd)
                            .stroke_width(2.0)
                            .dash_array(StrokeDashArray::Custom(vec![10.0, 4.0, 2.0, 4.0]))
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    )
            })
            .child(self.code_block(
                "line(&x, &y)\n    .dash_array(StrokeDashArray::Dashed)\n    .build()?\n\n// Patterns: Dotted, Dashed, DashDot\n// Custom:  StrokeDashArray::Custom(vec![10.0, 5.0])",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Features"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Smooth curve interpolation options"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Configurable stroke width"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Optional data point markers"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Automatic domain calculation"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Stroke dash patterns (Dotted, Dashed, DashDot, Custom)")),
            )
    }

    // ========================================================================
    // Bar Section
    // ========================================================================

    pub(super) fn render_bar_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Bar Chart"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Compares values across discrete categories. Great for showing rankings, counts, and distributions."),
            )
            .child({
                bar(&self.bar_categories, &self.bar_values)
                    .title("Weekly Activity")
                    .color(0x2ca02c)
                    .size(600.0, 400.0)
                    .build()
                    .unwrap()
            })
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "bar(&categories, &values)\n    .title(\"Weekly Activity\")\n    .color(0x2ca02c)\n    .size(600.0, 400.0)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Features"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Category labels on x-axis"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Automatic bar width calculation"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Custom colors and opacity"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Support for negative values")),
            )
    }

    // ========================================================================
    // Box Plot Section
    // ========================================================================

    pub(super) fn render_boxplot_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Box Plot"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Displays distribution of data based on quartiles. Shows median, interquartile range (IQR), whiskers extending to 1.5×IQR, and outliers as individual points."),
            )
            .child({
                boxplot(&self.boxplot_x, &self.boxplot_y)
                    .title("Morley Speed of Light Experiment")
                    .box_color(0xdddddd)
                    .median_color(0x000000)
                    .whisker_color(0x333333)
                    .outlier_color(0xd62728)
                    .box_width(30.0)
                    .size(600.0, 400.0)
                    .build()
                    .unwrap()
            })
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "boxplot(&x, &y)\n    .title(\"Distribution\")\n    .box_color(0xdddddd)\n    .median_color(0x000000)\n    .size(600.0, 400.0)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Features"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Automatic quartile calculation (Q1, Q2, Q3)"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Whiskers extend to 1.5×IQR from box"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Outliers displayed as individual points"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Customizable colors for box, median, whiskers, outliers"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Support for log scale axes")),
            )
    }

    // ========================================================================
    // Log Scales Section
    // ========================================================================

    pub(super) fn render_logscales_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        // Generate logarithmic data - power law relationship y = x^0.8
        // More data points spanning 4 decades (10 to 100,000)
        let log_x: Vec<f64> = (0..50)
            .map(|i| 10.0 * 10_f64.powf(f64::from(i) / 12.5)) // 10 to ~100,000
            .collect();
        let log_y: Vec<f64> = log_x.iter().map(|&x| x.powf(0.8)).collect();

        let freq_x: Vec<f64> = (0..50)
            .map(|i| 20.0 * 10_f64.powf(f64::from(i) / 15.0))
            .collect();
        let freq_y: Vec<f64> = freq_x
            .iter()
            .map(|&f| {
                // Simulated frequency response
                if f < 100.0 {
                    -12.0 * (100.0 - f) / 80.0
                } else if f > 5000.0 {
                    -6.0 * (f - 5000.0) / 15000.0
                } else {
                    0.0
                }
            })
            .collect();

        let bar_cats: Vec<&str> = vec!["10", "100", "1K", "10K", "100K"];
        let bar_vals: Vec<f64> = vec![10.0, 100.0, 1000.0, 10000.0, 100000.0];

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Logarithmic Scales"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Logarithmic scales are essential for visualizing data spanning multiple orders of magnitude, such as frequency responses (20 Hz to 20 kHz), power measurements, and exponential growth."),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Scatter Plot - Log-Log Scale"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child("Power-law relationship y = x^0.8 - appears as a straight line on log-log axes"),
            )
            .child({
                scatter(&log_x, &log_y)
                    .title("Power Law: y = x^0.8")
                    .color(0xe377c2)
                    .x_scale(ScaleType::Log)
                    .y_scale(ScaleType::Log)
                    .point_radius(4.0)
                    .size(600.0, 350.0)
                    .build()
                    .unwrap()
            })
            .child(self.code_block(
                "scatter(&x, &y)\n    .x_scale(ScaleType::Log)\n    .y_scale(ScaleType::Log)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap * 1.5))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Line Chart - Logarithmic X-Axis"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child("Frequency response plot with logarithmic frequency axis - standard for audio engineering"),
            )
            .child({
                line(&freq_x, &freq_y)
                    .title("Frequency Response (20 Hz - 20 kHz)")
                    .color(0x1f77b4)
                    .x_scale(ScaleType::Log)
                    .stroke_width(2.5)
                    .size(600.0, 350.0)
                    .build()
                    .unwrap()
            })
            .child(self.code_block(
                "line(&freq, &db)\n    .x_scale(ScaleType::Log)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap * 1.5))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Bar Chart - Logarithmic Y-Axis"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child("Bar chart with log scale for values spanning multiple magnitudes"),
            )
            .child({
                bar(&bar_cats, &bar_vals)
                    .title("Logarithmic Values")
                    .color(0x2ca02c)
                    .y_scale(ScaleType::Log)
                    .size(600.0, 350.0)
                    .build()
                    .unwrap()
            })
            .child(self.code_block(
                "bar(&categories, &values)\n    .y_scale(ScaleType::Log)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap * 1.5))
                    .p(px(ds.spacing.card_padding))
                    .bg(theme.warning)
                    .border_1()
                    .border_color(theme.warning)
                    .rounded(px(ds.corners.md))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(ds.spacing.control_gap))
                            .child(
                                div()
                                    .text_size(px(ds.typography.small_size))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_on_accent)
                                    .child("Important Notes:"),
                            )
                            .child(
                                div()
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_on_accent)
                                    .child("• Logarithmic scales require all values to be positive"),
                            )
                            .child(
                                div()
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_on_accent)
                                    .child("• Zero and negative values will cause validation errors"),
                            )
                            .child(
                                div()
                                    .text_size(px(ds.typography.small_size))
                                    .text_color(theme.text_on_accent)
                                    .child("• Each decade (10x) gets equal spacing on the axis"),
                            ),
                    ),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Supported Chart Types"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Scatter: Both X and Y axes can be logarithmic"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Line: Both X and Y axes can be logarithmic"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Bar: Only Y-axis (values) can be logarithmic"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Heatmap: Both axes support logarithmic scaling"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Contour/Isoline: Both axes support logarithmic scaling")),
            )
    }

    // ========================================================================
    // Heatmap Section
    // ========================================================================

    pub(super) fn render_heatmap_demo(
        &mut self,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> Div {
        let entity = cx.entity().clone();

        let accent = theme.accent;
        let muted = theme.muted;
        let text_on_accent = theme.text_on_accent;
        let text_primary = theme.text_primary;
        let control_padding_x = ds.spacing.control_padding_x;
        let control_padding_y = ds.spacing.control_padding_y * 0.5;
        let corners_md = ds.corners.md;
        let small_size_xs = ds.typography.small_size * 0.85;
        let current_heatmap_scale = self.heatmap_color_scale.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Heatmap"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Visualizes 2D scalar fields using color. Perfect for spectrograms, correlation matrices, and geographic data."),
            )
            .child({
                heatmap(&self.heatmap_z, self.heatmap_size, self.heatmap_size)
                    .title("Gaussian Peaks")
                    .color_scale(self.heatmap_color_scale.clone())
                    .size(500.0, 500.0)
                    .build()
                    .unwrap()
            })
            // Color scale selector
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.control_gap + ds.spacing.grid_unit))
                    .p(px(ds.spacing.card_padding))
                    .bg(theme.surface)
                    .rounded(px(ds.corners.lg))
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("Color Scale"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(ds.spacing.control_gap))
                            .children(
                                [
                                    ("Viridis", ColorScaleType::Viridis),
                                    ("Plasma", ColorScaleType::Plasma),
                                    ("Inferno", ColorScaleType::Inferno),
                                    ("Magma", ColorScaleType::Magma),
                                    ("Heat", ColorScaleType::Heat),
                                    ("Greys", ColorScaleType::Greys),
                                ]
                                .into_iter()
                                .map(|(label, scale_type)| {
                                    let entity = entity.clone();
                                    let is_selected = is_color_scale_type(&current_heatmap_scale, scale_type);

                                    div()
                                        .id(ElementId::Name(format!("hm-{label}").into()))
                                        .px(px(control_padding_x))
                                        .py(px(control_padding_y))
                                        .rounded(px(corners_md))
                                        .cursor_pointer()
                                        .bg(if is_selected {
                                            accent
                                        } else {
                                            muted
                                        })
                                        .text_color(if is_selected {
                                            text_on_accent
                                        } else {
                                            text_primary
                                        })
                                        .text_size(px(small_size_xs))
                                        .child(label)
                                        .on_click(move |_, _window, cx| {
                                            entity.update(cx, |this, _| {
                                                this.heatmap_color_scale = scale_type.to_color_scale();
                                            });
                                        })
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "heatmap(&z, width, height)\n    .title(\"My Heatmap\")\n    .color_scale(ColorScale::Viridis)\n    .size(500.0, 500.0)\n    .build()?",
                theme,
                ds,
            ))
    }

    // ========================================================================
    // Contour Section
    // ========================================================================

    pub(super) fn render_contour_demo(
        &mut self,
        theme: &Theme,
        ds: &DesignSystem,
        cx: &mut Context<Self>,
    ) -> Div {
        let entity = cx.entity().clone();

        let accent = theme.accent;
        let muted = theme.muted;
        let text_on_accent = theme.text_on_accent;
        let text_primary = theme.text_primary;
        let control_padding_x = ds.spacing.control_padding_x;
        let control_padding_y = ds.spacing.control_padding_y * 0.5;
        let corners_md = ds.corners.md;
        let small_size_xs = ds.typography.small_size * 0.85;
        let current_contour_scale = self.contour_color_scale.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Contour Chart"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Shows filled bands between threshold values. Great for topographic visualizations and density estimation."),
            )
            .child({
                contour(&self.contour_z, self.contour_size, self.contour_size)
                    .title("Filled Contours")
                    .color_scale(self.contour_color_scale.clone())
                    .size(500.0, 500.0)
                    .build()
                    .unwrap()
            })
            // Color scale selector
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.control_gap + ds.spacing.grid_unit))
                    .p(px(ds.spacing.card_padding))
                    .bg(theme.surface)
                    .rounded(px(ds.corners.lg))
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("Color Scale"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(ds.spacing.control_gap))
                            .children(
                                [
                                    ("Viridis", ColorScaleType::Viridis),
                                    ("Plasma", ColorScaleType::Plasma),
                                    ("Inferno", ColorScaleType::Inferno),
                                    ("Coolwarm", ColorScaleType::Coolwarm),
                                ]
                                .into_iter()
                                .map(|(label, scale_type)| {
                                    let entity = entity.clone();
                                    let is_selected = is_color_scale_type(&current_contour_scale, scale_type);

                                    div()
                                        .id(ElementId::Name(format!("ct-{label}").into()))
                                        .px(px(control_padding_x))
                                        .py(px(control_padding_y))
                                        .rounded(px(corners_md))
                                        .cursor_pointer()
                                        .bg(if is_selected {
                                            accent
                                        } else {
                                            muted
                                        })
                                        .text_color(if is_selected {
                                            text_on_accent
                                        } else {
                                            text_primary
                                        })
                                        .text_size(px(small_size_xs))
                                        .child(label)
                                        .on_click(move |_, _window, cx| {
                                            entity.update(cx, |this, _| {
                                                this.contour_color_scale = scale_type.to_color_scale();
                                            });
                                        })
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "contour(&z, width, height)\n    .title(\"My Contours\")\n    .thresholds(vec![0.0, 0.25, 0.5, 0.75, 1.0])\n    .color_scale(ColorScale::Viridis)\n    .build()?",
                theme,
                ds,
            ))
    }

    // ========================================================================
    // Isoline Section
    // ========================================================================

    pub(super) fn render_isoline_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Isoline Chart"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Draws unfilled contour lines at specific levels. Useful for elevation maps, pressure fields, and level curves."),
            )
            .child({
                isoline(&self.contour_z, self.contour_size, self.contour_size)
                    .title("Contour Lines")
                    .color(0x333333)
                    .stroke_width(1.5)
                    .size(500.0, 500.0)
                    .build()
                    .unwrap()
            })
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "isoline(&z, width, height)\n    .title(\"My Isolines\")\n    .levels(vec![0.2, 0.4, 0.6, 0.8])\n    .color(0x333333)\n    .stroke_width(1.5)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Features"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Unfilled contour lines (vs filled Contour)"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Custom stroke color and width"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Auto-generated or custom levels"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Line opacity control")),
            )
    }

    // ========================================================================
    // Treemap Section
    // ========================================================================

    pub(super) fn render_treemap_demo(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        use d3rs::color::ColorScheme;
        use gpui_px::{TilingMethod, TreemapNode, treemap};

        // Create sample hierarchical data representing a file system
        let file_system = TreemapNode::with_children(
            "root",
            vec![
                TreemapNode::with_children(
                    "src",
                    vec![
                        TreemapNode::new("main.rs", 45.0),
                        TreemapNode::new("lib.rs", 32.0),
                        TreemapNode::new("utils.rs", 18.0),
                        TreemapNode::with_children(
                            "components",
                            vec![
                                TreemapNode::new("button.rs", 12.0),
                                TreemapNode::new("input.rs", 15.0),
                                TreemapNode::new("layout.rs", 20.0),
                            ],
                        ),
                    ],
                ),
                TreemapNode::with_children(
                    "tests",
                    vec![
                        TreemapNode::new("integration.rs", 28.0),
                        TreemapNode::new("unit.rs", 22.0),
                    ],
                ),
                TreemapNode::with_children(
                    "docs",
                    vec![
                        TreemapNode::new("README.md", 8.0),
                        TreemapNode::new("CONTRIBUTING.md", 5.0),
                    ],
                ),
                TreemapNode::new("Cargo.toml", 6.0),
            ],
        );

        // Sales data example
        let sales_data = TreemapNode::with_children(
            "Global Sales",
            vec![
                TreemapNode::with_children(
                    "North America",
                    vec![
                        TreemapNode::new("USA", 450.0),
                        TreemapNode::new("Canada", 85.0),
                        TreemapNode::new("Mexico", 65.0),
                    ],
                ),
                TreemapNode::with_children(
                    "Europe",
                    vec![
                        TreemapNode::new("Germany", 180.0),
                        TreemapNode::new("France", 145.0),
                        TreemapNode::new("UK", 160.0),
                        TreemapNode::new("Spain", 95.0),
                    ],
                ),
                TreemapNode::with_children(
                    "Asia",
                    vec![
                        TreemapNode::new("China", 320.0),
                        TreemapNode::new("Japan", 220.0),
                        TreemapNode::new("India", 175.0),
                    ],
                ),
            ],
        );

        // Portfolio allocation
        let portfolio = TreemapNode::with_children(
            "Portfolio",
            vec![
                TreemapNode::with_children(
                    "Stocks",
                    vec![
                        TreemapNode::new("Tech", 35.0),
                        TreemapNode::new("Healthcare", 20.0),
                        TreemapNode::new("Finance", 15.0),
                    ],
                ),
                TreemapNode::with_children(
                    "Bonds",
                    vec![
                        TreemapNode::new("Government", 18.0),
                        TreemapNode::new("Corporate", 12.0),
                    ],
                ),
            ],
        );

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Treemap Chart"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .max_w(px(600.0))
                    .child("Displays hierarchical data as nested rectangles. The size of each rectangle represents a quantitative value. Great for visualizing file systems, organizational structures, and part-to-whole relationships."),
            )
            .child(
                div()
                    .mt(px(ds.spacing.control_gap))
                    .text_size(px(ds.typography.base_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Interactive: Hover over rectangles to highlight, click to log to console"),
            )
            .child({
                treemap(&file_system)
                    .title("File System Visualization (KB)")
                    .tiling_method(TilingMethod::Squarify)
                    .padding(2.0)
                    .size(600.0, 400.0)
                    .on_click(|name, value| {
                        eprintln!("Clicked: {name} (value: {value})");
                    })
                    .build()
                    .unwrap()
            })
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Code"),
            )
            .child(self.code_block(
                "let root = TreemapNode::with_children(\"root\", vec![\n    TreemapNode::new(\"file1.rs\", 45.0),\n    TreemapNode::with_children(\"dir\", vec![\n        TreemapNode::new(\"file2.rs\", 32.0),\n    ]),\n]);\n\ntreemap(&root)\n    .title(\"File System\")\n    .tiling_method(TilingMethod::Squarify)\n    .padding(2.0)\n    .build()?",
                theme,
                ds,
            ))
            .child(
                div()
                    .mt(px(ds.spacing.section_gap * 1.5))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("More Examples"),
            )
            .child(
                div()
                    .flex()
                    .gap(px(ds.spacing.section_gap))
                    .child({
                        treemap(&sales_data)
                            .title("Global Sales (Millions)")
                            .tiling_method(TilingMethod::Binary)
                            .color_scheme(ColorScheme::category10())
                            .size(350.0, 300.0)
                            .build()
                            .unwrap()
                    })
                    .child({
                        treemap(&portfolio)
                            .title("Portfolio Allocation (%)")
                            .tiling_method(TilingMethod::SliceDice)
                            .color_scheme(ColorScheme::pastel())
                            .padding(3.0)
                            .size(350.0, 300.0)
                            .build()
                            .unwrap()
                    }),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Features"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Multiple tiling algorithms (Squarify, Binary, Slice, Dice, SliceDice)"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Hierarchical data with unlimited nesting"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Custom color schemes (Tableau10, Category10, Pastel1, etc.)"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Interactive hover highlighting and click handlers"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Configurable padding between rectangles"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Automatic labels for larger rectangles")),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Tiling Methods"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ds.spacing.grid_unit))
                    .ml(px(ds.spacing.card_padding))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Squarify: Creates more square-like rectangles (best aspect ratios)"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Binary: Splits alternating horizontal/vertical"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Slice: Horizontal strips only"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• Dice: Vertical strips only"))
                    .child(div().text_size(px(ds.typography.small_size)).child("• SliceDice: Alternates between Slice and Dice per level")),
            )
            .child(
                div()
                    .mt(px(ds.spacing.section_gap))
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child("Customization"),
            )
            .child(self.code_block(
                "treemap(&data)\n    .title(\"My Treemap\")\n    .tiling_method(TilingMethod::Binary)\n    .color_scheme(ColorScheme::category10())\n    .padding(3.0)\n    .on_click(|name, value| {\n        println!(\"Clicked: {} ({})\", name, value);\n    })\n    .hover(true)  // Enable hover highlighting\n    .build()?",
                theme,
                ds,
            ))
    }

    // ========================================================================
    // Gallery Section
    // ========================================================================

    pub(super) fn render_gallery(&self, theme: &Theme, ds: &DesignSystem) -> Div {
        let small_w = 350.0;
        let small_h = 250.0;

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child("Chart Gallery"),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size))
                    .text_color(theme.text_secondary)
                    .child("All gpui-px chart types at a glance"),
            )
            // Row 1: Scatter, Line, Bar
            .child(
                div()
                    .flex()
                    .gap(px(ds.spacing.section_gap))
                    .child({
                        scatter(&self.scatter_x, &self.scatter_y)
                            .title("Scatter")
                            .color(0x1f77b4)
                            .point_radius(4.0)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    })
                    .child({
                        line(&self.line_x, &self.line_y)
                            .title("Line")
                            .color(0xff7f0e)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    })
                    .child({
                        bar(&self.bar_categories, &self.bar_values)
                            .title("Bar")
                            .color(0x2ca02c)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    }),
            )
            // Row 2: Box Plot, Heatmap, Contour
            .child(
                div()
                    .flex()
                    .gap(px(ds.spacing.section_gap))
                    .child({
                        boxplot(&self.boxplot_x, &self.boxplot_y)
                            .title("Box Plot")
                            .box_color(0xdddddd)
                            .median_color(0x000000)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    })
                    .child({
                        heatmap(&self.heatmap_z, self.heatmap_size, self.heatmap_size)
                            .title("Heatmap")
                            .color_scale(ColorScale::Viridis)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    })
                    .child({
                        contour(&self.contour_z, self.contour_size, self.contour_size)
                            .title("Contour")
                            .color_scale(ColorScale::Plasma)
                            .size(small_w, small_h)
                            .build()
                            .unwrap()
                    }),
            )
            // Row 3: Isoline
            .child(div().flex().gap(px(ds.spacing.section_gap)).child({
                isoline(&self.contour_z, self.contour_size, self.contour_size)
                    .title("Isoline")
                    .color(0x333333)
                    .size(small_w, small_h)
                    .build()
                    .unwrap()
            }))
    }
}

impl Render for ShowcaseApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bounds = window.bounds();
        let w: f32 = bounds.size.width.into();
        let h: f32 = bounds.size.height.into();
        let solved = self.solve_layout(w, h);
        let sidebar_width = solved.find("sidebar").unwrap().width;

        div()
            .size_full()
            .flex()
            .flex_row()
            .child(self.render_sidebar(sidebar_width, cx))
            .child(self.render_content(cx))
    }
}

fn renderer_selection_for(
    requested: Option<&str>,
) -> (
    d3rs::render2d::Renderer2D,
    d3rs::render2d::VelloBackend,
    &'static str,
) {
    match requested
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("legacy" | "gpu2d") => (
            d3rs::render2d::Renderer2D::Legacy,
            d3rs::render2d::VelloBackend::Auto,
            "Legacy",
        ),
        #[cfg(feature = "vello")]
        Some("cpu" | "vello-cpu") => (
            d3rs::render2d::Renderer2D::Vello,
            d3rs::render2d::VelloBackend::Cpu,
            "Vello · Cpu",
        ),
        #[cfg(not(feature = "vello"))]
        Some("cpu") | Some("vello-cpu") => (
            d3rs::render2d::Renderer2D::Legacy,
            d3rs::render2d::VelloBackend::Auto,
            "Legacy (Vello unavailable)",
        ),
        _ => {
            let renderer = d3rs::render2d::Renderer2D::default();
            if renderer.is_vello() {
                (renderer, d3rs::render2d::VelloBackend::Auto, "Vello · Auto")
            } else {
                (renderer, d3rs::render2d::VelloBackend::Auto, "Legacy")
            }
        }
    }
}
