//! Component unit tests for GPUI UI Kit
//!
//! This module provides unit tests for all UI components that verify
//! component creation, configuration, and API correctness without
//! requiring a GPUI window.
//!
//! Test organization:
//! - Each component has its own test file
//! - Tests verify builder patterns work correctly
//! - Tests verify all variants and sizes are accessible
//! - Tests verify event handlers can be attached
//!
//! Assert-free builder smokes whose component is covered at least as
//! well by `tests/integration` were deleted (2026 hardening pass);
//! files remain here only where they carry assertions or variant
//! coverage the integration twin lacks. New assert-free smokes
//! belong in the integration tree as render tests instead.

// Form Controls
mod button_test;
mod checkbox_test;
mod input_test;
mod interaction_test;
mod radio_group_test;
mod select_test;

// Display Components
mod accordion_test;
mod alert_test;
mod icon_button_test;
mod table_test;

// Navigation Components
mod context_menu_test;

// Layout Components
mod pane_divider_test;
mod sidebar_test;
mod stack_test;

// Color Components
mod color_picker_test;

// Wizard
mod wizard_test;

// Feedback Components
mod text_test;
mod toast_test;

// Overlay Components
mod popover_test;

// Search & Input
mod scene2d_test;

// Data Display

// Theme
mod theme_test;

// Tier 2 Components
mod image_view_test;
mod loading_overlay_test;
mod settings_form_test;
mod split_pane_test;
mod step_indicator_test;

// Thinking Orb (engine golden-vector parity)
mod thinking_orb_parity_test;
// Thinking Orb (API/behavior)
mod thinking_orb_test;

// Tier 3 Components
mod command_palette_test;
mod drag_list_test;
mod notification_test;
mod tag_test;
mod toolbar_test;
mod tree_view_test;
