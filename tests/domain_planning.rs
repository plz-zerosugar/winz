use winz::domain::entry::{CompressionMethod, EntryKind, RawEntry, RawPath};
use winz::domain::issue::{IssueCode, Severity};
use winz::domain::path::{NormalizedPath, PathSyntaxError, is_macos_metadata_path};
use winz::domain::plan::{SkipReason, plan_entries};
use winz::domain::policy::{PlanMode, Policy, SourceEncoding, SymlinkPolicy, TargetEncoding};
use winz::domain::ports::{
    DecodeError, DomainServices, EncodeError, EncodedFilename, FilenameDecoder, FilenameEncoder,
    PathNormalizer, Utf8OnlyEncoder,
};

fn text_file(path: &str) -> RawEntry {
    RawEntry {
        path: RawPath::Text(path.to_owned()),
        kind: EntryKind::File,
        compression: CompressionMethod::Deflate,
        encrypted: false,
    }
}

struct HangulTestNormalizer;

impl PathNormalizer for HangulTestNormalizer {
    fn normalize(&self, input: &str) -> String {
        input.replace("\u{1100}\u{1161}", "\u{AC00}")
    }
}

struct MockCp949Encoder;

impl FilenameEncoder for MockCp949Encoder {
    fn encode(
        &self,
        path: &NormalizedPath,
        encoding: TargetEncoding,
    ) -> Result<EncodedFilename, EncodeError> {
        match encoding {
            TargetEncoding::Utf8 => Utf8OnlyEncoder.encode(path, TargetEncoding::Utf8),
            TargetEncoding::Cp949 => {
                if let Some(ch) = path
                    .as_str()
                    .chars()
                    .find(|ch| !ch.is_ascii() && !('\u{AC00}'..='\u{D7A3}').contains(ch))
                {
                    return Err(EncodeError::Unencodable {
                        encoding: TargetEncoding::Cp949,
                        detail: format!("character '{ch}' cannot be encoded in CP949"),
                    });
                }
                Ok(EncodedFilename {
                    bytes: path.as_str().as_bytes().to_vec(),
                    set_utf8_flag: false,
                })
            }
        }
    }
}

struct MockCp949Decoder;

impl FilenameDecoder for MockCp949Decoder {
    fn decode(
        &self,
        raw_bytes: &[u8],
        utf8_flag: bool,
        _source_encoding: SourceEncoding,
    ) -> Result<String, DecodeError> {
        if utf8_flag {
            return std::str::from_utf8(raw_bytes)
                .map(ToOwned::to_owned)
                .map_err(|_| DecodeError::InvalidUtf8);
        }
        if raw_bytes == [0xB0, 0xA1, b'.', b't', b'x', b't'] {
            return Ok("가.txt".to_owned());
        }
        std::str::from_utf8(raw_bytes)
            .map(ToOwned::to_owned)
            .map_err(|_| DecodeError::InvalidCp949)
    }
}

#[test]
fn macos_metadata_is_filtered_in_transform_and_warned_in_check() {
    let entries = vec![
        text_file(".DS_Store"),
        text_file("docs/.DS_Store"),
        text_file(".VolumeIcon.icns"),
        text_file(".apdisk"),
        text_file("folder/Icon\r"),
        text_file("docs/._report.pdf"),
        text_file("__MACOSX/docs/._report.pdf"),
        text_file(".Spotlight-V100/Store-V2"),
        text_file(".Trashes/501/old.txt"),
        text_file(".fseventsd/fseventsd-uuid"),
        text_file(".TemporaryItems/tmp"),
        text_file("Thumbs.db"),
        text_file("nested/desktop.ini"),
        text_file("docs/report.pdf"),
    ];

    let policy = Policy::default();
    let services = DomainServices::std_default();
    let transform = plan_entries(&entries, &policy, PlanMode::Transform, &services);

    assert_eq!(transform.skipped.len(), 11);
    assert!(
        transform
            .skipped
            .iter()
            .all(|item| item.reason == SkipReason::MacOsMetadata)
    );
    assert_eq!(transform.issues, Vec::new());
    let kept_paths: Vec<&str> = transform.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        kept_paths,
        vec!["Thumbs.db", "nested/desktop.ini", "docs/report.pdf"]
    );
    assert_eq!(transform.exit_code(true), 0);

    let check = plan_entries(&entries, &policy, PlanMode::Check, &services);
    let metadata_warnings: Vec<_> = check
        .issues
        .iter()
        .filter(|i| i.code == IssueCode::MacOsMetadata)
        .collect();
    assert_eq!(metadata_warnings.len(), 11);
    assert!(
        metadata_warnings
            .iter()
            .all(|i| i.severity == Severity::Warning)
    );
    assert!(!is_macos_metadata_path("Thumbs.db"));
    assert!(!is_macos_metadata_path("nested/desktop.ini"));
}

