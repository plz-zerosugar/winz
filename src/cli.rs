use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::adapters::codec::{GlobExcludeMatcher, UnicodeNfcNormalizer, WindowsFilenameCodec};
use crate::adapters::fs_source::FsSource;
use crate::adapters::zip_source::ZipSource;
use crate::adapters::zip_writer::WinZipWriter;
use crate::adapters::{AdapterError, ArchiveSource, ArchiveWriter};
use crate::domain::plan::{ArchivePlan, plan_entries};
use crate::domain::policy::{PlanMode, Policy, SourceEncoding, SymlinkPolicy, TargetEncoding};
use crate::domain::ports::{DomainServices, PathNormalizer};

pub const EXIT_OK: u8 = 0;
pub const EXIT_ERROR: u8 = 1;
pub const EXIT_STRICT_WARNING: u8 = 2;
pub const EXIT_USAGE: u8 = 64;

pub const DEFAULT_COMPRESSION_LEVEL: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    Pack,
    Fix,
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackOptions {
    pub inputs: Vec<PathBuf>,
    pub output: Option<PathBuf>,
    pub level: u8,
    pub dry_run: bool,
    pub force: bool,
    pub json: bool,
    pub policy: Policy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixOptions {
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub level: u8,
    pub dry_run: bool,
    pub force: bool,
    pub json: bool,
    pub policy: Policy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOptions {
    pub target: PathBuf,
    pub json: bool,
    pub policy: Policy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help(Option<HelpTopic>),
    Version,
    Pack(PackOptions),
    Fix(FixOptions),
    Check(CheckOptions),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    message: String,
}

impl CliError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

pub fn parse_args<I, S>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let tokens: Vec<String> = args.into_iter().map(Into::into).collect();
    let Some(first) = tokens.first().map(String::as_str) else {
        return Err(CliError::new(
            "missing subcommand (expected: pack, fix, check)",
        ));
    };

    match first {
        "-h" | "--help" => Ok(Command::Help(None)),
        "-V" | "--version" => Ok(Command::Version),
        "help" => match tokens.get(1).map(String::as_str) {
            None => Ok(Command::Help(None)),
            Some("pack") if tokens.len() == 2 => Ok(Command::Help(Some(HelpTopic::Pack))),
            Some("fix") if tokens.len() == 2 => Ok(Command::Help(Some(HelpTopic::Fix))),
            Some("check") if tokens.len() == 2 => Ok(Command::Help(Some(HelpTopic::Check))),
            Some(other) => Err(CliError::new(format!("unknown help topic '{other}'"))),
        },
        "pack" => parse_pack(&tokens[1..]),
        "fix" => parse_fix(&tokens[1..]),
        "check" => parse_check(&tokens[1..]),
        other => Err(CliError::new(format!("unknown command '{other}'"))),
    }
}

fn parse_pack(args: &[String]) -> Result<Command, CliError> {
    let mut inputs = Vec::new();
    let mut output = None;
    let mut level = DEFAULT_COMPRESSION_LEVEL;
    let mut dry_run = false;
    let mut force = false;
    let mut json = false;
    let mut policy = Policy::default();
    let mut positional_only = false;

    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if positional_only {
            inputs.push(PathBuf::from(arg));
            idx += 1;
            continue;
        }

        if arg == "--" {
            positional_only = true;
            idx += 1;
            continue;
        }

        if arg == "-h" || arg == "--help" {
            return Ok(Command::Help(Some(HelpTopic::Pack)));
        }

        let (flag, inline_value) = split_flag(arg);
        match flag {
            "-o" | "--output" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                output = Some(PathBuf::from(value));
            }
            "--encoding" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                policy.target_encoding = parse_target_encoding(value)?;
            }
            "--level" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                level = parse_level(value)?;
            }
            "--exclude" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                policy.extra_excludes.push(value.to_owned());
            }
            "--keep-metadata" => {
                reject_inline_value(flag, inline_value)?;
                policy.exclude_macos_metadata = false;
            }
            "--symlinks" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                policy.symlink_policy = parse_symlink_policy(value)?;
            }
            "--dry-run" => {
                reject_inline_value(flag, inline_value)?;
                dry_run = true;
            }
            "--strict" => {
                reject_inline_value(flag, inline_value)?;
                policy.strict = true;
            }
            "--force" => {
                reject_inline_value(flag, inline_value)?;
                force = true;
            }
            "--json" => {
                reject_inline_value(flag, inline_value)?;
                json = true;
            }
            _ if arg.starts_with('-') => {
                return Err(CliError::new(format!("unknown option '{arg}' for 'pack'")));
            }
            _ => {
                inputs.push(PathBuf::from(arg));
            }
        }
        idx += 1;
    }

    if inputs.is_empty() {
        return Err(CliError::new(
            "missing required <PATH>... argument for 'pack'",
        ));
    }

    Ok(Command::Pack(PackOptions {
        inputs,
        output,
        level,
        dry_run,
        force,
        json,
        policy,
    }))
}

