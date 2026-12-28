"""V2 columnar resources and declarative data bindings.

Values deliberately never appear in ``to_spec``: a view binds the stable
resource identity and generation, while the session transport owns payload
publication.  The implementation is dependency-free; optional dataframe and
Arrow adapters are discovered only when callers use them.
"""
from __future__ import annotations

import struct
import sys

from collections.abc import Iterable, Iterator, Mapping, Sequence
from contextlib import AbstractContextManager
from dataclasses import dataclass, field as dataclass_field
from hashlib import sha256
from typing import Any
from uuid import uuid4


class _Unset:
    def __repr__(self) -> str:
        return "UNSET"


UNSET = _Unset()


class DataError(ValueError):
    """Base class for path-qualified v2 data declaration errors."""


class SchemaError(DataError):
    pass


class ClosedResourceError(DataError):
    pass


class MutationError(DataError):
    pass
class DataTransportError(DataError):
    """A resource cannot be encoded for binary host publication."""
    pass


@dataclass(frozen=True)
class Expr:
    """A serializable expression AST; it never evaluates Python source."""

    op: str
    args: tuple[Any, ...]

    def _binary(self, op: str, other: Any) -> "Expr":
        return Expr(op, (self, _expr_value(other)))

    def __eq__(self, other: object) -> "Expr":  # type: ignore[override]
        return self._binary("eq", other)

    def __ne__(self, other: object) -> "Expr":  # type: ignore[override]
        return self._binary("ne", other)

    def __lt__(self, other: Any) -> "Expr":
        return self._binary("lt", other)

    def __le__(self, other: Any) -> "Expr":
        return self._binary("le", other)

    def __gt__(self, other: Any) -> "Expr":
        return self._binary("gt", other)

    def __ge__(self, other: Any) -> "Expr":
        return self._binary("ge", other)

    def __and__(self, other: Any) -> "Expr":
        return self._binary("and", other)

    def __or__(self, other: Any) -> "Expr":
        return self._binary("or", other)

    def __invert__(self) -> "Expr":
        return Expr("not", (self,))

    def is_null(self) -> "Expr":
        return Expr("is_null", (self,))

    def isin(self, values: Sequence[str | int | float | bool | None]) -> "Expr":
        if not values:
            raise DataError("isin requires at least one literal")
        return Expr("in", (self, tuple(_expr_value(value) for value in values)))

    def to_spec(self) -> dict[str, Any]:
        return {"op": self.op, "args": [_expr_spec(arg) for arg in self.args]}


def _expr_value(value: Any) -> Any:
    if isinstance(value, Expr) or value is None or isinstance(value, (str, int, float, bool)):
        return value
    raise DataError(f"expression literal has unsupported type {type(value).__name__}")


def _expr_spec(value: Any) -> Any:
    if isinstance(value, Expr):
        return value.to_spec()
    if isinstance(value, tuple):
        return [_expr_spec(item) for item in value]
    return value


def col(name: str) -> Expr:
    if not isinstance(name, str) or not name:
        raise DataError("column name must be a non-empty string")
    return Expr("field", (name,))


@dataclass(frozen=True)
class FieldRef:
    """Explicit table-template field reference, distinct from a filter AST."""

    name: str

    def __post_init__(self) -> None:
        if not self.name:
            raise DataError("field reference must be a non-empty string")

    def to_spec(self) -> dict[str, str]:
        return {"kind": "field_ref", "field": self.name}


def field(name: str) -> FieldRef:
    return FieldRef(name)


@dataclass(frozen=True)
class Categorical:
    """Dictionary-encoded column input without an optional Arrow dependency."""

    codes: Sequence[int | None]
    categories: Sequence[str]

    def values(self) -> tuple[str | None, ...]:
        if not self.categories:
            raise DataError("categorical column requires at least one category")
        values: list[str | None] = []
        for code in self.codes:
            if code is None:
                values.append(None)
            elif code < 0 or code >= len(self.categories):
                raise DataError("categorical code is outside category range")
            else:
                values.append(self.categories[code])
        return tuple(values)


@dataclass(frozen=True)
class DatasetView:
    dataset: "Dataset"
    operations: tuple[dict[str, Any], ...] = ()

    @property
    def available_fields(self) -> tuple[str, ...]:
        fields = self.dataset.schema
        group_fields: tuple[str, ...] = ()
        for operation in self.operations:
            kind = operation.get("op")
            if kind == "select":
                fields = tuple(operation["fields"])
            elif kind == "group_by":
                group_fields = tuple(operation["fields"])
            elif kind == "aggregate":
                fields = (*group_fields, *operation["aggregations"].keys())
                group_fields = ()
        return fields

    def _validate_fields(self, fields: Iterable[str]) -> None:
        available = set(self.available_fields)
        missing = [field for field in fields if field not in available]
        if missing:
            raise DataError(
                "DatasetView fields are unavailable: " + ", ".join(sorted(set(missing)))
            )

    def filter(self, expression: Expr) -> "DatasetView":
        if not isinstance(expression, Expr):
            raise DataError("DatasetView.filter requires a data.Expr")
        if any(operation.get("op") == "aggregate" for operation in self.operations):
            raise DataError("DatasetView.filter after aggregate is not supported")
        spec = expression.to_spec()
        def expression_fields(value: Any) -> list[str]:
            if not isinstance(value, dict):
                return []
            if value.get("op") == "field":
                args = value.get("args", ())
                return [args[0]] if args and isinstance(args[0], str) else []
            return [
                field
                for argument in value.get("args", ())
                for field in expression_fields(argument)
            ]

        self._validate_fields(expression_fields(spec))
        return self._with("filter", expression=spec)

    def select(self, *fields: str) -> "DatasetView":
        if not fields:
            raise DataError("select requires at least one field")
        if len(set(fields)) != len(fields):
            raise DataError("select fields must be unique")
        if self.selected_fields is not None:
            raise DataError("DatasetView supports one select operation")
        self._validate_fields(fields)
        return self._with("select", fields=list(fields))

    def sort(self, field: str, *, descending: bool = False) -> "DatasetView":
        self._validate_fields((field,))
        if any(operation.get("op") == "sort" for operation in self.operations):
            raise DataError("DatasetView supports one sort operation")
        if any(operation.get("op") == "range" for operation in self.operations):
            raise DataError("DatasetView.sort must precede range")
        if self.selected_fields is not None and field not in self.selected_fields:
            raise DataError("sort field is unavailable after DatasetView.select")
        return self._with("sort", field=field, descending=bool(descending))

    @property
    def selected_fields(self) -> tuple[str, ...] | None:
        for operation in self.operations:
            if operation.get("op") == "select":
                return tuple(operation["fields"])
        return None

    def group_by(self, *fields: str) -> "DatasetView":
        if not fields:
            raise DataError("group_by requires at least one field")
        if len(set(fields)) != len(fields):
            raise DataError("group_by fields must be unique")
        if any(operation.get("op") in {"group_by", "aggregate"} for operation in self.operations):
            raise DataError("DatasetView supports one grouping stage")
        self._validate_fields(fields)
        return self._with("group_by", fields=list(fields))

    def aggregate(self, **aggregations: str) -> "DatasetView":
        if not aggregations:
            raise DataError("aggregate requires at least one named aggregation")
        if any(operation.get("op") == "aggregate" for operation in self.operations):
            raise DataError("DatasetView supports one aggregation stage")
        supported = {"count", "sum", "mean", "min", "max", "first", "last"}
        encoded: dict[str, str] = {}
        group_fields = next(
            (
                tuple(operation["fields"])
                for operation in reversed(self.operations)
                if operation.get("op") == "group_by"
            ),
            (),
        )
        for output, expression in aggregations.items():
            if not output or ":" not in expression:
                raise DataError("aggregation must be output='operation:field'")
            if output in group_fields:
                raise DataError(f"aggregation output {output!r} conflicts with group field")
            operation, field = expression.split(":", 1)
            if operation not in supported:
                raise DataError(f"unsupported aggregation {operation!r}")
            if operation == "count" and field == "*":
                pass
            else:
                self._validate_fields((field,))
            encoded[output] = expression
        return self._with("aggregate", aggregations=encoded)

    def bin(self, field: str, *, count: int) -> "DatasetView":
        self._validate_fields((field,))
        if count <= 0:
            raise DataError("bin count must be positive")
        return self._with("bin", field=field, count=int(count))

    def window(self, *, size: int, step: int = 1) -> "DatasetView":
        if size <= 0 or step <= 0:
            raise DataError("window size and step must be positive")
        return self._with("window", size=int(size), step=int(step))

    def range(self, start: int, stop: int) -> "DatasetView":
        if start < 0 or stop < start:
            raise DataError("range must satisfy 0 <= start <= stop")
        return self._with("range", start=start, stop=stop)

    def _with(self, op: str, **payload: Any) -> "DatasetView":
        return DatasetView(self.dataset, self.operations + ({"op": op, **payload},))

    def to_spec(self) -> dict[str, Any]:
        return {"kind": "dataset_view", "dataset": self.dataset.to_spec(), "operations": list(self.operations)}


