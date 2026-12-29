//! Theme- and platform-adaptive vector icon component.
//!
//! Wraps [`gpui_icons::Icon`] with semantic [`IconRole`] tinting resolved from
//! `cx.theme()` (so light/dark appearance switches re-tint every icon live),
//! platform rules from `DesignSystem::icons` (`stroke_width`, `line_cap`,
//! `active_style`, `surface_treatment`, `flip_in_rtl`), optional duotone
//! semantic halos, and macOS Liquid Glass / Material 3 tonal pill backing.

use crate::color_tokens::with_alpha;
use crate::i18n::I18nState;
use crate::theme::{Theme, ThemeExt};
use gpui::prelude::{IntoElement, ParentElement, RenderOnce, Styled};
use gpui::{AnyElement, App, Div, Pixels, Rgba, Window, div, px, svg};
use gpui_design::{DesignSystem, IconActiveStyle, IconLineCap as DesignLineCap, IconSurfaceTreatment};
use gpui_icons::{Icon, IconLineCap, IconName};
use std::sync::Arc;

/// Semantic tint role resolved against the active [`Theme`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconRole {
    /// Primary foreground (`theme.text_primary`).
    #[default]
    Primary,
    /// Secondary foreground (`theme.text_secondary`).
    Secondary,
    /// Muted chrome foreground (`theme.text_muted`).
    Muted,
    /// Active accent tint (`theme.accent`).
    Accent,
    /// Contrast foreground on accent fills (`theme.text_on_accent`).
    OnAccent,
    /// Positive / success state (`theme.success`).
    Success,
    /// Caution / warning state (`theme.warning`).
    Warning,
    /// Error / destructive state (`theme.error`).
    Error,
    /// Informational state (`theme.info`).
    Info,
}

impl IconRole {
    /// Resolve this semantic role to a concrete color in `theme`.
    pub fn resolve(self, theme: &Theme) -> Rgba {
        match self {
            Self::Primary => theme.text_primary,
            Self::Secondary => theme.text_secondary,
            Self::Muted => theme.text_muted,
            Self::Accent => theme.accent,
            Self::OnAccent => theme.text_on_accent,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Error => theme.error,
            Self::Info => theme.info,
        }
    }
}

/// Icon size tier aligned with `DesignSystem::typography` whole-pixel tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

impl IconSize {
    /// Resolve this tier to pixels using the active [`DesignSystem`].
    pub fn to_px(self, design: &DesignSystem) -> Pixels {
        let px_val = match self {
            Self::Xs => design.typography.xs_size(),
            Self::Sm => design.typography.sm_size(),
            Self::Md => design.typography.md_size(),
            Self::Lg => design.typography.lg_size(),
            Self::Xl => design.typography.xl_size(),
        };
        px(px_val)
    }
}

fn map_line_cap(cap: DesignLineCap) -> IconLineCap {
    match cap {
        DesignLineCap::Round => IconLineCap::Round,
        DesignLineCap::Square => IconLineCap::Square,
    }
}

/// Theme- and platform-adaptive Lucide icon element.
#[derive(IntoElement)]
pub struct ThemedIcon {
    name: IconName,
    role: IconRole,
    color_override: Option<Rgba>,
    inherit_color: bool,
    size_tier: IconSize,
    size_override: Option<Pixels>,
    active: bool,
    glass: Option<bool>,
    duotone: bool,
    bold: bool,
    rtl: Option<bool>,
    design: Option<Arc<DesignSystem>>,
}

