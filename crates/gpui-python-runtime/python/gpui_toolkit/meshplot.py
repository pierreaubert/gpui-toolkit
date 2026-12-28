"""Declarative unstructured-mesh plot protocol helpers."""
from __future__ import annotations

from dataclasses import dataclass, field, replace
from enum import Enum
import json
from math import isfinite, isnan, tau
from typing import Any, Sequence

from .resources import Resource

MESHPLOT_SCHEMA_VERSION = 1
MAX_INLINE_MESH_BYTES = 256 * 1024
_DEFAULT_INTERACTIONS = ("pan", "zoom", "inspect", "select", "reset", "fit")


def _array(value: Sequence[Any]) -> list[Any]:
    return [list(item) if isinstance(item, (tuple, list)) else item for item in value]


def _resource_handle(value: Any, name: str) -> None:
    if not isinstance(value, dict) or not str(value.get("resource_id", value.get("id", ""))).strip():
        raise ValueError(f"{name} resource handle requires a non-empty resource_id")
    generation = value.get("generation")
    if not isinstance(generation, int) or isinstance(generation, bool) or generation <= 0:
        raise ValueError(f"{name} resource generation must be positive")


def _normalize_axes(value: dict[str, Any] | "Axes2d" | None) -> dict[str, Any] | None:
    if isinstance(value, Axes2d):
        value = value.to_spec()
    if value is None:
        return None
    if not isinstance(value, dict):
        raise ValueError("mesh plot axes must be a mapping")
    allowed = {
        "horizontal_label",
        "vertical_label",
        "unit",
        "x_range",
        "y_range",
        "show_grid",
    }
    unknown = set(value) - allowed
    if unknown:
        raise ValueError(f"mesh plot axes contain unsupported properties: {sorted(unknown)!r}")
    normalized: dict[str, Any] = {}
    for name in ("horizontal_label", "vertical_label", "unit"):
        if name in value:
            if not isinstance(value[name], str):
                raise ValueError(f"mesh plot axes {name} must be a string")
            normalized[name] = value[name]
    for name in ("x_range", "y_range"):
        if name not in value:
            continue
        range_value = value[name]
        if (
            not isinstance(range_value, (list, tuple))
            or len(range_value) != 2
            or any(
                isinstance(item, bool)
                or not isinstance(item, (int, float))
                or not isfinite(float(item))
                for item in range_value
            )
            or float(range_value[0]) >= float(range_value[1])
        ):
            raise ValueError(f"mesh plot axes {name} must contain two increasing finite values")
        normalized[name] = [float(range_value[0]), float(range_value[1])]
    if "show_grid" in value:
        if not isinstance(value["show_grid"], bool):
            raise ValueError("mesh plot axes show_grid must be boolean")
        normalized["show_grid"] = value["show_grid"]
    return normalized


def _normalize_colorbar(value: dict[str, Any] | None) -> dict[str, Any] | None:
    if value is None:
        return None
    if not isinstance(value, dict):
        raise ValueError("mesh plot colorbar must be a mapping")
    allowed = {"label", "unit", "scale", "range", "ticks", "orientation"}
    if set(value) - allowed:
        raise ValueError("mesh plot colorbar contains unsupported properties")
    label = value.get("label")
    if not isinstance(label, str) or not label.strip():
        raise ValueError("mesh plot colorbar label must be a non-empty string")
    unit = value.get("unit")
    if unit is not None and not isinstance(unit, str):
        raise ValueError("mesh plot colorbar unit must be a string or null")
    scale = value.get("scale", "viridis")
    if scale not in {"viridis", "plasma", "inferno", "magma", "heat", "coolwarm", "greys"}:
        raise ValueError("mesh plot colorbar scale is unsupported")
    orientation = value.get("orientation", "vertical")
    if orientation not in {"vertical", "horizontal"}:
        raise ValueError("mesh plot colorbar orientation is unsupported")
    ticks = value.get("ticks")
    if ticks is not None:
        if not isinstance(ticks, (list, tuple)) or not ticks:
            raise ValueError("mesh plot colorbar ticks must be a non-empty sequence")
        ticks = [float(item) for item in ticks]
        if not all(isfinite(item) for item in ticks) or any(a >= b for a, b in zip(ticks, ticks[1:])):
            raise ValueError("mesh plot colorbar ticks must be finite and increasing")
    return {
        "label": label,
        "unit": unit,
        "scale": scale,
        "range": value.get("range", "auto"),
        "ticks": ticks,
        "orientation": orientation,
    }


def _validate_inline_geometry(
    positions: Sequence[Sequence[float]],
    triangles: Sequence[Sequence[int]],
    vertex_ids: Sequence[int] | None,
    cell_ids: Sequence[int] | None,
) -> None:
    if not positions:
        raise ValueError("mesh geometry positions must not be empty")
    for index, point in enumerate(positions):
        if len(point) != 3 or any(not isinstance(value, (int, float)) or not isfinite(float(value)) for value in point):
            raise ValueError(f"mesh geometry position {index} must contain three finite numbers")
    for index, triangle in enumerate(triangles):
        if len(triangle) != 3 or any(not isinstance(value, int) or isinstance(value, bool) for value in triangle):
            raise ValueError(f"mesh geometry triangle {index} must contain three integer indices")
        if any(value < 0 or value >= len(positions) for value in triangle):
            raise ValueError(f"mesh geometry triangle {index} references an invalid vertex")
    for name, values, expected in (("vertex_ids", vertex_ids, len(positions)), ("cell_ids", cell_ids, len(triangles))):
        if values is not None and (len(values) != expected or any(not isinstance(value, int) or isinstance(value, bool) for value in values)):
            raise ValueError(f"mesh geometry {name} must contain {expected} integer ids")


