"""Strict compatibility names for the resource-backed :mod:`gpui_toolkit.px` API.

Version 2 deliberately has no inline chart document.  These functions preserve
the familiar chart-family names while returning immutable px builders that
require an explicit Dataset, DatasetView, or ArrayData binding.
"""

from __future__ import annotations

from dataclasses import dataclass
from collections.abc import Mapping
from typing import TYPE_CHECKING, Any

from . import px
from .commands import CommandResult, CommandStatus

if TYPE_CHECKING:
    from .app import SessionContext


Annotation = px.Annotation
BarTheme = px.BarTheme
Chart = px.ChartBuilder
ChartAccessibilitySummary = px.ChartAccessibilitySummary
ChartAnnotationSummary = px.ChartAnnotationSummary
ChartAnnotationTarget = px.ChartAnnotationTarget
ChartBuilder = px.ChartBuilder
ChartError = px.ChartError
ChartInteraction = px.ChartInteraction
ChartKeyboardAction = px.ChartKeyboardAction
ChartLegendItem = px.ChartLegendItem
ChartLegendMarker = px.ChartLegendMarker
ChartLegendSummary = px.ChartLegendSummary
ChartSize = px.ChartSize
ChartTheme = px.ChartTheme
ColorRange = px.ColorRange
ColorScale = px.ColorScale
Colorbar = px.Colorbar
ColorbarOrientation = px.ColorbarOrientation
CurveType = px.CurveType
DECIMATION_BUDGET = px.DECIMATION_BUDGET
DECIMATION_THRESHOLD = px.DECIMATION_THRESHOLD
InteractionMode = px.InteractionMode
LegendPosition = px.LegendPosition
Lod = px.Lod
MouseState = px.MouseState
ScaleType = px.ScaleType
ScatterTheme = px.ScatterTheme
StaticSvgOptions = px.StaticSvgOptions
Surface3DCamera = px.Surface3DCamera
TilingMethod = px.TilingMethod
TreemapNode = px.TreemapNode
TreemapRect = px.TreemapRect
WheelConfig = px.WheelConfig
apply_wheel_zoom = px.apply_wheel_zoom
decimate_line_points = px.decimate_line_points
decimate_scatter_points = px.decimate_scatter_points
lttb_indices = px.lttb_indices
min_max_indices = px.min_max_indices
nearest_point_index = px.nearest_point_index


def scatter(id: str = "scatter") -> ChartBuilder:
    return px.scatter(id)


def line(id: str = "line") -> ChartBuilder:
    return px.line(id)


def area(id: str = "area") -> ChartBuilder:
    return px.area(id)


def boxplot(id: str = "boxplot") -> ChartBuilder:
    return px.boxplot(id)


def heatmap(id: str = "heatmap") -> ChartBuilder:
    return px.heatmap(id)


def contour(id: str = "contour") -> ChartBuilder:
    return px.contour(id)


def isoline(id: str = "isoline") -> ChartBuilder:
    return px.isoline(id)


def surface(id: str = "surface") -> ChartBuilder:
    return px.surface(id)


def pie(id: str = "pie") -> ChartBuilder:
    return px.pie(id)


def donut(id: str = "donut") -> ChartBuilder:
    return px.donut(id)


def bar(id: str = "bar") -> ChartBuilder:
    return px.bar(id)


def treemap(id: str = "treemap") -> ChartBuilder:
    return px.treemap(id)


def mesh(id: str = "mesh_plot") -> px.MeshPlotBuilder:
    return px.mesh(id)


@dataclass(frozen=True)
class ChartCapabilityEntry:
    id: str
    capability: str
    chart_families: tuple[str, ...]
    story_ids: tuple[str, ...]
    test_contracts: tuple[str, ...]
    status: str
    evidence: str
    release_requirement: str


@dataclass(frozen=True)
class ChartCapabilityReport:
    schema_version: int
    report_type: str
    reviewed_on: str
    all_release_ready: bool
    entries: tuple[ChartCapabilityEntry, ...]
    markdown: str


