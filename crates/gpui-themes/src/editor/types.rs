/// Main view tab
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EditorTab {
    #[default]
    Colors,
    Preview,
    Export,
}

/// Theme export format selected in the Export tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ExportFormat {
    #[default]
    Json,
    Rust,
    Css,
    Tokens,
}

impl ExportFormat {
    /// Canonical lowercase format identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Rust => "rust",
            Self::Css => "css",
            Self::Tokens => "tokens",
        }
    }

    /// File extension used when saving exported theme files.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Rust => "rs",
            Self::Css => "css",
            Self::Tokens => "tokens.json",
        }
    }
}

impl PartialEq<str> for ExportFormat {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ExportFormat {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}
