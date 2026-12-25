use std::borrow::Cow;
use std::collections::HashMap;

use crate::domain::entry::{CompressionMethod, EntryKind, RawEntry, RawPath};
use crate::domain::issue::{Issue, IssueCode, Severity};
use crate::domain::path::{NormalizedPath, is_macos_metadata_path, validate_windows_path};
use crate::domain::policy::{PlanMode, Policy, SourceEncoding, SymlinkPolicy, TargetEncoding};
use crate::domain::ports::{DecodeError, DomainServices, EncodedFilename};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    MacOsMetadata,
    UserExclude,
    Symlink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedEntry {
    pub source_index: usize,
    pub path: NormalizedPath,
    pub encoded: EncodedFilename,
    pub kind: EntryKind,
    pub compression: CompressionMethod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedEntry {
    pub source_index: usize,
    pub original_path: String,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStatus {
    Ok,
    Error,
    StrictWarning,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ArchivePlan {
    pub entries: Vec<PlannedEntry>,
    pub skipped: Vec<SkippedEntry>,
    pub issues: Vec<Issue>,
}

impl ArchivePlan {
    pub fn has_errors(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| issue.severity == Severity::Error)
    }

    pub fn has_warnings(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| issue.severity == Severity::Warning)
    }

    pub fn exit_status(&self, strict: bool) -> ExitStatus {
        if self.has_errors() {
            ExitStatus::Error
        } else if strict && self.has_warnings() {
            ExitStatus::StrictWarning
        } else {
            ExitStatus::Ok
        }
    }
}

enum PreparedPath<'a> {
    Text(&'a str),
    Zip {
        raw_bytes: &'a [u8],
        utf8_flag: bool,
        unicode_extra_path: Option<&'a str>,
        decoded: Result<String, DecodeError>,
    },
}

impl<'a> PreparedPath<'a> {
    fn from_raw(
        raw_path: &'a RawPath,
        policy: &Policy,
        mode: PlanMode,
        services: &DomainServices<'_>,
    ) -> Self {
        match raw_path {
            RawPath::Text(text) => Self::Text(text.as_str()),
            RawPath::ZipBytes {
                raw_bytes,
                utf8_flag,
                unicode_extra_path,
            } => {
                let source_encoding = if mode == PlanMode::Check
                    && policy.target_encoding == TargetEncoding::Cp949
                    && !*utf8_flag
                {
                    SourceEncoding::Cp949
                } else {
                    policy.source_encoding
                };
                let decoded = services
                    .decoder
                    .decode(raw_bytes, *utf8_flag, source_encoding);
                Self::Zip {
                    raw_bytes: raw_bytes.as_slice(),
                    utf8_flag: *utf8_flag,
                    unicode_extra_path: unicode_extra_path.as_deref(),
                    decoded,
                }
            }
        }
    }

    fn preliminary(&self) -> Cow<'_, str> {
        match self {
            Self::Text(text) => Cow::Borrowed(text),
            Self::Zip {
                decoded: Ok(text), ..
            } => Cow::Borrowed(text.as_str()),
            Self::Zip { raw_bytes, .. } => String::from_utf8_lossy(raw_bytes),
        }
    }
}

struct SeenEntry {
    path: String,
    kind: EntryKind,
}

struct ImplicitDir {
    exact_prefix: String,
    descendant: String,
}

