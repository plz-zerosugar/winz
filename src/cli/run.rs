use std::io::Write;
use std::path::{Path, PathBuf};

use crate::adapters::codec::{GlobExcludeMatcher, UnicodeNfcNormalizer, WindowsFilenameCodec};
use crate::adapters::fs_source::FsSource;
use crate::adapters::zip_source::ZipSource;
use crate::adapters::zip_writer::WinZipWriter;
use crate::adapters::{AdapterError, ArchiveSource, ArchiveWriter};
use crate::cli::args::{Command, TransformOptions, help_text};
use crate::cli::report::{format_plan_json, format_plan_text};
use crate::cli::{EXIT_ERROR, EXIT_OK, EXIT_STRICT_WARNING};
use crate::domain::plan::{ArchivePlan, ExitStatus, plan_entries};
use crate::domain::policy::{PlanMode, Policy};
use crate::domain::ports::{DomainServices, ExcludeMatcher, NoExcludes, PathNormalizer};

pub fn run(command: Command, stdout: &mut dyn Write, stderr: &mut dyn Write) -> u8 {
    match try_run(command, stdout) {
        Ok(code) => code,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            EXIT_ERROR
        }
    }
}

fn try_run(command: Command, stdout: &mut dyn Write) -> Result<u8, AdapterError> {
    match command {
        Command::Help(topic) => {
            let _ = write!(stdout, "{}", help_text(topic));
            Ok(EXIT_OK)
        }
        Command::Version => {
            let _ = writeln!(stdout, "winz {}", env!("CARGO_PKG_VERSION"));
            Ok(EXIT_OK)
        }
        Command::Pack(opts) => {
            let output = opts
                .transform
                .output
                .clone()
                .unwrap_or_else(|| default_pack_output(&opts.inputs));
            ensure_output_writable(&output, opts.transform.dry_run, opts.transform.force)?;
            let source = FsSource::scan(&opts.inputs, Some(&output))?;
            let writer = WinZipWriter::new(output, opts.transform.level, opts.transform.force);
            execute_transform(&source, &writer, &opts.transform, stdout)
        }
        Command::Fix(opts) => {
            let output = opts
                .transform
                .output
                .clone()
                .unwrap_or_else(|| default_fix_output(&opts.input));
            ensure_output_writable(&output, opts.transform.dry_run, opts.transform.force)?;
            let source = ZipSource::open(&opts.input)?;
            let writer = WinZipWriter::new(output, opts.transform.level, opts.transform.force);
            execute_transform(&source, &writer, &opts.transform, stdout)
        }
        Command::Check(opts) => {
            let meta = std::fs::metadata(&opts.target)?;
            if meta.is_dir() {
                let source = FsSource::scan_directory(&opts.target)?;
                let (_, code) = plan_and_report(
                    &source,
                    &opts.policy,
                    PlanMode::Check,
                    &NoExcludes,
                    opts.json,
                    stdout,
                )?;
                Ok(code)
            } else {
                let source = ZipSource::open(&opts.target)?;
                let (_, code) = plan_and_report(
                    &source,
                    &opts.policy,
                    PlanMode::Check,
                    &NoExcludes,
                    opts.json,
                    stdout,
                )?;
                Ok(code)
            }
        }
    }
}

fn ensure_output_writable(output: &Path, dry_run: bool, force: bool) -> Result<(), AdapterError> {
    if !dry_run && !force && output.symlink_metadata().is_ok() {
        return Err(AdapterError::OutputExists(output.to_path_buf()));
    }
    Ok(())
}

fn execute_transform(
    source: &dyn ArchiveSource,
    writer: &dyn ArchiveWriter,
    opts: &TransformOptions,
    stdout: &mut dyn Write,
) -> Result<u8, AdapterError> {
    let exclude_matcher = GlobExcludeMatcher::new(&opts.policy.extra_excludes)?;
    let (plan, code) = compute_plan(source, &opts.policy, PlanMode::Transform, &exclude_matcher)?;

    if code == EXIT_OK {
        source.validate_plan(&plan)?;
    }

    write_report(&plan, opts.json, stdout);
    if code != EXIT_OK || opts.dry_run {
        return Ok(code);
    }

    writer.write_plan(&plan, source)?;
    Ok(EXIT_OK)
}

fn plan_and_report(
    source: &dyn ArchiveSource,
    policy: &Policy,
    mode: PlanMode,
    excludes: &dyn ExcludeMatcher,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(ArchivePlan, u8), AdapterError> {
    let (plan, code) = compute_plan(source, policy, mode, excludes)?;
    write_report(&plan, json, stdout);
    Ok((plan, code))
}

fn compute_plan(
    source: &dyn ArchiveSource,
    policy: &Policy,
    mode: PlanMode,
    excludes: &dyn ExcludeMatcher,
) -> Result<(ArchivePlan, u8), AdapterError> {
    let raw_entries = source.read_entries()?;
    let normalizer = UnicodeNfcNormalizer;
    let codec = WindowsFilenameCodec;
    let services = DomainServices {
        normalizer: &normalizer,
        encoder: &codec,
        decoder: &codec,
        excludes,
    };
    let plan = plan_entries(&raw_entries, policy, mode, &services);
    let code = exit_code_for(plan.exit_status(policy.strict));
    Ok((plan, code))
}

fn write_report(plan: &ArchivePlan, json: bool, stdout: &mut dyn Write) {
    let report = if json {
        format_plan_json(plan)
    } else {
        format_plan_text(plan)
    };
    let _ = write!(stdout, "{report}");
}

fn exit_code_for(status: ExitStatus) -> u8 {
    match status {
        ExitStatus::Ok => EXIT_OK,
        ExitStatus::Error => EXIT_ERROR,
        ExitStatus::StrictWarning => EXIT_STRICT_WARNING,
    }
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