@dataclass(frozen=True)
class MeshGeometry:
    positions: Sequence[Sequence[float]]
    triangles: Sequence[Sequence[int]]
    id: str = "mesh"
    vertex_ids: Sequence[int] | None = None
    cell_ids: Sequence[int] | None = None
    resource_id: str | None = None
    generation: int | None = None
    positions_resource_id: str | None = None
    positions_generation: int | None = None
    positions_shape: tuple[int, ...] | None = None
    positions_dtype: str | None = None
    triangles_resource_id: str | None = None
    triangles_generation: int | None = None
    triangles_shape: tuple[int, ...] | None = None
    triangles_dtype: str | None = None
    vertex_ids_resource_id: str | None = None
    vertex_ids_generation: int | None = None
    vertex_ids_shape: tuple[int, ...] | None = None
    vertex_ids_dtype: str | None = None
    cell_ids_resource_id: str | None = None
    cell_ids_generation: int | None = None
    cell_ids_shape: tuple[int, ...] | None = None
    cell_ids_dtype: str | None = None

    def to_spec(self) -> dict[str, Any]:
        if not self.id.strip():
            raise ValueError("mesh geometry id must not be empty")
        if self.resource_id is not None:
            raise ValueError(
                "whole-geometry resource handles are unsupported; provide "
                "positions_resource_id and triangles_resource_id"
            )
        if self.positions_resource_id is not None or self.triangles_resource_id is not None:
            if (
                not self.positions_resource_id
                or not self.triangles_resource_id
                or self.positions_generation is None
                or self.positions_generation <= 0
                or self.triangles_generation is None
                or self.triangles_generation <= 0
            ):
                raise ValueError("resource-backed geometry requires positions and triangles resources")
            spec: dict[str, Any] = {
                "id": self.id,
                "positions": {
                    "resource_id": self.positions_resource_id,
                    "generation": self.positions_generation,
                    "dtype": self.positions_dtype or "f64le",
                },
                "triangles": {
                    "resource_id": self.triangles_resource_id,
                    "generation": self.triangles_generation,
                    "dtype": self.triangles_dtype or "u32le",
                },
            }
            if self.positions_shape is not None:
                spec["positions"].update(
                    {"kind": "array_data", "shape": list(self.positions_shape)}
                )
            if self.triangles_shape is not None:
                spec["triangles"].update(
                    {"kind": "array_data", "shape": list(self.triangles_shape)}
                )
        else:
            _validate_inline_geometry(self.positions, self.triangles, self.vertex_ids, self.cell_ids)
            spec = {
                "id": self.id, "positions": _array(self.positions),
                "triangles": _array(self.triangles), "dtype": "f64le",
            }
        if self.vertex_ids is not None:
            spec["vertex_ids"] = list(self.vertex_ids)
        elif self.vertex_ids_resource_id is not None:
            if not self.vertex_ids_resource_id.strip() or self.vertex_ids_generation is None or self.vertex_ids_generation <= 0:
                raise ValueError("resource-backed vertex ids require a positive generation")
            spec["vertex_ids"] = {
                "resource_id": self.vertex_ids_resource_id,
                "generation": self.vertex_ids_generation,
                "dtype": self.vertex_ids_dtype or "u64le",
            }
            if self.vertex_ids_shape is not None:
                spec["vertex_ids"].update(
                    {"kind": "array_data", "shape": list(self.vertex_ids_shape)}
                )
            _resource_handle(spec["vertex_ids"], "mesh geometry vertex_ids")
        if self.cell_ids is not None:
            spec["cell_ids"] = list(self.cell_ids)
        elif self.cell_ids_resource_id is not None:
            if not self.cell_ids_resource_id.strip() or self.cell_ids_generation is None or self.cell_ids_generation <= 0:
                raise ValueError("resource-backed cell ids require a positive generation")
            spec["cell_ids"] = {
                "resource_id": self.cell_ids_resource_id,
                "generation": self.cell_ids_generation,
                "dtype": self.cell_ids_dtype or "u64le",
            }
            if self.cell_ids_shape is not None:
                spec["cell_ids"].update(
                    {"kind": "array_data", "shape": list(self.cell_ids_shape)}
                )
            _resource_handle(spec["cell_ids"], "mesh geometry cell_ids")
        return spec


@dataclass(frozen=True)
class MeshScalarField:
    values: Sequence[float]
    association: str = "vertex"
    id: str = "field"
    label: str | None = None
    unit: str | None = None
    valid: Sequence[bool] | None = None
    resource_id: str | None = None
    generation: int | None = None
    shape: tuple[int, ...] | None = None
    dtype: str | None = None
    valid_resource_id: str | None = None
    valid_generation: int | None = None
    valid_shape: tuple[int, ...] | None = None
    valid_dtype: str | None = None

    def to_spec(self, missing_value_policy: str = "reject") -> dict[str, Any]:
        if not self.id.strip():
            raise ValueError("mesh field id must not be empty")
        valid: list[bool] | None = None
        if self.resource_id is not None:
            if not self.resource_id.strip() or self.generation is None or self.generation <= 0:
                raise ValueError("resource-backed field requires a positive generation")
            spec: dict[str, Any] = {
                "id": self.id, "resource_id": self.resource_id,
                "generation": self.generation, "association": self.association,
                "dtype": self.dtype or "f64le",
            }
            if self.shape is not None:
                spec.update({"kind": "array_data", "shape": list(self.shape)})
            _resource_handle(spec, "mesh field")
        else:
            values = list(self.values)
            if any(
                not isinstance(value, (int, float))
                or (not isfinite(float(value)) and not isnan(float(value)))
                for value in values
            ):
                raise ValueError("mesh field values must be finite numbers or NaN")
            valid = None if self.valid is None else list(self.valid)
            if valid is not None and (
                len(valid) != len(values)
                or any(not isinstance(value, bool) for value in valid)
            ):
                raise ValueError("mesh field valid mask must match values and contain booleans")
            for index, value in enumerate(values):
                if not isnan(float(value)):
                    continue
                explicitly_masked = valid is not None and not valid[index]
                if missing_value_policy != "mask_nan" and not explicitly_masked:
                    raise ValueError(
                        "NaN mesh field values require an explicit false validity entry "
                        "or missing_value_policy='mask_nan'"
                    )
                if valid is None:
                    valid = [True] * len(values)
                valid[index] = False
                values[index] = 0.0
            spec = {"id": self.id, "values": values, "dtype": "f64le", "association": self.association}
        if self.label is not None: spec["label"] = self.label
        if self.unit is not None: spec["unit"] = self.unit
        if self.resource_id is None and valid is not None:
            spec["valid"] = valid
        elif self.valid is not None:
            if len(self.valid) != len(self.values) or any(not isinstance(value, bool) for value in self.valid):
                raise ValueError("mesh field valid mask must match values and contain booleans")
            spec["valid"] = list(self.valid)
        elif self.valid_resource_id is not None:
            if not self.valid_resource_id.strip() or self.valid_generation is None or self.valid_generation <= 0:
                raise ValueError("resource-backed field mask requires a positive generation")
            spec["valid"] = {
                "resource_id": self.valid_resource_id,
                "generation": self.valid_generation,
                "dtype": self.valid_dtype or "bool_bytes",
            }
            if self.valid_shape is not None:
                spec["valid"].update(
                    {"kind": "array_data", "shape": list(self.valid_shape)}
                )
            _resource_handle(spec["valid"], "mesh field valid mask")
        return spec


