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

        // Published pictures use the fixed Python contour scale
        // (-30..+3 dB) so globes are comparable across speakers;
        // the interactive view keeps the data-driven range.
        let (spl_min, spl_max) = if self.chart_only {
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

        // Generate polar heatmap data - store wedge geometry and colors
        let (angular_resolution, radial_resolution) = if self.chart_only {
            (180_usize, 110_usize) // 2° steps, fine radial rings
        } else {
            (72_usize, 50_usize) // 5° steps
        };

        // Precompute 1D radial & angular brackets + trig once, and batch wedge quads
        // by quantized color bin (<= 256 batched PathBuilder draws instead of 19,800).
        const COLOR_BINS: usize = 256;

        let angle_min_data = contour_data.angles.first().copied().unwrap_or(-180.0);
        let angle_max_data = contour_data.angles.last().copied().unwrap_or(180.0);
        let log_freqs: Vec<f64> = contour_data.freq.iter().map(|f| f.ln()).collect();
        let w = contour_data.freq_count;
        let h_angles = contour_data.angle_count;

        struct RadialSample {
            flo: usize,
            fhi: usize,
            tf: f64,
            r_inner: f32,
            r_outer: f32,
        }

        struct AngularSample {
            alo: usize,
            ahi: usize,
            ta: f64,
            cos1: f32,
            sin1: f32,
            cos2: f32,
            sin2: f32,
        }

        let radial_lut: Vec<RadialSample> = (0..radial_resolution)
            .map(|r_idx| {
                let r_t = r_idx as f64 / radial_resolution as f64;
                let r_t_next = (r_idx + 1) as f64 / radial_resolution as f64;
                let log_freq = log_freq_min + r_t * (log_freq_max - log_freq_min);
                let (flo, tf) = axis_bracket(&log_freqs, log_freq);
                let fhi = (flo + 1).min(w.saturating_sub(1));
                let r_inner = (r_t * f64::from(outer_radius)) as f32;
                let r_outer = (r_t_next * f64::from(outer_radius)) as f32 + 1.0;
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
                let theta1 = ((angle_t * 360.0 - 90.0).to_radians()) as f32;
                let theta2 =
                    ((angle_t_next * 360.0 - 90.0 + theta_step * 0.2).to_radians()) as f32;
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

        let palette: [Rgba; COLOR_BINS] = std::array::from_fn(|b| {
            color_scale(b as f64 / (COLOR_BINS - 1) as f64).to_rgba()
        });
        let mut bins: Vec<Vec<[f32; 8]>> = (0..COLOR_BINS).map(|_| Vec::new()).collect();
        let spl_slice = contour_data.spl.as_slice();
        let at = |a: usize, f: usize| spl_slice.get(a * w + f).copied().unwrap_or(0.0);

        for r in &radial_lut {
            for a in &angular_lut {
                let top = at(a.alo, r.flo) + (at(a.alo, r.fhi) - at(a.alo, r.flo)) * r.tf;
                let bottom = at(a.ahi, r.flo) + (at(a.ahi, r.fhi) - at(a.ahi, r.flo)) * r.tf;
                let spl = top + (bottom - top) * a.ta;
                let color_t = ((spl - spl_min) / spl_range).clamp(0.0, 1.0);
                let bin = ((color_t * (COLOR_BINS - 1) as f64).round() as usize)
                    .min(COLOR_BINS - 1);
                bins[bin].push([
                    r.r_inner * a.cos1,
                    r.r_inner * a.sin1,
                    r.r_outer * a.cos1,
                    r.r_outer * a.sin1,
                    r.r_outer * a.cos2,
                    r.r_outer * a.sin2,
                    r.r_inner * a.cos2,
                    r.r_inner * a.sin2,
                ]);
            }
        }

        let wedge_batches: Arc<[(Rgba, Vec<[f32; 8]>)]> = bins
            .into_iter()
            .enumerate()
            .filter_map(|(b, quads)| (!quads.is_empty()).then_some((palette[b], quads)))
            .collect::<Vec<_>>()
            .into();

        // Grid frequencies for overlay
        let grid_frequencies = [100.0_f64, 1000.0, 10000.0];
        let grid_radii: Arc<[f32]> = grid_frequencies
            .iter()
            .filter(|&&f| f >= freq_min && f <= freq_max)
            .map(|&f| {
                let t = (f.ln() - log_freq_min) / (log_freq_max - log_freq_min);
                (t * f64::from(outer_radius)) as f32
            })
            .collect::<Vec<_>>()
            .into();

        let grid_angles: Arc<[f32]> = (0..12)
            .map(|i| ((f64::from(i) * 30.0).to_radians()) as f32)
            .collect::<Vec<_>>()
            .into();

        // Canvas-based polar contour plot
        let polar_canvas = canvas(
            move |_bounds, _window, _cx| {
                (
                    Arc::clone(&wedge_batches),
                    Arc::clone(&grid_radii),
                    Arc::clone(&grid_angles),
                    center_x,
                    center_y,
                    outer_radius,
                )
            },
            move |bounds, (batches, radii, angles, cx_f, cy_f, outer_r), window, cx| {
                let theme = cx.theme();
                let grid_color = Hsla::from(theme.border);
                let cx_abs = f32::from(bounds.origin.x) + cx_f;
                let cy_abs = f32::from(bounds.origin.y) + cy_f;

                // Draw batched wedges (one filled path per quantized color bin)
                for (color, quads) in batches.iter() {
                    let mut builder = PathBuilder::fill();
                    for q in quads {
                        builder.move_to(point(px(cx_abs + q[0]), px(cy_abs + q[1])));
                        builder.line_to(point(px(cx_abs + q[2]), px(cy_abs + q[3])));
                        builder.line_to(point(px(cx_abs + q[4]), px(cy_abs + q[5])));
                        builder.line_to(point(px(cx_abs + q[6]), px(cy_abs + q[7])));
                        builder.line_to(point(px(cx_abs + q[0]), px(cy_abs + q[1])));
                    }
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, *color);
                    }
                }

                // Draw grid circles
                for &r in radii.iter() {
                    let num_segments = 72;
                    let mut builder = PathBuilder::stroke(px(1.0));
                    for i in 0..=num_segments {
                        let theta = (i as f32 / num_segments as f32) * std::f32::consts::TAU;
                        let x = cx_abs + r * theta.cos();
                        let y = cy_abs + r * theta.sin();
                        if i == 0 {
                            builder.move_to(point(px(x), px(y)));
                        } else {
                            builder.line_to(point(px(x), px(y)));
                        }
                    }
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, grid_color);
                    }
                }

                // Draw grid rays
                for &angle in angles.iter() {
                    let mut builder = PathBuilder::stroke(px(1.0));
                    let x2 = cx_abs + outer_r * angle.cos();
                    let y2 = cy_abs + outer_r * angle.sin();
                    builder.move_to(point(px(cx_abs), px(cy_abs)));
                    builder.line_to(point(px(x2), px(y2)));
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, grid_color);
                    }
                }
            },
        )
        .w(px(chart_size))
        .h(px(chart_size));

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
