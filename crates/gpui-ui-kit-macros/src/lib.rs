//! Proc macros for gpui-ui-kit
//!
//! Provides derive macros to reduce boilerplate in component theme definitions.
//! The primary macro is [`ComponentTheme`] which generates `Default` and `From<&Theme>`
//! implementations for theme structs, reducing repetitive boilerplate code.
//!
//! - [`ComponentTheme`] also emits `THEME_SOURCES`, the sorted list of global
//!   theme fields a component consumes (coverage gate in
//!   `gpui-ui-kit/tests/theme_coverage.rs`).
//! - [`ComponentBuilder`] / [`FormField`] also emit `__PROP_DOCS_JSON`, a
//!   machine-readable prop table for showcase/Storybook-style docs.
//! - [`ComponentVariant`] generates cva-style matchers (`all()`, `as_str()`,
//!   `Display`/`FromStr`) for `*Variant`/`*Size` enums.
//!
//! # Quick Start
//!
//! ```ignore
//! use gpui_ui_kit_macros::ComponentTheme;
//!
//! #[derive(Debug, Clone, ComponentTheme)]
//! pub struct MyComponentTheme {
//!     #[theme(default = 0x007acc, from = accent)]
//!     pub primary_color: Rgba,
//!
//!     #[theme(default = 0xffffff, from = text_primary)]
//!     pub text_color: Rgba,
//! }
//! ```
//!
//! This generates:
//! - `impl Default for MyComponentTheme` using the hex `default` values
//! - `impl From<&Theme> for MyComponentTheme` mapping from global theme fields
//!
//! # Crate Features
//!
//! This is a proc-macro crate. It must be used alongside the main `gpui-ui-kit`
//! crate which re-exports the macro as `ComponentTheme`.

#![forbid(unsafe_code)]

use proc_macro::TokenStream;

mod builder_field;
mod derive;
pub(crate) mod layout;
mod misc;
mod prop_docs;
mod variant;

#[cfg(test)]
mod snapshots;
#[cfg(test)]
mod ui_fail;

#[proc_macro_derive(ComponentTheme, attributes(theme, theme_path, gpui_path))]
pub fn derive_component_theme(input: TokenStream) -> TokenStream {
    derive::derive_component_theme_impl(input.into()).into()
}

#[proc_macro_derive(ComponentBuilder, attributes(field, builder))]
pub fn derive_component_builder(input: TokenStream) -> TokenStream {
    derive::derive_component_builder_impl(input.into()).into()
}

#[proc_macro_derive(FormField, attributes(field, builder))]
pub fn derive_form_field(input: TokenStream) -> TokenStream {
    derive::derive_component_builder_impl(input.into()).into()
}

#[proc_macro_derive(ComponentVariant, attributes(variant))]
pub fn derive_component_variant(input: TokenStream) -> TokenStream {
    variant::derive_component_variant_impl(input.into()).into()
}

/// Expands a `layout!` token DSL to an element expression.
///
/// See `layout` for the syntax; unknown components, modifiers, and
/// attrs fail at compile time with the offending span.
#[proc_macro]
pub fn layout(input: TokenStream) -> TokenStream {
    layout::layout_impl(input.into()).into()
}
