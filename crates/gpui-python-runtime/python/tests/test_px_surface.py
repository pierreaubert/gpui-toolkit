import math
import unittest

from gpui_toolkit import accessibility, charts, meshplot, px


class PxSurfaceTests(unittest.TestCase):
    def test_chart_size_layout_dimensions(self) -> None:
        fill = px.ChartSize.fill()
        self.assertEqual(fill.layout_dimensions(), (600.0, 400.0))

        wide = fill.min_size(300.0, 200.0).aspect_ratio(2.0)
        self.assertEqual(wide.layout_dimensions(), (400.0, 200.0))

        tall = fill.min_size(400.0, 200.0).aspect_ratio(1.0)
        self.assertEqual(tall.layout_dimensions(), (400.0, 400.0))

        fixed = px.ChartSize.fixed(800.0, 500.0)
        self.assertEqual(fixed.layout_dimensions(), (800.0, 500.0))
        self.assertEqual(fixed.aspect_ratio(0.0).layout_dimensions(), (800.0, 500.0))

    def test_decimation_lttb_minmax_and_point_wrappers(self) -> None:
        self.assertEqual(px.DECIMATION_THRESHOLD, 10_000)
        self.assertEqual(px.DECIMATION_BUDGET, 4_000)

        x = [float(i) for i in range(1_000)]
        y = [0.0] * 1_000
        y[500] = 100.0
        selected = px.lttb_indices(x, y, 10)
        self.assertEqual(selected[0], 0)
        self.assertEqual(selected[-1], 999)
        self.assertIn(500, selected)

        self.assertEqual(px.lttb_indices([], [], 100), [])
        self.assertEqual(px.lttb_indices([1.0], [1.0, 2.0], 100), [])
        self.assertEqual(px.lttb_indices([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 100), [0, 1, 2])
        self.assertEqual(px.lttb_indices([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 1), [0])

        osc = [100.0 if i % 2 == 0 else -100.0 for i in range(2_000)]
        mm = px.min_max_indices(osc, 20)
        self.assertLessEqual(len(mm), 20)
        self.assertTrue(any(osc[i] == 100.0 for i in mm))
        self.assertTrue(any(osc[i] == -100.0 for i in mm))

        small_line = [(float(i), float(i)) for i in range(20)]
        self.assertEqual(px.decimate_line_points(small_line), small_line)

        big_line = [(float(i), math.sin(float(i))) for i in range(px.DECIMATION_THRESHOLD + 50)]
        dec_line = px.decimate_line_points(big_line)
        self.assertEqual(len(dec_line), px.DECIMATION_BUDGET)
        self.assertEqual(dec_line[0], big_line[0])
        self.assertEqual(dec_line[-1], big_line[-1])

        big_scatter = [(float(i), float(i % 7)) for i in range(px.DECIMATION_THRESHOLD + 50)]
        dec_scatter = px.decimate_scatter_points(big_scatter)
        self.assertLessEqual(len(dec_scatter), px.DECIMATION_BUDGET)
        self.assertGreater(len(dec_scatter), 0)

    def test_chart_error_variants_and_scale_type(self) -> None:
        self.assertFalse(px.ScaleType.LINEAR.requires_positive())
        self.assertTrue(px.ScaleType.LOG.requires_positive())

        err1 = px.ChartError.data_length_mismatch("x", "y", 3, 2)
        self.assertIsInstance(err1, ValueError)
        self.assertEqual(err1.x_len, 3)
        self.assertEqual(err1.y_len, 2)

        err2 = px.ChartError.grid_dimension_mismatch(5, 2, 3, 6)
        self.assertEqual(err2.expected, 6)
        self.assertIn("grid dimension mismatch", str(err2))

        for err in (
            px.ChartError.mesh_validation("bad tri"),
            px.ChartError.empty_data("x"),
            px.ChartError.invalid_data("y", "non-finite"),
            px.ChartError.invalid_dimension("width", -1.0),
            px.ChartError.image_export("io"),
            px.ChartError.invalid_color_range("empty"),
            px.ChartError.unsupported_view("3d", "disabled"),
        ):
            self.assertIsInstance(err, px.ChartError)

    def test_themes_camera_wheel_mouse_and_nearest_point(self) -> None:
        self.assertEqual(px.BarTheme().plot_background, "#f8f8f8")
        self.assertEqual(px.ChartTheme().plot_background, "#f8f8f8")
        self.assertEqual(px.ScatterTheme().plot_background, "#f8f8f8")

        cam = px.Surface3DCamera(distance=5.0, azimuth=0.5, elevation=0.25, target=(1.0, 2.0, 3.0))
        self.assertEqual(cam.distance, 5.0)
        self.assertEqual(cam.target, (1.0, 2.0, 3.0))

        wheel = px.WheelConfig()
        self.assertEqual(wheel.zoom_factor, 1.1)
        self.assertTrue(wheel.horizontal_pan)
        self.assertFalse(wheel.invert)

        mouse = px.MouseState()
        self.assertFalse(mouse.is_double_click(10.0, 10.0))
        mouse.record_click(10.0, 10.0)
        self.assertTrue(mouse.is_double_click(11.0, 11.0))
        self.assertFalse(mouse.is_double_click(30.0, 30.0))

        hit = px.nearest_point_index(
            [(0.0, 0.0), (5.0, 5.0), (10.0, 10.0)],
            (5.1, 4.9),
            (0.0, 10.0),
            (0.0, 10.0),
            (100.0, 100.0),
            10.0,
        )
        self.assertEqual(hit, 1)

    def test_colorbar_legend_annotation_and_accessibility_helpers(self) -> None:
        cb = px.Colorbar.new("Pressure").unit("Pa").color_scale(px.ColorScale.PLASMA).range(px.ColorRange.fixed(0.0, 10.0))
        svg = cb.to_svg(0.0, 0.0, 120.0)
        self.assertIn("Pressure", svg)
        self.assertIn("Pa", svg)
        self.assertIn("gpui-px-colorbar-stop", svg)
        with self.assertRaises(RuntimeError):
            cb.render(None, 120.0)

        self.assertEqual(px.ChartLegendMarker.LINE.as_str(), "line")
        self.assertEqual(px.ChartLegendMarker.CIRCLE.as_str(), "circle")
        self.assertEqual(px.ChartLegendMarker.SQUARE.as_str(), "square")

        legend = px.ChartLegendSummary(
            chart_type="line",
            visible=True,
            position=px.LegendPosition.RIGHT,
            position_explicit=True,
            items=(px.ChartLegendItem(0, "s1", 0x1F77B4, "line", False, False),),
            description="line legend",
        )
        self.assertEqual(legend.item_count(), 1)

        ann_summary = px.ChartAnnotationSummary(
            chart_type="line",
            annotations=(
                px.ChartAnnotationItem(
                    "a1",
                    "peak",
                    px.ChartAnnotationTarget("point", x=1.0, y=2.0),
                    None,
                    None,
                ),
            ),
            description="1 annotation",
        )
        self.assertEqual(ann_summary.annotation_count(), 1)

        summary = px.ChartAccessibilitySummary(
            chart_id="chart-1",
            chart_type="line",
            title="Frequency Response",
            series_count=1,
            datum_count=10,
            x_range=(20.0, 20000.0),
            y_range=(-12.0, 3.0),
            value_range=None,
            x_scale="log",
            y_scale="linear",
            series_labels=("L",),
            description="Line chart of response",
            accessible_label="Frequency Response",
            accessible_value_text="1 series; 10 data points",
        )
        tree = summary.to_accessibility_tree("chart-1")
        self.assertEqual(tree["nodes"][0]["props"]["role"], accessibility.AriaRole.IMG.value)
        self.assertEqual(summary.to_bridge_snapshot("chart-1"), tree)

        self.assertEqual(px.CHART_CAPABILITY_SCHEMA_VERSION, 1)
        self.assertEqual(px.CHART_CAPABILITY_REPORT_TYPE, "gpui-px-chart-capabilities")
        self.assertIn("px.mesh_plot", px.PUBLIC_CHART_STORY_IDS)
        self.assertEqual(px.ChartCapabilityStatus.IMPLEMENTED.as_str(), "implemented")

    def test_meshplot_types_axes_interactions_and_builder_integration(self) -> None:
        axes = (
            meshplot.Axes2d.equal_aspect()
            .labels("r", "z")
            .unit("m")
            .ranges((0.0, 2.0), (-1.0, 1.0))
            .grid(False)
        )
        self.assertTrue(axes.equal_aspect)
        self.assertFalse(axes.fill_aspect().equal_aspect)
        self.assertEqual(axes.to_spec()["unit"], "m")

        interactions = meshplot.PlotInteractions.from_names(["pan", "zoom", "inspect"])
        self.assertTrue(interactions.is_interactive())
        self.assertTrue(interactions.allows_pan())
        self.assertFalse(interactions.allows_select())
        self.assertEqual(
            interactions.controls_summary(),
            "Available controls: inspect, pan, and zoom.",
        )
        self.assertFalse(meshplot.PlotInteractions.none().is_interactive())

        geom = meshplot.geometry(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0, 1, 2]],
        )
        spec = (
            px.mesh("demo")
            .geometry(geom)
            .view(meshplot.MeshPlotView.PLANAR)
            .mode(meshplot.MeshRenderMode.MESH)
            .wireframe(meshplot.Wireframe.hidden())
            .axes(axes)
            .interactions(interactions)
            .to_spec()
        )
        self.assertFalse(spec["wireframe"])
        self.assertEqual(spec["interactions"], ["pan", "zoom", "inspect"])
        self.assertEqual(spec["axes"]["horizontal_label"], "r")

        state = meshplot.MeshPlotState.new(0.0, 1.0, -1.0, 1.0)
        state.set_style(meshplot.MeshRenderMode.SCALAR_FILL, meshplot.Wireframe.HIDDEN, "auto")
        snap = state.configuration_snapshot()
        state.toggle_wireframe()
        self.assertEqual(state.wireframe, meshplot.Wireframe.OVERLAY)
        state.restore_configuration(snap)
        self.assertEqual(state.wireframe, meshplot.Wireframe.HIDDEN)
        with self.assertRaises(RuntimeError):
            state.retained_3d_stats()
        with self.assertRaises(RuntimeError):
            meshplot.pick_3d(None, None, None, (0.0, 0.0), (100.0, 100.0), "p")

    def test_charts_reexports_new_px_surface(self) -> None:
        self.assertIs(charts.ChartSize, px.ChartSize)
        self.assertIs(charts.ChartError, px.ChartError)
        self.assertIs(charts.ScaleType, px.ScaleType)
        self.assertIs(charts.lttb_indices, px.lttb_indices)
        self.assertIs(charts.WheelConfig, px.WheelConfig)
        self.assertIs(charts.BarTheme, px.BarTheme)

    def test_chart_size_zero_fixed_aspect_ratio_and_colorbar_edge_cases(self) -> None:
        self.assertEqual(
            px.ChartSize.fixed(0.0, 500.0).aspect_ratio(2.0).layout_dimensions(),
            (0.0, 500.0),
        )

        cb_sym = px.Colorbar.new("SPL").range(
            px.ColorRange.symmetric(5.0, px.AutoOrFixed.auto())
        )
        svg_sym = cb_sym.to_svg(0.0, 0.0, 100.0)
        self.assertIn('data-lower="0.000000" data-upper="10.000000"', svg_sym)

        cb_desc = px.Colorbar.new("SPL").ticks([1.0, 0.5, 0.0])
        self.assertIn("0.500", cb_desc.to_svg(0.0, 0.0, 100.0))


if __name__ == "__main__":
    unittest.main()
