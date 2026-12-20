#!/usr/bin/env python3
"""Run all Criterion benches in the workspace and emit qa/perf/baseline.json.

Usage:
  python3 scripts/qa_perf_baseline.py --output qa/perf/baseline.json
  python3 scripts/qa_perf_baseline.py --output target/qa/perf/current.json
  python3 scripts/qa_perf_baseline.py --run gpui-builder:solved_tree
  python3 scripts/qa_perf_baseline.py --collect-only --output qa/perf/baseline.json

Baseline JSON schema (version 2):
{
  "version": 2,
  "generated_at": "<ISO-8601 UTC timestamp>",
  "metadata": {"criterion_flags": "...", "generator": "scripts/qa_perf_baseline.py"},
  "records": [
    {"crate": "...", "bench": "...", "group": "...", "function": "...",
     "median_ns": float, "mean_ns": float, "unit": "ns",\n     optional "alloc_calls"/"alloc_bytes"/"retained_bytes": int}
  ]
}
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import math
import os
import platform
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import Any
from uuid import uuid4

ROOT = Path(__file__).resolve().parents[1]
TARGET_CRITERION = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "criterion"
BASELINE_VERSION = 2
RUN_ID = uuid4().hex
RUN_SAMPLES: dict[str, str] = {}


class CollectionError(Exception):
    """A required benchmark did not produce trustworthy samples."""

# Criterion settings for comparison with the committed macOS baseline.
# Linux uses its own shorter sampling configuration and matching baseline.
CRITERION_FLAGS = [
    "--noplot",
    "--sample-size",
    "100",
    "--measurement-time",
    "5",
    "--warm-up-time",
    "2",
]


def host_criterion_flags() -> list[str]:
    """Use the platform's baseline-compatible sampling configuration."""

    if sys.platform.startswith("linux"):
        return [
            "--noplot", "--sample-size", "20",
            "--measurement-time", "1", "--warm-up-time", "1",
        ]
    return CRITERION_FLAGS


BENCH_TIMEOUT_SECS = 1800


@dataclass(frozen=True)
class BenchSpec:
    crate: str
    bench: str
    features: list[str]
    # Criterion group_id glob patterns that belong to this benchmark binary.
    groups: list[str] = field(default_factory=list)
    no_default_features: bool = False

    @property
    def key(self) -> str:
        return f"{self.crate}:{self.bench}"


# Benchmarks included in the non-regression suite.
# The `groups` patterns map Criterion group_id values to crate:bench.
BENCHMARKS: list[BenchSpec] = [
    BenchSpec(
        "gpui-scene3d", "render_bench", [],
        groups=["prepare_chunks_*", "render_surface_*", "raycast_volume_*"],
    ),
    BenchSpec(
        "gpui-dataset-transformation", "flow_bench", ["gpu"],
        groups=[
            "vorticity_*", "q_criterion_*", "isosurface_*",
            "cpu_threshold_*", "gpu_threshold_*", "gpu_jacobians_*",
            "cpu_vorticity_*", "gpu_prepared_*",
        ],
    ),
    BenchSpec(
        "gpui-d3rs",
        "mesh_prep",
        [],
        groups=["mesh_prep"],
    ),
    BenchSpec(
        "gpui-builder",
        "solved_tree",
        [],
        groups=["balanced_tree_*", "wide_tree_*", "text_cache_hit"],
    ),
    BenchSpec(
        "gpui-d3rs", "force_many_body", ["gpui", "gpu-2d", "gpu-3d"],
        groups=["force_many_body_10k"],
    ),
    BenchSpec(
        "gpui-d3rs",
        "d3_large_datasets",
        [],
        groups=["quadtree", "hexbin", "delaunay", "sankey", "hierarchy"],
    ),
    BenchSpec(
        "gpui-d3rs",
        "vello2d_bench",
        ["vello"],
        groups=["vello2d_scatter"],
    ),
    BenchSpec(
        "gpui-d3rs",
        "path_strings",
        ["gpui", "gpu-2d", "gpu-3d"],
        groups=["path/*", "geo_path/*"],
    ),
    BenchSpec(
        "gpui-keybinding",
        "discovery",
        [],
        groups=["search_command_palette_cached", "format_key_label"],
    ),
    BenchSpec(
        "gpui-pretext",
        "layout_temporaries",
        [],
        groups=["measurement/*", "layout/*"],
    ),
    BenchSpec(
        "gpui-px",
        "streaming_prepare",
        [],
        groups=["streaming_prepare"],
    ),
    BenchSpec(
        "gpui-px",
        "mesh_plot_frames",
        ["gpu-3d"],
        groups=[
            "mesh_plot_svg_frame",
            "mesh_plot_png_frame",
            "mesh_plot_build_*",
            "mesh_plot_fit_*",
            "mesh_plot_retained_frames",
            "mesh_plot_retained_picking",
        ],
    ),
    BenchSpec(
        "gpui-ui-kit",
        "edit_state",
        ["bench"],
        groups=["insert_char", "backspace", "delete_selection", "kill_word_backward"],
    ),
    BenchSpec("gpui-ios", "accessibility_diff", [], groups=["accessibility_diff*"]),
    BenchSpec(
        "gpui-ui-kit",
        "table",
        ["bench"],
        groups=["table_*"],
    ),
    BenchSpec(
        "gpui-showcase",
        "e2e_frames",
        [],
        groups=["showcase_frame_*"],
    ),
    BenchSpec(
        "gpui-showcase",
        "retained_frames",
        [],
        groups=["retained_*"],
    ),
]


