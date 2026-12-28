//! Steady-state allocation contracts for `gpui-themes` contrast checks.
//!
//! This is a dedicated integration-test process because allocation counters
//! are global. Every measured operation is warmed before the probe resets.

use gpui_profiler::{AllocProbe, AllocationBudget};
use gpui_themes::{Color, EditorTheme};
use std::hint::black_box;

#[test]
fn warmed_accessibility_issue_count_and_badge_static_are_allocation_free() {
    if std::env::var_os("CARGO_LLVM_COV").is_some() {
        return; // Coverage instrumentation allocates inside measured operations.
    }

    let passing = EditorTheme::dark();
    let light = EditorTheme::light();

    let mut one_issue = EditorTheme::dark();
    one_issue.text_on_accent = one_issue.accent;

    let mut three_issues = EditorTheme::dark();
    three_issues.text_primary = three_issues.background;
    three_issues.surface = three_issues.background;
    three_issues.text_on_accent = three_issues.accent;

    let mut translucent = EditorTheme::dark();
    translucent.text_primary = Color::new(255, 255, 255, 128);

    let themes = [passing, light, one_issue, three_issues, translucent];

    // Warm the sRGB-to-linear OnceLock LUT across all exercised channels.
    for theme in &themes {
        black_box(theme.accessibility_issue_count());
        black_box(theme.accessibility_badge_static());
    }

    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        for theme in &themes {
            black_box(theme.accessibility_issue_count());
            black_box(theme.accessibility_badge_static());
        }
    }

    AllocationBudget::zero("themes-accessibility-badge-static-1000x")
        .assert_contains(probe.sample("themes-accessibility-badge-static-1000x"));
}
