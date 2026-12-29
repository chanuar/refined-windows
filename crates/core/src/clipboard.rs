#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardCommand {
    EditSearch,
    SetSearch(String),
    Paste {
        item: String,
        /// Only its text, without format.
        plain: bool,
    },
    Delete(String),
    DeleteAll,
    OpenWindowsSettings,
}

impl ClipboardCommand {
    #[must_use]
    pub fn without_format(&self) -> Self {
        match self {
            Self::Paste { item, .. } => Self::Paste {
                item: item.clone(),
                plain: true,
            },
            other => other.clone(),
        }
    }
}