pub fn plan_entries(
    raw_entries: &[RawEntry],
    policy: &Policy,
    mode: PlanMode,
    services: &DomainServices<'_>,
) -> ArchivePlan {
    let mut plan = ArchivePlan::default();
    let mut seen_entries: HashMap<String, SeenEntry> = HashMap::new();
    let mut implicit_dirs: HashMap<String, ImplicitDir> = HashMap::new();

    for (source_index, entry) in raw_entries.iter().enumerate() {
        let prepared = PreparedPath::from_raw(&entry.path, policy, mode, services);
        let preliminary_path = prepared.preliminary();

        if is_macos_metadata_path(&preliminary_path) {
            match mode {
                PlanMode::Transform if policy.exclude_macos_metadata => {
                    plan.skipped.push(SkippedEntry {
                        source_index,
                        original_path: preliminary_path.into_owned(),
                        reason: SkipReason::MacOsMetadata,
                    });
                    continue;
                }
                PlanMode::Check => {
                    plan.issues.push(Issue::warning(
                        IssueCode::MacOsMetadata,
                        preliminary_path.as_ref(),
                        "macOS metadata entry found",
                    ));
                }
                PlanMode::Transform => {}
            }
        }

        if mode == PlanMode::Transform && is_user_excluded(&preliminary_path, services) {
            plan.skipped.push(SkippedEntry {
                source_index,
                original_path: preliminary_path.into_owned(),
                reason: SkipReason::UserExclude,
            });
            continue;
        }

        let mut entry_has_error = false;
        let planned_kind = if entry.kind == EntryKind::Symlink {
            match (mode, policy.symlink_policy) {
                (PlanMode::Transform, SymlinkPolicy::SkipWarn) => {
                    plan.issues.push(Issue::warning(
                        IssueCode::SymlinkEncountered,
                        preliminary_path.as_ref(),
                        "symlink entry skipped",
                    ));
                    plan.skipped.push(SkippedEntry {
                        source_index,
                        original_path: preliminary_path.into_owned(),
                        reason: SkipReason::Symlink,
                    });
                    continue;
                }
                (PlanMode::Check, SymlinkPolicy::SkipWarn) => {
                    plan.issues.push(Issue::warning(
                        IssueCode::SymlinkEncountered,
                        preliminary_path.as_ref(),
                        "symlink entry found",
                    ));
                    EntryKind::Symlink
                }
                (_, SymlinkPolicy::Dereference) => EntryKind::File,
                (PlanMode::Transform, SymlinkPolicy::Error) => {
                    plan.issues.push(Issue::error(
                        IssueCode::SymlinkEncountered,
                        preliminary_path.as_ref(),
                        "symlink entry is disallowed by policy",
                    ));
                    continue;
                }
                (PlanMode::Check, SymlinkPolicy::Error) => {
                    plan.issues.push(Issue::error(
                        IssueCode::SymlinkEncountered,
                        preliminary_path.as_ref(),
                        "symlink entry is disallowed by policy",
                    ));
                    entry_has_error = true;
                    EntryKind::Symlink
                }
            }
        } else {
            entry.kind
        };

        if entry.encrypted {
            plan.issues.push(Issue::error(
                IssueCode::EncryptedEntry,
                preliminary_path.as_ref(),
                "encrypted ZIP entries are not supported",
            ));
            entry_has_error = true;
        }

        if let CompressionMethod::Unsupported(method_id) = entry.compression {
            plan.issues.push(Issue::error(
                IssueCode::UnsupportedCompression,
                preliminary_path.as_ref(),
                format!("unsupported ZIP compression method ({method_id})"),
            ));
            entry_has_error = true;
        }

        let mut cp949_flag_error = false;
        let decoded = match prepared {
            PreparedPath::Text(text) => text.to_owned(),
            PreparedPath::Zip {
                raw_bytes,
                utf8_flag,
                unicode_extra_path,
                decoded,
            } => {
                if mode == PlanMode::Check && !raw_bytes.is_ascii() {
                    let display_path = match &decoded {
                        Ok(valid) => Cow::Borrowed(valid.as_str()),
                        Err(_) => String::from_utf8_lossy(raw_bytes),
                    };
                    if policy.target_encoding == TargetEncoding::Utf8 && !utf8_flag {
                        plan.issues.push(Issue::error(
                            IssueCode::MissingUtf8Flag,
                            display_path.as_ref(),
                            "non-ASCII ZIP entry is missing the UTF-8 flag (GPBF bit 11)",
                        ));
                        entry_has_error = true;
                    } else if policy.target_encoding == TargetEncoding::Cp949 && utf8_flag {
                        plan.issues.push(Issue::error(
                            IssueCode::InvalidEncoding,
                            display_path.as_ref(),
                            "non-ASCII ZIP entry sets UTF-8 flag (GPBF bit 11) instead of CP949",
                        ));
                        entry_has_error = true;
                        cp949_flag_error = true;
                    }
                }

                let decoded_header = match decoded {
                    Ok(valid) => valid,
                    Err(err) => {
                        if !cp949_flag_error {
                            let lossy = String::from_utf8_lossy(raw_bytes);
                            plan.issues.push(Issue::error(
                                IssueCode::InvalidEncoding,
                                lossy.as_ref(),
                                err.to_string(),
                            ));
                        }
                        continue;
                    }
                };

                if mode == PlanMode::Check
                    && let Some(extra_path) = unicode_extra_path
                    && extra_path != decoded_header
                {
                    plan.issues.push(Issue::warning(
                        IssueCode::UnicodeExtraMismatch,
                        decoded_header.as_str(),
                        "Info-ZIP Unicode Path extra field (0x7075) differs from header filename",
                    ));
                }

                decoded_header
            }
        };

        let normalized_str = services.normalizer.normalize(&decoded);
        if mode == PlanMode::Check && normalized_str != decoded {
            plan.issues.push(Issue::error(
                IssueCode::NonNfcPath,
                decoded.as_str(),
                "filename is not in Unicode NFC form",
            ));
            entry_has_error = true;
        }

        let candidate = strip_directory_trailing_slash(&normalized_str, planned_kind);
        let normalized_path = match NormalizedPath::parse(candidate) {
            Ok(path) => path,
            Err(err) => {
                plan.issues.push(Issue::error(
                    IssueCode::UnsafePath,
                    normalized_str.as_str(),
                    format!("unsafe archive path: {err}"),
                ));
                continue;
            }
        };

        let windows_issues = validate_windows_path(&normalized_path);
        if windows_issues
            .iter()
            .any(|issue| issue.severity == Severity::Error)
        {
            entry_has_error = true;
        }
        plan.issues.extend(windows_issues);

        if record_path_collisions(
            &normalized_path,
            planned_kind,
            &mut seen_entries,
            &mut implicit_dirs,
            &mut plan.issues,
        ) {
            entry_has_error = true;
        }

        match services
            .encoder
            .encode(&normalized_path, policy.target_encoding)
        {
            Ok(encoded) => {
                if mode == PlanMode::Check
                    && policy.target_encoding == TargetEncoding::Cp949
                    && !cp949_flag_error
                    && let RawPath::ZipBytes { raw_bytes, .. } = &entry.path
                {
                    let header_bytes = if planned_kind == EntryKind::Directory {
                        raw_bytes.strip_suffix(b"/").unwrap_or(raw_bytes.as_slice())
                    } else {
                        raw_bytes.as_slice()
                    };
                    if header_bytes != encoded.bytes.as_slice() {
                        plan.issues.push(Issue::error(
                            IssueCode::InvalidEncoding,
                            normalized_path.as_str(),
                            "ZIP header filename bytes do not match CP949 encoding",
                        ));
                        entry_has_error = true;
                    }
                }

                if !entry_has_error {
                    plan.entries.push(PlannedEntry {
                        source_index,
                        path: normalized_path,
                        encoded,
                        kind: planned_kind,
                        compression: entry.compression,
                    });
                }
            }
            Err(err) => {
                plan.issues.push(Issue::error(
                    IssueCode::UnencodableForTarget,
                    normalized_path.as_str(),
                    err.to_string(),
                ));
            }
        }
    }

    plan
}