@dataclass(frozen=True)
class DataBinding:
    """Maps dataset fields to chart/table semantic roles."""

    source: "Dataset | DatasetView | ArrayData"
    roles: Mapping[str, str] = dataclass_field(default_factory=dict)

    def role(self, name: str, field_name: str) -> "DataBinding":
        if not name or not field_name:
            raise DataError("binding role and field must be non-empty strings")
        if isinstance(self.source, DatasetView):
            self.source._validate_fields((field_name,))
        elif isinstance(self.source, Dataset):
            self.source._validate_fields((field_name,))
        return DataBinding(self.source, {**self.roles, name: field_name})

    def x(self, field_name: str) -> "DataBinding":
        return self.role("x", field_name)

    def y(self, field_name: str) -> "DataBinding":
        return self.role("y", field_name)

    def y0(self, field_name: str) -> "DataBinding":
        return self.role("y0", field_name)

    def y2(self, field_name: str) -> "DataBinding":
        return self.role("y2", field_name)

    def color(self, field_name: str) -> "DataBinding":
        return self.role("color", field_name)

    def size(self, field_name: str) -> "DataBinding":
        return self.role("size", field_name)

    def label(self, field_name: str) -> "DataBinding":
        return self.role("label", field_name)

    def series(self, field_name: str) -> "DataBinding":
        return self.role("series", field_name)

    def dash(self, field_name: str) -> "DataBinding":
        return self.role("dash", field_name)

    def row_id(self, field_name: str) -> "DataBinding":
        return self.role("row_id", field_name)

    def tooltip(self, field_name: str) -> "DataBinding":
        return self.role("tooltip", field_name)

    def accessibility_description(self, field_name: str) -> "DataBinding":
        return self.role("accessibility_description", field_name)

    def to_spec(self) -> dict[str, Any]:
        return {"kind": "data_binding", "source": self.source.to_spec(), "roles": dict(self.roles)}


# ---------------------------------------------------------------------------
# Built-in Arrow IPC stream encoding.
#
# Dataset publication needs Arrow IPC bytes even when neither pyarrow nor the
# compiled ``gpui_toolkit._native`` extension is installed (both stay
# optional so declarations install dependency-free). This encoder covers
# exactly the logical types the native ``dataset_arrow_ipc`` accepts — null,
# bool, int64, float64, and utf8 (dictionary-typed columns already hold
# plain strings after normalization) — as a single-record-batch stream the
# host reads with a standard IPC stream reader. Nested, temporal, and opaque
# values still require pyarrow.
# ---------------------------------------------------------------------------

_IPC_METADATA_VERSION_V5 = 4
_IPC_HEADER_SCHEMA = 1
_IPC_HEADER_RECORD_BATCH = 3

_IPC_TYPE_NULL = 1
_IPC_TYPE_INT = 2
_IPC_TYPE_FLOATING_POINT = 3
_IPC_TYPE_UTF8 = 5
_IPC_TYPE_BOOL = 6

_IPC_FLOATING_POINT_SINGLE = 1
_IPC_FLOATING_POINT_DOUBLE = 2


class _ContiguousBufferColumn(Sequence[Any]):
    """Zero-copy wrapper around a 1D C-contiguous little-endian numeric buffer."""

    __slots__ = (
        "_view",
        "_raw_bytes",
        "_struct_fmt",
        "_length",
        "logical_type",
        "ipc_type_id",
        "ipc_type_slots",
    )

    def __init__(
        self,
        *,
        view: memoryview | None,
        raw_bytes: bytes | None,
        struct_fmt: str,
        length: int,
        logical_type: str,
        ipc_type_id: int,
        ipc_type_slots: list[tuple[int, bytes]],
    ) -> None:
        self._view = view
        self._raw_bytes = raw_bytes
        self._struct_fmt = struct_fmt
        self._length = length
        self.logical_type = logical_type
        self.ipc_type_id = ipc_type_id
        self.ipc_type_slots = ipc_type_slots

    def __len__(self) -> int:
        return self._length

    def __getitem__(self, index: int | slice) -> Any:  # type: ignore[override]
        if isinstance(index, slice):
            if self._view is not None:
                return tuple(self._view[index])
            indices = range(*index.indices(self._length))
            return tuple(self[i] for i in indices)
        if index < 0:
            index += self._length
        if not 0 <= index < self._length:
            raise IndexError("buffer column index out of range")
        if self._view is not None:
            return self._view[index]
        assert self._raw_bytes is not None
        stride = struct.calcsize(self._struct_fmt)
        offset = index * stride
        return struct.unpack_from(self._struct_fmt, self._raw_bytes, offset)[0]

    def __iter__(self) -> Iterator[Any]:
        if self._view is not None:
            return iter(self._view)
        assert self._raw_bytes is not None
        return (item[0] for item in struct.iter_unpack(self._struct_fmt, self._raw_bytes))

    def tobytes(self) -> bytes:
        if self._view is not None:
            return self._view.cast("B").tobytes()
        assert self._raw_bytes is not None
        return self._raw_bytes


def _buffer_spec_from_format(
    fmt: str, itemsize: int
) -> tuple[str, str, int, list[tuple[int, bytes]]] | None:
    little = sys.byteorder == "little"
    if fmt == "<d" or (little and fmt == "d"):
        if itemsize == 8:
            return (
                "<d",
                "float64",
                _IPC_TYPE_FLOATING_POINT,
                [(0, struct.pack("<h", _IPC_FLOATING_POINT_DOUBLE))],
            )
    elif fmt == "<f" or (little and fmt == "f"):
        if itemsize == 4:
            return (
                "<f",
                "float64",
                _IPC_TYPE_FLOATING_POINT,
                [(0, struct.pack("<h", _IPC_FLOATING_POINT_SINGLE))],
            )
    elif fmt in {"<q", "<l"} or (little and fmt in {"q", "l"}):
        if itemsize in {4, 8}:
            return (
                "<q" if itemsize == 8 else "<i",
                "int64",
                _IPC_TYPE_INT,
                [(0, struct.pack("<i", itemsize * 8)), (1, b"\x01")],
            )
    elif fmt in {"<Q", "<L"} or (little and fmt in {"Q", "L"}):
        if itemsize in {4, 8}:
            return (
                "<Q" if itemsize == 8 else "<I",
                "int64",
                _IPC_TYPE_INT,
                [(0, struct.pack("<i", itemsize * 8)), (1, b"\x00")],
            )
    elif fmt == "<i" or (little and fmt == "i"):
        if itemsize == 4:
            return (
                "<i",
                "int64",
                _IPC_TYPE_INT,
                [(0, struct.pack("<i", 32)), (1, b"\x01")],
            )
    elif fmt == "<I" or (little and fmt == "I"):
        if itemsize == 4:
            return (
                "<I",
                "int64",
                _IPC_TYPE_INT,
                [(0, struct.pack("<i", 32)), (1, b"\x00")],
            )
    elif fmt == "<h" or (little and fmt == "h"):
        if itemsize == 2:
            return (
                "<h",
                "int64",
                _IPC_TYPE_INT,
                [(0, struct.pack("<i", 16)), (1, b"\x01")],
            )
    elif fmt == "<H" or (little and fmt == "H"):
        if itemsize == 2:
            return (
                "<H",
                "int64",
                _IPC_TYPE_INT,
                [(0, struct.pack("<i", 16)), (1, b"\x00")],
            )
    elif fmt == "b" and itemsize == 1:
        return ("<b", "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 8)), (1, b"\x01")])
    elif fmt == "B" and itemsize == 1:
        return ("<B", "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 8)), (1, b"\x00")])
    return None


def _buffer_spec_from_dtype_name(
    dtype_name: str,
) -> tuple[str, int, str, int, list[tuple[int, bytes]]] | None:
    name = dtype_name.strip().lower()
    little = sys.byteorder == "little"
    if name in {"<f8", "f64", "f64le"} or (little and name == "float64"):
        return ("<d", 8, "float64", _IPC_TYPE_FLOATING_POINT, [(0, struct.pack("<h", _IPC_FLOATING_POINT_DOUBLE))])
    if name in {"<f4", "f32", "f32le"} or (little and name == "float32"):
        return ("<f", 4, "float64", _IPC_TYPE_FLOATING_POINT, [(0, struct.pack("<h", _IPC_FLOATING_POINT_SINGLE))])
    if name in {"<i8", "i64", "i64le"} or (little and name == "int64"):
        return ("<q", 8, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 64)), (1, b"\x01")])
    if name in {"<u8", "u64", "u64le"} or (little and name == "uint64"):
        return ("<Q", 8, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 64)), (1, b"\x00")])
    if name in {"<i4", "i32", "i32le"} or (little and name == "int32"):
        return ("<i", 4, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 32)), (1, b"\x01")])
    if name in {"<u4", "u32", "u32le"} or (little and name == "uint32"):
        return ("<I", 4, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 32)), (1, b"\x00")])
    if name in {"<i2", "i16", "i16le"} or (little and name == "int16"):
        return ("<h", 2, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 16)), (1, b"\x01")])
    if name in {"<u2", "u16", "u16le"} or (little and name == "uint16"):
        return ("<H", 2, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 16)), (1, b"\x00")])
    if name in {"|i1", "i8", "int8"}:
        return ("<b", 1, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 8)), (1, b"\x01")])
    if name in {"|u1", "u8", "uint8"}:
        return ("<B", 1, "int64", _IPC_TYPE_INT, [(0, struct.pack("<i", 8)), (1, b"\x00")])
    return None


