#![cfg(feature = "host-view")]
#![allow(
    unused_imports,
    reason = "shared host_view facade keeps common imports for split showcase modules"
)]

//! Reusable native GPUI host view for retained `PythonAppIr` applications (Python, Elisp, etc.).

use gpui::*;
use gpui_design::{DesignExt, DesignSystem};
#[cfg(feature = "showcase")]
use gpui_miniapp::{MiniApp, MiniAppConfig};
use gpui_px::{ColorScale, ScaleType, bar, heatmap, line, scatter};
use gpui_python_runtime::gpui_adapter::Gpui3DCache;
use gpui_python_runtime::ui_ir::{
    BadgeNode, ButtonNode, CardNode, CustomSlotNode, ProgressNode, PythonAppIr, Scene3dNode,
    SectionHeaderNode, SimpleNode, SpinnerNode, StackNode, TableNode, TabsNode, TextNode, UiNode,
};
use gpui_python_runtime::{LinesSpec, MeshSpec, SceneSpec, SurfaceSpec};
use gpui_ui_kit::Language;
use gpui_ui_kit::theme::{Theme, ThemeExt, ThemeVariant};
#[cfg(feature = "embedded")]
use gpui_ui_kit::{I18nState, ThemeState, accessibility::AccessibilityTree};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../bin/showcase/credentials.rs"]
mod credentials;
#[path = "../bin/showcase/host_state.rs"]
pub mod host_state;
#[path = "../bin/showcase/misc.rs"]
mod misc;
#[path = "../bin/showcase/python.rs"]
pub mod python;
#[path = "../bin/showcase/python_ir_showcase.rs"]
pub mod python_ir_showcase;
#[path = "../bin/showcase/types.rs"]
mod types;

pub use host_state::{PresentationState, PresentationStore};
pub use python::{
    InProcessHostHandle, PythonEventSink, PythonSession, PythonSessionWake, new_in_process_session,
};
pub use python_ir_showcase::{CustomSlotRenderer, HostChromeMode, PythonIrShowcase};

#[cfg(feature = "showcase")]
fn theme_variant(value: &str) -> ThemeVariant {
    match value.to_ascii_lowercase().as_str() {
        "light" => ThemeVariant::Light,
        "midnight" => ThemeVariant::Midnight,
        "forest" => ThemeVariant::Forest,
        "black_and_white" => ThemeVariant::BlackAndWhite,
        "onyx" => ThemeVariant::Onyx,
        "carbon_white" => ThemeVariant::CarbonWhite,
        "carbon_gray_10" => ThemeVariant::CarbonGray10,
        "carbon_gray_90" => ThemeVariant::CarbonGray90,
        "carbon_gray_100" => ThemeVariant::CarbonGray100,
        _ => ThemeVariant::Dark,
    }
}

#[cfg(feature = "showcase")]
fn language(value: &str) -> Language {
    match value.to_ascii_lowercase().as_str() {
        "french" => Language::French,
        "german" => Language::German,
        "spanish" => Language::Spanish,
        "japanese" => Language::Japanese,
        _ => Language::English,
    }
}

#[cfg(feature = "showcase")]
pub fn miniapp_config(app: &PythonAppIr, presentation: &PresentationStore) -> MiniAppConfig {
    let saved = presentation.snapshot();
    let shell = app.miniapp.as_ref();
    let title = shell.map_or(&app.title, |config| &config.title);
    let width = shell.map_or(app.width, |config| Some(config.width));
    let height = shell.map_or(app.height, |config| Some(config.height));
    let mut config = MiniAppConfig::new(title)
        .size(width.unwrap_or(saved.width), height.unwrap_or(saved.height))
        .scrollable(false);
    if let Some(shell) = shell {
        config = config
            .app_name(shell.app_name.clone())
            .with_theme(shell.with_theme)
            .with_i18n(shell.with_i18n)
            .initial_theme(theme_variant(&shell.initial_theme))
            .initial_language(language(&shell.initial_language));
    }
    config
}

