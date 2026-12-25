use std::fmt;
use std::path::PathBuf;

use crate::cli::DEFAULT_COMPRESSION_LEVEL;
use crate::domain::policy::{Policy, SourceEncoding, SymlinkPolicy, TargetEncoding};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    Pack,
    Fix,
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransformOptions {
    pub output: Option<PathBuf>,
    pub level: u8,
    pub dry_run: bool,
    pub force: bool,
    pub json: bool,
    pub policy: Policy,
}

impl Default for TransformOptions {
    fn default() -> Self {
        Self {
            output: None,
            level: DEFAULT_COMPRESSION_LEVEL,
            dry_run: false,
            force: false,
            json: false,
            policy: Policy::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackOptions {
    pub inputs: Vec<PathBuf>,
    pub transform: TransformOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixOptions {
    pub input: PathBuf,
    pub transform: TransformOptions,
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
    let mut transform = TransformOptions::default();

    let help = parse_subcommand_tokens(
        args,
        "pack",
        HelpTopic::Pack,
        |flag, inline_value, tokens, idx| match flag {
            "--exclude" => {
                let value = take_value(tokens, idx, flag, inline_value)?;
                transform.policy.extra_excludes.push(value.to_owned());
                Ok(true)
            }
            _ => parse_transform_flag(&mut transform, flag, inline_value, tokens, idx),
        },
        |arg| {
            inputs.push(PathBuf::from(arg));
            Ok(())
        },
    )?;

    if let Some(cmd) = help {
        return Ok(cmd);
    }

    if inputs.is_empty() {
        return Err(CliError::new(
            "missing required <PATH>... argument for 'pack'",
        ));
    }

    Ok(Command::Pack(PackOptions { inputs, transform }))
}

fn parse_fix(args: &[String]) -> Result<Command, CliError> {
    let mut input: Option<PathBuf> = None;
    let mut transform = TransformOptions::default();

    let help = parse_subcommand_tokens(
        args,
        "fix",
        HelpTopic::Fix,
        |flag, inline_value, tokens, idx| match flag {
            "--from-encoding" => {
                let value = take_value(tokens, idx, flag, inline_value)?;
                transform.policy.source_encoding = parse_source_encoding(value)?;
                Ok(true)
            }
            _ => parse_transform_flag(&mut transform, flag, inline_value, tokens, idx),
        },
        |arg| assign_single_positional(&mut input, arg, "fix"),
    )?;

    if let Some(cmd) = help {
        return Ok(cmd);
    }

    let Some(input) = input else {
        return Err(CliError::new(
            "missing required <INPUT.zip> argument for 'fix'",
        ));
    };

    Ok(Command::Fix(FixOptions { input, transform }))
}

fn parse_check(args: &[String]) -> Result<Command, CliError> {
    let mut target: Option<PathBuf> = None;
    let mut json = false;
    let mut policy = Policy::default();

    let help = parse_subcommand_tokens(
        args,
        "check",
        HelpTopic::Check,
        |flag, inline_value, tokens, idx| match flag {
            "--encoding" => {
                let value = take_value(tokens, idx, flag, inline_value)?;
                policy.target_encoding = parse_target_encoding(value)?;
                Ok(true)
            }
            "--strict" => {
                reject_inline_value(flag, inline_value)?;
                policy.strict = true;
                Ok(true)
            }
            "--json" => {
                reject_inline_value(flag, inline_value)?;
                json = true;
                Ok(true)
            }
            _ => Ok(false),
        },
        |arg| assign_single_positional(&mut target, arg, "check"),
    )?;

    if let Some(cmd) = help {
        return Ok(cmd);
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

fn parse_subcommand_tokens<F, P>(
    args: &[String],
    cmd_name: &str,
    help_topic: HelpTopic,
    mut handle_flag: F,
    mut handle_positional: P,
) -> Result<Option<Command>, CliError>
where
    F: FnMut(&str, Option<&str>, &[String], &mut usize) -> Result<bool, CliError>,
    P: FnMut(&str) -> Result<(), CliError>,
{
    let mut positional_only = false;
    let mut idx = 0;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if positional_only {
            handle_positional(arg)?;
            idx += 1;
            continue;
        }

        if arg == "--" {
            positional_only = true;
            idx += 1;
            continue;
        }

        if arg == "-h" || arg == "--help" {
            return Ok(Some(Command::Help(Some(help_topic))));
        }

        let (flag, inline_value) = split_flag(arg);
        if handle_flag(flag, inline_value, args, &mut idx)? {
            idx += 1;
            continue;
        }

        if arg.starts_with('-') {
            return Err(CliError::new(format!(
                "unknown option '{arg}' for '{cmd_name}'"
            )));
        }

        handle_positional(arg)?;
        idx += 1;
    }

    Ok(None)
}

fn parse_transform_flag(
    transform: &mut TransformOptions,
    flag: &str,
    inline_value: Option<&str>,
    tokens: &[String],
    idx: &mut usize,
) -> Result<bool, CliError> {
    match flag {
        "-o" | "--output" => {
            let value = take_value(tokens, idx, flag, inline_value)?;
            transform.output = Some(PathBuf::from(value));
        }
        "--encoding" => {
            let value = take_value(tokens, idx, flag, inline_value)?;
            transform.policy.target_encoding = parse_target_encoding(value)?;
        }
        "--level" => {
            let value = take_value(tokens, idx, flag, inline_value)?;
            transform.level = parse_level(value)?;
        }
        "--keep-metadata" => {
            reject_inline_value(flag, inline_value)?;
            transform.policy.exclude_macos_metadata = false;
        }
        "--symlinks" => {
            let value = take_value(tokens, idx, flag, inline_value)?;
            transform.policy.symlink_policy = parse_symlink_policy(value)?;
        }
        "--dry-run" => {
            reject_inline_value(flag, inline_value)?;
            transform.dry_run = true;
        }
        "--strict" => {
            reject_inline_value(flag, inline_value)?;
            transform.policy.strict = true;
        }
        "--force" => {
            reject_inline_value(flag, inline_value)?;
            transform.force = true;
        }
        "--json" => {
            reject_inline_value(flag, inline_value)?;
            transform.json = true;
        }
        _ => return Ok(false),
    }
    Ok(true)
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
