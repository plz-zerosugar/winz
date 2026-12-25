use winz::adapters::codec::{GlobExcludeMatcher, UnicodeNfcNormalizer, WindowsFilenameCodec};
use winz::domain::entry::{CompressionMethod, EntryKind, RawEntry, RawPath};
use winz::domain::issue::{IssueCode, Severity};
use winz::domain::path::{NormalizedPath, PathSyntaxError, is_macos_metadata_path};
use winz::domain::plan::{ExitStatus, SkipReason, plan_entries};
use winz::domain::policy::{PlanMode, Policy, SymlinkPolicy, TargetEncoding};
use winz::domain::ports::{DomainServices, NoExcludes};

fn text_file(path: &str) -> RawEntry {
    RawEntry {
        path: RawPath::Text(path.to_owned()),
        kind: EntryKind::File,
        compression: CompressionMethod::Deflate,
        encrypted: false,
    }
}

fn default_services() -> DomainServices<'static> {
    DomainServices {
        normalizer: &UnicodeNfcNormalizer,
        encoder: &WindowsFilenameCodec,
        decoder: &WindowsFilenameCodec,
        excludes: &NoExcludes,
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
    let services = default_services();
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
    assert_eq!(transform.exit_status(true), ExitStatus::Ok);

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

    let plan = plan_entries(&entries, &policy, PlanMode::Transform, &default_services());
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
        text_file("docs/\u{1100}\u{1161}.tmp"),
        text_file("src/main.rs"),
    ];
    let patterns = vec![
        "*.log".to_owned(),
        "build/*".to_owned(),
        "가.tmp".to_owned(),
    ];
    let matcher = GlobExcludeMatcher::new(&patterns).unwrap();
    let policy = Policy {
        extra_excludes: patterns,
        ..Default::default()
    };
    let services = DomainServices {
        excludes: &matcher,
        ..default_services()
    };

    let plan = plan_entries(&entries, &policy, PlanMode::Transform, &services);

    assert_eq!(plan.skipped.len(), 4);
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
        &default_services(),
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
        &default_services(),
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
    let services = default_services();

    let check_single = plan_entries(
        std::slice::from_ref(&nfd_entry),
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(check_single.issues.len(), 1);
    assert_eq!(check_single.issues[0].code, IssueCode::NonNfcPath);
    assert_eq!(check_single.issues[0].severity, Severity::Error);
    assert_eq!(check_single.exit_status(false), ExitStatus::Error);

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
    assert_eq!(collision_plan.exit_status(false), ExitStatus::Error);
}

#[test]
fn case_insensitive_ntfs_collision_detected() {
    let entries = vec![text_file("Docs/ReadMe.md"), text_file("docs/readme.md")];
    let plan = plan_entries(
        &entries,
        &Policy::default(),
        PlanMode::Transform,
        &default_services(),
    );

    assert_eq!(plan.issues.len(), 1);
    assert_eq!(plan.issues[0].code, IssueCode::CaseInsensitiveCollision);
    assert_eq!(plan.issues[0].severity, Severity::Error);
    assert_eq!(plan.exit_status(false), ExitStatus::Error);
}

