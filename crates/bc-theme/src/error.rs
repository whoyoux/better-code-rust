use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// Syntax error or duplicated key.
    Json,
    UnsupportedVersion,
    MissingField,
    UnknownField,
    WrongType,
    InvalidId,
    DuplicateId,
    UnknownToken,
    InvalidColor,
    OutOfRange,
    /// `extends` names a theme that does not exist.
    MissingBase,
    /// `extends` names a theme that has errors of its own.
    InvalidBase,
    Cycle,
    /// A selected or previewed theme is not in the catalog.
    Unavailable,
    /// A light theme selected for the dark slot, or the reverse.
    WrongAppearance,
}

/// One problem, addressed by file and field so the user can find it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Label given to the [`Source`](crate::Source), usually the file name.
    pub source: String,
    /// Field such as `tokens.app.git.added`; empty for the whole document.
    pub path: String,
    pub kind: ErrorKind,
    /// Polish text for the user.
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn new(
        source: &str,
        path: impl Into<String>,
        kind: ErrorKind,
        message: impl Into<String>,
    ) -> Self {
        Self {
            source: source.into(),
            path: path.into(),
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for part in [&self.source, &self.path] {
            if !part.is_empty() {
                write!(f, "{part}: ")?;
            }
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for Diagnostic {}
