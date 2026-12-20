/// Stable O(1) Vello scene cache key for [`SpinoramaApp::render_polar_contour_plot`].
fn polar_contour_scene_cache_key(key: &PolarContourCacheKey) -> u64 {
    let mut cache_key = d3rs::vello2d::SceneCacheKey::new();
    cache_key
        .add(key.data_revision)
        .add(key.freq_min_bits)
        .add(key.freq_max_bits)
        .add(std::mem::discriminant(&key.colormap))
        .add(key.chart_only)
        .add(key.chart_size_bits)
        .add(key.grid_color_bits);
    cache_key.finish()
}

/// Build the batched Vello [`ChartScene`] for the polar contour disc.
///
/// Quantizes SPL values into 256 bins and appends every wedge quad of the same
/// bin into one `BezPath` (`<= 256` filled paths instead of up to 19,800
/// individual `PathBuilder` tessellations), plus a single stroked `BezPath`
/// for the radial frequency rings and 30° angular grid rays.
#[allow(
    clippy::too_many_arguments,
    reason = "pure geometry builder keeping all cache-key inputs explicit"
)]
fn build_polar_contour_scene(
    contour_data: &ContourPlotData,
    freq_min: f64,
    freq_max: f64,
    colormap: Colormap,
    chart_only: bool,
    chart_size: f32,
    grid_rgba: Rgba,
) -> (d3rs::vello2d::ChartScene, f64, f64) {
    use d3rs::vello2d::kurbo::{BezPath, Stroke};
    use d3rs::vello2d::peniko::{Brush, Color as PenikoColor};

    const COLOR_BINS: usize = 256;

    let center_x = f64::from(chart_size) / 2.0;
    let center_y = f64::from(chart_size) / 2.0;
    let outer_radius = (f64::from(chart_size) / 2.0) - 80.0;
    let log_freq_min = freq_min.ln();
    let log_freq_max = freq_max.ln();
    let color_scale = colormap.color_scale();

    // Published pictures use the fixed Python contour scale (-30..+3 dB) so
    // globes are comparable across speakers; interactive view keeps the
    // data-driven range.
    let (spl_min, spl_max) = if chart_only {
        (-30.0, 3.0)
    } else {
        (
            contour_data.spl.iter().copied().fold(f64::INFINITY, f64::min),
            contour_data
                .spl
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let spl_range = (spl_max - spl_min).max(1.0);

    let (angular_resolution, radial_resolution) = if chart_only {
        (180_usize, 110_usize) // 2° steps, fine radial rings
    } else {
        (72_usize, 50_usize) // 5° steps
    };

    let angle_min_data = contour_data.angles.first().copied().unwrap_or(-180.0);
    let angle_max_data = contour_data.angles.last().copied().unwrap_or(180.0);
    let log_freqs: Vec<f64> = contour_data.freq.iter().map(|f| f.ln()).collect();
    let w = contour_data.freq_count;
    let h_angles = contour_data.angle_count;

    struct RadialSample {
        flo: usize,
        fhi: usize,
        tf: f64,
        r_inner: f64,
        r_outer: f64,
    }

    struct AngularSample {
        alo: usize,
        ahi: usize,
        ta: f64,
        cos1: f64,
        sin1: f64,
        cos2: f64,
        sin2: f64,
    }

    let radial_lut: Vec<RadialSample> = (0..radial_resolution)
        .map(|r_idx| {
            let r_t = r_idx as f64 / radial_resolution as f64;
            let r_t_next = (r_idx + 1) as f64 / radial_resolution as f64;
            let log_freq = log_freq_min + r_t * (log_freq_max - log_freq_min);
            let (flo, tf) = axis_bracket(&log_freqs, log_freq);
            let fhi = (flo + 1).min(w.saturating_sub(1));
            let r_inner = r_t * outer_radius;
            let r_outer = r_t_next * outer_radius + 1.0;
            RadialSample {
                flo,
                fhi,
                tf,
                r_inner,
                r_outer,
            }
        })
        .collect();

    let angular_lut: Vec<AngularSample> = (0..angular_resolution)
        .map(|a_idx| {
            let angle_t = a_idx as f64 / angular_resolution as f64;
            let angle_t_next = (a_idx + 1) as f64 / angular_resolution as f64;
            let angle = angle_min_data + angle_t * (angle_max_data - angle_min_data);
            let (alo, ta) = axis_bracket(&contour_data.angles, angle);
            let ahi = (alo + 1).min(h_angles.saturating_sub(1));
            let theta_step = (angle_t_next - angle_t) * 360.0;
            let theta1 = (angle_t * 360.0 - 90.0).to_radians();
            let theta2 = (angle_t_next * 360.0 - 90.0 + theta_step * 0.2).to_radians();
            let (sin1, cos1) = theta1.sin_cos();
            let (sin2, cos2) = theta2.sin_cos();
            AngularSample {
                alo,
                ahi,
                ta,
                cos1,
                sin1,
                cos2,
                sin2,
            }
        })
        .collect();

    let palette: [PenikoColor; COLOR_BINS] = std::array::from_fn(|b| {
        let rgba = color_scale(b as f64 / (COLOR_BINS - 1) as f64).to_rgba();
        PenikoColor::new([rgba.r, rgba.g, rgba.b, rgba.a])
    });

    let mut bin_paths: Vec<BezPath> = (0..COLOR_BINS).map(|_| BezPath::new()).collect();
    let spl_slice = contour_data.spl.as_slice();
    let at = |a: usize, f: usize| spl_slice.get(a * w + f).copied().unwrap_or(0.0);

    for r in &radial_lut {
        for a in &angular_lut {
            let top = at(a.alo, r.flo) + (at(a.alo, r.fhi) - at(a.alo, r.flo)) * r.tf;
            let bottom = at(a.ahi, r.flo) + (at(a.ahi, r.fhi) - at(a.ahi, r.flo)) * r.tf;
            let spl = top + (bottom - top) * a.ta;
            let color_t = ((spl - spl_min) / spl_range).clamp(0.0, 1.0);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "color_t is clamped to [0.0, 1.0]"
            )]
            let bin = ((color_t * (COLOR_BINS - 1) as f64).round() as usize).min(COLOR_BINS - 1);
            let path = &mut bin_paths[bin];
            path.move_to((center_x + r.r_inner * a.cos1, center_y + r.r_inner * a.sin1));
            path.line_to((center_x + r.r_outer * a.cos1, center_y + r.r_outer * a.sin1));
            path.line_to((center_x + r.r_outer * a.cos2, center_y + r.r_outer * a.sin2));
            path.line_to((center_x + r.r_inner * a.cos2, center_y + r.r_inner * a.sin2));
            path.close_path();
        }
    }

    let mut scene = d3rs::vello2d::ChartScene::new();
    for (bin, path) in bin_paths.into_iter().enumerate() {
        if !path.elements().is_empty() {
            scene.fill_path(path, Brush::Solid(palette[bin]));
        }
    }

    // Batch grid circles + 12 radial rays into one stroked BezPath.
    let mut grid_path = BezPath::new();
    let grid_frequencies = [100.0_f64, 1000.0, 10000.0];
    for freq in grid_frequencies {
        if freq >= freq_min && freq <= freq_max {
            let t = (freq.ln() - log_freq_min) / (log_freq_max - log_freq_min);
            let r = t * outer_radius;
            let num_segments = 72_usize;
            for i in 0..=num_segments {
                let theta = (i as f64 / num_segments as f64) * std::f64::consts::TAU;
                let (sin_t, cos_t) = theta.sin_cos();
                let pt = (center_x + r * cos_t, center_y + r * sin_t);
                if i == 0 {
                    grid_path.move_to(pt);
                } else {
                    grid_path.line_to(pt);
                }
            }
        }
    }
    for i in 0..12_u32 {
        let angle = (f64::from(i) * 30.0).to_radians();
        let (sin_a, cos_a) = angle.sin_cos();
        grid_path.move_to((center_x, center_y));
        grid_path.line_to((center_x + outer_radius * cos_a, center_y + outer_radius * sin_a));
    }
    if !grid_path.elements().is_empty() {
        let grid_brush = Brush::Solid(PenikoColor::new([
            grid_rgba.r,
            grid_rgba.g,
            grid_rgba.b,
            grid_rgba.a,
        ]));
        scene.stroke_path(grid_path, Stroke::new(1.0), grid_brush);
    }

    (scene, spl_min, spl_max)
}

