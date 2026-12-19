impl SpinoramaApp {
    /// Render contour plot from directivity data (old format, typically -60 to +60 range)
    fn render_contour_from_directivity(
        &self,
        heatmap_id: &'static str,
        title: &str,
        render_mode: ContourRenderMode,
        colormap: Colormap,
        ds: &DesignSystem,
        theme: &Theme,
    ) -> Option<Div> {
        let axis_theme = ChartTheme::from_theme(theme);

        let directivity = self.directivity_data.as_ref()?;
        let curves = &directivity.horizontal;

        if curves.is_empty() {
            return None;
        }

        let is_isoline = render_mode == ContourRenderMode::Isoline;
        let is_surface = render_mode == ContourRenderMode::Surface;
        let is_heatmap = render_mode == ContourRenderMode::Heatmap;

        let cached = self
            .directivity_geometry_cache
            .borrow()
            .as_ref()
            .filter(|cache| {
                cache.data_revision == self.contour_data_revision && cache.mode == render_mode
            })
            .cloned();

        let (angle_min, angle_max, spl_min, spl_max, contours, contour_bands, heatmap_data) =
            if let Some(cache) = cached {
                (
                    cache.angle_range.0,
                    cache.angle_range.1,
                    cache.spl_range.0,
                    cache.spl_range.1,
                    cache.contours,
                    cache.bands,
                    cache.heatmap,
                )
            } else {
                // Get frequency points from first curve (assume all curves have same freq points)
                let all_freq_points = &curves[0].freq;

                // Filter frequencies to >= 100Hz
                let freq_start_idx = all_freq_points
                    .iter()
                    .position(|&f| f >= 100.0)
                    .unwrap_or(0);
                let freq_points: Vec<f64> = all_freq_points
                    .iter()
                    .skip(freq_start_idx)
                    .copied()
                    .collect();
                let freq_count = freq_points.len();

                // Get angles from curves
                let angles: Vec<f64> = curves.iter().map(|c| c.angle).collect();
                let angle_count = angles.len();

                let angle_min = angles.iter().copied().fold(f64::INFINITY, f64::min);
                let angle_max = angles.iter().copied().fold(f64::NEG_INFINITY, f64::max);

                if freq_count == 0 || angle_count == 0 {
                    return None;
                }

                // Create grid values (angle x frequency), filtered to >= 100Hz
                let mut grid_values: Vec<f64> = Vec::with_capacity(angle_count * freq_count);
                let mut spl_min = f64::INFINITY;
                let mut spl_max = f64::NEG_INFINITY;

                for curve in curves {
                    for &spl in curve.spl.iter().skip(freq_start_idx) {
                        grid_values.push(spl);
                        if spl < spl_min {
                            spl_min = spl;
                        }
                        if spl > spl_max {
                            spl_max = spl;
                        }
                    }
                }

                // Generate contour thresholds (every 3 dB)
                let threshold_min = ((spl_min / 3.0).floor() * 3.0) as i32;
                let threshold_max = ((spl_max / 3.0).ceil() * 3.0) as i32;
                let thresholds: Vec<f64> = (threshold_min..=threshold_max)
                    .step_by(3)
                    .map(f64::from)
                    .collect();

                let log_freq_values: Vec<f64> = freq_points.iter().map(|f| f.ln()).collect();

                let generator = (is_isoline || is_surface).then(|| {
                    ContourGenerator::new(freq_count, angle_count)
                        .x_values(log_freq_values.clone())
                        .y_values(angles.clone())
                });

                let contours = is_isoline.then(|| {
                    Arc::<[d3rs::contour::Contour]>::from(
                        generator
                            .as_ref()
                            .expect("generator built")
                            .contours(&grid_values, &thresholds),
                    )
                });
                let contour_bands = is_surface.then(|| {
                    Arc::<[d3rs::contour::ContourBand]>::from(
                        generator
                            .as_ref()
                            .expect("generator built")
                            .contour_bands(&grid_values, &thresholds),
                    )
                });
                let heatmap_data = is_heatmap
                    .then(|| Arc::new(HeatmapData::new(log_freq_values, angles, grid_values)));

                *self.directivity_geometry_cache.borrow_mut() = Some(DirectivityGeometryCache {
                    data_revision: self.contour_data_revision,
                    mode: render_mode,
                    spl_range: (spl_min, spl_max),
                    angle_range: (angle_min, angle_max),
                    contours: contours.clone(),
                    bands: contour_bands.clone(),
                    heatmap: heatmap_data.clone(),
                });

                (
                    angle_min,
                    angle_max,
                    spl_min,
                    spl_max,
                    contours,
                    contour_bands,
                    heatmap_data,
                )
            };

        let log_freq_min = 100.0_f64.ln();
        let log_freq_max = 20000.0_f64.ln();

        let chart_width = self.content_width;
        let chart_height = (chart_width * 0.625).min(self.content_height * 0.6);
        let font_scale = (chart_width / 800.0).clamp(0.7, 1.2);
        let label_sz = (10.0 * font_scale).round();
        let title_sz = (12.0 * font_scale).round();

        let freq_scale = LinearScale::new()
            .domain(log_freq_min, log_freq_max)
            .range(0.0, f64::from(chart_width));

        let angle_scale = LinearScale::new()
            .domain(angle_min, angle_max)
            .range(0.0, f64::from(chart_height));

        // Configure rendering based on mode
        let color_scale = colormap.color_scale();
        let contour_config = ContourConfig::new()
            .stroke_width(if is_isoline { 1.5 } else { 0.5 })
            .fill(is_surface)
            .fill_opacity(if is_surface {
                0.6
            } else if is_heatmap {
                1.0
            } else {
                0.0
            })
            .stroke_opacity(if is_isoline { 1.0 } else { 0.8 })
            .color_scale(color_scale);

        let freq_ticks: Vec<f64> = vec![
            100.0_f64.ln(),
            200.0_f64.ln(),
            500.0_f64.ln(),
            1000.0_f64.ln(),
            2000.0_f64.ln(),
            5000.0_f64.ln(),
            10000.0_f64.ln(),
            20000.0_f64.ln(),
        ];

        // The bottom axis is offset by exactly this config's
        // rendered width; a hard-coded spacer drifts the frequency
        // ticks sideways against the field.
        let angle_axis_config = AxisConfig::left()
            .with_ticks(9)
            .with_formatter(|v| format!("{v:.0}°"))
            .with_title("Angle")
            .with_label_font_size(label_sz)
            .with_title_font_size(title_sz);

        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(ds.spacing.section_gap))
                .child(
                    div()
                        .text_size(px(ds.typography.large_size * font_scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .child(render_axis(
                                    &angle_scale,
                                    &angle_axis_config,
                                    chart_height,
                                    &axis_theme,
                                ))
                                .child(
                                    div()
                                        .w(px(chart_width))
                                        .h(px(chart_height))
                                        .relative()
                                        .bg(theme.surface)
                                        // In Isoline mode, render grid first (underneath lines)
                                        .when(is_isoline, |el| {
                                            el.child(render_grid(
                                                &freq_scale,
                                                &angle_scale,
                                                &GridConfig::with_lines()
                                                    .with_vertical_values(freq_ticks.clone()),
                                                chart_width,
                                                chart_height,
                                                &axis_theme,
                                            ))
                                        })
                                        // Render contour bands (for Surface mode) - filled polygons
                                        .when_some(contour_bands, |el, bands| {
                                            el.child(render_contour_bands(
                                                bands,
                                                &freq_scale,
                                                &angle_scale,
                                                &contour_config,
                                            ))
                                        })
                                        // Render heatmap (for Heatmap mode) - zero-copy Arc<HeatmapData>
                                        .when_some(heatmap_data, |el, data| {
                                            let cache_key = arc_heatmap_cache_key(
                                                self.contour_data_revision,
                                                &data,
                                                colormap,
                                                &freq_scale,
                                                &angle_scale,
                                                &contour_config,
                                            );
                                            el.child(render_arc_heatmap(
                                                data,
                                                &freq_scale,
                                                &angle_scale,
                                                &contour_config,
                                                heatmap_id,
                                                cache_key,
                                            ))
                                        })
                                        // In Surface/Heatmap mode, render grid on top
                                        .when(is_heatmap, |el| {
                                            el.child(render_grid(
                                                &freq_scale,
                                                &angle_scale,
                                                &GridConfig::with_lines()
                                                    .with_vertical_values(freq_ticks.clone()),
                                                chart_width,
                                                chart_height,
                                                &axis_theme,
                                            ))
                                        })
                                        // Render contour lines (for Isoline mode)
                                        .when_some(contours, |el, c| {
                                            el.child(render_contour(
                                                c,
                                                &freq_scale,
                                                &angle_scale,
                                                &contour_config,
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .child(div().w(px(angle_axis_config.total_size())))
                                .child(render_axis(
                                    &freq_scale,
                                    &AxisConfig::bottom()
                                        .with_tick_values(freq_ticks)
                                        .with_formatter(|log_f| {
                                            let f = log_f.exp();
                                            if f >= 1000.0 {
                                                format!("{:.0}k", f / 1000.0)
                                            } else {
                                                format!("{f:.0}")
                                            }
                                        })
                                        .with_title("Frequency (Hz)")
                                        .with_label_font_size(label_sz)
                                        .with_title_font_size(title_sz),
                                    chart_width,
                                    &axis_theme,
                                )),
                        ),
                )
                // Color legend
                .child({
                    let font_config = GlyphTextConfig::horizontal(
                        (10.0 * font_scale).round(),
                        Hsla::from(theme.text_primary),
                    );
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ds.spacing.section_gap))
                        .py(px(ds.spacing.control_padding_y))
                        .bg(theme.muted)
                        .rounded(px(ds.corners.md))
                        .child(render_glyph_text(
                            &format!("{spl_min:.0} dB"),
                            &font_config,
                        ))
                        .children((0..15).map(|i| {
                            let t = f64::from(i) / 14.0;
                            let color = colormap.color_scale()(t);
                            let (r, g, b) = (
                                (color.r * 255.0) as u32,
                                (color.g * 255.0) as u32,
                                (color.b * 255.0) as u32,
                            );
                            div()
                                .w(px(15.0))
                                .h(px(15.0))
                                .bg(rgb((r << 16) | (g << 8) | b))
                        }))
                        .child(render_glyph_text(
                            &format!("{spl_max:.0} dB"),
                            &font_config,
                        ))
                }),
        )
    }
}