#[test]
fn file_and_implicit_parent_directory_collisions_are_detected_in_both_orders() {
    let services = default_services();

    let file_first = plan_entries(
        &[text_file("FOO"), text_file("foo/bar.txt")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(file_first.exit_status(false), ExitStatus::Error);
    assert!(
        file_first
            .issues
            .iter()
            .any(|i| i.code == IssueCode::CaseInsensitiveCollision)
    );

    let nested_first = plan_entries(
        &[text_file("foo/bar.txt"), text_file("FOO")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(nested_first.exit_status(false), ExitStatus::Error);
    assert!(
        nested_first
            .issues
            .iter()
            .any(|i| i.code == IssueCode::CaseInsensitiveCollision)
    );

    let exact_file_first = plan_entries(
        &[text_file("foo"), text_file("foo/bar.txt")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert!(
        exact_file_first
            .issues
            .iter()
            .any(|i| i.code == IssueCode::NormalizedPathCollision)
    );

    let exact_nested_first = plan_entries(
        &[text_file("foo/bar.txt"), text_file("foo")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert!(
        exact_nested_first
            .issues
            .iter()
            .any(|i| i.code == IssueCode::NormalizedPathCollision)
    );

    let dir_entry = RawEntry {
        path: RawPath::Text("foo/".to_owned()),
        kind: EntryKind::Directory,
        compression: CompressionMethod::Store,
        encrypted: false,
    };
    let dir_first = plan_entries(
        &[dir_entry.clone(), text_file("foo/bar.txt")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert!(dir_first.issues.is_empty());

    let file_before_dir = plan_entries(
        &[text_file("foo/bar.txt"), dir_entry],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert!(file_before_dir.issues.is_empty());
}

#[test]
fn cp949_unencodable_reports_error() {
    let entries = vec![text_file("한글.txt"), text_file("emoji_😀.txt")];
    let policy = Policy {
        target_encoding: TargetEncoding::Cp949,
        ..Default::default()
    };

    let plan = plan_entries(&entries, &policy, PlanMode::Transform, &default_services());

    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].path.as_str(), "한글.txt");
    assert!(!plan.entries[0].encoded.set_utf8_flag);
    assert_eq!(plan.issues.len(), 1);
    assert_eq!(plan.issues[0].code, IssueCode::UnencodableForTarget);
    assert_eq!(plan.issues[0].severity, Severity::Error);
}

#[test]
fn symlink_policies_behave_as_specified_and_check_still_runs_security_checks() {
    let symlink = RawEntry {
        path: RawPath::Text("link.txt".to_owned()),
        kind: EntryKind::Symlink,
        compression: CompressionMethod::Store,
        encrypted: false,
    };
    let services = default_services();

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
    assert_eq!(skip_plan.exit_status(false), ExitStatus::Ok);
    assert_eq!(skip_plan.exit_status(true), ExitStatus::StrictWarning);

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
    assert_eq!(err_plan.exit_status(false), ExitStatus::Error);

    let malicious_symlinks = vec![
        RawEntry {
            path: RawPath::Text("../../etc/passwd".to_owned()),
            kind: EntryKind::Symlink,
            compression: CompressionMethod::Store,
            encrypted: false,
        },
        RawEntry {
            path: RawPath::Text("secret_link.txt".to_owned()),
            kind: EntryKind::Symlink,
            compression: CompressionMethod::Store,
            encrypted: true,
        },
    ];
    let check_plan = plan_entries(
        &malicious_symlinks,
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(check_plan.exit_status(false), ExitStatus::Error);
    assert!(
        check_plan
            .issues
            .iter()
            .any(|i| i.code == IssueCode::UnsafePath && i.severity == Severity::Error)
    );
    assert!(
        check_plan
            .issues
            .iter()
            .any(|i| i.code == IssueCode::EncryptedEntry && i.severity == Severity::Error)
    );
    assert_eq!(
        check_plan
            .issues
            .iter()
            .filter(|i| i.code == IssueCode::SymlinkEncountered)
            .count(),
        2
    );
}

#[test]
fn zip_bytes_check_validates_utf8_and_cp949_both_directions() {
    let services = default_services();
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

    let check = plan_entries(&entries, &Policy::default(), PlanMode::Check, &services);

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
            .any(|i| i.code == IssueCode::UnicodeExtraMismatch && i.severity == Severity::Warning)
    );
    assert!(check.entries.iter().any(|e| e.path.as_str() == "ascii.txt"));
    assert!(!check.issues.iter().any(|i| i.path == "ascii.txt"));

    let cp949_policy = Policy {
        target_encoding: TargetEncoding::Cp949,
        ..Default::default()
    };

    // CP949 "트" (0xC6 0xAE) overlaps valid UTF-8 U+01AE ("Ʈ")
    let cp949_ambiguous = RawEntry {
        path: RawPath::ZipBytes {
            raw_bytes: vec![0xC6, 0xAE, b'.', b't', b'x', b't'],
            utf8_flag: false,
            unicode_extra_path: None,
        },
        kind: EntryKind::File,
        compression: CompressionMethod::Deflate,
        encrypted: false,
    };
    let cp949_ok = plan_entries(
        &[entries[1].clone(), cp949_ambiguous],
        &cp949_policy,
        PlanMode::Check,
        &services,
    );
    assert!(cp949_ok.issues.is_empty(), "issues: {:?}", cp949_ok.issues);
    assert_eq!(cp949_ok.entries.len(), 2);
    assert_eq!(cp949_ok.entries[0].path.as_str(), "가.txt");
    assert_eq!(cp949_ok.entries[1].path.as_str(), "트.txt");

    let utf8_flagged = RawEntry {
        path: RawPath::ZipBytes {
            raw_bytes: "한글.txt".as_bytes().to_vec(),
            utf8_flag: true,
            unicode_extra_path: None,
        },
        kind: EntryKind::File,
        compression: CompressionMethod::Deflate,
        encrypted: false,
    };
    let cp949_reject_utf8_flag =
        plan_entries(&[utf8_flagged], &cp949_policy, PlanMode::Check, &services);
    assert_eq!(cp949_reject_utf8_flag.exit_status(false), ExitStatus::Error);
    assert!(
        cp949_reject_utf8_flag
            .issues
            .iter()
            .any(|i| i.code == IssueCode::InvalidEncoding)
    );

    let cp949_reject_unflagged_utf8 = plan_entries(
        &[entries[0].clone()],
        &cp949_policy,
        PlanMode::Check,
        &services,
    );
    assert_eq!(
        cp949_reject_unflagged_utf8.exit_status(false),
        ExitStatus::Error
    );
    assert!(
        cp949_reject_unflagged_utf8
            .issues
            .iter()
            .any(|i| i.code == IssueCode::InvalidEncoding)
    );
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
        let plan = plan_entries(&entries, &Policy::default(), mode, &default_services());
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
        assert_eq!(plan.exit_status(false), ExitStatus::Error);
    }
}

#[test]
fn exit_statuses_distinguish_ok_error_and_strict_warning() {
    let services = default_services();
    let clean = plan_entries(
        &[text_file("clean.txt")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(clean.exit_status(false), ExitStatus::Ok);
    assert_eq!(clean.exit_status(true), ExitStatus::Ok);

    let warn_only = plan_entries(
        &[text_file(".DS_Store")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(warn_only.exit_status(false), ExitStatus::Ok);
    assert_eq!(warn_only.exit_status(true), ExitStatus::StrictWarning);

    let error_and_warn = plan_entries(
        &[text_file(".DS_Store"), text_file("CON.txt")],
        &Policy::default(),
        PlanMode::Check,
        &services,
    );
    assert_eq!(error_and_warn.exit_status(false), ExitStatus::Error);
    assert_eq!(error_and_warn.exit_status(true), ExitStatus::Error);
}