def _try_extract_buffer_column(values: Any) -> _ContiguousBufferColumn | None:
    if isinstance(values, _ContiguousBufferColumn):
        return values
    if isinstance(values, (str, bytes, bytearray, list, tuple, Mapping, Categorical)):
        return None
    candidate = values
    if hasattr(values, "to_numpy"):
        try:
            candidate = values.to_numpy(zero_copy_only=True)
        except TypeError:
            try:
                candidate = values.to_numpy()
            except Exception:
                candidate = values
        except Exception:
            candidate = values
    view: memoryview | None = None
    if isinstance(candidate, memoryview):
        view = candidate
    else:
        try:
            view = memoryview(candidate)
        except TypeError:
            view = None
    if view is not None:
        if view.ndim != 1 or not view.c_contiguous:
            return None
        # Raw byte buffers without explicit numeric dtype stay plain bytes/tuples unless typed.
        if view.format == "B" and isinstance(candidate, (bytes, bytearray)):
            return None
        spec = _buffer_spec_from_format(view.format, view.itemsize)
        if spec is None:
            return None
        struct_fmt, logical_type, ipc_type_id, ipc_type_slots = spec
        return _ContiguousBufferColumn(
            view=view,
            raw_bytes=None,
            struct_fmt=struct_fmt,
            length=len(view),
            logical_type=logical_type,
            ipc_type_id=ipc_type_id,
            ipc_type_slots=ipc_type_slots,
        )
    if hasattr(candidate, "tobytes") and hasattr(candidate, "dtype"):
        flags = getattr(candidate, "flags", None)
        is_contiguous = bool(
            getattr(candidate, "c_contiguous", getattr(flags, "c_contiguous", False))
        )
        if is_contiguous:
            spec2 = _buffer_spec_from_dtype_name(str(candidate.dtype))
            if spec2 is not None:
                struct_fmt, itemsize, logical_type, ipc_type_id, ipc_type_slots = spec2
                raw = bytes(candidate.tobytes())
                if len(raw) % itemsize == 0:
                    return _ContiguousBufferColumn(
                        view=None,
                        raw_bytes=raw,
                        struct_fmt=struct_fmt,
                        length=len(raw) // itemsize,
                        logical_type=logical_type,
                        ipc_type_id=ipc_type_id,
                        ipc_type_slots=ipc_type_slots,
                    )
    return None


class _IpcFlatBuilder:
    """Minimal forward-assembling FlatBuffers writer for Arrow IPC envelopes.

    Only the node types an IPC schema/record-batch envelope needs are
    supported: fixed-width scalars, strings, uoffset vectors, and inline
    struct vectors. FlatBuffers offsets are unsigned forward references, so
    every object is reserved before its children are placed and slots are
    backpatched once the child positions are known. Tables are finalized
    with :meth:`table_end` immediately after their slots are filled so the
    inline table length stays exact. The root table is built first. Four
    bytes for the root pointer are reserved up front so builder positions
    already match the finished message layout; :meth:`finish` patches the
    root offset into them. Reserving (instead of prepending) matters for
    alignment: readers verify 8-byte scalar alignment, and a trailing
    prepend would shift every 8-aligned builder position by four.
    """

    def __init__(self) -> None:
        self.buf = bytearray(b"\x00\x00\x00\x00")

    def _pad_to(self, alignment: int) -> None:
        pad = (-len(self.buf)) % alignment
        if pad:
            self.buf += b"\x00" * pad

    def set_bytes(self, pos: int, payload: bytes) -> None:
        """Write an inline scalar payload into a reserved slot."""
        if len(payload) not in (1, 2, 4, 8):
            raise DataTransportError(
                f"IPC table slot has unsupported width {len(payload)}"
            )
        self.buf[pos : pos + len(payload)] = payload

    def set_struct(self, pos: int, blob: bytes) -> None:
        """Write one FieldNode/Buffer struct into a reserved vector element."""
        if len(blob) != 16:
            raise DataTransportError("IPC struct element must be 16 bytes")
        self.buf[pos : pos + 16] = blob

    def set_forward_ref(self, slot: int, target: int) -> None:
        """Store an unsigned forward offset from ``slot`` to ``target``."""
        value = target - slot
        if value < 0 or value > 0xFFFFFFFF:
            raise DataTransportError("IPC forward reference out of range")
        struct.pack_into("<I", self.buf, slot, value)

    def table_begin(
        self, widths: list[tuple[int, int]]
    ) -> tuple[int, dict[int, int], int]:
        """Reserve a table; ``widths`` maps field ids to slot widths.

        Returns the table position, slot positions, and inline end. The
        inline end is captured here because children placed afterwards must
        not leak into the table length recorded in the vtable.
        """
        # FlatBuffers readers verify scalar alignment, so a table holding an
        # 8-byte slot (e.g. Message.bodyLength) must itself start 8-aligned.
        # This mirrors the C++ builder's max-field-alignment tracking.
        start_align = 4
        for _, width in widths:
            if width > start_align:
                start_align = width
        self._pad_to(start_align)
        table_pos = len(self.buf)
        self.buf += b"\x00\x00\x00\x00"
        slots: dict[int, int] = {}
        for field_id, width in sorted(widths):
            if width not in (1, 2, 4, 8):
                raise DataTransportError(
                    f"IPC table slot {field_id} has unsupported width {width}"
                )
            self._pad_to(width)
            slots[field_id] = len(self.buf)
            self.buf += b"\x00" * width
        return table_pos, slots, len(self.buf)

    def table_end(self, table_pos: int, slots: dict[int, int], inline_end: int) -> None:
        """Append the vtable and backpatch the table's vtable offset.

        The stored offset is ``table_pos - vtable_pos``: readers subtract
        it from the table position, so the vtable may sit on either side.
        """
        table_len = inline_end - table_pos
        self._pad_to(2)
        vtable_pos = len(self.buf)
        max_id = max(slots) if slots else -1
        self.buf += struct.pack("<HH", 4 + 2 * (max_id + 1), table_len)
        for field_id in range(max_id + 1):
            self.buf += struct.pack("<H", slots[field_id] - table_pos if field_id in slots else 0)
        struct.pack_into("<i", self.buf, table_pos, table_pos - vtable_pos)

    def scalar_table(self, fields: list[tuple[int, bytes]]) -> int:
        """Encode a table with only inline scalar payloads, in one step."""
        table_pos, slots, inline_end = self.table_begin(
            [(field_id, len(payload)) for field_id, payload in fields]
        )
        for field_id, payload in fields:
            self.set_bytes(slots[field_id], payload)
        self.table_end(table_pos, slots, inline_end)
        return table_pos

    def string(self, value: str) -> int:
        """Encode a UTF-8 string object."""
        data = value.encode("utf-8")
        self._pad_to(4)
        pos = len(self.buf)
        self.buf += struct.pack("<I", len(data)) + data + b"\x00"
        return pos

    def vector_begin(self, count: int, stride: int, align: int) -> tuple[int, int]:
        """Reserve a vector header plus ``count`` elements of ``stride`` bytes.

        Returns the vector position and the first element slot; element
        slots are filled with :meth:`set_forward_ref` (uoffset vectors) or
        :meth:`set_bytes` (inline struct vectors) once children are placed.
        """
        pad = (-(len(self.buf) + 4)) % align
        if pad:
            self.buf += b"\x00" * pad
        pos = len(self.buf)
        self.buf += struct.pack("<I", count)
        first = len(self.buf)
        self.buf += b"\x00" * (count * stride)
        return pos, first

    def finish(self, root: int) -> bytes:
        """Patch the root pointer reserved up front and return the message."""
        if not 0 < root < len(self.buf):
            raise DataTransportError("IPC envelope root is out of range")
        struct.pack_into("<I", self.buf, 0, root)
        return bytes(self.buf)


