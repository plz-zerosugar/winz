# winz

English | [한국어](README.ko.md) | [日本語](README.ja.md)

`winz` is a Rust CLI tool that creates and repairs Windows-compatible ZIP archives on macOS. It prevents Windows extraction failures, normalizes Unicode NFD filenames to NFC, and strips macOS metadata files.

Use `pack` to create a new archive, `fix` to repair an existing macOS archive, and `check` to inspect an archive or directory without modifying files.

## What `winz` fixes

macOS archives often break on Windows for three reasons.

- **Missing UTF-8 flags and Windows path errors.** Standard macOS tools write UTF-8 filenames without setting ZIP General Purpose Bit Flag (GPBF) bit 11 (`0x0800`). `winz` sets bit 11 by default and catches Windows forbidden characters, reserved device names, trailing spaces or dots, case-insensitive collisions, Zip Slip paths, and unsupported compression methods.
- **Unicode NFD filename decomposition.** macOS stores decomposed Unicode filenames that split Hangul syllables (`한` into `ㅎㅏㄴ`), Japanese dakuten (`パ` into `ハ゜`), and accented Latin characters (`café` into `café`) on Windows. `winz` normalizes every path to Unicode NFC and strips stale `0x7075` Info-ZIP Unicode Path extra fields during `fix`.
- **macOS metadata leaks.** `winz` excludes `.DS_Store`, `__MACOSX/`, AppleDouble `._*` files, and related macOS metadata while preserving Windows metadata such as `Thumbs.db` and `desktop.ini`.

## Install

You need a Rust toolchain that supports Rust Edition 2024 (`rustc` 1.85 or later and `cargo`).

1. Clone the repository and install from the local checkout.

   ```bash
   git clone -b dev https://github.com/plz-zerosugar/winz.git
   cd winz
   cargo install --path .
   ```

   To install directly from GitHub without cloning, run this command instead.

   ```bash
   cargo install --git https://github.com/plz-zerosugar/winz.git --branch dev
   ```

2. Confirm that `winz` runs from your `PATH`.

   ```bash
   winz --version
   ```

   The command prints `winz 0.1.0`. If your shell cannot find `winz`, add `~/.cargo/bin` to your `PATH`.

## Quick start

These examples assume a directory named `project` and an existing archive named `finder-archive.zip` in your current working directory.

### Create a Windows-compatible ZIP

Run `winz pack` on one or more files or directories.

```bash
winz pack ./project
```

When you omit `-o`, `winz` writes an NFC-normalized archive named `./project.zip` for a single directory input. It omits macOS metadata and encodes every entry in NFC UTF-8 with GPBF bit 11 enabled.

```text
planned: 4, skipped: 2, issues: 0
```

### Repair an existing macOS ZIP

Run `winz fix` on an archive created by Finder, `ditto`, or `zip`.

```bash
winz fix ./finder-archive.zip
```

`winz` leaves the original file untouched and writes `./finder-archive-win.zip` next to it. It removes macOS metadata entries, strips stale `0x7075` extra fields, and rewrites every path in NFC UTF-8.

### Inspect compatibility without modifying files

Run `winz check` on a ZIP archive or a local directory.

```bash
winz check ./finder-archive.zip
```

If `winz` finds compatibility problems, it prints each issue with its severity, code, path, and reason, then exits with code `1`.

```text
planned: 1, skipped: 0, issues: 3
[error] missing_utf8_flag (résumé.pdf): non-ASCII ZIP entry is missing the UTF-8 flag (GPBF bit 11)
[error] non_nfc_path (résumé.pdf): filename is not in Unicode NFC form
[warning] macos_metadata (.DS_Store): macOS metadata entry found
```

## Common tasks

### Preview planned changes before writing

Add `--dry-run` to inspect planned entries, skipped files, and diagnostics without creating a ZIP file.

```bash
winz pack ./project -o ./release.zip --dry-run
```

### Exclude additional patterns

Repeat `--exclude` to skip build artifacts or log files. Patterns without `/` match both full paths and individual path segments.

```bash
winz pack ./project --exclude "*.log" --exclude "node_modules" -o ./project.zip
```

### Target legacy Korean Windows tools with CP949

Default UTF-8 mode (GPBF bit 11) works across modern Windows 10 and 11 tools for Korean, Japanese, European, and other Unicode filenames. If you must send an archive to a legacy Korean Windows parser that requires CP949, pass `--encoding cp949`.

```bash
winz pack ./한글폴더 --encoding cp949 -o ./legacy_cp949.zip
```

If any filename contains a character that CP949 cannot represent, such as an emoji, `winz` stops with an error instead of dropping characters. To convert an existing CP949 archive to UTF-8, pass `--from-encoding cp949`.

```bash
winz fix ./legacy_cp949.zip --from-encoding cp949 --encoding utf8 -o ./converted.zip
```

### Replace an existing archive in place

By default, `winz` refuses to overwrite an existing output file. Pass `--force` to allow replacement. `winz` writes to a sibling temporary file (`.winz-tmp-...`), flushes it to disk with `sync_all`, and renames it atomically so a mid-run error never corrupts the original file.

