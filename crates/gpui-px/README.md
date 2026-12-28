# gpui-px

[![Crates.io](https://img.shields.io/crates/v/gpui-px)](https://crates.io/crates/gpui-px)
[![Documentation](https://docs.rs/gpui-px/badge.svg)](https://docs.rs/gpui-px)
[![License](https://img.shields.io/crates/l/gpui-px)](LICENSE)

High-level Plotly Express-style charting API for [GPUI](https://gpui.rs). Create beautiful, interactive charts in just a few lines of Rust.

Built on top of [gpui-d3rs](https://crates.io/crates/gpui-d3rs) primitives.

## Features

- **12 core chart families** (plus 22 `express::*` and 6 `acoustics::*` builders): Scatter, Line, Area, Bar, Heatmap, Contour, Isoline, Pie/Donut, Box Plot, Treemap, Surface 3D, and unstructured `MeshPlot`
- **Fluent builder API**: Chain methods for easy configuration
- **Color scales**: Viridis, Plasma, Inferno, Magma, Heat, Coolwarm, Greys, or custom
- **Logarithmic scales**: Both axes support log scaling for multi-magnitude data
- **Accessibility bridge payloads**: Structured chart metadata, readable descriptions, and `AccessibilityBridgeSnapshot` export for native adapters
- **Visual regression manifest**: Stable chart capture ids and baseline/actual/diff artifact paths for release QA
- **Validation**: Comprehensive error handling for invalid data

## Release QA

`gpui_px::chart_visual_regression_manifest()` exposes the release screenshot
inventory for chart stories. It covers scatter, line, bar, area, pie/donut,
heatmap, boxplot, treemap, isoline, contour, and optional surface3d across
dashboard, compact panel, and mobile card viewports plus light, dark, and
high-contrast schemes. Each generated capture has stable baseline, actual, and
diff paths under `artifacts/gpui-px/visual/`.

`ChartAccessibilitySummary::to_bridge_snapshot()` converts every public chart
family's structured summary into the same platform-neutral
`gpui-ui-kit::AccessibilityBridgeSnapshot` shape used by UI components. The
snapshot preserves an image role, accessible label, readable chart
description, finite ranges, scale types, datum counts, and series labels for
host/native accessibility adapters.

## Installation

```toml
[dependencies]
gpui-px = { git = "https://github.com/pierreaubert/gpui-toolkit", version = "0.12.0" }
gpui = { package = "sotf-gpui-toolkit-gpui", git = "https://github.com/pierreaubert/sotf-3rdparties", rev = "e2bd32ed1594103ad31a77b79ae078ff0cf8f395", version = "0.2.3", default-features = false }
```

## Quick Start

```rust
use gpui_px::{scatter, line, bar, heatmap, contour, isoline};

// Create a scatter plot in 3 lines
let chart = scatter(&x_data, &y_data)
    .title("My Chart")
    .build()?;
```

## Chart Types

### Unstructured Mesh Plot

`MeshPlot` renders indexed triangle meshes directly, with optional vertex or
cell scalar fields, equal-aspect planar/axisymmetric views, wireframe, contour
and isoline modes, deterministic SVG export, and an accessibility summary.
Coordinates remain `f64` at the public boundary; GPU upload preparation rebases
the bounds centre before converting to `f32`.

Rendering is GPU-first: the default `MeshPlotBackend::Auto` draws through
the wgpu renderer (or Metal with the `gpu-metal` feature on macOS), and
field reductions, clipping, and contour generation run as wgpu compute
kernels in `gpui-d3rs`. The CPU implementations remain as the golden
reference those kernels are diff-tested against, and as the deterministic
fallback for offscreen export and unsupported backends (currently the
Windows software scene path). Force the wgpu path with
`.backend(MeshPlotBackend::Wgpu)` when embedding.

```rust
use d3rs::mesh::{CoordinateAxis, ScalarAssociation, ScalarField, TriangleMesh};
use gpui_px::{mesh_plot, FieldInterpolation, MeshPlotView, MeshRenderMode};

let mesh = TriangleMesh {
    id: "plate".into(),
    positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    triangles: vec![[0, 1, 2]].into(),
    vertex_ids: None,
    cell_ids: None,
};
let field = ScalarField {
    id: "pressure".into(),
    label: "Pressure".into(),
    unit: Some("Pa".into()),
    values: vec![0.0, 1.0, 0.5].into(),
    association: ScalarAssociation::Vertex,
    valid: None,
};
let chart = mesh_plot(mesh)
    .field(field)
    .view(MeshPlotView::Planar {
        horizontal: CoordinateAxis::X,
        vertical: CoordinateAxis::Y,
    })
    .mode(MeshRenderMode::ScalarFill {
        interpolation: FieldInterpolation::Smooth,
    })
    .build()?;
```

The Python parity surface is available through `gpui_toolkit.meshplot` and
`ui.mesh_plot()`. Resource-backed binary frames should be used for production
arrays; inline JSON remains suitable for small examples and protocol tests.
The current Python showcase validates and retains resource-backed frames, but
its native mesh renderer requires inline geometry until a mixed-dtype packing
contract for positions and triangle indices is finalized.

### Scatter

Displays individual data points with x,y coordinates. Ideal for exploring correlations, identifying clusters, and spotting outliers.

```rust
use gpui_px::scatter;

let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
let y = vec![2.3, 4.1, 3.5, 5.2, 4.8];

let chart = scatter(&x, &y)
    .title("Correlation Analysis")
    .color(0x1f77b4)      // Plotly blue
    .point_radius(6.0)
    .opacity(0.8)
    .size(600.0, 400.0)
    .build()?;
```

### Line

Connects data points to show trends over continuous domains. Perfect for time series, measurements, and sequential data.

```rust
use gpui_px::{line, CurveType};

let time: Vec<f64> = (0..100).map(|i| i as f64 * 0.1).collect();
let signal: Vec<f64> = time.iter().map(|&t| (t * 2.0).sin()).collect();

let chart = line(&time, &signal)
    .title("Sine Wave")
    .color(0xff7f0e)       // Orange
    .stroke_width(2.5)
    .curve(CurveType::Linear)
    .show_points(false)
    .size(600.0, 400.0)
    .build()?;
```

### Bar

Compares values across discrete categories. Great for rankings, counts, and distributions.

```rust
use gpui_px::bar;

let categories = vec!["Mon", "Tue", "Wed", "Thu", "Fri"];
let values = vec![45.0, 62.0, 38.0, 78.0, 56.0];

let chart = bar(&categories, &values)
    .title("Weekly Sales")
    .color(0x2ca02c)       // Green
    .bar_gap(4.0)
    .border_radius(3.0)
    .size(600.0, 400.0)
    .build()?;
```

### Heatmap

Visualizes 2D scalar fields using color. Perfect for spectrograms, correlation matrices, and geographic data.

```rust
use gpui_px::{heatmap, ColorScale};

// 10x10 grid of values
let z: Vec<f64> = (0..100).map(|i| {
    let x = (i % 10) as f64 / 10.0;
    let y = (i / 10) as f64 / 10.0;
    (x * 3.14).sin() * (y * 3.14).cos()
}).collect();

let chart = heatmap(&z, 10, 10)
    .title("Interference Pattern")
    .color_scale(ColorScale::Viridis)
    .size(500.0, 500.0)
    .build()?;
```

### Contour

Shows filled bands between threshold values. Great for topographic visualizations and density estimation.

```rust
use gpui_px::{contour, ColorScale};

// Generate a 2D Gaussian
let size = 50;
let z: Vec<f64> = (0..size*size).map(|i| {
    let x = (i % size) as f64 / size as f64 * 4.0 - 2.0;
    let y = (i / size) as f64 / size as f64 * 4.0 - 2.0;
    (-x*x - y*y).exp()
}).collect();

let chart = contour(&z, size, size)
    .title("Gaussian Distribution")
    .thresholds(vec![0.1, 0.3, 0.5, 0.7, 0.9])
    .color_scale(ColorScale::Plasma)
    .size(500.0, 500.0)
    .build()?;
```

### Isoline

Draws unfilled contour lines at specific levels. Useful for elevation maps, pressure fields, and level curves.

```rust
use gpui_px::isoline;

// Same data as contour example
let z: Vec<f64> = /* ... */;

let chart = isoline(&z, 50, 50)
    .title("Elevation Contours")
    .levels(vec![0.2, 0.4, 0.6, 0.8])
    .color(0x333333)
    .stroke_width(1.5)
    .size(500.0, 500.0)
    .build()?;
```

## Logarithmic Scales

All chart types support logarithmic axis scaling for data spanning multiple orders of magnitude.

```rust
use gpui_px::{scatter, line, bar, ScaleType};

// Log-log scatter plot (power-law relationships)
let chart = scatter(&x, &y)
    .x_scale(ScaleType::Log)
    .y_scale(ScaleType::Log)
    .build()?;

// Frequency response (audio engineering)
let freq: Vec<f64> = (0..50).map(|i| 20.0 * 10_f64.powf(i as f64 / 15.0)).collect();
let chart = line(&freq, &magnitude_db)
    .x_scale(ScaleType::Log)
    .title("Frequency Response (20 Hz - 20 kHz)")
    .build()?;

// Bar chart with log Y-axis
let chart = bar(&["10", "100", "1K", "10K"], &[10.0, 100.0, 1000.0, 10000.0])
    .y_scale(ScaleType::Log)
    .build()?;
```

**Note**: Logarithmic scales require all values to be positive. Zero or negative values will cause validation errors.

## Accessibility Summaries

Every chart builder exposes `accessibility_summary()` before rendering. The summary includes the chart type, title, series labels, datum counts, finite data ranges, scale types, and a screen-reader-friendly description that app-level GPUI accessibility bridges can attach to rendered chart elements.

```rust
use gpui_px::line;

let summary = line(&[1.0, 2.0, 3.0], &[10.0, 20.0, 15.0])
    .title("Latency")
    .label("p95")
    .accessibility_summary();

assert_eq!(summary.chart_type, "line");
assert_eq!(summary.datum_count, 3);
```

## Color Scales

For 2D charts (heatmap, contour), use the `ColorScale` enum:

| Scale | Description |
|-------|-------------|
| `Viridis` | Perceptually uniform, colorblind-friendly (default) |
| `Plasma` | Perceptually uniform, purple-orange-yellow |
| `Inferno` | Perceptually uniform, black-purple-orange-yellow |
| `Magma` | Perceptually uniform, black-purple-orange-white |
| `Heat` | Diverging, blue-white-red |
| `Coolwarm` | Diverging, cool blue to warm red |
| `Greys` | Sequential grayscale |

Custom color scales:

```rust
use gpui_px::ColorScale;
use d3rs::color::D3Color;

let custom = ColorScale::custom(|t| {
    // t is in [0, 1]
    D3Color::from_hex(0x0000ff).interpolate(
        &D3Color::from_hex(0xff0000),
        t as f32
    )
});
```

## Color Format

For 1D charts (scatter, line, bar, isoline), colors use 24-bit RGB hex values:

```rust
.color(0x1f77b4)  // Plotly blue
.color(0xff7f0e)  // Plotly orange
.color(0x2ca02c)  // Plotly green
.color(0xd62728)  // Plotly red
.color(0x9467bd)  // Plotly purple
```

## Showcase

Run the interactive showcase to see all chart types:

```bash
cargo run -p gpui-px --bin px-showcase --features gpui
```

See [TUTORIAL.md](TUTORIAL.md) in this crate or the [live WASM charts demo](https://gpui-toolkit.spinorama.org/px/) for interactive examples.

## API Overview

All chart builders share a common pattern:

```rust
chart_type(&data)           // Create builder with required data
    .title("...")           // Optional title
    .color(0xRRGGBB)        // Color (1D charts)
    .color_scale(scale)     // Color scale (2D charts)
    .size(w, h)             // Chart dimensions
    .build()?               // Validate and build
```

### Scatter

| Method | Description |
|--------|-------------|
| `title(s)` | Chart title |
| `color(hex)` | Point color |
| `point_radius(r)` | Point size in pixels |
| `opacity(o)` | Point opacity (0.0-1.0) |
| `x_scale(type)` | X-axis scale (Linear/Log) |
| `y_scale(type)` | Y-axis scale (Linear/Log) |
| `size(w, h)` | Chart dimensions |

### Line

| Method | Description |
|--------|-------------|
| `title(s)` | Chart title |
| `color(hex)` | Line color |
| `stroke_width(w)` | Line width in pixels |
| `opacity(o)` | Line opacity (0.0-1.0) |
| `curve(type)` | Interpolation (Linear, etc.) |
| `show_points(b)` | Show data point markers |
| `x_scale(type)` | X-axis scale (Linear/Log) |
| `y_scale(type)` | Y-axis scale (Linear/Log) |
| `size(w, h)` | Chart dimensions |

### Bar

| Method | Description |
|--------|-------------|
| `title(s)` | Chart title |
| `color(hex)` | Bar fill color |
| `opacity(o)` | Bar opacity (0.0-1.0) |
| `bar_gap(g)` | Gap between bars in pixels |
| `border_radius(r)` | Corner radius |
| `y_scale(type)` | Y-axis scale (Linear/Log) |
| `size(w, h)` | Chart dimensions |

### Heatmap

| Method | Description |
|--------|-------------|
| `title(s)` | Chart title |
| `x(values)` | Custom x-axis values |
| `y(values)` | Custom y-axis values |
| `color_scale(scale)` | Color mapping |
| `opacity(o)` | Fill opacity (0.0-1.0) |
| `x_scale(type)` | X-axis scale (Linear/Log) |
| `y_scale(type)` | Y-axis scale (Linear/Log) |
| `size(w, h)` | Chart dimensions |

### Contour

| Method | Description |
|--------|-------------|
| `title(s)` | Chart title |
| `x(values)` | Custom x-axis values |
| `y(values)` | Custom y-axis values |
| `thresholds(vec)` | Threshold values for bands |
| `color_scale(scale)` | Color mapping |
| `opacity(o)` | Fill opacity (0.0-1.0) |
| `x_scale(type)` | X-axis scale (Linear/Log) |
| `y_scale(type)` | Y-axis scale (Linear/Log) |
| `size(w, h)` | Chart dimensions |

### Isoline

| Method | Description |
|--------|-------------|
| `title(s)` | Chart title |
| `x(values)` | Custom x-axis values |
| `y(values)` | Custom y-axis values |
| `levels(vec)` | Level values for lines |
| `color(hex)` | Line color |
| `stroke_width(w)` | Line width in pixels |
| `opacity(o)` | Line opacity (0.0-1.0) |
| `x_scale(type)` | X-axis scale (Linear/Log) |
| `y_scale(type)` | Y-axis scale (Linear/Log) |
| `size(w, h)` | Chart dimensions |

## Coordinate System

## Streaming line and scatter data

Line and scatter charts can replace shared primary arrays and prepare mapped
points before the next GPUI element is built:

```rust
use gpui_px::line;
use std::sync::Arc;

let mut chart = line(&[0.0, 1.0], &[2.0, 3.0]);
let x: Arc<[f64]> = Arc::from([0.5, 1.5]);
let y: Arc<[f64]> = Arc::from([2.5, 3.5]);
chart.replace_primary_data_shared(x, y)?;
assert_eq!(chart.prepare_primary_data(), 2);
# Ok::<(), gpui_px::ChartError>(())
```

When updates keep the same point count and the prior render element has
released its point-slice clone, preparation mutates the uniquely owned mapped
slice in place. The QA allocation contract alternates 10,000-point line and
scatter frames 1,000 times with zero allocations after warm-up.

## Coordinate System

All charts use standard mathematical coordinates:
- **Y-axis**: 0 at bottom, increases upward
- **X-axis**: 0 at left, increases rightward

## Error Handling

The `build()` method returns `Result<impl IntoElement, ChartError>`:

```rust
use gpui_px::ChartError;

match scatter(&x, &y).build() {
    Ok(chart) => { /* use chart */ }
    Err(ChartError::EmptyData { field }) => {
        println!("Empty data in {}", field);
    }
    Err(ChartError::DataLengthMismatch { .. }) => {
        println!("X and Y must have same length");
    }
    Err(e) => println!("Error: {:?}", e),
}
```

## License

- [ISC License](https://en.wikipedia.org/wiki/ISC_license)
## Cargo features

Default features mirror `gpui-d3rs` defaults: `gpui`, `gpu-2d`, `gpu-3d`
(`Surface3DChart` and the `MeshPlot` 3D views), `vello`, and `vello-metal`
(Vello scenes on the Metal renderer on macOS; a no-op elsewhere).
`gpu-metal` adds the full Metal/WGPU device path. A no-default-features
build keeps the Legacy escape hatch and does not require Vello.

## 2D renderer selection

All ordinary chart builders (line, area, bar, scatter, boxplot, pie/donut, treemap, heatmap, contour, and isoline) select Vello by default through `gpui-d3rs` when the `vello` feature is enabled. Use `.renderer_2d(Renderer2D::Legacy)` for the original `gpu2d` path, or select `VelloBackend::Cpu`, `Wgpu`, or `Auto` for Vello backend QA. A no-default-features build keeps the Legacy escape hatch and does not require Vello.
