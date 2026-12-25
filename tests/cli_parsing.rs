use std::path::PathBuf;

use winz::cli::{
    Command, EXIT_ERROR, EXIT_OK, HelpTopic, format_plan_json, format_plan_text, parse_args, run,
};
use winz::domain::issue::{Issue, IssueCode};
use winz::domain::plan::ArchivePlan;
use winz::domain::policy::{SourceEncoding, SymlinkPolicy, TargetEncoding};

#[test]
fn parses_help_and_version_commands() {
    assert_eq!(parse_args(["--help"]), Ok(Command::Help(None)));
    assert_eq!(parse_args(["-h"]), Ok(Command::Help(None)));
    assert_eq!(parse_args(["help"]), Ok(Command::Help(None)));
    assert_eq!(
        parse_args(["help", "pack"]),
        Ok(Command::Help(Some(HelpTopic::Pack)))
    );
    assert_eq!(
        parse_args(["pack", "--help"]),
        Ok(Command::Help(Some(HelpTopic::Pack)))
    );
    assert_eq!(
        parse_args(["fix", "--help"]),
        Ok(Command::Help(Some(HelpTopic::Fix)))
    );
    assert_eq!(
        parse_args(["check", "--help"]),
        Ok(Command::Help(Some(HelpTopic::Check)))
    );
    assert_eq!(parse_args(["--version"]), Ok(Command::Version));
    assert_eq!(parse_args(["-V"]), Ok(Command::Version));
}

#[test]
fn parses_pack_options() {
    let cmd = parse_args([
        "pack",
        "dir1",
        "file2.txt",
        "-o",
        "out.zip",
        "--encoding=cp949",
        "--level",
        "9",
        "--exclude",
        "*.log",
        "--exclude=tmp",
        "--keep-metadata",
        "--symlinks",
        "deref",
        "--dry-run",
        "--strict",
        "--force",
        "--json",
    ])
    .expect("pack args should parse");

    let Command::Pack(opts) = cmd else {
        panic!("expected Command::Pack");
    };
    assert_eq!(
        opts.inputs,
        vec![PathBuf::from("dir1"), PathBuf::from("file2.txt")]
    );
    assert_eq!(opts.transform.output, Some(PathBuf::from("out.zip")));
    assert_eq!(opts.transform.level, 9);
    assert!(opts.transform.dry_run);
    assert!(opts.transform.force);
    assert!(opts.transform.json);
    assert_eq!(opts.transform.policy.target_encoding, TargetEncoding::Cp949);
    assert!(!opts.transform.policy.exclude_macos_metadata);
    assert_eq!(opts.transform.policy.extra_excludes, vec!["*.log", "tmp"]);
    assert_eq!(
        opts.transform.policy.symlink_policy,
        SymlinkPolicy::Dereference
    );
    assert!(opts.transform.policy.strict);
}

#[test]
fn parses_fix_and_check_options() {
    let fix_cmd = parse_args([
        "fix",
        "input.zip",
        "--output=fixed.zip",
        "--from-encoding",
        "cp949",
        "--encoding",
        "utf8",
        "--level=0",
        "--keep-metadata",
        "--symlinks=error",
        "--dry-run",
        "--strict",
        "--force",
        "--json",
    ])
    .expect("fix args should parse");

    let Command::Fix(fix_opts) = fix_cmd else {
        panic!("expected Command::Fix");
    };
    assert_eq!(fix_opts.input, PathBuf::from("input.zip"));
    assert_eq!(fix_opts.transform.output, Some(PathBuf::from("fixed.zip")));
    assert_eq!(fix_opts.transform.level, 0);
    assert_eq!(
        fix_opts.transform.policy.source_encoding,
        SourceEncoding::Cp949
    );
    assert_eq!(
        fix_opts.transform.policy.target_encoding,
        TargetEncoding::Utf8
    );
    assert!(!fix_opts.transform.policy.exclude_macos_metadata);
    assert_eq!(
        fix_opts.transform.policy.symlink_policy,
        SymlinkPolicy::Error
    );
    assert!(fix_opts.transform.dry_run);
    assert!(fix_opts.transform.policy.strict);
    assert!(fix_opts.transform.force);
    assert!(fix_opts.transform.json);

    let check_cmd = parse_args([
        "check",
        "archive.zip",
        "--encoding",
        "cp949",
        "--strict",
        "--json",
    ])
    .expect("check args should parse");
    let Command::Check(check_opts) = check_cmd else {
        panic!("expected Command::Check");
    };
    assert_eq!(check_opts.target, PathBuf::from("archive.zip"));
    assert_eq!(check_opts.policy.target_encoding, TargetEncoding::Cp949);
    assert!(check_opts.policy.strict);
    assert!(check_opts.json);
}