@dataclass(frozen=True)
class MeshRevolve:
    radial: str = "x"
    axial: str = "z"
    start_angle: float = 0.0
    sweep_angle: float = tau
    segments: int = 64
    end_caps: bool = False

    def to_spec(self) -> dict[str, Any]:
        if self.radial not in {"x", "y", "z"} or self.axial not in {"x", "y", "z"}:
            raise ValueError("revolve radial and axial axes must be 'x', 'y', or 'z'")
        if self.radial == self.axial:
            raise ValueError("revolve radial and axial axes must be distinct")
        if not isfinite(float(self.start_angle)):
            raise ValueError("revolve start_angle must be finite")
        if not isfinite(float(self.sweep_angle)) or not 0.0 < float(self.sweep_angle) <= tau:
            raise ValueError("revolve sweep_angle must be in (0, 2*pi]")
        if not isinstance(self.segments, int) or isinstance(self.segments, bool) or self.segments < 3:
            raise ValueError("revolve segments must be an integer of at least 3")
        if not isinstance(self.end_caps, bool):
            raise ValueError("revolve end_caps must be boolean")
        return {
            "radial": self.radial,
            "axial": self.axial,
            "start_angle": float(self.start_angle),
            "sweep_angle": float(self.sweep_angle),
            "segments": self.segments,
            "end_caps": self.end_caps,
        }


class FieldInterpolation(str, Enum):
    """Scalar interpolation mode for filled unstructured mesh rendering."""

    SMOOTH = "smooth"
    FLAT = "flat"


class MeshPlotView(str, Enum):
    """Projection / view mode for ``gpui-px`` mesh plots."""

    PLANAR = "planar"
    AXISYMMETRIC_SECTION = "axisymmetric_section"
    AXISYMMETRIC_REVOLVE = "axisymmetric_revolve"
    SURFACE3D = "surface3d"


class MeshRenderMode(str, Enum):
    """Render mode for ``gpui-px`` mesh plots."""

    MESH = "mesh"
    SCALAR_FILL = "scalar_fill"
    FILLED_CONTOURS = "filled_contours"
    ISOLINES = "isolines"
    FILL_AND_ISOLINES = "fill_and_isolines"


class Wireframe(str, Enum):
    """Wireframe overlay toggle for ``gpui-px`` mesh plots."""

    OVERLAY = "overlay"
    HIDDEN = "hidden"

    @classmethod
    def overlay(cls) -> "Wireframe":
        return cls.OVERLAY

    @classmethod
    def hidden(cls) -> "Wireframe":
        return cls.HIDDEN

    def as_bool(self) -> bool:
        return self is Wireframe.OVERLAY


class _Axes2dEqualAspectDescriptor:
    """Allows ``Axes2d.equal_aspect()`` as constructor and ``instance.equal_aspect`` as bool."""

    def __get__(self, instance: Any, owner: type["Axes2d"]) -> Any:
        if instance is None:
            def equal_aspect() -> "Axes2d":
                return owner(_equal_aspect=True)
            return equal_aspect
        return bool(instance._equal_aspect)


@dataclass(frozen=True)
class Axes2d:
    """2D axis projection, aspect, label, range, and grid configuration for MeshPlot."""

    _equal_aspect: bool = True
    horizontal_label: str | None = None
    vertical_label: str | None = None
    unit_label: str | None = None
    horizontal_range_values: tuple[float, float] | None = None
    vertical_range_values: tuple[float, float] | None = None
    show_grid: bool = True
    equal_aspect = _Axes2dEqualAspectDescriptor()

    def fill_aspect(self) -> "Axes2d":
        return replace(self, _equal_aspect=False)

    def labels(self, horizontal: str, vertical: str) -> "Axes2d":
        return replace(
            self,
            horizontal_label=str(horizontal),
            vertical_label=str(vertical),
        )

    def unit(self, unit: str) -> "Axes2d":
        return replace(self, unit_label=str(unit))

    def ranges(
        self,
        horizontal: tuple[float, float] | list[float],
        vertical: tuple[float, float] | list[float],
    ) -> "Axes2d":
        if len(horizontal) != 2 or len(vertical) != 2:
            raise ValueError("axes ranges must have two elements")
        h0, h1 = float(horizontal[0]), float(horizontal[1])
        v0, v1 = float(vertical[0]), float(vertical[1])
        if not (isfinite(h0) and isfinite(h1) and h0 < h1):
            raise ValueError("horizontal range must contain two increasing finite values")
        if not (isfinite(v0) and isfinite(v1) and v0 < v1):
            raise ValueError("vertical range must contain two increasing finite values")
        return replace(
            self,
            horizontal_range_values=(h0, h1),
            vertical_range_values=(v0, v1),
        )

    def horizontal_range(self, min: float, max: float) -> "Axes2d":
        lo, hi = float(min), float(max)
        if not (isfinite(lo) and isfinite(hi) and lo < hi):
            raise ValueError("horizontal range must contain two increasing finite values")
        return replace(self, horizontal_range_values=(lo, hi))

    def vertical_range(self, min: float, max: float) -> "Axes2d":
        lo, hi = float(min), float(max)
        if not (isfinite(lo) and isfinite(hi) and lo < hi):
            raise ValueError("vertical range must contain two increasing finite values")
        return replace(self, vertical_range_values=(lo, hi))

    def grid(self, show: bool) -> "Axes2d":
        if not isinstance(show, bool):
            raise TypeError("axes grid flag must be bool")
        return replace(self, show_grid=show)

    def to_spec(self) -> dict[str, Any]:
        spec: dict[str, Any] = {"show_grid": self.show_grid}
        if self.horizontal_label is not None:
            spec["horizontal_label"] = self.horizontal_label
        if self.vertical_label is not None:
            spec["vertical_label"] = self.vertical_label
        if self.unit_label is not None:
            spec["unit"] = self.unit_label
        if self.horizontal_range_values is not None:
            spec["x_range"] = [self.horizontal_range_values[0], self.horizontal_range_values[1]]
        if self.vertical_range_values is not None:
            spec["y_range"] = [self.vertical_range_values[0], self.vertical_range_values[1]]
        return spec


