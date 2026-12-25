use std::fmt;

use crate::domain::issue::{Issue, IssueCode};

pub const WINDOWS_MAX_PATH: usize = 260;

const MACOS_METADATA_FILES: &[&str] = &[".DS_Store", ".VolumeIcon.icns", ".apdisk", "Icon\r"];
const MACOS_METADATA_DIRS: &[&str] = &[
    "__MACOSX",
    ".Spotlight-V100",
    ".Trashes",
    ".fseventsd",
    ".TemporaryItems",
];

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSyntaxError {
    Empty,
    LeadingSlash,
    Backslash,
    EmptySegment,
    DotSegment,
    ParentSegment,
    NulByte,
}

impl fmt::Display for PathSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "path is empty"),
            Self::LeadingSlash => write!(f, "absolute path starting with '/' is not allowed"),
            Self::Backslash => write!(f, "backslash '\\' separator is not allowed"),
            Self::EmptySegment => write!(f, "empty path segment is not allowed"),
            Self::DotSegment => write!(f, "current-directory segment '.' is not allowed"),
            Self::ParentSegment => write!(f, "parent-directory segment '..' is not allowed"),
            Self::NulByte => write!(f, "NUL byte is not allowed in path"),
        }
    }
}

impl std::error::Error for PathSyntaxError {}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NormalizedPath(String);

impl NormalizedPath {
    pub fn parse(input: &str) -> Result<Self, PathSyntaxError> {
        if input.is_empty() {
            return Err(PathSyntaxError::Empty);
        }
        if input.contains('\0') {
            return Err(PathSyntaxError::NulByte);
        }
        if input.starts_with('/') {
            return Err(PathSyntaxError::LeadingSlash);
        }
        if input.contains('\\') {
            return Err(PathSyntaxError::Backslash);
        }

        for segment in input.split('/') {
            if segment.is_empty() {
                return Err(PathSyntaxError::EmptySegment);
            }
            if segment == "." {
                return Err(PathSyntaxError::DotSegment);
            }
            if segment == ".." {
                return Err(PathSyntaxError::ParentSegment);
            }
        }

        Ok(Self(input.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    pub fn parent_prefixes(&self) -> impl Iterator<Item = &str> {
        self.0.match_indices('/').map(|(idx, _)| &self.0[..idx])
    }

    pub fn case_folded_key(&self) -> String {
        self.0.to_lowercase()
    }
}

impl AsRef<str> for NormalizedPath {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for NormalizedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn is_macos_metadata_path(path: &str) -> bool {
    let mut last_segment = None;
    for segment in path.split(['/', '\\']).filter(|s| !s.is_empty()) {
        if MACOS_METADATA_DIRS.contains(&segment) {
            return true;
        }
        last_segment = Some(segment);
    }

    let Some(name) = last_segment else {
        return false;
    };

    MACOS_METADATA_FILES.contains(&name) || name.starts_with("._")
}

pub fn is_windows_forbidden_char(ch: char) -> bool {
    matches!(
        ch,
        '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*' | '\0'..='\x1F'
    )
}

pub fn is_windows_reserved_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ');
    WINDOWS_RESERVED_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

pub fn validate_windows_path(path: &NormalizedPath) -> Vec<Issue> {
    let mut issues = Vec::new();
    let full = path.as_str();

    if let Some(ch) = path
        .segments()
        .flat_map(str::chars)
        .find(|&ch| is_windows_forbidden_char(ch))
    {
        issues.push(Issue::error(
            IssueCode::WindowsForbiddenChar,
            full,
            format!("contains Windows forbidden character (U+{:04X})", ch as u32),
        ));
    }

    if let Some(segment) = path
        .segments()
        .find(|segment| is_windows_reserved_name(segment))
    {
        issues.push(Issue::error(
            IssueCode::WindowsReservedName,
            full,
            format!("segment '{segment}' is a Windows reserved device name"),
        ));
    }

    if let Some(segment) = path
        .segments()
        .find(|segment| segment.ends_with(' ') || segment.ends_with('.'))
    {
        issues.push(Issue::error(
            IssueCode::TrailingSpaceOrDot,
            full,
            format!("segment '{segment}' ends with a space or dot"),
        ));
    }

    let char_len = full.chars().count();
    if char_len >= WINDOWS_MAX_PATH {
        issues.push(Issue::warning(
            IssueCode::PathTooLong,
            full,
            format!(
                "path length {char_len} reaches or exceeds Windows MAX_PATH ({WINDOWS_MAX_PATH})"
            ),
        ));
    }

    issues
}
