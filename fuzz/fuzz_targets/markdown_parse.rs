#![no_main]

//! Fuzz the markdown, mermaid, and math parsers plus the streaming
//! buffer: incremental parsing of byte-chunked input must never
//! panic, overflow, or loop on adversarial structure (deep nesting,
//! unterminated fences, pathological tables).

use gpui_ui_kit::{MarkdownStreamBuffer, parse_markdown, parse_math, parse_mermaid};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let bounded = &data[..data.len().min(8192)];
    let Ok(text) = std::str::from_utf8(bounded) else {
        return;
    };
    let _ = parse_markdown(text);
    let _ = parse_mermaid(text);
    let _ = parse_math(text);

    // Stream the same input in 17-byte chunks, sealing blocks as
    // they complete; boundaries land inside multibyte chars only
    // where the underlying &str allows, so split on char boundaries
    // near each cut.
    let mut buffer = MarkdownStreamBuffer::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut cut = rest.len().min(17);
        while cut > 0 && !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (chunk, tail) = rest.split_at(cut.max(1));
        buffer.push_chunk(chunk);
        rest = tail;
    }
    let _ = buffer.document();
});