def _ipc_pad(buffer: bytes) -> bytes:
    """Pad a message body buffer to the IPC 8-byte boundary."""
    return buffer + b"\x00" * ((-len(buffer)) % 8)


def _ipc_validity(values: Sequence[Any]) -> tuple[bytes, int]:
    """Pack the LSB-first validity bitmap; returns bitmap and null count."""
    bitmap = bytearray()
    bits = 0
    nulls = 0
    for index, value in enumerate(values):
        if value is None:
            nulls += 1
        else:
            bits |= 1 << (index % 8)
        if index % 8 == 7:
            bitmap.append(bits)
            bits = 0
    if len(values) % 8:
        bitmap.append(bits)
    return bytes(bitmap), nulls


def _ipc_encode_column(
    dataset_id: str, name: str, logical: str, values: Sequence[Any]
) -> tuple[int, list[tuple[int, bytes]], list[bytes], int]:
    """Encode one column; returns type id, type slots, body buffers, nulls."""
    error = DataTransportError(
        f"built-in dataset transport does not support logical type {logical!r} "
        f"in column {name!r}; install pyarrow for nested or temporal values"
    )
    if isinstance(values, _ContiguousBufferColumn):
        return (
            values.ipc_type_id,
            values.ipc_type_slots,
            [b"", values.tobytes()],
            0,
        )
    if logical == "null":
        return _IPC_TYPE_NULL, [], [], len(values)
    if logical == "bool":
        bits = 0
        data = bytearray()
        for index, value in enumerate(values):
            if value is None:
                pass
            elif value is True:
                bits |= 1 << (index % 8)
            elif value is not False:
                raise DataTransportError(
                    f"dataset {dataset_id!r} column {name!r} value at row {index} "
                    f"is incompatible with bool"
                )
            if index % 8 == 7:
                data.append(bits)
                bits = 0
        if len(values) % 8:
            data.append(bits)
        validity, nulls = _ipc_validity(values)
        buffers = [validity if nulls else b"", bytes(data)]
        return _IPC_TYPE_BOOL, [], buffers, nulls
    if logical == "int64":
        packed: list[int] = []
        for index, value in enumerate(values):
            if value is None:
                packed.append(0)
            elif isinstance(value, int) and not isinstance(value, bool):
                if not -(1 << 63) <= value < (1 << 63):
                    raise DataTransportError(
                        f"dataset {dataset_id!r} column {name!r} value at row {index} "
                        f"is out of int64 range"
                    )
                packed.append(value)
            else:
                raise DataTransportError(
                    f"dataset {dataset_id!r} column {name!r} value at row {index} "
                    f"is incompatible with int64"
                )
        validity, nulls = _ipc_validity(values)
        data_blob = struct.pack(f"<{len(packed)}q", *packed)
        buffers = [validity if nulls else b"", data_blob]
        return (
            _IPC_TYPE_INT,
            [(0, struct.pack("<i", 64)), (1, b"\x01")],
            buffers,
            nulls,
        )
    if logical == "float64":
        doubles: list[float] = []
        for index, value in enumerate(values):
            if value is None:
                doubles.append(0.0)
            elif isinstance(value, float):
                doubles.append(value)
            elif isinstance(value, int) and not isinstance(value, bool):
                try:
                    doubles.append(float(value))
                except OverflowError as overflow:
                    raise DataTransportError(
                        f"dataset {dataset_id!r} column {name!r} value at row {index} "
                        f"is incompatible with float64"
                    ) from overflow
            else:
                raise DataTransportError(
                    f"dataset {dataset_id!r} column {name!r} value at row {index} "
                    f"is incompatible with float64"
                )
        validity, nulls = _ipc_validity(values)
        try:
            data = struct.pack(f"<{len(doubles)}d", *doubles)
        except (struct.error, OverflowError) as error:
            raise DataTransportError(
                f"dataset {dataset_id!r} column {name!r} cannot encode float64"
            ) from error
        buffers = [validity if nulls else b"", data]
        return (
            _IPC_TYPE_FLOATING_POINT,
            [(0, struct.pack("<h", _IPC_FLOATING_POINT_DOUBLE))],
            buffers,
            nulls,
        )
    if logical in ("utf8", "dictionary"):
        encoded: list[bytes] = []
        for index, value in enumerate(values):
            if value is None:
                encoded.append(b"")
            elif isinstance(value, str):
                encoded.append(value.encode("utf-8"))
            else:
                raise DataTransportError(
                    f"dataset {dataset_id!r} column {name!r} value at row {index} "
                    f"is incompatible with utf8"
                )
        offsets = bytearray()
        cursor = 0
        for blob in encoded:
            offsets += struct.pack("<i", cursor)
            cursor += len(blob)
        offsets += struct.pack("<i", cursor)
        validity, nulls = _ipc_validity(values)
        body_buffers = [bytes(offsets), b"".join(encoded)]
        buffers = [validity if nulls else b"", *body_buffers]
        return _IPC_TYPE_UTF8, [], buffers, nulls
    raise error


def _ipc_message(metadata: bytes, body: bytes) -> bytes:
    """Frame one stream message; the metadata length includes its padding."""
    padded = len(metadata) + (-len(metadata) % 8)
    return (
        struct.pack("<i", -1)
        + struct.pack("<i", padded)
        + metadata
        + b"\x00" * (padded - len(metadata))
        + body
    )


def _builtin_dataset_arrow_ipc(
    dataset_id: str, columns: list[tuple[str, str, Sequence[Any]]]
) -> bytes:
    """Encode one record batch as an Arrow IPC stream without dependencies."""
    counts = {len(values) for _, _, values in columns}
    if len(counts) > 1:
        raise DataTransportError(
            f"dataset {dataset_id!r} columns have mismatched lengths"
        )
    row_count = next(iter(counts), 0)
    encoded = [
        (name, *_ipc_encode_column(dataset_id, name, logical, values), len(values))
        for name, logical, values in columns
    ]
    body = bytearray()
    nodes: list[bytes] = []
    buffers: list[bytes] = []
    for _, _, _, blobs, nulls, count in encoded:
        nodes.append(struct.pack("<qq", count, nulls))
        for blob in blobs:
            buffers.append(struct.pack("<qq", len(body), len(blob)))
            body += _ipc_pad(blob)
    schema_builder = _IpcFlatBuilder()
    message_pos, message_slots, message_end = schema_builder.table_begin(
        [(0, 2), (1, 1), (2, 4), (3, 8)]
    )
    schema_pos, schema_slots, schema_end = schema_builder.table_begin([(1, 4)])
    fields_pos, fields_first = schema_builder.vector_begin(len(encoded), 4, 4)
    for index, (name, type_id, slots, _, _, _) in enumerate(encoded):
        field_pos, field_slots, field_end = schema_builder.table_begin(
            [(0, 4), (1, 1), (2, 1), (3, 4)]
        )
        name_pos = schema_builder.string(name)
        type_pos = schema_builder.scalar_table(slots)
        schema_builder.set_forward_ref(field_slots[0], name_pos)
        schema_builder.set_bytes(field_slots[1], b"\x01")
        schema_builder.set_bytes(field_slots[2], bytes([type_id]))
        schema_builder.set_forward_ref(field_slots[3], type_pos)
        schema_builder.table_end(field_pos, field_slots, field_end)
        schema_builder.set_forward_ref(fields_first + 4 * index, field_pos)
    schema_builder.set_forward_ref(schema_slots[1], fields_pos)
    schema_builder.table_end(schema_pos, schema_slots, schema_end)
    schema_builder.set_bytes(
        message_slots[0], struct.pack("<h", _IPC_METADATA_VERSION_V5)
    )
    schema_builder.set_bytes(message_slots[1], bytes([_IPC_HEADER_SCHEMA]))
    schema_builder.set_forward_ref(message_slots[2], schema_pos)
    schema_builder.set_bytes(message_slots[3], struct.pack("<q", 0))
    schema_builder.table_end(message_pos, message_slots, message_end)
    schema_metadata = schema_builder.finish(message_pos)
    batch_builder = _IpcFlatBuilder()
    batch_message_pos, batch_message_slots, batch_message_end = batch_builder.table_begin(
        [(0, 2), (1, 1), (2, 4), (3, 8)]
    )
    batch_pos, batch_slots, batch_end = batch_builder.table_begin([(0, 8), (1, 4), (2, 4)])
    nodes_pos, nodes_first = batch_builder.vector_begin(len(nodes), 16, 8)
    for index, blob in enumerate(nodes):
        batch_builder.set_struct(nodes_first + 16 * index, blob)
    buffers_pos, buffers_first = batch_builder.vector_begin(len(buffers), 16, 8)
    for index, blob in enumerate(buffers):
        batch_builder.set_struct(buffers_first + 16 * index, blob)
    batch_builder.set_bytes(batch_slots[0], struct.pack("<q", row_count))
    batch_builder.set_forward_ref(batch_slots[1], nodes_pos)
    batch_builder.set_forward_ref(batch_slots[2], buffers_pos)
    batch_builder.table_end(batch_pos, batch_slots, batch_end)
    batch_builder.set_bytes(
        batch_message_slots[0], struct.pack("<h", _IPC_METADATA_VERSION_V5)
    )
    batch_builder.set_bytes(
        batch_message_slots[1], bytes([_IPC_HEADER_RECORD_BATCH])
    )
    batch_builder.set_forward_ref(batch_message_slots[2], batch_pos)
    batch_builder.set_bytes(batch_message_slots[3], struct.pack("<q", len(body)))
    batch_builder.table_end(batch_message_pos, batch_message_slots, batch_message_end)
    batch_metadata = batch_builder.finish(batch_message_pos)
    end_of_stream = struct.pack("<ii", -1, 0)
    return (
        _ipc_message(schema_metadata, b"")
        + _ipc_message(batch_metadata, bytes(body))
        + end_of_stream
    )