@dataclass(frozen=True)
class PlotInteractions:
    """Allowed interactive gestures for a MeshPlot."""

    _PAN = 1 << 0
    _ZOOM = 1 << 1
    _INSPECT = 1 << 2
    _SELECT = 1 << 3
    _RESET = 1 << 4
    _FIT = 1 << 5
    _ALL_FLAGS = _PAN | _ZOOM | _INSPECT | _SELECT | _RESET | _FIT

    _flags: int | None = None

    @classmethod
    def inspect_and_navigate(cls) -> "PlotInteractions":
        return cls(None)

    @classmethod
    def none(cls) -> "PlotInteractions":
        return cls(0)

    @classmethod
    def from_names(cls, names: Sequence[str]) -> "PlotInteractions":
        mapping = {
            "pan": cls._PAN,
            "zoom": cls._ZOOM,
            "inspect": cls._INSPECT,
            "select": cls._SELECT,
            "reset": cls._RESET,
            "fit": cls._FIT,
        }
        if not names:
            return cls.none()
        flags = 0
        for raw_name in names:
            name = str(raw_name)
            if name not in mapping:
                raise ValueError(f"unsupported mesh plot interaction {name!r}")
            flag = mapping[name]
            if flags & flag:
                raise ValueError(f"duplicate mesh plot interaction {name!r}")
            flags |= flag
        return cls(flags)

    def _has(self, flag: int) -> bool:
        if self._flags is None:
            return True
        return bool(self._flags & flag)

    def is_interactive(self) -> bool:
        return self._flags is None or self._flags != 0

    def allows_pan(self) -> bool:
        return self._has(self._PAN)

    def allows_zoom(self) -> bool:
        return self._has(self._ZOOM)

    def allows_inspect(self) -> bool:
        return self._has(self._INSPECT)

    def allows_select(self) -> bool:
        return self._has(self._SELECT)

    def allows_reset(self) -> bool:
        return self._has(self._RESET)

    def allows_fit(self) -> bool:
        return self._has(self._FIT)

    def to_names(self) -> tuple[str, ...]:
        controls: list[str] = []
        if self.allows_pan():
            controls.append("pan")
        if self.allows_zoom():
            controls.append("zoom")
        if self.allows_inspect():
            controls.append("inspect")
        if self.allows_select():
            controls.append("select")
        if self.allows_reset():
            controls.append("reset")
        if self.allows_fit():
            controls.append("fit")
        return tuple(controls)

    def controls_summary(self) -> str:
        controls: list[str] = []
        if self.allows_inspect():
            controls.append("inspect")
        if self.allows_select():
            controls.append("select")
        if self.allows_pan():
            controls.append("pan")
        if self.allows_zoom():
            controls.append("zoom")
        if self.allows_fit():
            controls.append("fit")
        if self.allows_reset():
            controls.append("reset")
        if not controls:
            return "Available controls: none."
        if len(controls) == 1:
            return f"Available controls: {controls[0]}."
        if len(controls) == 2:
            return f"Available controls: {controls[0]} and {controls[1]}."
        last = controls.pop()
        return f"Available controls: {', '.join(controls)}, and {last}."


@dataclass(frozen=True)
class MeshPlotTimingStats:
    """CPU-side timing counters reported by host-retained MeshPlot instances."""

    frame_preparation_count: int = 0
    frame_preparation_ns: int = 0
    contour_preparation_count: int = 0
    contour_preparation_ns: int = 0
    revolve_preparation_count: int = 0
    revolve_preparation_ns: int = 0
    pick_count: int = 0
    pick_ns: int = 0


@dataclass(frozen=True)
class RetainedMesh3DStats:
    """Read-only diagnostics for a host-retained 3D MeshPlot scene."""

    geometry_revision: int = 0
    scene_identity: int = 0
    geometry_upload_count: int = 0
    geometry_upload_bytes: int = 0
    geometry_resident_bytes: int = 0
    field_write_count: int = 0
    field_write_bytes: int = 0
    field_resident_bytes: int = 0
    field_capacity_bytes: int = 0
    gpu_geometry_upload_count: int = 0
    gpu_geometry_upload_bytes: int = 0
    gpu_field_write_count: int = 0
    gpu_field_write_bytes: int = 0
    gpu_field_capacity_bytes: int = 0
    gpu_resident_bytes: int = 0
    gpu_driver_allocated_bytes: int | None = None
    gpu_peak_driver_allocated_bytes: int = 0
    gpu_peak_resident_bytes: int = 0
    gpu_peak_field_capacity_bytes: int = 0
    gpu_memory_release_count: int = 0
    lod_proxy_active: bool = False
    lod_proxy_upload_count: int = 0
    lod_full_restore_count: int = 0
    lod_proxy_triangle_count: int = 0
    lod_full_triangle_count: int = 0
    lod_proxy_upload_time_ns: int = 0
    lod_full_restore_time_ns: int = 0
    gpu_geometry_upload_time_ns: int = 0
    gpu_field_write_time_ns: int = 0
    gpu_frame_time_ns: int = 0
    gpu_frame_count: int = 0
    gpu_frame_gpu_time_count: int = 0
    gpu_frame_gpu_time_ns: int = 0