#[test]
fn keep_metadata_preserves_ds_store_in_transform() {
    let entries = vec![text_file(".DS_Store"), text_file("docs/ok.txt")];
    let policy = Policy {
        exclude_macos_metadata: false,
        ..Default::default()
    };

    let plan = plan_entries(
        &entries,
        &policy,
        PlanMode::Transform,
        &DomainServices::std_default(),
    );
    assert!(plan.skipped.is_empty());
    assert_eq!(plan.entries.len(), 2);
    assert!(plan.issues.is_empty());
}

#[test]
fn user_excludes_skip_matching_entries_in_transform() {
    let entries = vec![
        text_file("debug.log"),
        text_file("logs/server.log"),
        text_file("build/output.o"),
        text_file("src/main.rs"),
    ];
    let policy = Policy {
        extra_excludes: vec!["*.log".to_owned(), "build/*".to_owned()],
        ..Default::default()
    };

    let plan = plan_entries(
        &entries,
        &policy,
        PlanMode::Transform,
        &DomainServices::std_default(),
    );

    assert_eq!(plan.skipped.len(), 3);
    assert!(
        plan.skipped
            .iter()
            .all(|s| s.reason == SkipReason::UserExclude)
    );
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].path.as_str(), "src/main.rs");
}

#[test]
fn windows_forbidden_chars_reserved_names_trailing_chars_and_long_paths() {
    let exact_259 = "a".repeat(259);
    let exact_260 = "b".repeat(260);
    let entries = vec![
        text_file("bad:name.txt"),
        text_file("bad*glob?.txt"),
        text_file("ctrl\x07char.txt"),
        text_file("CON"),
        text_file("dir/NUL.txt"),
        text_file("dir/con.tar.gz"),
        text_file("lpt9/file.txt"),
        text_file("COM0.txt"),
        text_file("console.txt"),
        text_file("trailing_dot."),
        text_file("trailing_space "),
        text_file("bad_dir /inside.txt"),
        text_file(&exact_259),
        text_file(&exact_260),
    ];

    let plan = plan_entries(
        &entries,
        &Policy::default(),
        PlanMode::Check,
        &DomainServices::std_default(),
    );

    let count = |code: IssueCode| plan.issues.iter().filter(|i| i.code == code).count();
    assert_eq!(count(IssueCode::WindowsForbiddenChar), 3);
    assert_eq!(count(IssueCode::WindowsReservedName), 4);
    assert_eq!(count(IssueCode::TrailingSpaceOrDot), 3);
    assert_eq!(count(IssueCode::PathTooLong), 1);

    let path_too_long = plan
        .issues
        .iter()
        .find(|i| i.code == IssueCode::PathTooLong)
        .unwrap();
    assert_eq!(path_too_long.severity, Severity::Warning);
    assert_eq!(path_too_long.path, exact_260);

    let ok_paths: Vec<&str> = plan.entries.iter().map(|e| e.path.as_str()).collect();
    assert!(ok_paths.contains(&"COM0.txt"));
    assert!(ok_paths.contains(&"console.txt"));
    assert!(ok_paths.contains(&exact_259.as_str()));
    assert!(ok_paths.contains(&exact_260.as_str()));
}