def _arrow_type_to_logical(arrow_type: Any, pa: Any) -> str:
    if pa.types.is_null(arrow_type):
        return "null"
    if pa.types.is_boolean(arrow_type):
        return "bool"
    if pa.types.is_integer(arrow_type):
        return "int64"
    if pa.types.is_floating(arrow_type):
        return "float64"
    if pa.types.is_string(arrow_type) or pa.types.is_large_string(arrow_type):
        return "utf8"
    if pa.types.is_dictionary(arrow_type):
        return "dictionary"
    if pa.types.is_struct(arrow_type):
        return "struct"
    if pa.types.is_list(arrow_type) or pa.types.is_large_list(arrow_type):
        return "list"
    if pa.types.is_temporal(arrow_type):
        return "temporal"
    return "opaque"


class Dataset:
    """Mutable, revisioned columnar data with immutable declarations around it."""

    def __init__(self, columns: Mapping[str, Sequence[Any]], *, key: str | None = None, id: str | None = None) -> None:
        if not columns:
            raise SchemaError("dataset requires at least one column")
        self.id = id or f"dataset-{uuid4().hex}"
        if not self.id.strip():
            raise DataError("dataset id must be non-empty")
        self._categorical_fields = {name for name, values in columns.items() if isinstance(values, Categorical)}
        self._columns = self._normalize_columns(columns)
        self._arrow_table: Any = None
        self._arrow_ipc_bytes: bytes | None = None
        self._arrow_schema: tuple[str, ...] | None = None
        self._arrow_column_types: dict[str, str] | None = None
        self._arrow_row_count = 0
        self.key = key
        if key is not None:
            self._validate_fields((key,))
            self._assert_unique_keys(self._columns[key])
        self.generation = 1
        self._closed = False
        self._listeners: list[Any] = []

    @classmethod
    def _from_arrow_backing(
        cls,
        *,
        schema: tuple[str, ...],
        column_types: dict[str, str],
        row_count: int,
        arrow_table: Any = None,
        arrow_ipc_bytes: bytes | None = None,
        key: str | None = None,
        id: str | None = None,
    ) -> "Dataset":
        if not schema:
            raise SchemaError("dataset requires at least one column")
        instance = cls.__new__(cls)
        instance.id = id or f"dataset-{uuid4().hex}"
        if not instance.id.strip():
            raise DataError("dataset id must be non-empty")
        instance._categorical_fields = {
            name for name, kind in column_types.items() if kind == "dictionary"
        }
        instance._columns = {}
        instance._arrow_table = arrow_table
        instance._arrow_ipc_bytes = arrow_ipc_bytes
        instance._arrow_schema = schema
        instance._arrow_column_types = dict(column_types)
        instance._arrow_row_count = int(row_count)
        instance.key = key
        instance.generation = 1
        instance._closed = False
        instance._listeners = []
        return instance

    @classmethod
    def from_mapping(cls, columns: Mapping[str, Sequence[Any]], *, key: str | None = None, id: str | None = None) -> "Dataset":
        return cls(columns, key=key, id=id)

    @classmethod
    def from_rows(cls, rows: Iterable[Mapping[str, Any]], *, key: str | None = None, id: str | None = None) -> "Dataset":
        materialized = list(rows)
        if not materialized:
            raise SchemaError("dataset rows must not be empty; use from_mapping for an empty schema")
        fields = tuple(materialized[0])
        if any(tuple(row) != fields for row in materialized):
            raise SchemaError("all rows must contain the same ordered fields")
        return cls({field: [row[field] for row in materialized] for field in fields}, key=key, id=id)

    @classmethod
    def from_pandas(cls, frame: Any, *, key: str | None = None, id: str | None = None) -> "Dataset":
        if not isinstance(frame, Mapping) and hasattr(frame, "columns") and hasattr(frame, "__getitem__"):
            try:
                import pyarrow as pa  # type: ignore[import-not-found]
            except ImportError:
                pa = None
            if pa is not None and hasattr(frame, "dtypes"):
                try:
                    arrow_table = pa.Table.from_pandas(frame, preserve_index=False)
                except (TypeError, ValueError, pa.ArrowException):
                    pass
                else:
                    return cls.from_arrow(arrow_table, key=key, id=id)
            try:
                column_names = [str(name) for name in frame.columns]
            except TypeError:
                column_names = []
            if column_names:
                extracted: dict[str, Any] = {}
                can_extract = True
                for name in column_names:
                    column = frame[name]
                    buffered = _try_extract_buffer_column(column)
                    if buffered is not None:
                        extracted[name] = buffered
                    elif hasattr(column, "tolist"):
                        extracted[name] = column.tolist()
                    elif isinstance(column, Sequence) and not isinstance(column, (str, bytes, bytearray)):
                        extracted[name] = column
                    else:
                        can_extract = False
                        break
                if can_extract:
                    return cls(extracted, key=key, id=id)
        if not hasattr(frame, "to_dict"):
            raise DataError("from_pandas requires a dataframe-like object with to_dict")
        return cls(frame.to_dict(orient="list"), key=key, id=id)

    @classmethod
    def from_polars(cls, frame: Any, *, key: str | None = None, id: str | None = None) -> "Dataset":
        if hasattr(frame, "to_arrow"):
            try:
                arrow_table = frame.to_arrow()
            except ImportError:
                pass
            else:
                return cls.from_arrow(arrow_table, key=key, id=id)
        if not isinstance(frame, Mapping) and hasattr(frame, "columns") and (
            hasattr(frame, "get_column") or hasattr(frame, "__getitem__")
        ):
            try:
                column_names = [str(name) for name in frame.columns]
            except TypeError:
                column_names = []
            if column_names:
                extracted: dict[str, Any] = {}
                can_extract = True
                for name in column_names:
                    column = frame.get_column(name) if hasattr(frame, "get_column") else frame[name]
                    buffered = _try_extract_buffer_column(column)
                    if buffered is not None:
                        extracted[name] = buffered
                    elif hasattr(column, "to_list"):
                        extracted[name] = column.to_list()
                    elif hasattr(column, "tolist"):
                        extracted[name] = column.tolist()
                    elif isinstance(column, Sequence) and not isinstance(column, (str, bytes, bytearray)):
                        extracted[name] = column
                    else:
                        can_extract = False
                        break
                if can_extract:
                    return cls(extracted, key=key, id=id)
        if not hasattr(frame, "to_dict"):
            raise DataError("from_polars requires a dataframe-like object with to_dict")
        try:
            columns = frame.to_dict(as_series=False)
        except TypeError:
            columns = frame.to_dict()
        return cls(columns, key=key, id=id)

    @classmethod
    def from_arrow(cls, table: Any, *, key: str | None = None, id: str | None = None) -> "Dataset":
        try:
            import pyarrow as pa  # type: ignore[import-not-found]
        except ImportError:
            pa = None
        if pa is not None and (
            isinstance(table, (pa.Table, pa.RecordBatch)) or hasattr(table, "__arrow_c_stream__")
        ):
            if not isinstance(table, (pa.Table, pa.RecordBatch)):
                table = pa.table(table)
            schema = tuple(table.schema.names)
            if not schema:
                raise SchemaError("dataset requires at least one column")
            if key is not None:
                if key not in schema:
                    raise SchemaError(f"unknown dataset column(s): {key}")
                key_values = table.column(key).to_pylist()
                cls._assert_unique_keys(key_values)
            column_types = {
                field.name: _arrow_type_to_logical(field.type, pa) for field in table.schema
            }
            return cls._from_arrow_backing(
                schema=schema,
                column_types=column_types,
                row_count=int(table.num_rows),
                arrow_table=table,
                key=key,
                id=id,
            )
        if hasattr(table, "to_arrow_ipc") and hasattr(table, "column_names"):
            ipc_payload = bytes(table.to_arrow_ipc())
            schema = tuple(str(name) for name in table.column_names)
            if not schema:
                raise SchemaError("dataset requires at least one column")
            raw_types = getattr(table, "column_types", None)
            if isinstance(raw_types, Mapping):
                column_types = {str(name): str(raw_types[name]) for name in schema}
            else:
                column_types = {name: "opaque" for name in schema}
            row_count = int(getattr(table, "num_rows", 0))
            if key is not None:
                if key not in schema:
                    raise SchemaError(f"unknown dataset column(s): {key}")
                if hasattr(table, "column"):
                    cls._assert_unique_keys(list(table.column(key)))
            return cls._from_arrow_backing(
                schema=schema,
                column_types=column_types,
                row_count=row_count,
                arrow_ipc_bytes=ipc_payload,
                key=key,
                id=id,
            )
        if hasattr(table, "column_names") and hasattr(table, "column"):
            names = [str(name) for name in table.column_names]
            if names:
                extracted: dict[str, Any] = {}
                can_extract = True
                for name in names:
                    column = table.column(name)
                    buffered = _try_extract_buffer_column(column)
                    if buffered is not None:
                        extracted[name] = buffered
                    elif hasattr(column, "to_pylist"):
                        extracted[name] = column.to_pylist()
                    elif isinstance(column, Sequence) and not isinstance(column, (str, bytes, bytearray)):
                        extracted[name] = column
                    else:
                        can_extract = False
                        break
                if can_extract:
                    return cls(extracted, key=key, id=id)
        if not hasattr(table, "to_pydict"):
            raise DataError("from_arrow requires a PyArrow-compatible table with to_pydict")
        return cls(table.to_pydict(), key=key, id=id)

    @classmethod
    def from_dataframe(cls, frame: Any, *, key: str | None = None, id: str | None = None) -> "Dataset":
        interchange = getattr(frame, "__dataframe__", None)
        if interchange is None:
            raise DataError("object does not implement the dataframe interchange protocol")
        exported = interchange()
        # When present, PyArrow's optional adapter consumes the standardized
        # interchange buffers without turning it into a wheel dependency.
        try:
            from pyarrow.interchange import from_dataframe as arrow_from_dataframe
        except ImportError:
            arrow_from_dataframe = None
        if arrow_from_dataframe is not None:
            return cls.from_arrow(arrow_from_dataframe(frame), key=key, id=id)
        to_pydict = getattr(exported, "to_pydict", None)
        if callable(to_pydict):
            return cls(to_pydict(), key=key, id=id)
        names = list(exported.column_names())
        # The interchange protocol has no universal Python-value extractor;
        # adapters can provide to_dict without making pandas a dependency.
        if not hasattr(frame, "to_dict"):
            raise DataError("dataframe interchange import requires a to_dict adapter in this build")
        return cls(frame.to_dict(orient="list"), key=key, id=id)

    @property
    def schema(self) -> tuple[str, ...]:
        if self._arrow_schema is not None and not self._columns:
            return self._arrow_schema
        return tuple(self._columns)

    @property
    def row_count(self) -> int:
        if self._arrow_schema is not None and not self._columns:
            return self._arrow_row_count
        return len(next(iter(self._columns.values())))

    @property
    def schema_fingerprint(self) -> str:
        signature = "\x1f".join(f"{name}:{self.column_types[name]}" for name in self.schema)
        return sha256(signature.encode()).hexdigest()

    @property
    def column_types(self) -> dict[str, str]:
        if self._arrow_column_types is not None and not self._columns:
            return dict(self._arrow_column_types)
        return {name: "dictionary" if name in self._categorical_fields else self._infer_type(values) for name, values in self._columns.items()}

    def view(self) -> DatasetView:
        self._ensure_open()
        return DatasetView(self)

    def binding(self) -> DataBinding:
        self._ensure_open()
        return DataBinding(self)

    def _ensure_materialized(self) -> None:
        if self._columns:
            return
        if self._arrow_table is not None:
            self._columns = self._normalize_columns(self._arrow_table.to_pydict())
            self._arrow_table = None
            self._arrow_ipc_bytes = None
            self._arrow_schema = None
            self._arrow_column_types = None
            return
        if self._arrow_ipc_bytes is not None:
            raise DataError("dataset created from raw Arrow IPC bytes cannot be mutated in Python without pyarrow")

    def append(self, batch: Mapping[str, Sequence[Any]] | Iterable[Mapping[str, Any]]) -> None:
        self._ensure_open()
        self._ensure_materialized()
        incoming = self._batch_columns(batch)
        merged = {
            name: (tuple(self._columns[name]) if isinstance(self._columns[name], _ContiguousBufferColumn) else self._columns[name])
            + (tuple(incoming[name]) if isinstance(incoming[name], _ContiguousBufferColumn) else incoming[name])
            for name in self.schema
        }
        if self.key is not None:
            self._assert_unique_keys(merged[self.key])
        self._commit(merged)

    def upsert(self, batch: Mapping[str, Sequence[Any]] | Iterable[Mapping[str, Any]], *, key: str | None = None) -> None:
        self._ensure_open()
        self._ensure_materialized()
        key = key or self.key
        if key is None:
            raise MutationError("upsert requires a declared primary key")
        self._validate_fields((key,))
        incoming = self._batch_columns(batch)
        self._assert_unique_keys(incoming[key])
        positions = {value: index for index, value in enumerate(self._columns[key])}
        rows = [{name: self._columns[name][index] for name in self.schema} for index in range(self.row_count)]
        for index, value in enumerate(incoming[key]):
            row = {name: incoming[name][index] for name in self.schema}
            if value in positions:
                rows[positions[value]] = row
            else:
                positions[value] = len(rows)
                rows.append(row)
        self._commit({name: tuple(row[name] for row in rows) for name in self.schema})

    def delete(self, keys: Iterable[Any]) -> None:
        self._ensure_open()
        self._ensure_materialized()
        if self.key is None:
            raise MutationError("delete requires a declared primary key")
        removed = set(keys)
        self._commit({name: tuple(value for index, value in enumerate(values) if self._columns[self.key][index] not in removed) for name, values in self._columns.items()})

    def replace(self, snapshot: Mapping[str, Sequence[Any]] | Iterable[Mapping[str, Any]]) -> None:
        columns = self._batch_columns(snapshot)
        if self.key is not None:
            self._assert_unique_keys(columns[self.key])
        self._commit(columns)

    def migrate(self, snapshot: Mapping[str, Sequence[Any]], *, key: str | None = None) -> None:
        """Explicitly replace a dataset with a changed schema and new revision."""
        self._ensure_open()
        columns = self._normalize_columns(snapshot)
        next_key = self.key if key is None else key
        if next_key is not None:
            if next_key not in columns:
                raise SchemaError(f"migration primary key {next_key!r} is not in the new schema")
            self._assert_unique_keys(columns[next_key])
        self._columns = columns
        self._arrow_table = None
        self._arrow_ipc_bytes = None
        self._arrow_schema = None
        self._arrow_column_types = None
        self._categorical_fields = {name for name, values in snapshot.items() if isinstance(values, Categorical)}
        self.key = next_key
        self.generation += 1
        for listener in tuple(self._listeners):
            listener(self)

    def transaction(self) -> "DatasetTransaction":
        self._ensure_open()
        self._ensure_materialized()
        return DatasetTransaction(self)

    def close(self) -> None:
        self._closed = True
        self._columns = {}
        self._arrow_table = None
        self._arrow_ipc_bytes = None
        self._arrow_schema = None
        self._arrow_column_types = None
        self._listeners.clear()

    def subscribe(self, callback: Any) -> Any:
        """Observe committed generations; returns an idempotent unsubscribe."""
        self._ensure_open()
        if not callable(callback):
            raise TypeError("dataset subscriber must be callable")
        self._listeners.append(callback)
        def unsubscribe() -> None:
            if callback in self._listeners:
                self._listeners.remove(callback)
        return unsubscribe

    def __enter__(self) -> "Dataset":
        self._ensure_open()
        return self

    def __exit__(self, exc_type: Any, exc: Any, traceback: Any) -> None:
        self.close()

    def to_spec(self) -> dict[str, Any]:
        self._ensure_open()
        return {"kind": "dataset", "id": self.id, "generation": self.generation, "schema": list(self.schema), "column_types": self.column_types, "schema_fingerprint": self.schema_fingerprint, "row_count": self.row_count, "key": self.key}

    def to_arrow_ipc(self) -> bytes:
        """Encode this generation as Arrow IPC without values in UI IR.

        Prefers pre-encoded Arrow IPC / zero-copy Arrow tables or contiguous
        buffers, then pyarrow, then the compiled ``gpui_toolkit._native``
        extension, then the dependency-free built-in encoder for flat
        logical types (null, bool, int64, float64, utf8).
        """
        self._ensure_open()
        if self._arrow_ipc_bytes is not None:
            return self._arrow_ipc_bytes
        if self._arrow_table is not None:
            import pyarrow as pa  # type: ignore[import-not-found]

            try:
                sink = pa.BufferOutputStream()
                with pa.ipc.new_stream(sink, self._arrow_table.schema) as writer:
                    if isinstance(self._arrow_table, pa.RecordBatch):
                        writer.write_batch(self._arrow_table)
                    else:
                        writer.write_table(self._arrow_table)
                return sink.getvalue().to_pybytes()
            except (TypeError, ValueError, pa.ArrowException) as error:
                raise DataTransportError(
                    f"dataset {self.id!r} cannot encode Arrow IPC: {error}"
                ) from error
        if any(isinstance(values, _ContiguousBufferColumn) for values in self._columns.values()):
            return _builtin_dataset_arrow_ipc(
                self.id,
                [
                    (name, self.column_types[name], values)
                    for name, values in self._columns.items()
                ],
            )
        try:
            import pyarrow as pa  # type: ignore[import-not-found]
        except ImportError:
            pass
        else:
            try:
                table = pa.Table.from_pydict(
                    {name: list(values) for name, values in self._columns.items()}
                )
                sink = pa.BufferOutputStream()
                with pa.ipc.new_stream(sink, table.schema) as writer:
                    writer.write_table(table)
                return sink.getvalue().to_pybytes()
            except (TypeError, ValueError, pa.ArrowException) as error:
                raise DataTransportError(
                    f"dataset {self.id!r} cannot encode Arrow IPC: {error}"
                ) from error
        try:
            from . import _native

            columns = [
                (name, self.column_types[name], list(values))
                for name, values in self._columns.items()
            ]
            return bytes(_native.dataset_arrow_ipc(columns))
        except (ImportError, AttributeError):
            pass
        except (TypeError, ValueError) as error:
            raise DataTransportError(
                f"dataset {self.id!r} built-in IPC encoding failed: {error}"
            ) from error
        return _builtin_dataset_arrow_ipc(
            self.id,
            [
                (name, self.column_types[name], list(values))
                for name, values in self._columns.items()
            ],
        )

    def arrow_ipc_chunks(self, *, max_bytes: int = 16 * 1024 * 1024) -> tuple[bytes, ...]:
        """Return bounded IPC chunks in deterministic sequence order."""
        if not isinstance(max_bytes, int) or max_bytes <= 0 or max_bytes > 16 * 1024 * 1024:
            raise DataTransportError("max_bytes must be an integer in 1..16 MiB")
        payload = self.to_arrow_ipc()
        return tuple(payload[start : start + max_bytes] for start in range(0, len(payload), max_bytes)) or (b"",)

    def _commit(self, columns: Mapping[str, Sequence[Any]]) -> None:
        self._ensure_open()
        self._columns = self._normalize_columns(columns)
        self._arrow_table = None
        self._arrow_ipc_bytes = None
        self._arrow_schema = None
        self._arrow_column_types = None
        self.generation += 1
        for listener in tuple(self._listeners):
            listener(self)

    def _batch_columns(self, batch: Mapping[str, Sequence[Any]] | Iterable[Mapping[str, Any]]) -> dict[str, Sequence[Any]]:
        self._ensure_open()
        if isinstance(batch, Mapping):
            columns = self._normalize_columns(batch)
        else:
            rows = list(batch)
            columns = self._normalize_columns({name: [row[name] for row in rows] for name in self.schema})
        if tuple(columns) != self.schema:
            raise SchemaError(f"dataset schema mismatch: expected {self.schema}, got {tuple(columns)}")
        return columns

    @staticmethod
    def _normalize_columns(columns: Mapping[str, Sequence[Any]]) -> dict[str, Sequence[Any]]:
        if not all(isinstance(name, str) and name for name in columns):
            raise SchemaError("column names must be non-empty strings")
        normalized: dict[str, Sequence[Any]] = {}
        for name, values in columns.items():
            if isinstance(values, Categorical):
                normalized[name] = values.values()
            else:
                buffered = _try_extract_buffer_column(values)
                normalized[name] = buffered if buffered is not None else tuple(values)
        lengths = {len(values) for values in normalized.values()}
        if len(lengths) > 1:
            raise SchemaError("all dataset columns must have equal length")
        for name, values in normalized.items():
            Dataset._validate_column_values(name, values)
        return normalized

    @staticmethod
    def _validate_column_values(name: str, values: Sequence[Any]) -> None:
        if isinstance(values, _ContiguousBufferColumn):
            return
        non_null = [value for value in values if value is not None]
        if not non_null:
            return
        categories = {Dataset._value_category(value) for value in non_null}
        if categories <= {"int", "float"}:
            return
        if len(categories) != 1:
            raise SchemaError(f"column {name!r} has incompatible value categories: {', '.join(sorted(categories))}")

    @staticmethod
    def _value_category(value: Any) -> str:
        if isinstance(value, bool):
            return "bool"
        if isinstance(value, int):
            return "int"
        if isinstance(value, float):
            return "float"
        if isinstance(value, str):
            return "utf8"
        if isinstance(value, Mapping):
            return "struct"
        if isinstance(value, Sequence) and not isinstance(value, (str, bytes, bytearray)):
            return "list"
        if type(value).__module__ == "datetime":
            return "temporal"
        return type(value).__qualname__

    def _validate_fields(self, fields: Iterable[str]) -> None:
        available = self.schema if not self._columns else self._columns
        unknown = [field for field in fields if field not in available]
        if unknown:
            raise SchemaError(f"unknown dataset column(s): {', '.join(unknown)}")

    @staticmethod
    def _assert_unique_keys(values: Sequence[Any]) -> None:
        if len(set(values)) != len(values):
            raise SchemaError("primary key values must be unique")

    @staticmethod
    def _infer_type(values: Sequence[Any]) -> str:
        if isinstance(values, _ContiguousBufferColumn):
            return values.logical_type
        non_null = [item for item in values if item is not None]
        if not non_null:
            return "null"
        categories = {Dataset._value_category(item) for item in non_null}
        if categories <= {"int", "float"}:
            return "float64" if "float" in categories else "int64"
        value = non_null[0]
        if isinstance(value, bool):
            return "bool"
        if isinstance(value, str):
            return "utf8"
        if isinstance(value, Mapping):
            return "struct"
        if isinstance(value, Sequence) and not isinstance(value, (str, bytes, bytearray)):
            return "list"
        module = type(value).__module__
        if module == "datetime":
            return "temporal"
        return "opaque"

    def _ensure_open(self) -> None:
        if self._closed:
            raise ClosedResourceError(f"dataset {self.id!r} is closed")