fn record_path_collisions(
    normalized_path: &NormalizedPath,
    kind: EntryKind,
    seen_entries: &mut HashMap<String, SeenEntry>,
    implicit_dirs: &mut HashMap<String, ImplicitDir>,
    issues: &mut Vec<Issue>,
) -> bool {
    let mut collided = false;
    let exact_key = normalized_path.as_str();
    let folded_key = normalized_path.case_folded_key();

    if let Some(existing) = seen_entries.get(&folded_key) {
        if existing.path == exact_key {
            issues.push(Issue::error(
                IssueCode::NormalizedPathCollision,
                exact_key,
                "duplicate path after normalization",
            ));
        } else {
            issues.push(Issue::error(
                IssueCode::CaseInsensitiveCollision,
                exact_key,
                format!("case-insensitive path collision with '{}'", existing.path),
            ));
        }
        collided = true;
    }

    if kind != EntryKind::Directory
        && let Some(dir) = implicit_dirs.get(&folded_key)
    {
        if dir.exact_prefix == exact_key {
            issues.push(Issue::error(
                IssueCode::NormalizedPathCollision,
                exact_key,
                format!(
                    "file path collides with parent directory of '{}'",
                    dir.descendant
                ),
            ));
        } else {
            issues.push(Issue::error(
                IssueCode::CaseInsensitiveCollision,
                exact_key,
                format!(
                    "file path collides case-insensitively with parent directory of '{}'",
                    dir.descendant
                ),
            ));
        }
        collided = true;
    }

    for prefix in normalized_path.parent_prefixes() {
        let folded_prefix = prefix.to_lowercase();
        if let Some(existing) = seen_entries.get(&folded_prefix)
            && existing.kind != EntryKind::Directory
        {
            if existing.path == prefix {
                issues.push(Issue::error(
                    IssueCode::NormalizedPathCollision,
                    exact_key,
                    format!(
                        "parent directory '{prefix}' collides with file '{}'",
                        existing.path
                    ),
                ));
            } else {
                issues.push(Issue::error(
                    IssueCode::CaseInsensitiveCollision,
                    exact_key,
                    format!(
                        "parent directory '{prefix}' collides case-insensitively with file '{}'",
                        existing.path
                    ),
                ));
            }
            collided = true;
        }

        implicit_dirs
            .entry(folded_prefix)
            .or_insert_with(|| ImplicitDir {
                exact_prefix: prefix.to_owned(),
                descendant: exact_key.to_owned(),
            });
    }

    seen_entries.entry(folded_key).or_insert_with(|| SeenEntry {
        path: exact_key.to_owned(),
        kind,
    });

    collided
}

fn is_user_excluded(path: &str, services: &DomainServices<'_>) -> bool {
    if services.excludes.is_excluded(path) {
        return true;
    }
    let normalized = services.normalizer.normalize(path);
    normalized != path && services.excludes.is_excluded(&normalized)
}

fn strip_directory_trailing_slash(path: &str, kind: EntryKind) -> &str {
    if kind == EntryKind::Directory && !path.starts_with('/') && path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    }
}