def host_benchmarks() -> list[BenchSpec]:
    """Select benchmark binaries that can run on the current host."""

    return [
        spec for spec in BENCHMARKS
        if spec.crate != "gpui-ios" or sys.platform == "darwin"
    ]


def existing_criterion_dirs() -> set[str]:
    if not TARGET_CRITERION.exists():
        return set()
    return {str(p.relative_to(TARGET_CRITERION)) for p in TARGET_CRITERION.rglob("new") if p.is_dir()}


def run_bench(spec: BenchSpec, sample_dir: Path) -> None:
    print(f"Running {spec.key} ...")
    cmd = ["cargo", "bench", "-p", spec.crate, "--bench", spec.bench]
    if spec.no_default_features:
        cmd.append("--no-default-features")
    if spec.features:
        cmd.extend(["--features", ",".join(spec.features)])
    cmd.extend(["--", *host_criterion_flags()])

    # Criterion honors CRITERION_HOME. Never reuse previous samples, including
    # when a successful benchmark binary accidentally executes no benchmarks.
    sample_dir.mkdir(parents=True, exist_ok=False)
    environment = {**os.environ, "CRITERION_HOME": str(sample_dir)}
    try:
        subprocess.run(
            resolve_command(cmd), cwd=ROOT, env=environment,
            check=True, timeout=BENCH_TIMEOUT_SECS,
        )
    except FileNotFoundError:
        print("ERROR: cargo executable not found; is Rust installed?", file=sys.stderr)
        sys.exit(2)
    except subprocess.CalledProcessError as exc:
        print(f"ERROR: benchmark {spec.key} failed: {exc}", file=sys.stderr)
        sys.exit(2)
    except subprocess.TimeoutExpired:
        print(f"ERROR: benchmark {spec.key} timed out after {BENCH_TIMEOUT_SECS}s", file=sys.stderr)
        sys.exit(2)

def parse_estimates(new_dir: Path) -> dict[str, Any] | None:
    estimates = new_dir / "estimates.json"
    try:
        return json.loads(estimates.read_text())  # type: ignore[no-any-return]
    except (json.JSONDecodeError, OSError) as exc:
        print(f"WARNING: could not read {estimates}: {exc}", file=sys.stderr)
        return None


def _meta_str(value: Any) -> str:
    return "" if value is None else str(value)


