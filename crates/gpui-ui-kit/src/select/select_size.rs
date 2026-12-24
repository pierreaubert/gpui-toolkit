/// Select size variants
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectSize {
    /// Extra small
    Xs,
    /// Small
    Sm,
    /// Medium (default)
    #[default]
    Md,
    /// Large
    Lg,
}

impl From<SelectSize> for crate::ComponentSize {
    fn from(size: SelectSize) -> Self {
        match size {
            SelectSize::Xs => Self::Xs,
            SelectSize::Sm => Self::Sm,
            SelectSize::Md => Self::Md,
            SelectSize::Lg => Self::Lg,
        }
    }
}

impl From<crate::ComponentSize> for SelectSize {
    fn from(size: crate::ComponentSize) -> Self {
        match size {
            crate::ComponentSize::Xs => Self::Xs,
            crate::ComponentSize::Sm => Self::Sm,
            crate::ComponentSize::Md => Self::Md,
            crate::ComponentSize::Lg | crate::ComponentSize::Xl => Self::Lg,
        }
    }
}
