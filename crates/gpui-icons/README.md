# gpui-icons

Lucide-backed SVG icon catalog for `gpui-toolkit` applications and components.

All bundled SVGs use a `24x24` `viewBox`, `fill="none"`, `stroke="currentColor"`, and rounded caps/joins under the ISC license ([LICENSE.lucide](assets/LICENSE.lucide)).

## Features

- Default: pure data (`IconName` enum, `svg_bytes()`, `as_str()`, `from_id()`, `all()`), zero GPUI dependency.
- `gpui`: enables the `Icon` element backed by `gpui::svg().data(...)`, tinted with GPUI `text_color`.
