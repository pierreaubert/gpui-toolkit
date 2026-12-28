//! Installed Python application host. Runs in `StandaloneHost` chrome mode
//! via `gpui_python_runtime::host_view::main_host`.

#![recursion_limit = "512"]
#![forbid(unsafe_code)]

fn main() {
    gpui_python_runtime::host_view::main_host();
}
