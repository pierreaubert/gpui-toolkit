# gpui-px (lib: `gpui-px`, version: 0.12.0)

High-level Plotly Express-style charting API built on gpui-d3rs.

## Purpose

Provides a simple, high-level API for creating charts, similar to Plotly Express in Python. Built on top of `gpui-d3rs`. Read `../../gpui-skill.md` and `../../AGENTS.md` at the workspace root before working on GPUI code.

## Features

- `gpui` (default)
- `gpu-2d` (default) - 2D GPU rendering
- `gpu-3d` - 3D GPU rendering
- `vello` - Vello-backed 2D chart rendering (enables `gpui-d3rs/vello-gpui`; scatter charts via `VelloChartElement`)

## Binaries and related demos

- `px-showcase` - Chart showcase
- `px-spinorama` - AutoEQ-owned Spinorama visualization demo in `autoeq-gpui-examples`

## Examples

```bash
cargo run --release --example logscale_demo -p gpui-px
```

## Testing

```bash
cargo check -p gpui-px && cargo clippy -p gpui-px
```