class DatasetTransaction(AbstractContextManager["DatasetTransaction"]):
    def __init__(self, dataset: Dataset) -> None:
        dataset._ensure_materialized()
        self.dataset, self._columns, self._done = dataset, dict(dataset._columns), False

    def append(self, batch: Mapping[str, Sequence[Any]] | Iterable[Mapping[str, Any]]) -> "DatasetTransaction":
        temporary = Dataset(self._columns, key=self.dataset.key, id=self.dataset.id)
        temporary.append(batch)
        self._columns = temporary._columns
        return self

    def replace(self, snapshot: Mapping[str, Sequence[Any]] | Iterable[Mapping[str, Any]]) -> "DatasetTransaction":
        self._columns = self.dataset._batch_columns(snapshot)
        return self

    def upsert(self, batch: Mapping[str, Sequence[Any]] | Iterable[Mapping[str, Any]], *, key: str | None = None) -> "DatasetTransaction":
        temporary = Dataset(self._columns, key=self.dataset.key, id=self.dataset.id)
        temporary.upsert(batch, key=key)
        self._columns = temporary._columns
        return self

    def delete(self, keys: Iterable[Any]) -> "DatasetTransaction":
        temporary = Dataset(self._columns, key=self.dataset.key, id=self.dataset.id)
        temporary.delete(keys)
        self._columns = temporary._columns
        return self

    def commit(self) -> None:
        if self._done:
            raise MutationError("transaction is already closed")
        if self.dataset.key is not None:
            self.dataset._assert_unique_keys(self._columns[self.dataset.key])
        self.dataset._commit(self._columns)
        self._done = True

    def __exit__(self, exc_type: Any, exc: Any, traceback: Any) -> None:
        if exc_type is None and not self._done:
            self.commit()
        self._done = True


