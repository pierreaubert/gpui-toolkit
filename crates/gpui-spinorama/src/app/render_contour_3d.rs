impl SpinoramaApp {
    /// Render 3D surface plot - SPL as a function of frequency and angle
    fn render_surface_3d_plot(&mut self, cx: &mut Context<Self>) -> Div {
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

        let colormap = self.contour_colormap.surface_colormap();

        let bg = theme.surface;
        let config_key = Surface3DConfigKey {
            colormap: self.contour_colormap,
            wireframe: self.surface_wireframe,
            background_rgb_bits: [bg.r.to_bits(), bg.g.to_bits(), bg.b.to_bits()],
            opacity_bits: self.surface_opacity.to_bits(),
            isolines: self.surface_isolines,
            show_grid: self.surface_show_grid,
            chart_only: self.chart_only,
            azimuth_bits: self.surface_rotation_azimuth.to_bits(),
            elevation_bits: self.surface_rotation_elevation.to_bits(),
            spherical: false,
        };
        let build_config = || {
            Surface3DConfig::new()
                .colormap(colormap)
                .wireframe(self.surface_wireframe)
                .background_color(bg.r, bg.g, bg.b)
                .opacity(self.surface_opacity)
                .isolines(self.surface_isolines)
                .show_grid(self.surface_show_grid)
                .plot_type(SurfacePlotType::Cartesian)
                .camera_position(
                    // Published pictures sit further back so the whole
                    // surface (incl. the low front edge) fits the frame
                    // instead of being truncated at the bottom.
                    if self.chart_only { 7.8 } else { 5.0 },
                    self.surface_rotation_azimuth,
                    self.surface_rotation_elevation,
                )
        };

        // The camera lives in the shared state (config distance only
        // seeds new elements); published pictures pull it back so
        // the front edge of the surface fits the frame.
        if self.chart_only {
            let mut state = self.surface_state.borrow_mut();
            state.controls.distance = 5.4;
            state.update_camera();
        }

        // Gate Surface3DData::from_grid and Surface3DElement::set_config behind
        // revision + config-key checks so interactive camera orbits do not
        // rebuild the 3D grid or clear the element's geometry_cache every frame.
        let surface_element = if let Some(element) = self.surface_element.as_mut()
            && self.surface_data_revision == self.contour_data_revision
        {
            if self.surface_config_key != Some(config_key) {
                element.set_config(build_config());
                self.surface_config_key = Some(config_key);
            }
            element.clone()
        } else {
            let freq_values = contour_data.freq.clone();
            let angle_values = contour_data.angles.clone();
            let spl_values = &contour_data.spl;
            let freq_count = contour_data.freq_count;
            let angle_count = contour_data.angle_count;

            // Reshape SPL values into 2D grid [angle][freq]
            let mut z_values = Vec::with_capacity(angle_count);
            for i in 0..angle_count {
                let start = i * freq_count;
                let end = start + freq_count;
                if end <= spl_values.len() {
                    z_values.push(
                        spl_values[start..end]
                            .iter()
                            .map(|value| value.clamp(CONTOUR_SPL_RANGE.0, CONTOUR_SPL_RANGE.1))
                            .collect(),
                    );
                } else {
                    z_values.push(vec![0.0; freq_count]);
                }
            }

            let surface_data = Surface3DData::from_grid(freq_values, angle_values, z_values)
                .with_log_x(true)
                .with_x_label("Frequency (Hz)")
                .with_x_range(100.0, 20000.0)
                .with_x_ticks(vec![
                    100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0,
                ])
                .with_y_label("Angle (deg)")
                .with_y_ticks(vec![
                    -180.0, -120.0, -60.0, 0.0, 60.0, 120.0, 180.0,
                ])
                .with_z_label("SPL (dB)")
                .with_z_range(CONTOUR_SPL_RANGE.0, CONTOUR_SPL_RANGE.1)
                .with_z_ticks(vec![-30.0, -20.0, -10.0, 0.0, 3.0]);

            let config = build_config();
            let element = if let Some(element) = self.surface_element.as_mut() {
                element.set_data(surface_data);
                if self.surface_config_key != Some(config_key) {
                    element.set_config(config);
                }
                element.clone()
            } else {
                let element = Surface3DElement::new(surface_data, config)
                    .with_state(self.surface_state.clone());
                self.surface_element = Some(element.clone());
                element
            };
            self.surface_data_revision = self.contour_data_revision;
            self.surface_config_key = Some(config_key);
            element
        };

        // Colormap selector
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

        // Wireframe toggle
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

        // Isolines toggle
        let isolines_toggle = div()
            .id("surface-isolines-toggle-3d")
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

        // Grid toggle
        let grid_toggle = div()
            .id("surface-grid-toggle-3d")
            .px(px(ds.spacing.control_padding_x))
            .py(px(ds.spacing.control_padding_y * 0.5))
            .rounded(px(ds.corners.sm))
            .cursor_pointer()
            .text_size(px(ds.typography.small_size * s))
            .bg(if self.surface_show_grid {
                theme.accent
            } else {
                theme.muted
            })
            .text_color(if self.surface_show_grid {
                theme.text_on_accent
            } else {
                theme.text_secondary
            })
            .child("Grid")
            .on_click(cx.listener(|this, _, _window, cx| {
                this.surface_show_grid = !this.surface_show_grid;
                cx.notify();
            }));

        // Opacity slider using gpui-ui-kit Slider
        let entity = cx.entity().clone();
        let opacity_slider = gpui_ui_kit::Slider::new("opacity-slider-3d")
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

        // Interactive container for the 3D view — fills remaining space
        let surface_view = div()
            .id("surface-3d-view")
            .flex_1()
            .w_full()
            .bg(theme.surface)
            .child(surface_element)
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
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                let mut state = this.surface_state.borrow_mut();
                let delta = match event.delta {
                    ScrollDelta::Lines(lines) => lines.y * 0.5,
                    ScrollDelta::Pixels(pixels) => {
                        let py: f32 = pixels.y.into();
                        py * 0.01
                    }
                };
                state.controls.zoom(delta);
                state.update_camera();
                cx.notify();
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
                        "3D Surface - {}",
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
                    .child(div().text_size(px(ds.typography.small_size * s)).text_color(theme.text_secondary).child("Colormap:"))
                    .child(colormap_selector)
                    .child(wireframe_toggle)
                    .child(isolines_toggle)
                    .child(grid_toggle)
                    .child(opacity_slider),
            )
            .child(surface_view)

    }
}
