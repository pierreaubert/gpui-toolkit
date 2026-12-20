#!/usr/bin/env python3
"""Reject first-party unsafe Rust outside explicit native FFI boundaries."""

from __future__ import annotations

import pathlib
import re


ROOT = pathlib.Path(__file__).resolve().parents[1]

# These crates translate between Rust and native platform ABIs. Their
# callbacks, raw handles, and Objective-C/JNI state share one FFI ownership
# contract, so the policy treats each backend crate as a boundary. The
# foreign-parent bindings are the same shape: they own GPUI editors inside
# plugin-host windows (HWND, X11, Wayland) behind C ABI exports.
FFI_BOUNDARY_DIRS = (
    "crates/gpui-android/",
    "crates/gpui-au/",
    "crates/gpui-ios/",
    "crates/gpui-linux-foreign/",
    "crates/gpui-showcase/android/",
    "crates/gpui-showcase/ios/",
    "crates/gpui-showcase/tvos/",
    "crates/gpui-win-foreign/",
)

# The retained Metal mesh backend writes shared Metal buffers through native
# pointers returned by `MTLBuffer::contents()`. This file is the explicit
# native-renderer boundary for that access, even though the rest of gpui-d3rs
# remains safe Rust.
#
# The Python runtime retains published dataset generations through a read-only
# `mmap` syscall (`memmap2::MmapOptions::map`, an `unsafe fn`). This file is
# the explicit OS-mapping boundary for that single call: the mapped file is
# session-private 0600, opened `O_NOFOLLOW | O_CLOEXEC` after the publisher
# closed it, unlinked on Unix at map time, and the crate root denies
# `unsafe_code` with one targeted `#[allow]` on the mapping function.
# gpui-foreign-parent is the platform-neutral core shared by the
# foreign-parent bindings. Only its FFI surface is a boundary: `ffi.rs`
# provides the C ABI helpers and `registry.rs` stores opaque host instance
# pointers (`unsafe impl Send/Sync`, raw-pointer registration). The rest of
# the crate (throttle, debounce, slots) remains safe Rust.
FFI_BOUNDARY_FILES = {
    "crates/gpui-d3rs/src/mesh/gpu/metal_backend.rs",
    # Metal HAL / Objective-C interop (MTLDevice, MTLTexture, MTLCommandBuffer)
    # for zero-copy Vello2D compositing into GPUI's Metal layer.
    "crates/gpui-d3rs/src/vello2d/metal_draw.rs",
    "crates/gpui-foreign-parent/src/ffi.rs",
    "crates/gpui-foreign-parent/src/registry.rs",
    # AppKit view handles and the C ABI bridge are native ownership boundaries.
    "crates/gpui-macos-platform-view/src/lib.rs",
    "crates/gpui-macos-platform-view/src/host.rs",
    "crates/gpui-macos-platform-view/examples/below_gpui.rs",
    # Mobile entry points cross JNI and the iOS C ABI respectively.
    "crates/gpui-python-runtime/mobile/android/src/lib.rs",
    "crates/gpui-python-runtime/mobile/ios/src/lib.rs",
    "crates/gpui-python-runtime/src/dataset_frames.rs",
}

# This safe crate contains FFI attributes only as generated Rust source text.
# Its crate root also uses `forbid(unsafe_code)`, so executable scaffolder code
# cannot use this text-level exemption.
GENERATED_FFI_TEMPLATE_FILES = {
    "crates/gpui-scaffolder/src/lib.rs",
}

VENDORED_DIRS = (
    "../sotf-3rdparties/gpui/crates/",
)

# Match Rust unsafe constructs, including Rust 2024 unsafe attributes, while
# allowing documentation to discuss the word "unsafe".
UNSAFE_CONSTRUCT = re.compile(
    r"\bunsafe\s*(?:\(|\{|fn\b|impl\b|trait\b|extern\b)",
    re.MULTILINE,
)


def _is_allowed(relative_path: str) -> bool:
    return (
        relative_path in GENERATED_FFI_TEMPLATE_FILES
        or relative_path in FFI_BOUNDARY_FILES
        or relative_path.startswith(FFI_BOUNDARY_DIRS)
        or relative_path.startswith(VENDORED_DIRS)
    )


def check(root: pathlib.Path = ROOT) -> list[str]:
    """Return unsafe-policy violations below ``root``."""
    violations: list[str] = []
    crates = root / "crates"
    if not crates.is_dir():
        return [f"{crates}: missing crates directory"]

    for source in sorted(crates.rglob("*.rs")):
        relative = source.relative_to(root).as_posix()
        if _is_allowed(relative):
            continue

        text = source.read_text(encoding="utf-8")
        for match in UNSAFE_CONSTRUCT.finditer(text):
            line = text.count("\n", 0, match.start()) + 1
            violations.append(
                f"{relative}:{line}: unsafe Rust is allowed only at an "
                "explicit FFI boundary"
            )

    return violations


if __name__ == "__main__":
    errors = check()
    if errors:
        raise SystemExit("\n".join(errors))