#[test]
fn normalized_path_parse_and_unsafe_paths() {
    assert_eq!(NormalizedPath::parse(""), Err(PathSyntaxError::Empty));
    assert_eq!(
        NormalizedPath::parse("/etc/passwd"),
        Err(PathSyntaxError::LeadingSlash)
    );
    assert_eq!(
        NormalizedPath::parse(r"a\b.txt"),
        Err(PathSyntaxError::Backslash)
    );
    assert_eq!(
        NormalizedPath::parse("a//b.txt"),
        Err(PathSyntaxError::EmptySegment)
    );
    assert_eq!(
        NormalizedPath::parse("a/./b.txt"),
        Err(PathSyntaxError::DotSegment)
    );
    assert_eq!(
        NormalizedPath::parse("../secret.txt"),
        Err(PathSyntaxError::ParentSegment)
    );
    assert_eq!(
        NormalizedPath::parse("bad\0name"),
        Err(PathSyntaxError::NulByte)
    );

    let entries = vec![
        text_file("../escape.txt"),
        text_file("/abs/file.txt"),
        text_file(r"win\sep.txt"),
        RawEntry {
            path: RawPath::Text("docs/".to_owned()),
            kind: EntryKind::Directory,
            compression: CompressionMethod::Store,
            encrypted: false,
        },
        RawEntry {
            path: RawPath::Text("/".to_owned()),
            kind: EntryKind::Directory,
            compression: CompressionMethod::Store,
            encrypted: false,
        },
    ];

    let plan = plan_entries(
        &entries,
        &Policy::default(),
        PlanMode::Transform,
        &DomainServices::std_default(),
    );

    let unsafe_count = plan
        .issues
        .iter()
        .filter(|i| i.code == IssueCode::UnsafePath && i.severity == Severity::Error)
        .count();
    assert_eq!(unsafe_count, 4);
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].path.as_str(), "docs");
}

#[test]
fn nfd_detection_and_normalized_path_collision() {
    let nfd_entry = text_file("docs/\u{1100}\u{1161}.txt");
    let nfc_entry = text_file("docs/\u{AC00}.txt");
    let services = DomainServices {
        normalizer: &HangulTestNormalizer,
        ..DomainServices::std_default()
    };

    let check_single = plan_entries(
        std::slice::from_ref(&nfd_entry),
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(check_single.issues.len(), 1);
    assert_eq!(check_single.issues[0].code, IssueCode::NonNfcPath);
    assert_eq!(check_single.issues[0].severity, Severity::Error);
    assert_eq!(check_single.exit_code(false), 1);

    let transform_single = plan_entries(
        std::slice::from_ref(&nfd_entry),
        &Policy::default(),
        PlanMode::Transform,
        &services,
    );
    assert!(transform_single.issues.is_empty());
    assert_eq!(transform_single.entries.len(), 1);
    assert_eq!(
        transform_single.entries[0].path.as_str(),
        "docs/\u{AC00}.txt"
    );

    let collision_plan = plan_entries(
        &[nfc_entry, nfd_entry],
        &Policy::default(),
        PlanMode::Transform,
        &services,
    );
    assert_eq!(collision_plan.issues.len(), 1);
    assert_eq!(
        collision_plan.issues[0].code,
        IssueCode::NormalizedPathCollision
    );
    assert_eq!(collision_plan.issues[0].severity, Severity::Error);
    assert_eq!(collision_plan.exit_code(false), 1);
}

#[test]
fn case_insensitive_ntfs_collision_detected() {
    let entries = vec![text_file("Docs/ReadMe.md"), text_file("docs/readme.md")];
    let plan = plan_entries(
        &entries,
        &Policy::default(),
        PlanMode::Transform,
        &DomainServices::std_default(),
    );

    assert_eq!(plan.issues.len(), 1);
    assert_eq!(plan.issues[0].code, IssueCode::CaseInsensitiveCollision);
    assert_eq!(plan.issues[0].severity, Severity::Error);
    assert_eq!(plan.exit_code(false), 1);
}

#[test]
fn cp949_unencodable_reports_error() {
    let entries = vec![text_file("한글.txt"), text_file("emoji_😀.txt")];
    let policy = Policy {
        target_encoding: TargetEncoding::Cp949,
        ..Default::default()
    };
    let cp949_services = DomainServices {
        encoder: &MockCp949Encoder,
        ..DomainServices::std_default()
    };

    let plan = plan_entries(&entries, &policy, PlanMode::Transform, &cp949_services);

    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].path.as_str(), "한글.txt");
    assert!(!plan.entries[0].encoded.set_utf8_flag);
    assert_eq!(plan.issues.len(), 1);
    assert_eq!(plan.issues[0].code, IssueCode::UnencodableForTarget);
    assert_eq!(plan.issues[0].severity, Severity::Error);

    let utf8_only_plan = plan_entries(
        &[text_file("ascii.txt")],
        &policy,
        PlanMode::Transform,
        &DomainServices::std_default(),
    );
    assert!(utf8_only_plan.entries.is_empty());
    assert_eq!(utf8_only_plan.issues.len(), 1);
    assert_eq!(
        utf8_only_plan.issues[0].code,
        IssueCode::UnencodableForTarget
    );
}