#[test]
fn rejects_invalid_cli_arguments() {
    assert!(parse_args::<[&str; 0], &str>([]).is_err());
    assert!(parse_args(["unknown"]).is_err());
    assert!(parse_args(["pack"]).is_err());
    assert!(parse_args(["pack", "a.txt", "--level", "10"]).is_err());
    assert!(parse_args(["pack", "a.txt", "--encoding", "sjis"]).is_err());
    assert!(parse_args(["pack", "a.txt", "--symlinks", "follow"]).is_err());
    assert!(parse_args(["pack", "a.txt", "-o"]).is_err());
    assert!(parse_args(["pack", "a.txt", "--strict=true"]).is_err());
    assert!(parse_args(["fix"]).is_err());
    assert!(parse_args(["fix", "a.zip", "b.zip"]).is_err());
    assert!(parse_args(["fix", "a.zip", "--from-encoding", "euckr"]).is_err());
    assert!(parse_args(["check"]).is_err());
    assert!(parse_args(["check", "a.zip", "b.zip"]).is_err());
    assert!(parse_args(["check", "a.zip", "--unknown"]).is_err());
}

#[test]
fn run_outputs_help_version_missing_target_and_dry_run_errors() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(run(Command::Help(None), &mut out, &mut err), EXIT_OK);
    assert!(String::from_utf8(out).unwrap().contains("USAGE:"));
    assert!(err.is_empty());

    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(run(Command::Version, &mut out, &mut err), EXIT_OK);
    assert_eq!(String::from_utf8(out).unwrap(), "winz 0.1.0\n");

    let mut out = Vec::new();
    let mut err = Vec::new();
    let cmd = parse_args(["check", "/nonexistent/winz-missing-sample.zip"]).unwrap();
    assert_eq!(run(cmd, &mut out, &mut err), EXIT_ERROR);
    assert!(String::from_utf8(err).unwrap().contains("I/O error"));

    let mut out = Vec::new();
    let mut err = Vec::new();
    let cmd = parse_args(["pack", "Cargo.toml", "--exclude", "[invalid", "--dry-run"]).unwrap();
    assert_eq!(run(cmd, &mut out, &mut err), EXIT_ERROR);
    assert!(
        String::from_utf8(err)
            .unwrap()
            .contains("invalid exclude pattern")
    );

    let mut out = Vec::new();
    let mut err = Vec::new();
    let cmd = parse_args(["pack", "Cargo.toml", "--dry-run", "--json"]).unwrap();
    assert_eq!(run(cmd, &mut out, &mut err), EXIT_OK);
    assert!(String::from_utf8(out).unwrap().contains("\"planned\":1"));
    assert!(err.is_empty());
}

#[test]
fn formats_plan_as_text_and_escaped_json() {
    let mut plan = ArchivePlan::default();
    plan.issues.push(Issue::error(
        IssueCode::WindowsForbiddenChar,
        "a\"b\\c\r.txt",
        "forbidden \"char\"",
    ));

    let text = format_plan_text(&plan);
    assert!(text.contains("planned: 0, skipped: 0, issues: 1"));
    assert!(text.contains("[error] windows_forbidden_char"));

    let json = format_plan_json(&plan);
    assert!(json.contains("\"code\":\"windows_forbidden_char\""));
    assert!(json.contains("\"path\":\"a\\\"b\\\\c\\r.txt\""));
    assert!(json.contains("\"message\":\"forbidden \\\"char\\\"\""));
}