fn parse_fix(args: &[String]) -> Result<Command, CliError> {
    let mut input: Option<PathBuf> = None;
    let mut output = None;
    let mut level = DEFAULT_COMPRESSION_LEVEL;
    let mut dry_run = false;
    let mut force = false;
    let mut json = false;
    let mut policy = Policy::default();
    let mut positional_only = false;

    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if positional_only {
            assign_single_positional(&mut input, arg, "fix")?;
            idx += 1;
            continue;
        }

        if arg == "--" {
            positional_only = true;
            idx += 1;
            continue;
        }

        if arg == "-h" || arg == "--help" {
            return Ok(Command::Help(Some(HelpTopic::Fix)));
        }

        let (flag, inline_value) = split_flag(arg);
        match flag {
            "-o" | "--output" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                output = Some(PathBuf::from(value));
            }
            "--from-encoding" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                policy.source_encoding = parse_source_encoding(value)?;
            }
            "--encoding" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                policy.target_encoding = parse_target_encoding(value)?;
            }
            "--level" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                level = parse_level(value)?;
            }
            "--keep-metadata" => {
                reject_inline_value(flag, inline_value)?;
                policy.exclude_macos_metadata = false;
            }
            "--symlinks" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                policy.symlink_policy = parse_symlink_policy(value)?;
            }
            "--dry-run" => {
                reject_inline_value(flag, inline_value)?;
                dry_run = true;
            }
            "--strict" => {
                reject_inline_value(flag, inline_value)?;
                policy.strict = true;
            }
            "--force" => {
                reject_inline_value(flag, inline_value)?;
                force = true;
            }
            "--json" => {
                reject_inline_value(flag, inline_value)?;
                json = true;
            }
            _ if arg.starts_with('-') => {
                return Err(CliError::new(format!("unknown option '{arg}' for 'fix'")));
            }
            _ => {
                assign_single_positional(&mut input, arg, "fix")?;
            }
        }
        idx += 1;
    }

    let Some(input) = input else {
        return Err(CliError::new(
            "missing required <INPUT.zip> argument for 'fix'",
        ));
    };

    Ok(Command::Fix(FixOptions {
        input,
        output,
        level,
        dry_run,
        force,
        json,
        policy,
    }))
}

fn parse_check(args: &[String]) -> Result<Command, CliError> {
    let mut target: Option<PathBuf> = None;
    let mut json = false;
    let mut policy = Policy::default();
    let mut positional_only = false;

    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if positional_only {
            assign_single_positional(&mut target, arg, "check")?;
            idx += 1;
            continue;
        }

        if arg == "--" {
            positional_only = true;
            idx += 1;
            continue;
        }

        if arg == "-h" || arg == "--help" {
            return Ok(Command::Help(Some(HelpTopic::Check)));
        }

        let (flag, inline_value) = split_flag(arg);
        match flag {
            "--encoding" => {
                let value = take_value(args, &mut idx, flag, inline_value)?;
                policy.target_encoding = parse_target_encoding(value)?;
            }
            "--strict" => {
                reject_inline_value(flag, inline_value)?;
                policy.strict = true;
            }
            "--json" => {
                reject_inline_value(flag, inline_value)?;
                json = true;
            }
            _ if arg.starts_with('-') => {
                return Err(CliError::new(format!("unknown option '{arg}' for 'check'")));
            }
            _ => {
                assign_single_positional(&mut target, arg, "check")?;
            }
        }
        idx += 1;
    }

    let Some(target) = target else {
        return Err(CliError::new(
            "missing required <TARGET> argument for 'check'",
        ));
    };

    Ok(Command::Check(CheckOptions {
        target,
        json,
        policy,
    }))
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    if arg.starts_with('-')
        && let Some((flag, value)) = arg.split_once('=')
    {
        return (flag, Some(value));
    }
    (arg, None)
}

