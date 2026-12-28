#![cfg(feature = "ui")]

use gpui::{TestAppContext, VisualTestContext};
use gpui_themes::{ComponentShowcase, EditorTab, EditorTheme, ThemeEditor};
use std::sync::Arc;

#[gpui::test]
async fn test_component_showcase_renders(cx: &mut TestAppContext) {
    let theme = Arc::new(EditorTheme::dark());
    let window = cx.add_window(|_window, _cx| ComponentShowcase::new(theme));
    let cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
}

#[gpui::test]
async fn test_theme_editor_renders(cx: &mut TestAppContext) {
    let window = cx.add_window(|_window, cx| ThemeEditor::new(cx));
    let cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
}

#[gpui::test]
async fn test_theme_editor_light_modal_and_export_render(cx: &mut TestAppContext) {
    let window = cx.add_window(|_window, cx| {
        let mut editor = ThemeEditor::new(cx);
        editor.theme = Arc::new(EditorTheme::light());
        editor.show_color_modal = true;
        editor.current_tab = EditorTab::Export;
        editor
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("close-modal-btn").is_some(),
        "modal close IconButton should render with debug bounds"
    );
    assert!(
        cx.debug_bounds("cancel-btn").is_some(),
        "modal cancel Button should render with debug bounds"
    );
    assert!(
        cx.debug_bounds("apply-btn").is_some(),
        "modal apply Button should render with debug bounds"
    );
}