impl ThemedIcon {
    /// Create a themed icon using `cx.theme()` and `cx.design()` defaults.
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            role: IconRole::default(),
            color_override: None,
            inherit_color: false,
            size_tier: IconSize::default(),
            size_override: None,
            active: false,
            glass: None,
            duotone: false,
            bold: false,
            rtl: None,
            design: None,
        }
    }

    /// Set the semantic tint role (adapts automatically to light/dark theme changes).
    pub fn role(mut self, role: IconRole) -> Self {
        self.role = role;
        self
    }

    /// Override tint with an explicit color (takes precedence over `role`).
    pub fn color(mut self, color: Rgba) -> Self {
        self.color_override = Some(color);
        self.inherit_color = false;
        self
    }

    /// Omit explicit glyph tint so the icon inherits `text_color` from its parent (including hover states).
    pub fn inherit_color(mut self) -> Self {
        self.inherit_color = true;
        self.color_override = None;
        self
    }

    /// Set size tier derived from `DesignSystem::typography`.
    pub fn size_tier(mut self, tier: IconSize) -> Self {
        self.size_tier = tier;
        self
    }

    /// Set an explicit square icon size in pixels.
    pub fn size(mut self, size: Pixels) -> Self {
        self.size_override = Some(size);
        self
    }

    /// Mark the icon active/selected so platform `active_style` applies.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Explicitly enable or disable the translucent glass backing plate.
    /// When unset, follows `DesignSystem::icons.surface_treatment == Glass`.
    pub fn glass(mut self, enabled: bool) -> Self {
        self.glass = Some(enabled);
        self
    }

    /// Render a soft semantic halo behind the glyph when available.
    pub fn duotone(mut self, enabled: bool) -> Self {
        self.duotone = enabled;
        self
    }

    /// Bump stroke weight by `+0.5` for bold/high-legibility contexts.
    pub fn bold(mut self, enabled: bool) -> Self {
        self.bold = enabled;
        self
    }

    /// Override RTL mirroring (defaults to `I18nState` layout direction).
    pub fn rtl(mut self, rtl: bool) -> Self {
        self.rtl = Some(rtl);
        self
    }

    /// Override the active [`DesignSystem`] used for icon rules and sizing.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Compute the effective stroke width including optional bold boost.
    pub fn effective_stroke_width(&self, design: &DesignSystem) -> f32 {
        let base = design.icons.stroke_width;
        if self.bold { base + 0.5 } else { base }
    }

    /// Build a flat or duotone icon directly from `design` rules and RTL state
    /// without cloning `Arc<DesignSystem>`. Callers using this path should set
    /// `.color(...)` or `.inherit_color()` and `.glass(false)`.
    pub fn build_with_design(self, design: &DesignSystem, is_rtl: bool) -> AnyElement {
        let rules = &design.icons;
        let icon_size = self
            .size_override
            .unwrap_or_else(|| self.size_tier.to_px(design));
        let stroke_width = self.effective_stroke_width(design);
        let line_cap = map_line_cap(rules.line_cap);
        let filled = self.active && rules.active_style == IconActiveStyle::Filled;
        let mirror = rules.flip_in_rtl && self.rtl.unwrap_or(is_rtl);

        let mut glyph = Icon::new(self.name)
            .size(icon_size)
            .stroke_width(stroke_width)
            .line_cap(line_cap)
            .filled(filled)
            .rtl(mirror);
        if !self.inherit_color
            && let Some(color) = self.color_override
        {
            glyph = glyph.color(color);
        }

        if self.duotone
            && let Some(halo_bytes) = self.name.halo_svg_bytes()
        {
            let halo_color = self.color_override.map(|c| with_alpha(c, 0.16));
            let mut halo = svg()
                .data(halo_bytes)
                .absolute()
                .inset_0()
                .w(icon_size)
                .h(icon_size);
            if let Some(color) = halo_color {
                halo = halo.text_color(color);
            }
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .w(icon_size)
                .h(icon_size)
                .child(halo)
                .child(glyph)
                .into_any_element()
        } else {
            glyph.into_any_element()
        }
    }

    fn build_any_with_theme_and_design(
        self,
        theme: &Theme,
        design: &DesignSystem,
        is_rtl: bool,
    ) -> AnyElement {
        let rules = &design.icons;
        let use_glass = self.glass.unwrap_or(
            rules.surface_treatment == IconSurfaceTreatment::Glass
                && (self.active || rules.active_style == IconActiveStyle::Glass),
        );
        let use_tonal_pill = !use_glass
            && self.active
            && (rules.surface_treatment == IconSurfaceTreatment::TonalPill
                || rules.active_style == IconActiveStyle::TonalPill);
        if !use_glass && !use_tonal_pill && !self.duotone {
            let effective_color = self.color_override.unwrap_or_else(|| {
                if self.active && matches!(self.role, IconRole::Muted | IconRole::Secondary) {
                    theme.accent
                } else {
                    self.role.resolve(theme)
                }
            });
            let icon_size = self
                .size_override
                .unwrap_or_else(|| self.size_tier.to_px(design));
            let stroke_width = self.effective_stroke_width(design);
            let line_cap = map_line_cap(rules.line_cap);
            let filled = self.active && rules.active_style == IconActiveStyle::Filled;
            let mirror = rules.flip_in_rtl && self.rtl.unwrap_or(is_rtl);
            let mut glyph = Icon::new(self.name)
                .size(icon_size)
                .stroke_width(stroke_width)
                .line_cap(line_cap)
                .filled(filled)
                .rtl(mirror);
            if !self.inherit_color {
                glyph = glyph.color(effective_color);
            }
            return glyph.into_any_element();
        }
        self.build_with_theme_and_design(theme, design, is_rtl)
            .into_any_element()
    }

    /// Build the element directly from explicit theme, design, and RTL state.
    pub fn build_with_theme_and_design(
        self,
        theme: &Theme,
        design: &DesignSystem,
        is_rtl: bool,
    ) -> Div {
        let rules = &design.icons;
        let effective_color = self
            .color_override
            .unwrap_or_else(|| {
                if self.active && matches!(self.role, IconRole::Muted | IconRole::Secondary) {
                    theme.accent
                } else {
                    self.role.resolve(theme)
                }
            });
        let icon_size = self
            .size_override
            .unwrap_or_else(|| self.size_tier.to_px(design));
        let stroke_width = self.effective_stroke_width(design);
        let line_cap = map_line_cap(rules.line_cap);
        let filled = self.active && rules.active_style == IconActiveStyle::Filled;
        let mirror = rules.flip_in_rtl && self.rtl.unwrap_or(is_rtl);

        let mut glyph = Icon::new(self.name)
            .size(icon_size)
            .stroke_width(stroke_width)
            .line_cap(line_cap)
            .filled(filled)
            .rtl(mirror);
        if !self.inherit_color {
            glyph = glyph.color(effective_color);
        }

        let content = if self.duotone
            && let Some(halo_bytes) = self.name.halo_svg_bytes()
        {
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .w(icon_size)
                .h(icon_size)
                .child(
                    svg()
                        .data(halo_bytes)
                        .absolute()
                        .inset_0()
                        .w(icon_size)
                        .h(icon_size)
                        .text_color(with_alpha(effective_color, 0.16)),
                )
                .child(glyph)
        } else {
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(icon_size)
                .h(icon_size)
                .child(glyph)
        };

        let use_glass = self.glass.unwrap_or(
            rules.surface_treatment == IconSurfaceTreatment::Glass
                && (self.active || rules.active_style == IconActiveStyle::Glass),
        );
        let use_tonal_pill = !use_glass
            && self.active
            && (rules.surface_treatment == IconSurfaceTreatment::TonalPill
                || rules.active_style == IconActiveStyle::TonalPill);

        let pad = px(design.spacing.grid_unit);
        if use_glass {
            let alpha = rules.glass_opacity.max(0.12);
            let tint_base = if self.active {
                theme.accent
            } else {
                theme.text_primary
            };
            let rim = with_alpha(theme.text_primary, if self.active { 0.24 } else { 0.14 });
            div()
                .flex()
                .items_center()
                .justify_center()
                .p(pad)
                .rounded(crate::design::control_radius(design))
                .bg(with_alpha(tint_base, alpha))
                .border(crate::design::hairline_width(design))
                .border_color(rim)
                .child(content)
        } else if use_tonal_pill {
            let alpha = rules.glass_opacity.max(0.14);
            div()
                .flex()
                .items_center()
                .justify_center()
                .px(px(design.spacing.grid_unit * 2.0))
                .py(pad)
                .rounded_full()
                .bg(with_alpha(theme.accent, alpha))
                .child(content)
        } else {
            content
        }
    }
}