fn reject_inline_value(flag: &str, inline_value: Option<&str>) -> Result<(), CliError> {
    if inline_value.is_some() {
        return Err(CliError::new(format!(
            "option '{flag}' does not take a value"
        )));
    }
    Ok(())
}

fn take_value<'a>(
    args: &'a [String],
    idx: &mut usize,
    flag: &str,
    inline_value: Option<&'a str>,
) -> Result<&'a str, CliError> {
    if let Some(value) = inline_value {
        return Ok(value);
    }
    *idx += 1;
    args.get(*idx)
        .map(String::as_str)
        .ok_or_else(|| CliError::new(format!("option '{flag}' requires a value")))
}

fn assign_single_positional(
    slot: &mut Option<PathBuf>,
    arg: &str,
    cmd: &str,
) -> Result<(), CliError> {
    if slot.is_some() {
        return Err(CliError::new(format!(
            "unexpected extra argument '{arg}' for '{cmd}'"
        )));
    }
    *slot = Some(PathBuf::from(arg));
    Ok(())
}

fn parse_target_encoding(value: &str) -> Result<TargetEncoding, CliError> {
    match value {
        "utf8" => Ok(TargetEncoding::Utf8),
        "cp949" => Ok(TargetEncoding::Cp949),
        other => Err(CliError::new(format!(
            "invalid encoding '{other}' (expected: utf8, cp949)"
        ))),
    }
}

fn parse_source_encoding(value: &str) -> Result<SourceEncoding, CliError> {
    match value {
        "auto" => Ok(SourceEncoding::Auto),
        "utf8" => Ok(SourceEncoding::Utf8),
        "cp949" => Ok(SourceEncoding::Cp949),
        other => Err(CliError::new(format!(
            "invalid source encoding '{other}' (expected: auto, utf8, cp949)"
        ))),
    }
}

fn parse_symlink_policy(value: &str) -> Result<SymlinkPolicy, CliError> {
    match value {
        "skip" => Ok(SymlinkPolicy::SkipWarn),
        "deref" => Ok(SymlinkPolicy::Dereference),
        "error" => Ok(SymlinkPolicy::Error),
        other => Err(CliError::new(format!(
            "invalid symlink policy '{other}' (expected: skip, deref, error)"
        ))),
    }
}

fn parse_level(value: &str) -> Result<u8, CliError> {
    let parsed: u8 = value.parse().map_err(|_| {
        CliError::new(format!(
            "invalid compression level '{value}' (expected: 0..9)"
        ))
    })?;
    if parsed > 9 {
        return Err(CliError::new(format!(
            "compression level {parsed} out of range (expected: 0..9)"
        )));
    }
    Ok(parsed)
}

pub fn help_text(topic: Option<HelpTopic>) -> &'static str {
    match topic {
        None => {
            "\
winz - Create, fix, and check Windows-compatible ZIP archives from macOS

USAGE:
  winz <COMMAND> [OPTIONS]

COMMANDS:
  pack    Pack local files or directories into a Windows-compatible ZIP
  fix     Rebuild an existing ZIP for Windows compatibility
  check   Inspect a ZIP archive or directory without modifying files
  help    Show help for a command

OPTIONS:
  -h, --help       Print help information
  -V, --version    Print version information

EXIT CODES:
  0   Success / compatible
  1   Compatibility or execution error
  2   Warnings present with --strict
  64  CLI usage error
"
        }
        Some(HelpTopic::Pack) => {
            "\
winz pack - Pack local files or directories into a Windows-compatible ZIP

USAGE:
  winz pack <PATH>... [OPTIONS]

OPTIONS:
  -o, --output <FILE>           Output ZIP path
  --encoding <utf8|cp949>       Target filename encoding (default: utf8)
  --level <0..9>                Deflate compression level (default: 6)
  --exclude <PATTERN>           Additional exclude pattern (repeatable)
  --keep-metadata               Keep macOS metadata files
  --symlinks <skip|deref|error> Symlink handling policy (default: skip)
  --dry-run                     Plan and report without writing a ZIP
  --strict                      Treat warnings as failure (exit code 2)
  --force                       Overwrite existing output file
  --json                        Emit JSON output
  -h, --help                    Print help information
"
        }
        Some(HelpTopic::Fix) => {
            "\
winz fix - Rebuild an existing ZIP for Windows compatibility

USAGE:
  winz fix <INPUT.zip> [OPTIONS]

OPTIONS:
  -o, --output <FILE>               Output ZIP path (default: <input>-win.zip)
  --from-encoding <auto|utf8|cp949> Source filename encoding detection (default: auto)
  --encoding <utf8|cp949>           Target filename encoding (default: utf8)
  --level <0..9>                    Deflate compression level (default: 6)
  --keep-metadata                   Keep macOS metadata files
  --symlinks <skip|deref|error>     Symlink handling policy (default: skip)
  --dry-run                         Plan and report without writing a ZIP
  --strict                          Treat warnings as failure (exit code 2)
  --force                           Overwrite existing output file
  --json                            Emit JSON output
  -h, --help                        Print help information
"
        }
        Some(HelpTopic::Check) => {
            "\
winz check - Inspect a ZIP archive or directory without modifying files

USAGE:
  winz check <TARGET> [OPTIONS]

OPTIONS:
  --encoding <utf8|cp949>  Target filename encoding to validate against (default: utf8)
  --strict                 Treat warnings as failure (exit code 2)
  --json                   Emit JSON output
  -h, --help               Print help information
"
        }
    }
}

