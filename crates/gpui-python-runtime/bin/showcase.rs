#![recursion_limit = "512"]
#![forbid(unsafe_code)]

//! Native GPUI host binary delegating to `gpui_python_runtime::host_view`.

pub fn main() {
    gpui_python_runtime::host_view::main();
}

/// Launches a Python app from an embedded-host app callback (mobile).
#[cfg(all(
    feature = "embedded",
    any(target_os = "ios", target_os = "tvos", target_os = "android")
))]
pub fn run_embedded_app(
    cx: &mut gpui::App,
    script: std::path::PathBuf,
    python_paths: Vec<std::path::PathBuf>,
) {
    gpui_python_runtime::host_view::run_embedded_app(cx, script, python_paths);
}