class ArrayData:
    """Revisioned dense-buffer descriptor; payload remains out of the UI IR."""

    def __init__(self, data: Any, *, shape: Sequence[int], dtype: str, id: str | None = None) -> None:
        self.id = id or f"array-{uuid4().hex}"
        self.shape = tuple(int(size) for size in shape)
        if not self.shape or any(size <= 0 for size in self.shape):
            raise DataError("array shape must contain positive dimensions")
        self.dtype = dtype
        self.generation = 1
        self._closed = False
        self._data = self._buffer(data)
        self._validate_buffer()
        self._listeners: list[Any] = []

    @classmethod
    def from_buffer(cls, data: Any, *, shape: Sequence[int], dtype: str, id: str | None = None) -> "ArrayData":
        return cls(data, shape=shape, dtype=dtype, id=id)

    @classmethod
    def from_sequence(
        cls,
        values: Sequence[Any] | Iterable[Any],
        *,
        shape: Sequence[int],
        dtype: str,
        id: str | None = None,
    ) -> "ArrayData":
        """Create a dense resource from a small typed Python sequence.

        Buffer-protocol producers should use :meth:`from_buffer` to preserve
        zero-copy ingestion. This convenience path validates the declared
        shape and packs values into the little-endian wire format used by the
        native host.
        """
        normalized_shape = tuple(int(size) for size in shape)
        if not normalized_shape or any(size <= 0 for size in normalized_shape):
            raise DataError("array shape must contain positive dimensions")
        flat = _flatten_array_sequence(values, normalized_shape)
        payload = _pack_array_values(flat, dtype)
        return cls(payload, shape=normalized_shape, dtype=dtype, id=id)

    @classmethod
    def from_numpy(cls, array: Any, *, id: str | None = None) -> "ArrayData":
        if not hasattr(array, "shape") or not hasattr(array, "dtype"):
            raise DataError("from_numpy requires a NumPy-compatible shape and dtype")
        return cls(array, shape=tuple(array.shape), dtype=str(array.dtype), id=id)

    @classmethod
    def from_dlpack(cls, source: Any, *, id: str | None = None) -> "ArrayData":
        """Import a DLPack producer through optional NumPy support."""
        try:
            import numpy
        except ImportError as error:
            raise DataError("from_dlpack requires optional NumPy support") from error
        try:
            array = numpy.from_dlpack(source)
        except (AttributeError, TypeError, ValueError) as error:
            raise DataError("from_dlpack requires a valid DLPack producer") from error
        return cls.from_numpy(array, id=id)

    def replace(self, data: Any, *, shape: Sequence[int] | None = None, dtype: str | None = None) -> None:
        self._ensure_open()
        if shape is not None:
            candidate = tuple(int(size) for size in shape)
            if candidate != self.shape:
                raise SchemaError("array shape changes require a new ArrayData resource")
        if dtype is not None and dtype != self.dtype:
            raise SchemaError("array dtype changes require a new ArrayData resource")
        self._data = self._buffer(data)
        self._validate_buffer()
        self.generation += 1
        for listener in tuple(self._listeners):
            listener(self)

    def close(self) -> None:
        self._closed = True
        self._data = memoryview(b"")
        self._listeners.clear()

    def subscribe(self, callback: Any) -> Any:
        self._ensure_open()
        if not callable(callback):
            raise TypeError("array subscriber must be callable")
        self._listeners.append(callback)
        def unsubscribe() -> None:
            if callback in self._listeners:
                self._listeners.remove(callback)
        return unsubscribe

    def __enter__(self) -> "ArrayData":
        self._ensure_open()
        return self

    def __exit__(self, exc_type: Any, exc: Any, traceback: Any) -> None:
        self.close()

    def to_spec(self) -> dict[str, Any]:
        self._ensure_open()
        return {
            "kind": "array_data",
            "id": self.id,
            "generation": self.generation,
            "shape": list(self.shape),
            "dtype": self.dtype,
            "byte_length": self._data.nbytes,
            "schema_fingerprint": self.schema_fingerprint,
        }

    @property
    def schema_fingerprint(self) -> str:
        signature = f"{self.dtype.lower()}:{','.join(map(str, self.shape))}"
        return sha256(signature.encode()).hexdigest()

    def binary_chunks(self, *, max_bytes: int = 16 * 1024 * 1024) -> tuple[bytes, ...]:
        """Return bounded raw-buffer chunks for the binary session channel."""
        self._ensure_open()
        if not isinstance(max_bytes, int) or not 0 < max_bytes <= 16 * 1024 * 1024:
            raise DataTransportError("max_bytes must be an integer in 1..16 MiB")
        if not self._data.c_contiguous:
            raise DataTransportError("ArrayData transport requires a C-contiguous buffer")
        try:
            payload = self._data.cast("B").tobytes()
        except (TypeError, ValueError) as error:
            raise DataTransportError("ArrayData transport requires a byte-addressable buffer") from error
        return tuple(payload[start : start + max_bytes] for start in range(0, len(payload), max_bytes)) or (b"",)

    @staticmethod
    def _buffer(data: Any) -> memoryview:
        try:
            return memoryview(data)
        except TypeError as error:
            raise DataError("ArrayData requires an object implementing the buffer protocol") from error

    def _validate_buffer(self) -> None:
        bytes_per_value = {
            "u8": 1, "uint8": 1, "i8": 1, "int8": 1, "bool": 1,
            "u16": 2, "uint16": 2, "i16": 2, "int16": 2, "f16": 2, "float16": 2,
            "u32": 4, "uint32": 4, "i32": 4, "int32": 4, "f32": 4, "float32": 4,
            "u64": 8, "uint64": 8, "i64": 8, "int64": 8, "f64": 8, "float64": 8,
        }.get(self.dtype.lower())
        if bytes_per_value is None:
            raise DataError(f"unsupported array dtype {self.dtype!r}")
        expected = bytes_per_value
        for dimension in self.shape:
            expected *= dimension
        if self._data.nbytes != expected:
            raise DataError(f"array buffer length {self._data.nbytes} does not match shape {self.shape} and dtype {self.dtype} ({expected} bytes expected)")

    def _ensure_open(self) -> None:
        if self._closed:
            raise ClosedResourceError(f"array {self.id!r} is closed")