@dataclass(frozen=True)
class MeshPlotStateConfiguration:
    """Snapshot of declarative MeshPlot interaction/style configuration."""

    x_domain: tuple[float, float]
    y_domain: tuple[float, float]
    selection: dict[str, Any] | None = None
    wireframe: Wireframe = Wireframe.OVERLAY
    render_mode: MeshRenderMode = MeshRenderMode.MESH
    color_range: str | tuple[float, float] | dict[str, Any] = "auto"


class MeshPlotState:
    """Host-owned retained MeshPlot state mirror and configuration helper."""

    def __init__(self, x_min: float, x_max: float, y_min: float, y_max: float) -> None:
        lo_x, hi_x = float(x_min), float(x_max)
        lo_y, hi_y = float(y_min), float(y_max)
        if not (isfinite(lo_x) and isfinite(hi_x) and lo_x < hi_x):
            raise ValueError("x bounds must be finite and increasing")
        if not (isfinite(lo_y) and isfinite(hi_y) and lo_y < hi_y):
            raise ValueError("y bounds must be finite and increasing")
        self._x_domain = (lo_x, hi_x)
        self._y_domain = (lo_y, hi_y)
        self.interaction: tuple[tuple[float, float], tuple[float, float]] = (
            self._x_domain,
            self._y_domain,
        )
        self.hover: Any = None
        self.selection: Any = None
        self.geometry_revision: int = 0
        self.field_revision: int = 0
        self._field_values: list[float] = []
        self.wireframe: Wireframe = Wireframe.OVERLAY
        self.render_mode: MeshRenderMode = MeshRenderMode.MESH
        self.color_range: Any = "auto"
        self._timing = MeshPlotTimingStats()
        self.camera: Any = None
        self.orbit: Any = None
        self.camera_fitted: bool = False

    @classmethod
    def new(cls, x_min: float, x_max: float, y_min: float, y_max: float) -> "MeshPlotState":
        return cls(x_min, x_max, y_min, y_max)

    def clear_selection(self) -> None:
        self.selection = None

    def set_selection(self, pick: Any) -> None:
        self.selection = pick

    def set_hover(self, pick: Any) -> None:
        self.hover = pick

    def set_style(self, mode: MeshRenderMode | str, wireframe: Wireframe | bool, color_range: Any) -> None:
        self.render_mode = MeshRenderMode(mode)
        self.wireframe = (
            wireframe
            if isinstance(wireframe, Wireframe)
            else (Wireframe.OVERLAY if wireframe else Wireframe.HIDDEN)
        )
        self.color_range = color_range

    def toggle_wireframe(self) -> None:
        self.wireframe = Wireframe.HIDDEN if self.wireframe is Wireframe.OVERLAY else Wireframe.OVERLAY

    def reset_color_range(self) -> None:
        self.color_range = "auto"

    def set_viewport_without_history(self, x_min: float, x_max: float, y_min: float, y_max: float) -> None:
        self._x_domain = (float(x_min), float(x_max))
        self._y_domain = (float(y_min), float(y_max))
        self.interaction = (self._x_domain, self._y_domain)

    def mark_resources_changed(self, geometry_changed: bool, field_changed: bool) -> None:
        if geometry_changed:
            self.geometry_revision += 1
        if field_changed:
            self.field_revision += 1

    def replace_field_values(self, revision: int, values: Sequence[float]) -> None:
        self.field_revision = int(revision)
        self._field_values = [float(value) for value in values]

    def reserve_field_capacity(self, capacity: int) -> None:
        del capacity

    def field_values(self) -> list[float]:
        return list(self._field_values)

    def configuration_snapshot(self) -> MeshPlotStateConfiguration:
        return MeshPlotStateConfiguration(
            x_domain=self._x_domain,
            y_domain=self._y_domain,
            selection=self.selection,
            wireframe=self.wireframe,
            render_mode=self.render_mode,
            color_range=self.color_range,
        )

    def restore_configuration(self, snapshot: MeshPlotStateConfiguration) -> None:
        self._x_domain = snapshot.x_domain
        self._y_domain = snapshot.y_domain
        self.interaction = (self._x_domain, self._y_domain)
        self.selection = snapshot.selection
        self.wireframe = snapshot.wireframe
        self.render_mode = snapshot.render_mode
        self.color_range = snapshot.color_range

    def timing_stats(self) -> MeshPlotTimingStats:
        return self._timing

    def retained_3d_stats(self) -> RetainedMesh3DStats | None:
        raise RuntimeError("retained 3D MeshPlot GPU stats are owned by the GPUI host")

    def hover_tooltip(self) -> str | None:
        return None if self.hover is None else str(self.hover)

    def hover_tooltip_with_field(self, field: Any) -> str | None:
        del field
        return self.hover_tooltip()

    def fit_camera_to_bounds(self, bounds: Any, viewport_aspect: float) -> None:
        del bounds, viewport_aspect
        raise RuntimeError("MeshPlot 3D camera state is owned by the GPUI host")

    def handle_key(self, key: str) -> bool:
        del key
        raise RuntimeError("MeshPlot live key handling is owned by the GPUI host")

    def handle_key_with_permissions(
        self, key: str, allow_pan: bool, allow_zoom: bool, allow_reset: bool, allow_fit: bool
    ) -> bool:
        del key, allow_pan, allow_zoom, allow_reset, allow_fit
        raise RuntimeError("MeshPlot live key handling is owned by the GPUI host")

    def handle_3d_key(self, key: str) -> bool:
        del key
        raise RuntimeError("MeshPlot 3D camera key handling is owned by the GPUI host")

    def handle_3d_key_with_permissions(
        self, key: str, allow_pan: bool, allow_zoom: bool, allow_reset: bool, allow_fit: bool
    ) -> bool:
        del key, allow_pan, allow_zoom, allow_reset, allow_fit
        raise RuntimeError("MeshPlot 3D camera key handling is owned by the GPUI host")

    def orbit_pan(self, delta_x: float, delta_y: float) -> None:
        del delta_x, delta_y
        raise RuntimeError("MeshPlot 3D orbit controls are owned by the GPUI host")

    def orbit_reset(self) -> None:
        raise RuntimeError("MeshPlot 3D orbit controls are owned by the GPUI host")

    def orbit_rotate(self, delta_x: float, delta_y: float) -> None:
        del delta_x, delta_y
        raise RuntimeError("MeshPlot 3D orbit controls are owned by the GPUI host")

    def orbit_standard_view(self, view: Any) -> None:
        del view
        raise RuntimeError("MeshPlot 3D orbit controls are owned by the GPUI host")

    def orbit_zoom(self, delta: float) -> None:
        del delta
        raise RuntimeError("MeshPlot 3D orbit controls are owned by the GPUI host")

    def set_camera_aspect(self, width: float, height: float) -> None:
        del width, height
        raise RuntimeError("MeshPlot 3D camera state is owned by the GPUI host")

    def toggle_projection(self) -> None:
        raise RuntimeError("MeshPlot 3D camera state is owned by the GPUI host")

    def pick_at(
        self,
        mesh: Any,
        field: Any,
        index: Any,
        horizontal: Any,
        vertical: Any,
        point_2d: Any,
        plot_id: str,
        select: bool,
    ) -> Any:
        del mesh, field, index, horizontal, vertical, point_2d, plot_id, select
        raise RuntimeError("MeshPlot live picking is owned by the GPUI host")