def read_benchmark_meta(new_dir: Path, criterion_dir: Path | None = None) -> tuple[str, str, str]:
    """Return (group_id, function_id, value_str) from the nearest benchmark.json."""
    benchmark_json = new_dir / "benchmark.json"
    try:
        meta = json.loads(benchmark_json.read_text())
        return (
            _meta_str(meta.get("group_id", "")),
            _meta_str(meta.get("function_id", "")),
            _meta_str(meta.get("value_str", "")),
        )
    except (json.JSONDecodeError, OSError):
        pass

    # Fallback: derive from directory layout target/criterion/<group>/<function>/<value>/new
    parts = new_dir.relative_to(criterion_dir or TARGET_CRITERION).parts
    if len(parts) >= 4 and parts[-1] == "new":
        return parts[-4], parts[-3], parts[-2]
    if len(parts) == 3 and parts[-1] == "new":
        return parts[-3], parts[-2], ""
    if len(parts) == 2 and parts[-1] == "new":
        return parts[-2], parts[-2], ""
    return "", "", ""


def discover_records(criterion_dir: Path | None = None) -> list[dict[str, Any]]:
    criterion_dir = criterion_dir or TARGET_CRITERION
    records: list[dict[str, Any]] = []
    if not criterion_dir.exists():
        return records

    for new_dir in sorted(criterion_dir.rglob("new")):
        if not new_dir.is_dir():
            continue
        estimates = parse_estimates(new_dir)
        if estimates is None:
            continue
        try:
            median_ns = float(estimates["median"]["point_estimate"])
            mean_ns = float(estimates["mean"]["point_estimate"])
        except (KeyError, TypeError, ValueError) as exc:
            print(f"WARNING: unexpected estimates JSON in {new_dir}: {exc}", file=sys.stderr)
            continue
        if not all(math.isfinite(value) and value > 0 for value in (median_ns, mean_ns)):
            raise CollectionError(f"invalid timing sample in {new_dir}")

        group_name, function_name, value_str = read_benchmark_meta(new_dir, criterion_dir)
        if not group_name:
            group_name = new_dir.parent.name
        if not function_name:
            function_name = new_dir.parent.name
        if value_str:
            function_name = f"{function_name}/{value_str}" if function_name else value_str

        record: dict[str, Any] = {
            "crate": "",  # filled in later
            "bench": "",
            "group": group_name,
            "function": function_name,
            "median_ns": median_ns,
            "mean_ns": mean_ns,
            "unit": "ns",
        }
        # Optional allocation sidecar written by allocation-aware benches
        # next to Criterion estimates; absent means "not measured".
        allocations = new_dir / "allocations.json"
        if allocations.exists():
            try:
                sidecar = json.loads(allocations.read_text())
                for field in ("alloc_calls", "alloc_bytes", "retained_bytes"):
                    value = sidecar.get(field)
                    if isinstance(value, int) and value >= 0:
                        record[field] = value
            except (json.JSONDecodeError, OSError) as exc:
                print(f"WARNING: could not read {allocations}: {exc}", file=sys.stderr)
        records.append(record)
    return records


def spec_for_group(group: str) -> BenchSpec | None:
    """Map a Criterion group_id to the benchmark spec that owns it."""
    for spec in BENCHMARKS:
        if spec.groups:
            for pattern in spec.groups:
                if fnmatch.fnmatch(group, pattern):
                    return spec
        # Fallback: some groups are named exactly like the bench binary.
        if group == spec.bench:
            return spec
    return None


