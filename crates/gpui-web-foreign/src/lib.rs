//! Foreign-parent editor embedding for the browser.
//!
//! Implements the wasm binding of `docs/foreign-parent-editor-embedding.md`:
//! GPUI editors that render into page-owned `<canvas>` elements instead of a
//! GPUI-created full-page canvas. The page provides the canvas and its CSS
//! size; this crate installs the `ResizeObserver`, the `requestAnimationFrame`
//! pump, and the pointer/keyboard/paste/composition listeners, and drives the
//! shared host/guest policies (frame throttle, resize debounce,
//! transition-only focus/hover).
//!
//! Call [`host::create_editor_with`] or [`host::create_editor_with_backend`] to
//! attach the in-tree [`host::GpuiWebForeignRenderer`] provider (`gpui_wgpu`
//! asynchronous `WgpuContext::new_web` + `WgpuRenderer::new_from_surface` and
//! `gpui_web` dispatcher/display/keyboard layout), or supply a custom
//! [`host::ForeignRenderer`] through [`host::create_editor_with_renderer`] /
//! [`host::set_renderer`]. Companion upstream `gpui_web` §16 `WebPlatform`
//! constructor parity (`WebTextSystem` emoji fallback and `ImeMirror`) is
//! specified in `specs/014-abi-foreign-parent-hardening/contracts/abi-and-web-provider.md`.
//!
//! [`input`] holds the DOM mapping tables as pure functions with host-side
//! unit tests; [`host`] and [`renderer`] (wasm only) own the live DOM and
//! WebGPU/WebGL2 objects.

#![forbid(unsafe_code)]

pub mod input;

#[cfg(any(target_family = "wasm", test))]
mod dispatch;

#[cfg(target_family = "wasm")]
pub mod host;

#[cfg(target_family = "wasm")]
pub mod renderer;
