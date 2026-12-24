use std::borrow::Cow;
use std::collections::HashMap;

use crate::domain::entry::{CompressionMethod, EntryKind, RawEntry, RawPath};
use crate::domain::issue::{Issue, IssueCode, Severity};
use crate::domain::path::{NormalizedPath, is_macos_metadata_path, validate_windows_path};
use crate::domain::policy::{PlanMode, Policy, SymlinkPolicy, TargetEncoding};
use crate::domain::ports::{DomainServices, EncodedFilename};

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

impl ExitStatus {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::Ok => 0,
            Self::Error => 1,
            Self::StrictWarning => 2,
        }
    }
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

    pub fn exit_code(&self, strict: bool) -> u8 {
        self.exit_status(strict).as_u8()
    }
}

pub fn plan_entries(
    raw_entries: &[RawEntry],
    policy: &Policy,
    mode: PlanMode,
    services: &DomainServices<'_>,
) -> ArchivePlan {
    let mut plan = ArchivePlan::default();
    let mut exact_paths: HashMap<String, usize> = HashMap::new();
    let mut folded_paths: HashMap<String, String> = HashMap::new();

    for (source_index, entry) in raw_entries.iter().enumerate() {
        let decoded_zip = match &entry.path {
            RawPath::Text(_) => None,
            RawPath::ZipBytes {
                raw_bytes,
                utf8_flag,
                ..
            } => Some(
                services
                    .decoder
                    .decode(raw_bytes, *utf8_flag, policy.source_encoding),
            ),
        };

        let preliminary_path: Cow<'_, str> = match (&entry.path, &decoded_zip) {
            (RawPath::Text(text), _) => Cow::Borrowed(text.as_str()),
            (_, Some(Ok(decoded))) => Cow::Borrowed(decoded.as_str()),
            (RawPath::ZipBytes { raw_bytes, .. }, _) => String::from_utf8_lossy(raw_bytes),
        };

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

        if mode == PlanMode::Transform && is_user_excluded(&preliminary_path, policy, services) {
            plan.skipped.push(SkippedEntry {
                source_index,
                original_path: preliminary_path.into_owned(),
                reason: SkipReason::UserExclude,
            });
            continue;
        }

        let planned_kind = if matches!(entry.kind, EntryKind::Symlink { .. }) {
            match policy.symlink_policy {
                SymlinkPolicy::SkipWarn => {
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
                SymlinkPolicy::Dereference => EntryKind::File,
                SymlinkPolicy::Error => {
                    plan.issues.push(Issue::error(
                        IssueCode::SymlinkEncountered,
                        preliminary_path.as_ref(),
                        "symlink entry is disallowed by policy",
                    ));
                    continue;
                }
            }
        } else {
            entry.kind.clone()
        };

        let mut entry_has_error = false;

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

        let decoded = match (&entry.path, &decoded_zip) {
            (RawPath::Text(text), _) => text.clone(),
            (
                RawPath::ZipBytes {
                    raw_bytes,
                    utf8_flag,
                    unicode_extra_path,
                },
                Some(decode_result),
            ) => {
                if mode == PlanMode::Check
                    && !*utf8_flag
                    && !raw_bytes.is_ascii()
                    && policy.target_encoding == TargetEncoding::Utf8
                {
                    plan.issues.push(Issue::error(
                        IssueCode::MissingUtf8Flag,
                        preliminary_path.as_ref(),
                        "non-ASCII ZIP entry is missing the UTF-8 flag (GPBF bit 11)",
                    ));
                    entry_has_error = true;
                }

                let decoded_header = match decode_result {
                    Ok(valid) => valid.clone(),
                    Err(err) => {
                        plan.issues.push(Issue::error(
                            IssueCode::InvalidEncoding,
                            preliminary_path.as_ref(),
                            err.to_string(),
                        ));
                        continue;
                    }
                };

                if mode == PlanMode::Check
                    && let Some(extra_path) = unicode_extra_path
                    && extra_path != &decoded_header
                {
                    plan.issues.push(Issue::warning(
                        IssueCode::UnicodeExtraMismatch,
                        decoded_header.as_str(),
                        "Info-ZIP Unicode Path extra field (0x7075) differs from header filename",
                    ));
                }

                decoded_header
            }
            (RawPath::ZipBytes { .. }, None) => unreachable!(),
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

        let candidate = strip_directory_trailing_slash(&normalized_str, &planned_kind);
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

        let exact_key = normalized_path.as_str();
        let folded_key = normalized_path.case_folded_key();
        if exact_paths.contains_key(exact_key) {
            plan.issues.push(Issue::error(
                IssueCode::NormalizedPathCollision,
                exact_key,
                "duplicate path after normalization",
            ));
            entry_has_error = true;
        } else if let Some(existing) = folded_paths.get(&folded_key) {
            plan.issues.push(Issue::error(
                IssueCode::CaseInsensitiveCollision,
                exact_key,
                format!("case-insensitive path collision with '{existing}'"),
            ));
            entry_has_error = true;
        } else {
            exact_paths.insert(exact_key.to_owned(), source_index);
            folded_paths.insert(folded_key, exact_key.to_owned());
        }

        match services
            .encoder
            .encode(&normalized_path, policy.target_encoding)
        {
            Ok(encoded) => {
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

fn is_user_excluded(path: &str, policy: &Policy, services: &DomainServices<'_>) -> bool {
    if let Some(matcher) = services.excludes {
        if matcher.is_excluded(path) {
            return true;
        }
        let normalized = services.normalizer.normalize(path);
        normalized != path && matcher.is_excluded(&normalized)
    } else if policy.extra_excludes.is_empty() {
        false
    } else if matches_any_exclude(path, &policy.extra_excludes) {
        true
    } else {
        let normalized = services.normalizer.normalize(path);
        normalized != path && matches_any_exclude(&normalized, &policy.extra_excludes)
    }
}

fn strip_directory_trailing_slash<'a>(path: &'a str, kind: &EntryKind) -> &'a str {
    if matches!(kind, EntryKind::Directory) && !path.starts_with('/') && path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    }
}

fn matches_any_exclude(path: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| {
        if pattern.contains('/') {
            wildcard_match(pattern, path)
        } else {
            wildcard_match(pattern, path)
                || path
                    .split(['/', '\\'])
                    .filter(|seg| !seg.is_empty())
                    .any(|seg| wildcard_match(pattern, seg))
        }
    })
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0;

    while t < txt.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == txt[t]) {
            p += 1;
            t += 1;
        } else if p < pat.len() && pat[p] == '*' {
            star_idx = Some(p);
            match_idx = t;
            p += 1;
        } else if let Some(star) = star_idx {
            p = star + 1;
            match_idx += 1;
            t = match_idx;
        } else {
            return false;
        }
    }

    while p < pat.len() && pat[p] == '*' {
        p += 1;
    }

    p == pat.len()
}