impl SpinoramaApp {
    /// Render polar contour plot - contour in polar coordinates (r=frequency, θ=angle)
    fn render_polar_contour_plot(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        let s = self.font_scale();
        let Some(ref contour_data) = self.contour_data else {
            return div().flex().items_center().justify_center().h_full().child(
                div()
                    .text_size(px(ds.typography.base_size * s))
                    .text_color(theme.text_secondary)
                    .child("No contour data available for this speaker."),
            );
        };

        let chart_size = if self.chart_only {
            self.content_width.min(self.content_height * 0.86)
        } else {
            self.content_width.min(self.content_height * 0.7).min(700.0)
        };
        let center_x = chart_size / 2.0;
        let center_y = chart_size / 2.0;
        let outer_radius = (chart_size / 2.0) - 80.0;

        // Frequency range (logarithmic radial axis)
        let freq_min = self.polar_contour_freq_range.0.max(20.0);
        let freq_max = self.polar_contour_freq_range.1.min(20000.0);
        let log_freq_min = freq_min.ln();
        let log_freq_max = freq_max.ln();

        // Color scale
        let color_scale = self.contour_colormap.color_scale();
        let grid_rgba = theme.border;
        let cache_key_struct = PolarContourCacheKey {
            data_revision: self.contour_data_revision,
            freq_min_bits: freq_min.to_bits(),
            freq_max_bits: freq_max.to_bits(),
            colormap: self.contour_colormap,
            chart_only: self.chart_only,
            chart_size_bits: chart_size.to_bits(),
            grid_color_bits: [
                grid_rgba.r.to_bits(),
                grid_rgba.g.to_bits(),
                grid_rgba.b.to_bits(),
                grid_rgba.a.to_bits(),
            ],
        };

        // Memoize the Vello ChartScene and SPL bounds by data revision, freq
        // range, colormap, chart mode, dimensions, and theme grid color.
        let (cached_scene, scene_cache_key, spl_min, spl_max) = {
            let cached = self.polar_contour_cache.borrow();
            if let Some(entry) = cached.as_ref().filter(|entry| entry.key == cache_key_struct) {
                (
                    Arc::clone(&entry.scene),
                    entry.scene_cache_key,
                    entry.spl_min,
                    entry.spl_max,
                )
            } else {
                drop(cached);
                let (scene, spl_min, spl_max) = build_polar_contour_scene(
                    contour_data,
                    freq_min,
                    freq_max,
                    self.contour_colormap,
                    self.chart_only,
                    chart_size,
                    grid_rgba,
                );
                let scene = Arc::new(scene);
                let scene_cache_key = polar_contour_scene_cache_key(&cache_key_struct);
                *self.polar_contour_cache.borrow_mut() = Some(PolarContourCache {
                    key: cache_key_struct,
                    scene_cache_key,
                    spl_min,
                    spl_max,
                    scene: Arc::clone(&scene),
                });
                (scene, scene_cache_key, spl_min, spl_max)
            }
        };
        let spl_range = (spl_max - spl_min).max(1.0);
        let angle_min_data = contour_data.angles.first().copied().unwrap_or(-180.0);
        let angle_max_data = contour_data.angles.last().copied().unwrap_or(180.0);
        let grid_frequencies = [100.0_f64, 1000.0, 10000.0];

        // Retained Vello-backed polar contour plot with stable ElementId & SceneCacheKey.
        let polar_canvas = div()
            .relative()
            .w(px(chart_size))
            .h(px(chart_size))
            .child(
                d3rs::vello2d::VelloChartElement::with_builder(move |_w, _h| (*cached_scene).clone())
                    .id("polar-contour-vello")
                    .cache_key(scene_cache_key)
                    .absolute(),
            );

        // Frequency labels using render_glyph_text
        let font_config = GlyphTextConfig::horizontal((10.0 * s).round(), Hsla::from(theme.text_primary));
        let freq_labels = div().absolute().inset_0().children(
            grid_frequencies
                .iter()
                .filter(|&&f| f >= freq_min && f <= freq_max)
                .map(|&freq| {
                    let t = (freq.ln() - log_freq_min) / (log_freq_max - log_freq_min);
                    let r = (t * f64::from(outer_radius)) as f32;
                    let x = center_x;
                    let y = center_y - r - 8.0;

                    div()
                        .absolute()
                        .left(px(x - 15.0))
                        .top(px(y))
                        .child(render_glyph_text(&format_frequency(freq), &font_config))
                }),
        );

        // Angle labels
        let angle_font_config = GlyphTextConfig::horizontal((10.0 * s).round(), Hsla::from(theme.text_primary));
        let angle_labels = div().absolute().inset_0().children((0..12).map(|i| {
            let angle_deg = f64::from(i) * 30.0;
            let angle_rad = (angle_deg - 90.0).to_radians();
            let label_radius = outer_radius + 25.0;
            let x = center_x + label_radius * angle_rad.cos() as f32;
            let y = center_y + label_radius * angle_rad.sin() as f32;

            // Map display angle to data angle convention
            let display_angle =
                angle_min_data + (angle_deg / 360.0) * (angle_max_data - angle_min_data);

            div()
                .absolute()
                .left(px(x - 15.0))
                .top(px(y - 6.0))
                .child(render_glyph_text(
                    &format!("{display_angle:.0}°"),
                    &angle_font_config,
                ))
        }));

        // Colorbar using div elements
        let colorbar_height = if self.chart_only { chart_size * 0.45 } else { 200.0_f32 };
        let colorbar_width = 20.0_f32;
        let num_color_steps = 20;

        let colorbar = div()
            .flex()
            .flex_col()
            .children((0..num_color_steps).map(|i| {
                let t = f64::from(i) / f64::from(num_color_steps);
                let color = color_scale(1.0 - t); // Invert so high values at top
                let h = colorbar_height / num_color_steps as f32;

                div().w(px(colorbar_width)).h(px(h)).bg(color.to_rgba())
            }));

        // Colorbar labels
        let colorbar_label_font = GlyphTextConfig::horizontal((10.0 * s).round(), Hsla::from(theme.text_primary));
        let colorbar_labels = div()
            .flex()
            .flex_col()
            .justify_between()
            .h(px(colorbar_height))
            .children([1.0, 0.5, 0.0].iter().map(|&t| {
                let spl_val = spl_min + t * spl_range;
                div().child(render_glyph_text(
                    &format!("{spl_val:.0} dB"),
                    &colorbar_label_font,
                ))
            }));

        // Colormap selector
        let colormaps = [
            (Colormap::Viridis, "Viridis"),
            (Colormap::Plasma, "Plasma"),
            (Colormap::Magma, "Magma"),
            (Colormap::Inferno, "Inferno"),
            (Colormap::Heat, "Heat"),
            (Colormap::Coolwarm, "Coolwarm"),
        ];

        let colormap_selector =
            div()
                .flex()
                .flex_row()
                .gap(px(ds.spacing.control_gap))
                .children(colormaps.iter().enumerate().map(|(i, &(cmap, label))| {
                    div()
                        .id(ElementId::NamedInteger(
                            "polar-contour-colormap".into(),
                            i as u64,
                        ))
                        .px(px(ds.spacing.control_padding_x))
                        .py(px(ds.spacing.control_padding_y * 0.5))
                        .rounded(px(ds.corners.sm))
                        .cursor_pointer()
                        .when(self.contour_colormap == cmap, |el| {
                            el.bg(theme.accent).text_color(theme.text_on_accent)
                        })
                        .when(self.contour_colormap != cmap, |el| {
                            el.bg(theme.muted).text_color(theme.text_secondary)
                        })
                        .child(label)
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.contour_colormap = cmap;
                            cx.notify();
                        }))
                }));

        // Headless (chart-only) pictures carry the payload title and
        // no interactive controls.
        if self.chart_only {
            return div()
                .flex()
                .flex_col()
                .gap(px(ds.spacing.section_gap))
                .child(
                    div()
                        .text_size(px(ds.typography.large_size * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(self.title_override.clone().unwrap_or_default()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_center()
                        .gap(px(ds.spacing.section_gap * 2.0))
                        .child(
                            div()
                                .relative()
                                .w(px(chart_size))
                                .h(px(chart_size))
                                .child(polar_canvas)
                                .child(freq_labels)
                                .child(angle_labels),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(ds.spacing.control_gap))
                                .child(div().text_size(px(ds.typography.small_size * s)).text_color(theme.text_secondary).child("SPL (dB)"))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(ds.spacing.control_gap))
                                        .child(colorbar)
                                        .child(colorbar_labels),
                                ),
                        ),
                );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.section_gap * 1.5))
            .child(
                div()
                    .text_size(px(ds.typography.large_size * s))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(format!(
                        "Polar Contour - {}",
                        self.selected_speaker.as_deref().unwrap_or("Unknown")
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(ds.spacing.section_gap))
                    .items_center()
                    .child(div().text_size(px(ds.typography.small_size * s)).text_color(theme.text_secondary).child("Colormap:"))
                    .child(colormap_selector),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_center()
                    .gap(px(ds.spacing.section_gap * 2.0))
                    .child(
                        div()
                            .relative()
                            .w(px(chart_size))
                            .h(px(chart_size))
                            .child(polar_canvas)
                            .child(freq_labels)
                            .child(angle_labels),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(ds.spacing.control_gap))
                            .child(div().text_size(px(ds.typography.small_size * s)).text_color(theme.text_secondary).child("SPL (dB)"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(ds.spacing.control_gap))
                                    .child(colorbar)
                                    .child(colorbar_labels),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_center()
                    .gap(px(ds.spacing.section_gap))
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * s))
                            .text_color(theme.text_secondary)
                            .child("Radial: Frequency (log scale)"),
                    )
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * s))
                            .text_color(theme.text_secondary)
                            .child("Angular: Angle (degrees)"),
                    )
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * s))
                            .text_color(theme.text_secondary)
                            .child("Color: SPL (dB)"),
                    ),
            )
    }
}

