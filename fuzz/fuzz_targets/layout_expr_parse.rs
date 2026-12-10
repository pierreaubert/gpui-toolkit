#![no_main]

//! Fuzz the layout-expression parser and its canonical round-trip:
//! any text that parses must canonicalize to text that reparses to
//! the identical forest (the contract `layout check` echoes).

use gpui_layout_expr::{canonical_layout, layout_node_count, parse_layout, validate_layout};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let bounded = &data[..data.len().min(4096)];
    let Ok(text) = std::str::from_utf8(bounded) else {
        return;
    };
    let Ok(nodes) = parse_layout(text) else {
        return;
    };
    let _ = layout_node_count(&nodes);
    let _ = validate_layout(&nodes);
    let canonical = canonical_layout(&nodes);
    let reparsed = parse_layout(&canonical)
        .unwrap_or_else(|e| panic!("canonical form must reparse: {e:?} for {canonical:?}"));
    assert_eq!(reparsed, nodes, "canonical round-trip changed the forest");
});
