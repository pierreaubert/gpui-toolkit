use crate::ComponentVariant;

/// Button size
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ComponentVariant)]
pub enum ButtonSize {
    /// Extra small button
    Xs,
    /// Small button
    Sm,
    /// Medium button (default)
    #[default]
    Md,
    /// Large button
    Lg,
}

impl From<ButtonSize> for crate::ComponentSize {
    fn from(size: ButtonSize) -> Self {
        match size {
            ButtonSize::Xs => Self::Xs,
            ButtonSize::Sm => Self::Sm,
            ButtonSize::Md => Self::Md,
            ButtonSize::Lg => Self::Lg,
        }
    }
}

impl From<crate::ComponentSize> for ButtonSize {
    fn from(size: crate::ComponentSize) -> Self {
        match size {
            crate::ComponentSize::Xs => Self::Xs,
            crate::ComponentSize::Sm => Self::Sm,
            crate::ComponentSize::Md => Self::Md,
            crate::ComponentSize::Lg | crate::ComponentSize::Xl => Self::Lg,
        }
    }
}
