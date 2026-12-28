//! Steady-state allocation contracts for cached `DesignSystem` lookups.
//!
//! This is a dedicated integration-test process because allocation counters
//! are global. Every measured operation is warmed before the probe resets.

use gpui_design::{DesignLanguage, DesignSystem};
use gpui_profiler::{AllocProbe, AllocationBudget};
use std::hint::black_box;

const ALL_LANGUAGES: [DesignLanguage; 8] = [
    DesignLanguage::Neutral,
    DesignLanguage::Macos,
    DesignLanguage::AppleHig,
    DesignLanguage::Material3,
    DesignLanguage::Fluent,
    DesignLanguage::Adwaita,
    DesignLanguage::Breeze,
    DesignLanguage::Carbon,
];

#[test]
fn warmed_shared_for_language_and_platform_default_are_allocation_free() {
    if std::env::var_os("CARGO_LLVM_COV").is_some() {
        return; // Coverage instrumentation allocates inside measured operations.
    }

    for language in ALL_LANGUAGES {
        black_box(DesignSystem::shared_for_language(language));
    }
    black_box(DesignSystem::shared_platform_default());

    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        for language in ALL_LANGUAGES {
            black_box(DesignSystem::shared_for_language(language));
        }
        black_box(DesignSystem::shared_platform_default());
    }

    AllocationBudget::zero("design-shared-for-language-1000x")
        .assert_contains(probe.sample("design-shared-for-language-1000x"));
}