def assign_crates(records: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Map Criterion records to crate:bench pairs by group_id."""
    assigned: list[dict[str, Any]] = []
    for rec in records:
        spec = spec_for_group(rec["group"])
        if spec is None:
            print(
                f"WARNING: could not map record group={rec['group']} function={rec['function']} to a crate",
                file=sys.stderr,
            )
            continue
        rec["crate"] = spec.crate
        rec["bench"] = spec.bench
        assigned.append(rec)
    return assigned


def run_all() -> list[dict[str, Any]]:
    records: list[dict[str, Any]] = []
    for spec in host_benchmarks():
        records.extend(run_one(spec))
    return records


def run_one(spec: BenchSpec) -> list[dict[str, Any]]:
    """Run one benchmark and return only that benchmark's records."""
    sample_dir = (
        TARGET_CRITERION.parent / "qa" / "perf" / "criterion-runs"
        / RUN_ID / uuid4().hex / spec.crate / spec.bench
    )
    run_bench(spec, sample_dir)
    records = assign_crates(discover_records(sample_dir))
    selected = [
        record
        for record in records
        if record["crate"] == spec.crate and record["bench"] == spec.bench
    ]
    if not selected:
        raise CollectionError(f"no fresh Criterion results for {spec.key} in {sample_dir}")
    for record in selected:
        record["run_id"] = RUN_ID
    RUN_SAMPLES[spec.key] = str(sample_dir)
    return selected


def collect_all() -> list[dict[str, Any]]:
    records = discover_records()
    assigned = assign_crates(records)
    found_keys = {(r["crate"], r["bench"]) for r in assigned}
    missing = [spec.key for spec in host_benchmarks() if (spec.crate, spec.bench) not in found_keys]
    if missing:
        raise CollectionError(f"missing required benchmark families: {', '.join(missing)}")
    return assigned


def build_baseline(records: list[dict[str, Any]]) -> dict[str, Any]:
    return {
        "version": BASELINE_VERSION,
        "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "metadata": {
            "criterion_flags": " ".join(host_criterion_flags()),
            "generator": "scripts/qa_perf_baseline.py",
            "environment": environment_metadata(),
            "run_id": RUN_ID,
            "criterion_directory": str(TARGET_CRITERION),
            "sample_directories": dict(RUN_SAMPLES),
            "collection": "fresh-run" if RUN_SAMPLES else "existing-samples",
            "benchmarks": {
                spec.key: {
                    "features": sorted(spec.features),
                    "no_default_features": spec.no_default_features,
                }
                for spec in BENCHMARKS
                if any(r["crate"] == spec.crate and r["bench"] == spec.bench for r in records)
            },
        },
        "records": records,
    }


def resolve_command(command: list[str]) -> list[str]:
    """Resolve Rust tools even when a restricted shell omits Cargo from PATH."""

    if not command:
        return command
    executable = command[0]
    if Path(executable).is_absolute():
        return command
    found = shutil.which(executable)
    if found:
        return [found, *command[1:]]
    if executable in {"cargo", "rustc", "rustup"}:
        fallback = Path.home() / ".cargo" / "bin" / executable
        if fallback.is_file() or fallback.is_symlink():
            return [str(fallback), *command[1:]]
    return command


def command_output(command: list[str]) -> str:
    """Return a stable one-line command result without making QA fragile."""
    try:
        result = subprocess.run(
            resolve_command(command),
            cwd=ROOT,
            check=True,
            capture_output=True,
            text=True,
            timeout=10,
        )
    except (FileNotFoundError, subprocess.CalledProcessError, subprocess.TimeoutExpired):
        return "unknown"
    return " ".join(result.stdout.strip().split()) or "unknown"


def resolve_criterion_directory(override: Path | None = None) -> Path:
    """Use Cargo's effective target directory, including config overrides."""
    if override is not None:
        return override.resolve()
    try:
        result = subprocess.run(
            resolve_command(["cargo", "metadata", "--no-deps", "--format-version", "1"]),
            cwd=ROOT, capture_output=True, text=True, check=True, timeout=30,
        )
        target = json.loads(result.stdout)["target_directory"]
        return Path(target).resolve() / "criterion"
    except (OSError, subprocess.SubprocessError, ValueError, KeyError) as exc:
        raise CollectionError(f"cannot resolve Cargo target directory: {exc}") from exc


def cpu_model() -> str:
    """Return the most useful stable CPU identity available on this host."""
    machine = platform.machine()
    if sys.platform == "darwin":
        brand = command_output(["/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string"])
        hardware = command_output(["/usr/sbin/sysctl", "-n", "hw.model"])
        identity = " | ".join(value for value in (brand, hardware) if value != "unknown")
        if identity:
            return identity
        return machine
    if sys.platform.startswith("linux"):
        try:
            for line in Path("/proc/cpuinfo").read_text().splitlines():
                if line.startswith(("model name", "Hardware")):
                    return line.split(":", 1)[-1].strip()
        except OSError:
            pass
    return platform.processor() or "unknown"