def pick_3d(
    mesh: Any,
    field: Any,
    camera: Any,
    screen: Sequence[float],
    viewport: Sequence[float],
    plot_id: str,
) -> Any:
    del mesh, field, camera, screen, viewport, plot_id
    raise RuntimeError("3D mesh picking is owned by the GPUI host")


def pick_3d_with_bvh(
    mesh: Any,
    field: Any,
    bvh: Any,
    camera: Any,
    screen: Sequence[float],
    viewport: Sequence[float],
    plot_id: str,
) -> Any:
    del mesh, field, bvh, camera, screen, viewport, plot_id
    raise RuntimeError("3D mesh picking with retained BVH is owned by the GPUI host")


def pick_revolved_3d(
    source_mesh: Any,
    revolved: Any,
    field: Any,
    camera: Any,
    screen: Sequence[float],
    viewport: Sequence[float],
    plot_id: str,
) -> Any:
    del source_mesh, revolved, field, camera, screen, viewport, plot_id
    raise RuntimeError("revolved 3D mesh picking is owned by the GPUI host")


def pick_revolved_3d_with_bvh(
    source_mesh: Any,
    revolved: Any,
    derived_field: Any,
    bvh: Any,
    field_id: str | None,
    camera: Any,
    screen: Sequence[float],
    viewport: Sequence[float],
    plot_id: str,
) -> Any:
    del source_mesh, revolved, derived_field, bvh, field_id, camera, screen, viewport, plot_id
    raise RuntimeError("revolved 3D mesh picking with retained BVH is owned by the GPUI host")