def _flatten_array_sequence(values: Any, shape: tuple[int, ...]) -> list[Any]:
    """Flatten nested sequences while enforcing every declared dimension."""
    def walk(value: Any, depth: int, path: tuple[int, ...]) -> list[Any]:
        if depth == len(shape):
            if isinstance(value, (str, bytes, bytearray, memoryview)):
                raise DataError(f"array sequence value at {path!r} must be numeric")
            return [value]
        if isinstance(value, (str, bytes, bytearray, memoryview)):
            raise DataError(f"array sequence dimension at {path!r} is not a sequence")
        try:
            items = list(value)
        except TypeError as error:
            raise DataError(f"array sequence dimension at {path!r} is not a sequence") from error
        expected = shape[depth]
        if len(items) != expected:
            raise DataError(
                f"array sequence shape mismatch at dimension {depth}: "
                f"expected {expected}, got {len(items)}"
            )
        flattened: list[Any] = []
        for index, item in enumerate(items):
            flattened.extend(walk(item, depth + 1, (*path, index)))
        return flattened

    return walk(values, 0, ())


def _pack_array_values(values: Sequence[Any], dtype: str) -> bytes:
    formats = {
        "u8": "B", "uint8": "B", "bool": "B",
        "i8": "b", "int8": "b",
        "u16": "H", "uint16": "H", "i16": "h", "int16": "h",
        "u32": "I", "uint32": "I", "i32": "i", "int32": "i",
        "u64": "Q", "uint64": "Q", "i64": "q", "int64": "q",
        "f16": "e", "float16": "e", "f32": "f", "float32": "f",
        "f64": "d", "float64": "d",
    }
    format_code = formats.get(str(dtype).lower())
    if format_code is None:
        raise DataError(f"unsupported array dtype {dtype!r}")
    normalized: list[Any] = []
    for index, value in enumerate(values):
        try:
            if format_code == "B" and str(dtype).lower() == "bool":
                if not isinstance(value, (bool, int)) or isinstance(value, bool) and value not in (True, False):
                    raise TypeError
                normalized.append(1 if value else 0)
            elif format_code in {"B", "b", "H", "h", "I", "i", "Q", "q"}:
                if not isinstance(value, int) or isinstance(value, bool):
                    raise TypeError
                normalized.append(value)
            else:
                if isinstance(value, bool):
                    raise TypeError
                normalized.append(float(value))
        except (TypeError, ValueError, OverflowError) as error:
            raise DataError(
                f"array sequence value at flat index {index} is incompatible with dtype {dtype!r}"
            ) from error
    try:
        return struct.pack("<" + format_code * len(normalized), *normalized)
    except (struct.error, TypeError, ValueError, OverflowError) as error:
        raise DataError(f"array sequence values cannot be packed as dtype {dtype!r}") from error