pub fn format_plan_text(plan: &ArchivePlan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "planned: {}, skipped: {}, issues: {}\n",
        plan.entries.len(),
        plan.skipped.len(),
        plan.issues.len()
    ));
    for issue in &plan.issues {
        out.push_str(&format!(
            "[{}] {} ({}): {}\n",
            issue.severity.as_str(),
            issue.code.as_str(),
            issue.path,
            issue.message
        ));
    }
    out
}

pub fn format_plan_json(plan: &ArchivePlan) -> String {
    let mut out = String::new();
    out.push_str("{\"planned\":");
    out.push_str(&plan.entries.len().to_string());
    out.push_str(",\"skipped\":");
    out.push_str(&plan.skipped.len().to_string());
    out.push_str(",\"issues\":[");
    for (idx, issue) in plan.issues.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"code\":\"");
        out.push_str(issue.code.as_str());
        out.push_str("\",\"severity\":\"");
        out.push_str(issue.severity.as_str());
        out.push_str("\",\"path\":\"");
        push_json_escaped(&mut out, &issue.path);
        out.push_str("\",\"message\":\"");
        push_json_escaped(&mut out, &issue.message);
        out.push_str("\"}");
    }
    out.push_str("]}\n");
    out
}

fn push_json_escaped(out: &mut String, input: &str) {
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
}

pub fn run(command: Command, stdout: &mut dyn Write, stderr: &mut dyn Write) -> u8 {
    match command {
        Command::Help(topic) => {
            let _ = write!(stdout, "{}", help_text(topic));
            EXIT_OK
        }
        Command::Version => {
            let _ = writeln!(stdout, "winz {}", env!("CARGO_PKG_VERSION"));
            EXIT_OK
        }
        Command::Pack(opts) => {
            let output = opts
                .output
                .unwrap_or_else(|| default_pack_output(&opts.inputs));
            if !opts.dry_run && !opts.force && output.exists() {
                let _ = writeln!(stderr, "error: {}", AdapterError::OutputExists(output));
                return EXIT_ERROR;
            }
            let source = match FsSource::scan(&opts.inputs, Some(&output)) {
                Ok(source) => source,
                Err(err) => {
                    let _ = writeln!(stderr, "error: {err}");
                    return EXIT_ERROR;
                }
            };
            let writer = WinZipWriter::new(output, opts.level, opts.force);
            execute_transform(
                &source,
                &writer,
                &opts.policy,
                opts.dry_run,
                opts.json,
                stdout,
                stderr,
            )
        }
        Command::Fix(opts) => {
            let output = opts
                .output
                .unwrap_or_else(|| default_fix_output(&opts.input));
            if !opts.dry_run && !opts.force && output.exists() {
                let _ = writeln!(stderr, "error: {}", AdapterError::OutputExists(output));
                return EXIT_ERROR;
            }
            let source = match ZipSource::open(&opts.input) {
                Ok(source) => source,
                Err(err) => {
                    let _ = writeln!(stderr, "error: {err}");
                    return EXIT_ERROR;
                }
            };
            let writer = WinZipWriter::new(output, opts.level, opts.force);
            execute_transform(
                &source,
                &writer,
                &opts.policy,
                opts.dry_run,
                opts.json,
                stdout,
                stderr,
            )
        }
        Command::Check(opts) => {
            let meta = match std::fs::metadata(&opts.target) {
                Ok(meta) => meta,
                Err(err) => {
                    let _ = writeln!(stderr, "error: {}", AdapterError::Io(err));
                    return EXIT_ERROR;
                }
            };
            if meta.is_dir() {
                let source = match FsSource::scan(std::slice::from_ref(&opts.target), None) {
                    Ok(source) => source,
                    Err(err) => {
                        let _ = writeln!(stderr, "error: {err}");
                        return EXIT_ERROR;
                    }
                };
                execute_check(&source, &opts.policy, opts.json, stdout, stderr)
            } else {
                let source = match ZipSource::open(&opts.target) {
                    Ok(source) => source,
                    Err(err) => {
                        let _ = writeln!(stderr, "error: {err}");
                        return EXIT_ERROR;
                    }
                };
                execute_check(&source, &opts.policy, opts.json, stdout, stderr)
            }
        }
    }
}

