# gpui-layout-expr

Compact layout-expression AST, parser, and validation for
[gpui-toolkit](https://github.com/pierreaubert/gpui-toolkit).

Expressions describe a component tree in one line, for example
`V > (H > B.primary"Save"#save + I#name)`. The parser builds `LayoutNode`
trees, validation enforces the node registry (including project-defined
custom components), and `canonical_layout` re-serializes the normalized
form.

The crate is pure `std` with no GPUI dependencies, so both the
`gpui-toolkit` CLI and the `layout!` proc macro in `gpui-ui-kit-macros`
share it. Parser input is bounded (nesting depth and expanded-node caps),
so untrusted expression strings cannot exhaust memory or the stack.

See `docs/superpowers/2026-10-07-layout-expressions.md` in the
gpui-toolkit repository for the full grammar and design.