```bash
winz fix ./finder-archive.zip -o ./finder-archive.zip --force
```

### Enforce strict checks in scripts and CI

Pass `--strict` to fail on warnings (exit code `2`) and `--json` to emit machine-readable output.

```bash
winz check --strict --json ./release.zip
```

```json
{"planned":4,"skipped":0,"issues":[]}
```

## Command reference

### `winz pack`

```text
winz pack <PATH>... [OPTIONS]
```

| Option | Default | Description |
|---|---|---|
| `-o, --output <FILE>` | `<NFC-name>.zip` for one input, `archive.zip` for multiple | Output ZIP path. |
| `--encoding <utf8\|cp949>` | `utf8` | Target filename encoding. |
| `--level <0..9>` | `6` | Deflate compression level. Level `0` writes uncompressed `Store` entries. |
| `--exclude <PATTERN>` | None | Additional glob exclude pattern. Repeat as needed. |
| `--keep-metadata` | Off | Keep macOS metadata files instead of excluding them. |
| `--symlinks <skip\|deref\|error>` | `skip` | Skip symlinks with a warning (`skip`), pack the target file contents (`deref`), or fail (`error`). |
| `--dry-run` | Off | Print the plan and diagnostics without writing a ZIP file. |
| `--strict` | Off | Treat warnings as failure (exit code `2`). |
| `--force` | Off | Overwrite an existing output file. |
| `--json` | Off | Emit JSON output. |

### `winz fix`

```text
winz fix <INPUT.zip> [OPTIONS]
```

| Option | Default | Description |
|---|---|---|
| `-o, --output <FILE>` | `<NFC-stem>-win.zip` | Output ZIP path. |
| `--from-encoding <auto\|utf8\|cp949>` | `auto` | Encoding detection mode for source entries that lack GPBF bit 11. |
| `--encoding <utf8\|cp949>` | `utf8` | Target filename encoding. |
| `--level <0..9>` | `6` | Deflate compression level. |
| `--keep-metadata` | Off | Keep macOS metadata entries instead of removing them. |
| `--symlinks <skip\|deref\|error>` | `skip` | Symlink handling policy. |
| `--dry-run` | Off | Print the plan and diagnostics without writing a ZIP file. |
| `--strict` | Off | Treat warnings as failure (exit code `2`). |
| `--force` | Off | Overwrite an existing output file. |
| `--json` | Off | Emit JSON output. |

### `winz check`

```text
winz check <TARGET> [OPTIONS]
```

`<TARGET>` accepts either a ZIP archive or a local directory.

| Option | Default | Description |
|---|---|---|
| `--encoding <utf8\|cp949>` | `utf8` | Target encoding to validate against. |
| `--strict` | Off | Treat warnings as failure (exit code `2`). |
| `--json` | Off | Emit JSON output. |

### Excluded macOS metadata

Unless you pass `--keep-metadata`, `winz` excludes the entries listed below. Windows metadata files (`Thumbs.db` and `desktop.ini`) are preserved by default.

| Match rule | Excluded entries |
|---|---|
| Exact filename | `.DS_Store`, `.VolumeIcon.icns`, `.apdisk`, `Icon\r` |
| Filename prefix | `._*` (AppleDouble) |
| Directory segment | `__MACOSX`, `.Spotlight-V100`, `.Trashes`, `.fseventsd`, `.TemporaryItems` |

### Compatibility checks and severity

`winz` classifies compatibility checks into errors and warnings.

| Severity | Checked conditions |
|---|---|
| Error (aborts) | Windows forbidden characters (`<`, `>`, `:`, `"`, `\`, `\|`, `?`, `*`, control characters `0x00` to `0x1F`), Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1` to `COM9`, `LPT1` to `LPT9`, including names with extensions), trailing space or dot in any path segment, absolute paths or `..` traversal (Zip Slip), NTFS case-insensitive collisions, duplicate paths after NFC normalization, compression methods other than `Store` and `Deflate`, encrypted entries, and characters that cannot be encoded in CP949 |
| Warning (fails with `--strict`) | Paths of 260 characters or longer (`MAX_PATH`), symlinks under default `--symlinks skip`, macOS metadata entries in `check` mode, and `0x7075` extra field mismatches in `check` mode |

### Exit codes

| Code | Meaning |
|---|---|
| `0` | Success or compatibility check passed |
| `1` | Compatibility error, I/O error, or execution failure |
| `2` | No errors, but warnings are present and `--strict` is set |
| `64` | Invalid CLI arguments or usage error |

## Limitations

Version `0.1.0` has two known limitations.

- Encrypted ZIP creation and conversion are not supported. `winz` aborts with an error if an input archive contains encrypted entries.
- Single files of 4 GiB or larger are not supported yet and return an explicit error. Archives whose total size exceeds 4 GiB or whose entry count exceeds 65,535 write ZIP64 records in the Central Directory and EOCD.

## Development and design docs

Run formatting, lint, and test checks from the repository root.

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

See these documents for architecture and repository conventions (written in Korean).

- [Architecture and CLI specification](doc/architecture.md)
- [Repository development guide](AGENTS.md)