#[cfg(feature = "showcase")]
pub fn main() {
    let is_serve = matches!(
        python::parse_showcase_cli_args(env::args_os().skip(1)),
        python::HostCliTarget::ServeStdio
    );
    if env::var_os("GPUI_TOOLKIT_VALIDATE_ONLY").is_some() {
        match python::load_python_app_blocking() {
            Ok(app) => {
                if !is_serve {
                    println!(
                        "validated Python GPUI app {:?} with {} sections",
                        app.title,
                        app.sections.len()
                    );
                }
            }
            Err(error) => {
                eprintln!("failed to validate Python GPUI app: {error}");
                std::process::exit(1);
            }
        }
        return;
    }

    let (app, session) = match python::load_python_session_blocking() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("failed to initialize Python GPUI app: {error}");
            std::process::exit(1);
        }
    };
    let serve_cleanup = is_serve.then(|| session.serve_cleanup_handle());
    let presentation = PresentationStore::open();
    let config = miniapp_config(&app, &presentation);
    MiniApp::run(config, move |cx| {
        cx.new(|cx| PythonIrShowcase::new_ready(cx, presentation, app, session))
    });
    if let Some(cleanup) = serve_cleanup {
        cleanup.finish_sync();
    }
}

/// Entry point for the standalone `gpui-python-host` binary.
#[cfg(feature = "showcase")]
pub fn main_host() {
    let target = match python::parse_host_cli_args(env::args_os().skip(1)) {
        Ok(target) => target,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let is_serve = matches!(target, python::HostCliTarget::ServeStdio);
    if env::var_os("GPUI_TOOLKIT_VALIDATE_ONLY").is_some() {
        match python::load_host_app_blocking(target) {
            Ok(app) => {
                if !is_serve {
                    println!(
                        "validated Python GPUI app {:?} with {} sections",
                        app.title,
                        app.sections.len()
                    );
                }
            }
            Err(error) => {
                eprintln!("failed to validate Python GPUI app: {error}");
                std::process::exit(1);
            }
        }
        return;
    }

    let (app, session) = match python::load_host_session_blocking(target) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("failed to initialize Python GPUI app: {error}");
            std::process::exit(1);
        }
    };
    let serve_cleanup = is_serve.then(|| session.serve_cleanup_handle());
    let presentation =
        PresentationStore::open_standalone(app.miniapp.as_ref().map(|m| m.app_name.as_str()));
    let config = miniapp_config(&app, &presentation);
    MiniApp::run(config, move |cx| {
        cx.new(|cx| PythonIrShowcase::new_standalone(cx, presentation, app, session))
    });
    if let Some(cleanup) = serve_cleanup {
        cleanup.finish_sync();
    }
}

/// Launches a Python app from an embedded-host app callback (mobile).
#[cfg(all(
    feature = "showcase",
    feature = "embedded",
    any(target_os = "ios", target_os = "tvos", target_os = "android")
))]
pub fn run_embedded_app(cx: &mut App, script: PathBuf, python_paths: Vec<PathBuf>) {
    let (app, session) = match python::load_embedded_python_session_blocking(script, python_paths) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("failed to initialize embedded Python GPUI app: {error}");
            return;
        }
    };
    let presentation = PresentationStore::open();
    let config = miniapp_config(&app, &presentation);
    cx.set_global(ThemeState::with_variant(config.initial_theme));
    cx.set_global(gpui_design::DesignSystemState::new());
    cx.set_global(AccessibilityTree::new());
    let mut i18n = I18nState::new();
    i18n.set_language(config.initial_language);
    cx.set_global(i18n);

    let open_result = cx.open_window(
        WindowOptions {
            window_bounds: None,
            ..Default::default()
        },
        |_, cx| cx.new(|cx| PythonIrShowcase::new_standalone(cx, presentation, app, session)),
    );
    match open_result {
        Ok(_) => cx.activate(true),
        Err(error) => eprintln!("failed to open embedded Python app window: {error}"),
    }
}