#[test]
fn symlink_policies_behave_as_specified() {
    let symlink = RawEntry {
        path: RawPath::Text("link.txt".to_owned()),
        kind: EntryKind::Symlink {
            target: Some("target.txt".to_owned()),
        },
        compression: CompressionMethod::Store,
        encrypted: false,
    };
    let services = DomainServices::std_default();

    let skip_plan = plan_entries(
        std::slice::from_ref(&symlink),
        &Policy::default(),
        PlanMode::Transform,
        &services,
    );
    assert!(skip_plan.entries.is_empty());
    assert_eq!(skip_plan.skipped.len(), 1);
    assert_eq!(skip_plan.skipped[0].reason, SkipReason::Symlink);
    assert_eq!(skip_plan.issues.len(), 1);
    assert_eq!(skip_plan.issues[0].code, IssueCode::SymlinkEncountered);
    assert_eq!(skip_plan.issues[0].severity, Severity::Warning);
    assert_eq!(skip_plan.exit_code(false), 0);
    assert_eq!(skip_plan.exit_code(true), 2);

    let deref_policy = Policy {
        symlink_policy: SymlinkPolicy::Dereference,
        ..Default::default()
    };
    let deref_plan = plan_entries(
        std::slice::from_ref(&symlink),
        &deref_policy,
        PlanMode::Transform,
        &services,
    );
    assert_eq!(deref_plan.entries.len(), 1);
    assert_eq!(deref_plan.entries[0].kind, EntryKind::File);
    assert!(deref_plan.skipped.is_empty());
    assert!(deref_plan.issues.is_empty());

    let err_policy = Policy {
        symlink_policy: SymlinkPolicy::Error,
        ..Default::default()
    };
    let err_plan = plan_entries(&[symlink], &err_policy, PlanMode::Transform, &services);
    assert!(err_plan.entries.is_empty());
    assert_eq!(err_plan.issues.len(), 1);
    assert_eq!(err_plan.issues[0].code, IssueCode::SymlinkEncountered);
    assert_eq!(err_plan.issues[0].severity, Severity::Error);
    assert_eq!(err_plan.exit_code(false), 1);
}