#[cfg(test)]
mod polar_contour_vello_tests {
    use super::{
        Colormap, ContourPlotData, PolarContourCacheKey, Rgba, build_polar_contour_scene,
        polar_contour_scene_cache_key,
    };

    #[test]
    fn polar_contour_scene_batches_wedges_by_color_bin_and_grid() {
        let freq = vec![20.0, 200.0, 2000.0, 20000.0];
        let angles = vec![-180.0, -90.0, 0.0, 90.0, 180.0];
        let mut spl = Vec::with_capacity(freq.len() * angles.len());
        for a in 0..angles.len() {
            for f in 0..freq.len() {
                spl.push(-25.0 + (a as f64) * 3.0 + (f as f64) * 4.0);
            }
        }
        let data = ContourPlotData {
            freq_count: freq.len(),
            angle_count: angles.len(),
            freq,
            angles,
            spl,
        };
        let grid = Rgba {
            r: 0.5,
            g: 0.5,
            b: 0.5,
            a: 1.0,
        };
        let (scene, spl_min, spl_max) =
            build_polar_contour_scene(&data, 20.0, 20000.0, Colormap::Viridis, true, 600.0, grid);
        assert_eq!((spl_min, spl_max), (-30.0, 3.0));
        // 19,800 quads in chart_only mode are batched into <= 256 filled color
        // paths plus 1 combined grid stroke path.
        assert!(!scene.is_empty());
        assert!(
            scene.len() <= 257,
            "expected <= 257 batched draw commands, got {}",
            scene.len()
        );
        let stroke_cmds = scene
            .commands()
            .iter()
            .filter(|cmd| matches!(cmd, d3rs::vello2d::ChartCmd::Stroke { .. }))
            .count();
        assert_eq!(stroke_cmds, 1);
    }

    #[test]
    fn polar_contour_cache_key_tracks_revision_freq_colormap_and_dims() {
        let base = PolarContourCacheKey {
            data_revision: 1,
            freq_min_bits: 20.0_f64.to_bits(),
            freq_max_bits: 20000.0_f64.to_bits(),
            colormap: Colormap::Viridis,
            chart_only: false,
            chart_size_bits: 600.0_f32.to_bits(),
            grid_color_bits: [0, 0, 0, 1.0_f32.to_bits()],
        };
        let k0 = polar_contour_scene_cache_key(&base);
        assert_eq!(k0, polar_contour_scene_cache_key(&base));

        let mut rev = base;
        rev.data_revision = 2;
        assert_ne!(k0, polar_contour_scene_cache_key(&rev));

        let mut cmap = base;
        cmap.colormap = Colormap::Plasma;
        assert_ne!(k0, polar_contour_scene_cache_key(&cmap));

        let mut size = base;
        size.chart_size_bits = 700.0_f32.to_bits();
        assert_ne!(k0, polar_contour_scene_cache_key(&size));
    }
}