@dataclass(frozen=True)
class MeshPlotSpec:
    geometry: MeshGeometry
    id: str = "mesh_plot"
    revision: int = 0
    field: MeshScalarField | None = None
    view: str = "planar"
    mode: str = "mesh"
    color_scale: str = "viridis"
    # ``{"symmetric": {"center": 0.0, "extent": "auto"}}`` or a
    # positive numeric extent mirrors Rust's ColorRange::Symmetric.
    color_range: str | tuple[float, float] | dict[str, Any] = "auto"
    # ``mask_nan`` converts NaN field samples into explicit invalid-mask
    # entries; ``reject`` preserves the strict default validation.
    missing_value_policy: str = "reject"
    wireframe: bool | Wireframe = True
    title: str | None = None
    width: float | None = None
    height: float | None = None
    fill: bool = False
    min_width: float | None = None
    min_height: float | None = None
    aspect_ratio: float | None = None
    selection: dict[str, Any] | None = None
    camera: dict[str, Any] | None = None
    viewport: dict[str, Any] | None = None
    contour_levels: dict[str, Any] | None = None
    equal_aspect: bool = True
    axes: dict[str, Any] | Axes2d | None = None
    interactions: Sequence[str] | PlotInteractions = _DEFAULT_INTERACTIONS
    toolbar: bool = True
    hidden_toolbar_actions: Sequence[str] = ()
    colorbar: dict[str, Any] | None = None
    renderer_backend: str = "auto"
    revolve: MeshRevolve | None = None

    def to_spec(self) -> dict[str, Any]:
        view = self.view.value if isinstance(self.view, MeshPlotView) else self.view
        mode = self.mode.value if isinstance(self.mode, MeshRenderMode) else self.mode
        wireframe = (
            self.wireframe.as_bool()
            if isinstance(self.wireframe, Wireframe)
            else self.wireframe
        )
        if not self.id.strip():
            raise ValueError("mesh plot id must not be empty")
        if view not in {"planar", "axisymmetric_section", "axisymmetric_revolve", "surface3d"}:
            raise ValueError(f"unsupported mesh plot view: {view!r}")
        if mode not in {"mesh", "scalar_fill", "filled_contours", "isolines", "fill_and_isolines"}:
            raise ValueError(f"unsupported mesh plot mode: {mode!r}")
        if self.color_scale not in {"viridis", "plasma", "inferno", "magma", "cividis", "turbo", "coolwarm", "cool_warm"}:
            raise ValueError(f"unsupported mesh plot color scale: {self.color_scale!r}")
        if mode != "mesh" and self.field is None:
            raise ValueError(f"mesh plot mode {mode!r} requires a scalar field")
        if self.missing_value_policy not in {"reject", "mask_nan"}:
            raise ValueError("missing_value_policy must be 'reject' or 'mask_nan'")
        geometry = self.geometry.to_spec()
        field = None if self.field is None else self.field.to_spec(self.missing_value_policy)
        if field is not None and "values" in field:
            expected = len(geometry["positions"]) if field.get("association", "vertex") == "vertex" else len(geometry["triangles"])
            if len(field["values"]) != expected:
                raise ValueError(f"mesh {field.get('association', 'vertex')} field must contain {expected} values")
            if mode in {"filled_contours", "isolines", "fill_and_isolines"} and field.get("association", "vertex") != "vertex":
                raise ValueError("mesh plot contours require a vertex field")
        if self.color_range != "auto":
            if isinstance(self.color_range, tuple):
                if len(self.color_range) != 2 or not all(float(value) == float(value) and abs(float(value)) < float("inf") for value in self.color_range) or self.color_range[0] >= self.color_range[1]:
                    raise ValueError("color_range must be increasing finite values")
            elif isinstance(self.color_range, dict):
                symmetric = self.color_range.get("symmetric")
                if set(self.color_range) != {"symmetric"} or not isinstance(symmetric, dict) or set(symmetric) != {"center", "extent"}:
                    raise ValueError("symmetric color_range must be {'symmetric': {'center': number, 'extent': 'auto' or positive number}}")
                center, extent = symmetric["center"], symmetric["extent"]
                if not isinstance(center, (int, float)) or not isfinite(float(center)):
                    raise ValueError("symmetric color_range center must be finite")
                if extent != "auto" and (not isinstance(extent, (int, float)) or not isfinite(float(extent)) or float(extent) <= 0):
                    raise ValueError("symmetric color_range extent must be 'auto' or a positive finite number")
            else:
                raise ValueError("color_range must be 'auto', a (min, max) tuple, or a symmetric range mapping")
        if not isinstance(self.revision, int) or self.revision < 0:
            raise ValueError("revision must be a non-negative integer")
        if (self.width is None) != (self.height is None):
            raise ValueError("mesh plot fixed size requires both width and height")
        for name, value in (
            ("width", self.width), ("height", self.height),
            ("min_width", self.min_width), ("min_height", self.min_height),
            ("aspect_ratio", self.aspect_ratio),
        ):
            if value is not None and (not isfinite(float(value)) or float(value) <= 0.0):
                raise ValueError(f"mesh plot {name} must be finite and positive")
        if (self.min_width is None) != (self.min_height is None):
            raise ValueError("mesh plot minimum size requires both dimensions")
        if not isinstance(self.fill, bool):
            raise TypeError("mesh plot fill must be bool")
        if self.fill and self.width is not None:
            raise ValueError("mesh plot fill and fixed size are mutually exclusive")
        if self.revolve is not None and view != "axisymmetric_revolve":
            raise ValueError("revolve settings require view='axisymmetric_revolve'")
        if self.contour_levels is not None:
            if not isinstance(self.contour_levels, dict):
                raise ValueError("contour_levels must be a mapping")
            count = self.contour_levels.get("count")
            values = self.contour_levels.get("values")
            if count is not None and (not isinstance(count, int) or isinstance(count, bool) or count <= 0):
                raise ValueError("contour_levels.count must be positive")
            if values is not None and (len(values) < 2 or any(not isfinite(float(value)) for value in values) or any(values[index] >= values[index + 1] for index in range(len(values) - 1))):
                raise ValueError("contour_levels.values must be increasing finite values")
            if count is None and values is None:
                raise ValueError("contour_levels requires count or values")
        raw_interactions = (
            self.interactions.to_names()
            if isinstance(self.interactions, PlotInteractions)
            else self.interactions
        )
        allowed_interactions = {"pan", "zoom", "inspect", "select", "reset", "fit"}
        if any(interaction not in allowed_interactions for interaction in raw_interactions) or len(set(raw_interactions)) != len(raw_interactions):
            raise ValueError("mesh plot interactions contain an unsupported or duplicate value")
        if not isinstance(self.toolbar, bool):
            raise TypeError("mesh plot toolbar must be bool")
        if self.renderer_backend not in {"auto", "wgpu"}:
            raise ValueError(
                f"unsupported mesh plot renderer backend {self.renderer_backend!r}"
            )
        allowed_toolbar_actions = {
            "fit", "reset", "open_mode_menu", "toggle_wireframe",
            "reset_color_range", "open_view_menu", "export",
        }
        hidden_toolbar_actions = list(self.hidden_toolbar_actions)
        if any(action not in allowed_toolbar_actions for action in hidden_toolbar_actions) or len(
            set(hidden_toolbar_actions)
        ) != len(hidden_toolbar_actions):
            raise ValueError("mesh plot hidden toolbar actions are unsupported or duplicated")
        interactions = list(raw_interactions)
        axes = _normalize_axes(self.axes)
        colorbar = _normalize_colorbar(self.colorbar)
        spec = {"kind": "mesh_plot", "schema_version": MESHPLOT_SCHEMA_VERSION, "id": self.id, "revision": self.revision, "geometry": geometry, "field": field, "view": view, "mode": mode, "color_scale": self.color_scale, "color_range": list(self.color_range) if isinstance(self.color_range, tuple) else self.color_range, "missing_value_policy": self.missing_value_policy, "wireframe": wireframe, "title": self.title, "width": self.width, "height": self.height, "selection": self.selection, "camera": self.camera, "viewport": self.viewport, "contour_levels": self.contour_levels, "equal_aspect": self.equal_aspect, "axes": axes, "interactions": interactions}
        spec["toolbar"] = self.toolbar
        spec["hidden_toolbar_actions"] = hidden_toolbar_actions
        spec["renderer_backend"] = self.renderer_backend
        spec["colorbar"] = colorbar
        spec["fill"] = self.fill
        spec["min_width"] = self.min_width
        spec["min_height"] = self.min_height
        spec["aspect_ratio"] = self.aspect_ratio
        if view == "axisymmetric_revolve":
            spec["revolve"] = (self.revolve or MeshRevolve()).to_spec()
        if "positions" in geometry and len(json.dumps(spec, separators=(",", ":")).encode("utf-8")) > MAX_INLINE_MESH_BYTES:
            raise ValueError(
                "inline mesh plot payload exceeds 256 KiB; use ResourceStore mesh handles"
            )
        return spec


