use super::super::{CONTOUR_SPL_RANGE, SpinoramaApp, Surface3DConfigKey};
use crate::api::DirectivityData;
use crate::types::Colormap;
use d3rs::gpu3d::{
    Surface3DConfig, Surface3DElement, SurfaceData as Surface3DData,
    SurfacePlotType,
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_design::DesignExt;
use gpui_ui_kit::Slider;
use gpui_ui_kit::theme::ThemeExt;

impl SpinoramaApp {
    /// Interpolate SPL at a given frequency from a directivity curve.
    /// Uses binary search (`partition_point`) with logarithmic frequency interpolation
    /// when `f0 > 0.0`.
    pub(super) fn interpolate_spl_at_freq(freq: &[f64], spl: &[f64], target_freq: f64) -> f64 {
        let n = freq.len().min(spl.len());
        if n == 0 {
            return 0.0;
        }
        if n == 1 || target_freq <= freq[0] {
            return spl[0];
        }
        if target_freq >= freq[n - 1] {
            return spl[n - 1];
        }

        let hi = freq[..n].partition_point(|&f| f < target_freq);
        if hi < n && freq[hi] == target_freq {
            return spl[hi];
        }
        let lo = hi.saturating_sub(1).min(n - 2);
        let f0 = freq[lo];
        let f1 = freq[lo + 1];
        let t = if f0 > 0.0 && f1 > f0 && target_freq > 0.0 {
            ((target_freq.ln() - f0.ln()) / (f1.ln() - f0.ln())).clamp(0.0, 1.0)
        } else {
            let span = f1 - f0;
            if span == 0.0 {
                0.0
            } else {
                ((target_freq - f0) / span).clamp(0.0, 1.0)
            }
        };
        spl[lo] * (1.0 - t) + spl[lo + 1] * t
    }

    /// Precompute a sorted `(angle, spl)` 1D profile at `target_freq`.
    fn build_angle_profile(
        curves: &[crate::api::DirectivityCurve],
        target_freq: f64,
    ) -> Vec<(f64, f64)> {
        let mut angle_spl: Vec<(f64, f64)> = curves
            .iter()
            .map(|c| {
                let spl = Self::interpolate_spl_at_freq(
                    c.freq.as_slice().unwrap_or(&[]),
                    c.spl.as_slice().unwrap_or(&[]),
                    target_freq,
                );
                (c.angle, spl)
            })
            .collect();
        angle_spl.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        angle_spl
    }

    /// Interpolate SPL at `angle` from a sorted `(angle, spl)` profile using binary search.
    fn sample_angle_profile(angle_spl: &[(f64, f64)], angle: f64) -> f64 {
        if angle_spl.is_empty() {
            return 0.0;
        }
        let n = angle_spl.len();
        if n == 1 || angle <= angle_spl[0].0 {
            return angle_spl[0].1;
        }
        if angle >= angle_spl[n - 1].0 {
            return angle_spl[n - 1].1;
        }
        let hi = angle_spl.partition_point(|&(a, _)| a < angle);
        if hi < n && angle_spl[hi].0 == angle {
            return angle_spl[hi].1;
        }
        let lo = hi.saturating_sub(1).min(n - 2);
        let (a0, spl0) = angle_spl[lo];
        let (a1, spl1) = angle_spl[lo + 1];
        let span = a1 - a0;
        let t = if span == 0.0 {
            0.0
        } else {
            ((angle - a0) / span).clamp(0.0, 1.0)
        };
        spl0 * (1.0 - t) + spl1 * t
    }

    /// Get SPL at a given angle from directivity curves at a specific frequency.
    /// Interpolates between measured angles.
    #[allow(dead_code)]
    pub(super) fn get_spl_at_angle(
        curves: &[crate::api::DirectivityCurve],
        angle: f64,
        target_freq: f64,
    ) -> f64 {
        let profile = Self::build_angle_profile(curves, target_freq);
        Self::sample_angle_profile(&profile, angle)
    }

    /// Interpolate SPL for a point (`h_angle`, `v_angle`) on the sphere.
    #[allow(dead_code)]
    pub(super) fn interpolate_sphere_spl(
        directivity: &DirectivityData,
        h_angle: f64,
        v_angle: f64,
        target_freq: f64,
    ) -> f64 {
        let spl_h = Self::get_spl_at_angle(&directivity.horizontal, h_angle, target_freq);
        let spl_v = Self::get_spl_at_angle(&directivity.vertical, v_angle, target_freq);
        let spl_00 = Self::get_spl_at_angle(&directivity.horizontal, 0.0, target_freq);
        spl_h + spl_v - spl_00
    }

    /// Render 3D Sphere plot - SPL of a single frequency mapped to color.
    /// Uses both horizontal and vertical directivity data to interpolate
    /// SPL values across the entire sphere.
    pub fn render_sphere_plot(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let ds = cx.design();
        let s = self.font_scale();
        let Some(ref directivity) = self.directivity_data else {
            return div().flex().items_center().justify_center().h_full().child(
                div()
                    .text_size(px(ds.typography.base_size * s))
                    .text_color(theme.text_secondary)
                    .child("No directivity data available for this speaker."),
            );
        };

        // Check we have both horizontal and vertical data
        if directivity.horizontal.is_empty() || directivity.vertical.is_empty() {
            return div().flex().items_center().justify_center().h_full().child(
                div()
                    .text_size(px(ds.typography.base_size * s))
                    .text_color(theme.text_secondary)
                    .child(
                        "Both horizontal and vertical directivity data required for sphere plot.",
                    ),
            );
        }

        // Borrow frequency values directly from the first horizontal curve
        // without allocating a Vec<f64> on every orbit frame.
        let freq_values: &[f64] = directivity.horizontal[0].freq.as_slice().unwrap_or(&[]);
        let freq_count = freq_values.len();

        if freq_count == 0 {
            return div().flex().items_center().justify_center().h_full().child(
                div()
                    .text_size(px(ds.typography.base_size * s))
                    .text_color(theme.text_secondary)
                    .child("No frequency data available."),
            );
        }

        // Ensure frequency index is valid
        if self.sphere_freq_idx >= freq_count {
            self.sphere_freq_idx = freq_count.saturating_sub(1);
        }
        let current_freq = freq_values[self.sphere_freq_idx];
        let freq_min = freq_values.first().copied().unwrap_or(20.0).max(1.0);
        let freq_max = freq_values.last().copied().unwrap_or(20000.0);

        // Get angle ranges from data without intermediate Vec allocations
        let h_min = directivity
            .horizontal
            .iter()
            .map(|c| c.angle)
            .fold(f64::INFINITY, f64::min);
        let h_max = directivity
            .horizontal
            .iter()
            .map(|c| c.angle)
            .fold(f64::NEG_INFINITY, f64::max);
        let v_min = directivity
            .vertical
            .iter()
            .map(|c| c.angle)
            .fold(f64::INFINITY, f64::min);
        let v_max = directivity
            .vertical
            .iter()
            .map(|c| c.angle)
            .fold(f64::NEG_INFINITY, f64::max);

        let colormap = self.contour_colormap.surface_colormap();

        let config_key = Surface3DConfigKey {
            colormap: self.contour_colormap,
            wireframe: self.surface_wireframe,
            background_rgb_bits: [
                theme.surface.r.to_bits(),
                theme.surface.g.to_bits(),
                theme.surface.b.to_bits(),
            ],
            opacity_bits: self.surface_opacity.to_bits(),
            isolines: self.surface_isolines,
            show_grid: false,
            chart_only: false,
            azimuth_bits: self.surface_rotation_azimuth.to_bits(),
            elevation_bits: self.surface_rotation_elevation.to_bits(),
            spherical: true,
        };
        let build_config = || {
            Surface3DConfig::new()
                .colormap(colormap)
                .wireframe(self.surface_wireframe)
                .background_color(theme.surface.r, theme.surface.g, theme.surface.b)
                .opacity(self.surface_opacity)
                .isolines(self.surface_isolines)
                .plot_type(SurfacePlotType::Spherical)
                .camera_position(
                    5.0,
                    self.surface_rotation_azimuth,
                    self.surface_rotation_elevation,
                )
        };

        let revision = (self.contour_data_revision, self.sphere_freq_idx);
        // Check revision and config_key BEFORE computing z_values or calling
        // set_config: camera drags skip both the 73x37 grid rebuild and the
        // geometry_cache invalidation inside Surface3DElement::set_config.
        let surface_element = if let Some(element) = self.sphere_element.as_mut()
            && self.sphere_data_revision == Some(revision)
        {
            if self.sphere_config_key != Some(config_key) {
                element.set_config(build_config());
                self.sphere_config_key = Some(config_key);
            }
            element.clone()
        } else {
                let h_steps = 73; // -180 to 180 in 5° steps
                let v_steps = 37; // -90 to 90 in 5° steps

                let h_values: Vec<f64> = (0..h_steps).map(|i| -180.0 + (i as f64) * 5.0).collect();
                let v_values: Vec<f64> =
                    (0..v_steps).map(|i| -90.0 + f64::from(i) * 5.0).collect();

                // Precompute 1D angle profiles and on-axis reference ONCE outside the 73x37 loop.
                let h_profile = Self::build_angle_profile(&directivity.horizontal, current_freq);
                let v_profile = Self::build_angle_profile(&directivity.vertical, current_freq);
                let spl_00 = Self::sample_angle_profile(&h_profile, 0.0);

                let h_spls: Vec<f64> = h_values
                    .iter()
                    .map(|&h| Self::sample_angle_profile(&h_profile, h.clamp(h_min, h_max)))
                    .collect();
                let v_spls: Vec<f64> = v_values
                    .iter()
                    .map(|&v| Self::sample_angle_profile(&v_profile, v.clamp(v_min, v_max)))
                    .collect();

                let mut z_values: Vec<Vec<f64>> = Vec::with_capacity(h_steps);
                for &spl_h in &h_spls {
                    let spl_column: Vec<f64> =
                        v_spls.iter().map(|&spl_v| spl_h + spl_v - spl_00).collect();
                    z_values.push(spl_column);
                }

                // Configure Surface Data
                // X axis = Elevation (v_angle), Y axis = Azimuth (h_angle)
                let surface_data = Surface3DData::from_grid(v_values, h_values, z_values)
                    .with_log_x(false)
                    .with_x_label("Elevation (°)")
                    .with_x_range(-90.0, 90.0)
                    .with_x_ticks(vec![-90.0, -45.0, 0.0, 45.0, 90.0])
                    .with_y_label("Azimuth (°)")
                    .with_y_range(-180.0, 180.0)
                    .with_y_ticks(vec![-180.0, -90.0, 0.0, 90.0, 180.0])
                    .with_z_label("SPL (dB)")
                    .with_z_range(CONTOUR_SPL_RANGE.0, CONTOUR_SPL_RANGE.1)
                    .with_z_ticks(vec![-30.0, -20.0, -10.0, 0.0, 3.0]);

                let config = build_config();
                let element = if let Some(element) = self.sphere_element.as_mut() {
                    element.set_data(surface_data);
                    if self.sphere_config_key != Some(config_key) {
                        element.set_config(config);
                    }
                    element.clone()
                } else {
                    let element = Surface3DElement::new(surface_data, config)
                        .with_state(self.surface_state.clone());
                    self.sphere_element = Some(element.clone());
                    element
                };
                self.sphere_data_revision = Some(revision);
                self.sphere_config_key = Some(config_key);
                element
            };

        // Colormap UI
        let colormaps = [
            (Colormap::Spinorama, "Spinorama"),
            (Colormap::Viridis, "Viridis"),
            (Colormap::Plasma, "Plasma"),
            (Colormap::Magma, "Magma"),
            (Colormap::Inferno, "Inferno"),
            (Colormap::Heat, "Heat"),
            (Colormap::Coolwarm, "Coolwarm"),
        ];

        let colormap_selector = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(ds.spacing.control_gap))
            .children(colormaps.iter().map(|&(cm, label)| {
                div()
                    .id(ElementId::Name(format!("cmap-{label}").into()))
                    .px(px(ds.spacing.control_padding_x))
                    .py(px(ds.spacing.control_padding_y * 0.5))
                    .rounded(px(ds.corners.sm))
                    .cursor_pointer()
                    .when(self.contour_colormap == cm, |el| {
                        el.bg(theme.accent).text_color(theme.text_on_accent)
                    })
                    .when(self.contour_colormap != cm, |el| {
                        el.bg(theme.muted).text_color(theme.text_secondary)
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.contour_colormap = cm;
                        cx.notify();
                    }))
            }));

        let wireframe_toggle = div()
            .id("surface-wireframe-toggle")
            .px(px(ds.spacing.control_padding_x))
            .py(px(ds.spacing.control_padding_y * 0.5))
            .rounded(px(ds.corners.sm))
            .cursor_pointer()
            .when(self.surface_wireframe, |el| {
                el.bg(theme.accent).text_color(theme.text_on_accent)
            })
            .when(!self.surface_wireframe, |el| {
                el.bg(theme.muted).text_color(theme.text_secondary)
            })
            .child("Wireframe")
            .on_click(cx.listener(|this, _, _window, cx| {
                this.surface_wireframe = !this.surface_wireframe;
                cx.notify();
            }));

        let isolines_toggle = div()
            .id("surface-isolines-toggle")
            .px(px(ds.spacing.control_padding_x))
            .py(px(ds.spacing.control_padding_y * 0.5))
            .rounded(px(ds.corners.sm))
            .cursor_pointer()
            .text_size(px(ds.typography.small_size * s))
            .bg(if self.surface_isolines {
                theme.accent
            } else {
                theme.muted
            })
            .text_color(if self.surface_isolines {
                theme.text_on_accent
            } else {
                theme.text_secondary
            })
            .child("Isolines")
            .on_click(cx.listener(|this, _, _window, cx| {
                this.surface_isolines = !this.surface_isolines;
                cx.notify();
            }));

        // Opacity slider
        let entity = cx.entity().clone();
        let opacity_slider = Slider::new("opacity-slider")
            .value(self.surface_opacity * 100.0)
            .min(0.0)
            .max(100.0)
            .step(5.0)
            .width(120.0)
            .label("Opacity")
            .show_value(true)
            .on_change(move |value, _window, cx| {
                entity.update(cx, |this, cx| {
                    this.surface_opacity = value / 100.0;
                    cx.notify();
                });
            });

        // Frequency slider - uses log scale to match audio perception
        // Slider value is log10(freq), mapped to nearest data index
        let log_min = freq_min.log10() as f32;
        let log_max = freq_max.log10() as f32;
        let current_log_freq = current_freq.log10() as f32;

        let entity_freq = cx.entity().clone();
        let freq_slider = Slider::new("freq-slider")
            .value(current_log_freq)
            .min(log_min)
            .max(log_max)
            .step(0.01) // Fine-grained log steps
            .width((self.content_width - 120.0).clamp(140.0, 400.0))
            .label("Frequency")
            .show_value(false)
            .on_change(move |log_value, _window, cx| {
                // Convert log value back to frequency
                let target_freq = 10.0_f64.powf(f64::from(log_value));
                entity_freq.update(cx, |this, cx| {
                    let nearest_idx = this
                        .directivity_data
                        .as_ref()
                        .and_then(|d| d.horizontal.first())
                        .and_then(|c| c.freq.as_slice())
                        .and_then(|freqs| {
                            freqs
                                .iter()
                                .enumerate()
                                .min_by(|(_, a), (_, b)| {
                                    let da = (*a - target_freq).abs();
                                    let db = (*b - target_freq).abs();
                                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .map(|(i, _)| i)
                        })
                        .unwrap_or(0);
                    if this.sphere_freq_idx != nearest_idx {
                        this.sphere_freq_idx = nearest_idx;
                        cx.notify();
                    }
                });
            });

        // Frequency display
        let freq_display_text = if current_freq >= 1000.0 {
            format!("{:.1} kHz", current_freq / 1000.0)
        } else {
            format!("{current_freq:.0} Hz")
        };

        // Frequency Overlay on the 3D view
        let freq_overlay = div()
            .absolute()
            .top(px(20.0))
            .right(px(20.0))
            .bg(theme.overlay_bg)
            .text_color(theme.text_on_accent)
            .px(px(ds.spacing.card_padding))
            .py(px(ds.spacing.control_padding_y))
            .rounded(px(ds.corners.md))
            .text_size(px(ds.typography.large_size * s))
            .font_weight(FontWeight::BOLD)
            .child(freq_display_text.clone());

        // Data range info
        let range_info = format!(
            "H: [{h_min:.0}°, {h_max:.0}°]  V: [{v_min:.0}°, {v_max:.0}°]  {freq_count} freq points"
        );

        // Interactive View — fills remaining space
        let surface_view = div()
            .id("sphere-3d-view")
            .flex_1()
            .w_full()
            .bg(theme.surface)
            .relative()
            .child(surface_element)
            .child(freq_overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _cx| {
                    let mut state = this.surface_state.borrow_mut();
                    state.dragging = true;
                    state.last_mouse = Some(event.position);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _cx| {
                    let mut state = this.surface_state.borrow_mut();
                    state.dragging = false;
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let mut state = this.surface_state.borrow_mut();
                if let Some(last) = state.last_mouse {
                    let delta_x: f32 = event.position.x.into();
                    let delta_y: f32 = event.position.y.into();
                    let last_x: f32 = last.x.into();
                    let last_y: f32 = last.y.into();
                    let dx = delta_x - last_x;
                    let dy = delta_y - last_y;

                    if state.dragging {
                        state.controls.rotate(dx, dy);
                        state.update_camera();
                        cx.notify();
                    }
                }
                if state.dragging {
                    state.last_mouse = Some(event.position);
                }
            }))
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| {
                let delta_y = match event.delta {
                    ScrollDelta::Lines(lines) => lines.y,
                    ScrollDelta::Pixels(pixels) => {
                        let py: f32 = pixels.y.into();
                        if py.abs() > 0.0 { py.signum() } else { 0.0 }
                    }
                };

                if delta_y != 0.0 {
                    let max_idx = freq_count.saturating_sub(1);
                    if delta_y > 0.0 && this.sphere_freq_idx < max_idx {
                        this.sphere_freq_idx += 1;
                    } else if delta_y < 0.0 && this.sphere_freq_idx > 0 {
                        this.sphere_freq_idx -= 1;
                    }
                    cx.notify();
                }
            }));

        // Headless (chart-only) pictures carry the payload title and
        // no interactive controls.
        if self.chart_only {
            return div()
                .size_full()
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
                .child(surface_view);
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(ds.spacing.control_gap))
            .child(
                div()
                    .text_size(px(ds.typography.large_size * s))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(format!(
                        "Sphere Plot - {}",
                        self.selected_speaker.as_deref().unwrap_or("Unknown")
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(ds.spacing.section_gap))
                    .items_center()
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * s))
                            .text_color(theme.text_secondary)
                            .child("Colormap:"),
                    )
                    .child(colormap_selector)
                    .child(wireframe_toggle)
                    .child(isolines_toggle)
                    .child(opacity_slider),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(ds.spacing.section_gap))
                    .items_center()
                    .child(
                        div()
                            .text_size(px(ds.typography.small_size * s))
                            .text_color(theme.text_secondary)
                            .child("Frequency:"),
                    )
                    .child(freq_slider)
                    .child(
                        div()
                            .min_w(px(80.0))
                            .text_size(px(ds.typography.base_size * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(freq_display_text),
                    ),
            )
            .child(
                div()
                    .text_size(px(ds.typography.small_size * 0.85 * s))
                    .text_color(theme.text_muted)
                    .child(range_info),
            )
            .child(surface_view)
    }
}