@dataclass(frozen=True)
class ChartVisualRegressionReport:
    schema_version: int
    report_type: str
    crate_name: str
    crate_version: str
    capture_count: int
    expected_capture_count: int
    unique_capture_ids: bool
    chart_families: tuple[str, ...]
    markdown: str


@dataclass(frozen=True)
class ChartReports:
    capability: ChartCapabilityReport
    visual: ChartVisualRegressionReport


def request_reports(context: "SessionContext", request_id: str) -> None:
    if not isinstance(request_id, str) or not request_id.strip():
        raise ValueError("chart report request id must be non-empty")
    context.command(request_id, "px.reports")


def _mapping(value: Any, name: str) -> Mapping[str, Any]:
    if not isinstance(value, Mapping):
        raise ValueError(f"chart reports missing {name} object")
    return value


def reports_from_command(result: CommandResult) -> ChartReports:
    if result.status is not CommandStatus.SUCCEEDED:
        raise RuntimeError(result.error or "chart reports failed")
    payload = _mapping(result.data, "result")
    capability = _mapping(payload.get("capability"), "capability")
    visual = _mapping(payload.get("visual"), "visual")
    entries_value = capability.get("entries")
    if not isinstance(entries_value, list):
        raise ValueError("chart capability report entries must be a list")
    entries = tuple(
        ChartCapabilityEntry(
            id=str(entry["id"]),
            capability=str(entry["capability"]),
            chart_families=tuple(str(value) for value in entry["chart_families"]),
            story_ids=tuple(str(value) for value in entry["story_ids"]),
            test_contracts=tuple(str(value) for value in entry["test_contracts"]),
            status=str(entry["status"]),
            evidence=str(entry["evidence"]),
            release_requirement=str(entry["release_requirement"]),
        )
        for entry_value in entries_value
        for entry in (_mapping(entry_value, "capability entry"),)
    )
    return ChartReports(
        capability=ChartCapabilityReport(
            schema_version=int(capability["schema_version"]),
            report_type=str(capability["report_type"]),
            reviewed_on=str(capability["reviewed_on"]),
            all_release_ready=bool(capability["all_release_ready"]),
            entries=entries,
            markdown=str(capability["markdown"]),
        ),
        visual=ChartVisualRegressionReport(
            schema_version=int(visual["schema_version"]),
            report_type=str(visual["report_type"]),
            crate_name=str(visual["crate_name"]),
            crate_version=str(visual["crate_version"]),
            capture_count=int(visual["capture_count"]),
            expected_capture_count=int(visual["expected_capture_count"]),
            unique_capture_ids=bool(visual["unique_capture_ids"]),
            chart_families=tuple(str(value) for value in visual["chart_families"]),
            markdown=str(visual["markdown"]),
        ),
    )


__all__ = [
    "Annotation",
    "BarTheme",
    "Chart",
    "ChartAccessibilitySummary",
    "ChartAnnotationSummary",
    "ChartAnnotationTarget",
    "ChartBuilder",
    "ChartCapabilityEntry",
    "ChartCapabilityReport",
    "ChartError",
    "ChartInteraction",
    "ChartKeyboardAction",
    "ChartLegendItem",
    "ChartLegendMarker",
    "ChartLegendSummary",
    "ChartReports",
    "ChartSize",
    "ChartTheme",
    "ChartVisualRegressionReport",
    "ColorRange",
    "ColorScale",
    "Colorbar",
    "ColorbarOrientation",
    "CurveType",
    "DECIMATION_BUDGET",
    "DECIMATION_THRESHOLD",
    "InteractionMode",
    "LegendPosition",
    "Lod",
    "MouseState",
    "ScaleType",
    "ScatterTheme",
    "StaticSvgOptions",
    "Surface3DCamera",
    "TilingMethod",
    "TreemapNode",
    "TreemapRect",
    "WheelConfig",
    "apply_wheel_zoom",
    "area",
    "bar",
    "boxplot",
    "contour",
    "decimate_line_points",
    "decimate_scatter_points",
    "donut",
    "heatmap",
    "isoline",
    "line",
    "lttb_indices",
    "mesh",
    "min_max_indices",
    "nearest_point_index",
    "pie",
    "reports_from_command",
    "request_reports",
    "scatter",
    "surface",
    "treemap",
]