fn execute_transform(
    source: &dyn ArchiveSource,
    writer: &dyn ArchiveWriter,
    policy: &Policy,
    dry_run: bool,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> u8 {
    let exclude_matcher = match GlobExcludeMatcher::new(&policy.extra_excludes) {
        Ok(matcher) => matcher,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return EXIT_ERROR;
        }
    };

    let raw_entries = match source.read_entries() {
        Ok(entries) => entries,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return EXIT_ERROR;
        }
    };

    let normalizer = UnicodeNfcNormalizer;
    let codec = WindowsFilenameCodec;
    let services = DomainServices {
        normalizer: &normalizer,
        encoder: &codec,
        decoder: &codec,
        excludes: Some(&exclude_matcher),
    };
    let plan = plan_entries(&raw_entries, policy, PlanMode::Transform, &services);
    let report = if json {
        format_plan_json(&plan)
    } else {
        format_plan_text(&plan)
    };
    let _ = write!(stdout, "{report}");

    let code = plan.exit_code(policy.strict);
    if dry_run || code != EXIT_OK {
        return code;
    }

    if let Err(err) = writer.write_plan(&plan, source) {
        let _ = writeln!(stderr, "error: {err}");
        return EXIT_ERROR;
    }

    EXIT_OK
}

fn execute_check(
    source: &dyn ArchiveSource,
    policy: &Policy,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> u8 {
    let raw_entries = match source.read_entries() {
        Ok(entries) => entries,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return EXIT_ERROR;
        }
    };

    let normalizer = UnicodeNfcNormalizer;
    let codec = WindowsFilenameCodec;
    let services = DomainServices {
        normalizer: &normalizer,
        encoder: &codec,
        decoder: &codec,
        excludes: None,
    };
    let plan = plan_entries(&raw_entries, policy, PlanMode::Check, &services);
    let report = if json {
        format_plan_json(&plan)
    } else {
        format_plan_text(&plan)
    };
    let _ = write!(stdout, "{report}");

    plan.exit_code(policy.strict)
}

fn default_pack_output(inputs: &[PathBuf]) -> PathBuf {
    if inputs.len() != 1 {
        return PathBuf::from("archive.zip");
    }

    let input = &inputs[0];
    let is_dir = std::fs::metadata(input)
        .map(|meta| meta.is_dir())
        .unwrap_or(false);
    let raw_name = if is_dir {
        input
            .file_name()
            .and_then(|s| s.to_str())
            .map(ToOwned::to_owned)
            .or_else(|| {
                std::fs::canonicalize(input).ok().and_then(|p| {
                    p.file_name()
                        .and_then(|s| s.to_str())
                        .map(ToOwned::to_owned)
                })
            })
    } else {
        input
            .file_stem()
            .and_then(|s| s.to_str())
            .map(ToOwned::to_owned)
    };

    let base = raw_name
        .map(|name| UnicodeNfcNormalizer.normalize(&name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "archive".to_owned());
    PathBuf::from(format!("{base}.zip"))
}

fn default_fix_output(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| UnicodeNfcNormalizer.normalize(s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "archive".to_owned());
    input.with_file_name(format!("{stem}-win.zip"))
}