def geometry(positions: Sequence[Sequence[float]], triangles: Sequence[Sequence[int]], *, id: str = "mesh", vertex_ids: Sequence[int] | None = None, cell_ids: Sequence[int] | None = None, resource_id: str | None = None, generation: int | None = None) -> MeshGeometry:
    return MeshGeometry(positions, triangles, id, vertex_ids, cell_ids, resource_id, generation)


def resource_geometry(resource_id: str, generation: int, *, id: str = "mesh", vertex_ids: Sequence[int] | None = None, cell_ids: Sequence[int] | None = None, triangles_resource_id: str | None = None, triangles_generation: int | None = None, vertex_ids_resource_id: str | None = None, vertex_ids_generation: int | None = None, cell_ids_resource_id: str | None = None, cell_ids_generation: int | None = None) -> MeshGeometry:
    """Reference geometry sent through :class:`ResourceStore` mesh frames.

    Native rendering requires explicit position and triangle resources because
    positions and indices have different portable dtypes. Prefer
    :func:`resource_geometry_from_resources` for resources returned by
    :class:`ResourceStore`.
    """
    if triangles_resource_id is None:
        raise ValueError(
            "resource_geometry requires triangles_resource_id and "
            "triangles_generation; use resource_geometry_from_resources"
        )
    return MeshGeometry(
        positions=(), triangles=(), id=id, vertex_ids=vertex_ids, cell_ids=cell_ids,
        positions_resource_id=resource_id, positions_generation=generation,
        triangles_resource_id=triangles_resource_id,
        triangles_generation=triangles_generation,
        vertex_ids_resource_id=vertex_ids_resource_id,
        vertex_ids_generation=vertex_ids_generation,
        cell_ids_resource_id=cell_ids_resource_id,
        cell_ids_generation=cell_ids_generation,
    )


def resource_geometry_from_resources(
    positions: Resource,
    triangles: Resource,
    *,
    id: str = "mesh",
    vertex_ids: Sequence[int] | None = None,
    cell_ids: Sequence[int] | None = None,
    vertex_ids_resource: Resource | None = None,
    cell_ids_resource: Resource | None = None,
) -> MeshGeometry:
    """Create geometry backed by separate position and index resources."""
    return resource_geometry(
        positions.id,
        positions.generation,
        id=id,
        vertex_ids=vertex_ids,
        cell_ids=cell_ids,
        triangles_resource_id=triangles.id,
        triangles_generation=triangles.generation,
        vertex_ids_resource_id=None if vertex_ids_resource is None else vertex_ids_resource.id,
        vertex_ids_generation=None if vertex_ids_resource is None else vertex_ids_resource.generation,
        cell_ids_resource_id=None if cell_ids_resource is None else cell_ids_resource.id,
        cell_ids_generation=None if cell_ids_resource is None else cell_ids_resource.generation,
    )


def scalar_field(values: Sequence[float], *, association: str = "vertex", id: str = "field", label: str | None = None, unit: str | None = None, valid: Sequence[bool] | None = None) -> MeshScalarField:
    if association not in {"vertex", "cell"}: raise ValueError("association must be 'vertex' or 'cell'")
    if not id.strip(): raise ValueError("mesh field id must not be empty")
    values = tuple(values)
    if any(
        not isinstance(value, (int, float))
        or (not isfinite(float(value)) and not isnan(float(value)))
        for value in values
    ):
        raise ValueError("mesh field values must be finite numbers or NaN")
    if valid is not None and len(valid) != len(values): raise ValueError("mesh field valid mask length must match values")
    return MeshScalarField(values, association, id, label, unit, valid)


def revolve(*, radial: str = "x", axial: str = "z", start_angle: float = 0.0, sweep_angle: float = tau, segments: int = 64, end_caps: bool = False) -> MeshRevolve:
    return MeshRevolve(radial, axial, start_angle, sweep_angle, segments, end_caps)


def resource_field(resource_id: str, generation: int, *, association: str = "vertex", id: str = "field", label: str | None = None, unit: str | None = None, valid_resource_id: str | None = None, valid_generation: int | None = None) -> MeshScalarField:
    """Reference a scalar field sent through :class:`ResourceStore` frames."""
    if association not in {"vertex", "cell"}:
        raise ValueError("association must be 'vertex' or 'cell'")
    return MeshScalarField(
        values=(), association=association, id=id, label=label, unit=unit,
        resource_id=resource_id, generation=generation,
        valid_resource_id=valid_resource_id, valid_generation=valid_generation,
    )


def plot(
    mesh: MeshGeometry | None = None,
    field: MeshScalarField | None = None,
    *,
    id: str = "mesh_plot",
    geometry: MeshGeometry | None = None,
    revision: int = 0,
    view: str = "planar",
    mode: str = "mesh",
    color_scale: str = "viridis",
    color_range: str | tuple[float, float] | dict[str, Any] = "auto",
    missing_value_policy: str = "reject",
    wireframe: bool = True,
    title: str | None = None,
    width: float | None = None,
    height: float | None = None,
    selection: dict[str, Any] | None = None,
    camera: dict[str, Any] | None = None,
    viewport: dict[str, Any] | None = None,
    contour_levels: dict[str, Any] | None = None,
    equal_aspect: bool = True,
    axes: dict[str, Any] | None = None,
    interactions: Sequence[str] = _DEFAULT_INTERACTIONS,
    revolve: MeshRevolve | None = None,
) -> MeshPlotSpec:
    """Build a plot; ``geometry=`` is accepted alongside the short positional form."""
    geometry = geometry or mesh
    if geometry is None:
        raise TypeError("meshplot.plot requires geometry")
    return MeshPlotSpec(
        geometry=geometry,
        id=geometry.id if id == "mesh_plot" else id,
        field=field,
        revision=revision,
        view=view,
        mode=mode,
        color_scale=color_scale,
        color_range=color_range,
        missing_value_policy=missing_value_policy,
        wireframe=wireframe,
        title=title,
        width=width,
        height=height,
        selection=selection,
        camera=camera,
        viewport=viewport,
        contour_levels=contour_levels,
        equal_aspect=equal_aspect,
        axes=axes,
        interactions=interactions,
        revolve=revolve,
    )