impl RenderOnce for ThemedIcon {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = crate::design::resolve_design(self.design.clone(), cx);
        let theme = cx.theme();
        let is_rtl = cx
            .try_global::<I18nState>()
            .is_some_and(|state| state.language.layout_direction().is_rtl());
        self.build_any_with_theme_and_design(&theme, &design, is_rtl)
    }
}

#[cfg(test)]
mod tests {
    use super::{IconName, IconRole, IconSize, ThemedIcon};
    use crate::theme::Theme;
    use gpui::px;
    use gpui_design::DesignSystem;

    #[test]
    fn role_colors_adapt_across_light_and_dark_themes() {
        let dark = Theme::dark();
        let light = Theme::light();
        assert_eq!(IconRole::Primary.resolve(&dark), dark.text_primary);
        assert_eq!(IconRole::Primary.resolve(&light), light.text_primary);
        assert_ne!(
            IconRole::Primary.resolve(&dark),
            IconRole::Primary.resolve(&light)
        );
        assert_eq!(IconRole::Warning.resolve(&dark), dark.warning);
    }

    #[test]
    fn size_tiers_and_bold_boost_follow_design_system() {
        let neutral = DesignSystem::neutral();
        assert_eq!(IconSize::Md.to_px(&neutral), px(14.0));
        assert_eq!(IconSize::Lg.to_px(&neutral), px(16.0));
        let mac = DesignSystem::macos();
        let regular = ThemedIcon::new(IconName::Settings);
        let bold = ThemedIcon::new(IconName::Settings).bold(true);
        assert_eq!(regular.effective_stroke_width(&mac), 1.5);
        assert_eq!(bold.effective_stroke_width(&mac), 2.0);
    }

    #[test]
    fn themed_icon_builds_across_glass_tonal_and_duotone_modes() {
        let dark = Theme::dark();
        let _mac_glass = ThemedIcon::new(IconName::Settings)
            .active(true)
            .build_with_theme_and_design(&dark, &DesignSystem::macos(), false);
        let _m3_pill = ThemedIcon::new(IconName::Home)
            .active(true)
            .build_with_theme_and_design(&dark, &DesignSystem::material3(), false);
        let _duotone = ThemedIcon::new(IconName::Warning)
            .role(IconRole::Warning)
            .duotone(true)
            .build_with_theme_and_design(&dark, &DesignSystem::neutral(), true);
    }
}