def linux_render_devices(dev_dir: Path = Path("/dev/dri"), sys_dir: Path = Path("/sys/class/drm")) -> str:
    """Record visible render devices rather than unrelated display controllers."""
    devices = sorted(dev_dir.glob("renderD*"))
    if not devices:
        return "no-render-device"
    identities = []
    for device in devices:
        try:
            pci = sys_dir / device.name / "device"
            identities.append(f"{(pci / 'vendor').read_text().strip()}:{(pci / 'device').read_text().strip()}")
        except OSError:
            return "unknown"
    return "render-devices:" + ",".join(sorted(identities))


def gpu_model() -> str:
    """Best-effort GPU identity for provenance; "unknown" stays comparable."""
    if sys.platform == "darwin":
        try:
            result = subprocess.run(
                resolve_command(["/usr/sbin/system_profiler", "-json", "SPDisplaysDataType"]),
                cwd=ROOT, capture_output=True, text=True, timeout=15, check=True,
            )
            for display in json.loads(result.stdout).get("SPDisplaysDataType", []):
                model = display.get("sppci_model") or display.get("_name")
                if model:
                    return str(model)
        except (OSError, subprocess.SubprocessError, ValueError, AttributeError):
            pass
        return "unknown"
    if sys.platform.startswith("linux"):
        return linux_render_devices()
    return "unknown"


def rustc_metadata() -> dict[str, str]:
    output = command_output(["rustc", "-Vv"])
    release = re.search(r"(?:^| )release: ([^ ]+)", output)
    host = re.search(r"(?:^| )host: ([^ ]+)", output)
    # `command_output` flattens lines, so retain the full value for diagnostics
    # even when a future rustc changes the verbose layout.
    return {
        "release": release.group(1) if release else "unknown",
        "host": host.group(1) if host else "unknown",
        "verbose": output,
    }


def environment_metadata() -> dict[str, Any]:
    """Describe the benchmark environment and source used for this run."""
    source_status = command_output(["git", "status", "--porcelain"])
    return {
        "system": platform.system(),
        "release": platform.release(),
        "machine": platform.machine(),
        "cpu_model": cpu_model(),
        "gpu_model": gpu_model(),
        "rustc": rustc_metadata(),
        "cargo": command_output(["cargo", "-V"]),
        "source_revision": command_output(["git", "rev-parse", "HEAD"]),
        "source_dirty": source_status not in ("", "unknown"),
    }


def main(argv: list[str]) -> int:
    global ROOT, TARGET_CRITERION, RUN_ID
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        help="Path to write the baseline JSON (default: print to stdout)",
    )
    parser.add_argument(
        "--run",
        type=str,
        help="Run one benchmark by key (crate:bench) and write only its fresh results",
    )
    parser.add_argument(
        "--no-write",
        action="store_true",
        help="Run benchmarks but do not write the output file",
    )
    parser.add_argument(
        "--collect-only",
        action="store_true",
        help="Re-collect results already present in target/criterion without running benches",
    )
    parser.add_argument("--workspace-root", type=Path, default=ROOT)
    parser.add_argument("--criterion-dir", type=Path, help="Explicit Criterion collection directory")
    args = parser.parse_args(argv)
    ROOT = args.workspace_root.resolve()
    RUN_ID = uuid4().hex
    RUN_SAMPLES.clear()
    try:
        TARGET_CRITERION = resolve_criterion_directory(args.criterion_dir)
        if args.collect_only:
            records = collect_all()
        elif args.run:
            spec = next((s for s in BENCHMARKS if s.key == args.run), None)
            if spec is None:
                raise CollectionError(f"unknown benchmark {args.run!r}")
            records = run_one(spec)
        else:
            records = run_all()
        if not records:
            raise CollectionError("no benchmark samples collected")
    except CollectionError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2

    baseline = build_baseline(records)

    if args.no_write or args.output is None:
        print(json.dumps(baseline, indent=2))
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(baseline, indent=2) + "\n")
        print(f"Wrote {len(records)} records to {args.output}")

    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
