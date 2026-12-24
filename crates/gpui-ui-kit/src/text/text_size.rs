use gpui::{Rems, rems};

/// Text size variants
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextSize {
    /// Extra small
    Xs,
    /// Small
    Sm,
    /// Medium (default)
    #[default]
    Md,
    /// Large
    Lg,
    /// Extra large
    Xl,
    /// 2X large
    Xxl,
}

impl TextSize {
    /// Resolve this variant to a rem value matching GPUI / Tailwind conventions.
    ///
    /// The values are identical to what GPUI's `text_xs()` / `text_sm()` /
    /// `text_base()` / `text_lg()` / `text_xl()` / `text_2xl()` helpers apply,
    /// and scale with `window.set_rem_size()` so font-zoom actions propagate
    /// uniformly.
    pub fn to_rems(self) -> Rems {
        match self {
            TextSize::Xs => rems(0.75),
            TextSize::Sm => rems(0.875),
            TextSize::Md => rems(1.0),
            TextSize::Lg => rems(1.125),
            TextSize::Xl => rems(1.25),
            TextSize::Xxl => rems(1.5),
        }
    }

    /// Resolve this variant to rems derived from the active
    /// [`gpui_design::DesignSystem`] typography scale (at a `16 px` rem
    /// baseline so font-zoom actions scale uniformly).
    pub fn to_rems_for_design(self, design: &gpui_design::DesignSystem) -> Rems {
        let px_value = match self {
            TextSize::Xs => design.typography.xs_size(),
            TextSize::Sm => design.typography.sm_size(),
            TextSize::Md => design.typography.md_size(),
            TextSize::Lg => design.typography.lg_size(),
            TextSize::Xl => design.typography.xl_size(),
            TextSize::Xxl => design.typography.xxl_size(),
        };
        rems(px_value / 16.0)
    }
}