#[test]
fn zip_bytes_missing_utf8_flag_invalid_encoding_and_unicode_extra_mismatch() {
    let entries = vec![
        RawEntry {
            path: RawPath::ZipBytes {
                raw_bytes: "보고서.txt".as_bytes().to_vec(),
                utf8_flag: false,
                unicode_extra_path: None,
            },
            kind: EntryKind::File,
            compression: CompressionMethod::Deflate,
            encrypted: false,
        },
        RawEntry {
            path: RawPath::ZipBytes {
                raw_bytes: vec![0xB0, 0xA1, b'.', b't', b'x', b't'],
                utf8_flag: false,
                unicode_extra_path: None,
            },
            kind: EntryKind::File,
            compression: CompressionMethod::Deflate,
            encrypted: false,
        },
        RawEntry {
            path: RawPath::ZipBytes {
                raw_bytes: "notes.txt".as_bytes().to_vec(),
                utf8_flag: true,
                unicode_extra_path: Some("other.txt".to_owned()),
            },
            kind: EntryKind::File,
            compression: CompressionMethod::Deflate,
            encrypted: false,
        },
        RawEntry {
            path: RawPath::ZipBytes {
                raw_bytes: b"ascii.txt".to_vec(),
                utf8_flag: false,
                unicode_extra_path: Some("ascii.txt".to_owned()),
            },
            kind: EntryKind::File,
            compression: CompressionMethod::Deflate,
            encrypted: false,
        },
    ];

    let check = plan_entries(
        &entries,
        &Policy::default(),
        PlanMode::Check,
        &DomainServices::std_default(),
    );

    assert!(
        check
            .issues
            .iter()
            .any(|i| i.code == IssueCode::MissingUtf8Flag && i.severity == Severity::Error)
    );
    assert!(
        check
            .issues
            .iter()
            .any(|i| i.code == IssueCode::InvalidEncoding && i.severity == Severity::Error)
    );
    assert!(
        check
            .issues
            .iter()
            .any(|i| i.code == IssueCode::UnicodeExtraMismatch && i.severity == Severity::Warning)
    );
    assert!(check.entries.iter().any(|e| e.path.as_str() == "ascii.txt"));
    assert!(!check.issues.iter().any(|i| i.path == "ascii.txt"));

    let cp949_policy = Policy {
        target_encoding: TargetEncoding::Cp949,
        ..Default::default()
    };
    let cp949_services = DomainServices {
        encoder: &MockCp949Encoder,
        decoder: &MockCp949Decoder,
        ..DomainServices::std_default()
    };
    let cp949_check = plan_entries(
        &[entries[1].clone()],
        &cp949_policy,
        PlanMode::Check,
        &cp949_services,
    );
    assert!(cp949_check.issues.is_empty());
    assert_eq!(cp949_check.entries.len(), 1);
    assert_eq!(cp949_check.entries[0].path.as_str(), "가.txt");
}

#[test]
fn unsupported_compression_and_encrypted_entries_fail_in_both_modes() {
    let entries = vec![
        RawEntry {
            path: RawPath::Text("zstd.bin".to_owned()),
            kind: EntryKind::File,
            compression: CompressionMethod::Unsupported(93),
            encrypted: false,
        },
        RawEntry {
            path: RawPath::Text("secret.txt".to_owned()),
            kind: EntryKind::File,
            compression: CompressionMethod::Deflate,
            encrypted: true,
        },
    ];

    for mode in [PlanMode::Transform, PlanMode::Check] {
        let plan = plan_entries(
            &entries,
            &Policy::default(),
            mode,
            &DomainServices::std_default(),
        );
        assert!(plan.entries.is_empty());
        assert!(
            plan.issues
                .iter()
                .any(|i| i.code == IssueCode::UnsupportedCompression
                    && i.severity == Severity::Error)
        );
        assert!(
            plan.issues
                .iter()
                .any(|i| i.code == IssueCode::EncryptedEntry && i.severity == Severity::Error)
        );
        assert_eq!(plan.exit_code(false), 1);
    }
}

#[test]
fn exit_codes_distinguish_ok_error_and_strict_warning() {
    let services = DomainServices::std_default();
    let clean = plan_entries(
        &[text_file("clean.txt")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(clean.exit_code(false), 0);
    assert_eq!(clean.exit_code(true), 0);

    let warn_only = plan_entries(
        &[text_file(".DS_Store")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(warn_only.exit_code(false), 0);
    assert_eq!(warn_only.exit_code(true), 2);

    let error_and_warn = plan_entries(
        &[text_file(".DS_Store"), text_file("CON.txt")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(error_and_warn.exit_code(false), 1);
    assert_eq!(error_and_warn.exit_code(true), 1);
}
