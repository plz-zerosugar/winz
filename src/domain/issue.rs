#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IssueCode {
    MissingUtf8Flag,
    NonNfcPath,
    InvalidEncoding,
    UnicodeExtraMismatch,
    MacOsMetadata,
    WindowsForbiddenChar,
    WindowsReservedName,
    TrailingSpaceOrDot,
    PathTooLong,
    UnsafePath,
    CaseInsensitiveCollision,
    NormalizedPathCollision,
    UnsupportedCompression,
    EncryptedEntry,
    SymlinkEncountered,
    UnencodableForTarget,
}

impl IssueCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingUtf8Flag => "missing_utf8_flag",
            Self::NonNfcPath => "non_nfc_path",
            Self::InvalidEncoding => "invalid_encoding",
            Self::UnicodeExtraMismatch => "unicode_extra_mismatch",
            Self::MacOsMetadata => "macos_metadata",
            Self::WindowsForbiddenChar => "windows_forbidden_char",
            Self::WindowsReservedName => "windows_reserved_name",
            Self::TrailingSpaceOrDot => "trailing_space_or_dot",
            Self::PathTooLong => "path_too_long",
            Self::UnsafePath => "unsafe_path",
            Self::CaseInsensitiveCollision => "case_insensitive_collision",
            Self::NormalizedPathCollision => "normalized_path_collision",
            Self::UnsupportedCompression => "unsupported_compression",
            Self::EncryptedEntry => "encrypted_entry",
            Self::SymlinkEncountered => "symlink_encountered",
            Self::UnencodableForTarget => "unencodable_for_target",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub code: IssueCode,
    pub severity: Severity,
    pub path: String,
    pub message: String,
}

impl Issue {
    pub fn error(code: IssueCode, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Error,
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn warning(code: IssueCode, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Warning,
            path: path.into(),
            message: message.into(),
        }
    }
}
