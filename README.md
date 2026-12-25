# winz

English | [한국어](README.ko.md) | [日本語](README.ja.md)

`winz` is a Rust CLI tool that creates, repairs, and checks Windows-compatible ZIP archives from macOS workflows. It prevents Windows extraction failures, normalizes Unicode NFD filenames to NFC, and excludes macOS metadata files.

Use `pack` to create a new archive, `fix` to repair an existing macOS archive, and `check` to inspect an archive or directory without modifying files.

## What `winz` fixes

macOS archives often break on Windows for four reasons:

- **Missing UTF-8 flags.** Standard macOS tools write UTF-8 filenames without setting ZIP General Purpose Bit Flag (GPBF) bit 11 (`0x0800`). `winz` sets bit 11 by default.
- **Windows path and ZIP errors.** `winz` catches Windows forbidden characters, reserved device names, trailing spaces or dots, case-insensitive collisions, Zip Slip paths, and unsupported compression methods.
- **Unicode NFD filename decomposition.** macOS stores decomposed Unicode filenames. On Windows, they split into separate characters: Hangul syllables (`한` becomes `ㅎㅏㄴ`), Japanese dakuten and handakuten (`ガ` becomes `カ゛`, `パ` becomes `ハ゜`), and accented Latin letters (`café` becomes `cafe` plus combining accent `U+0301`). `winz` normalizes every path to Unicode NFC and removes stale `0x7075` Info-ZIP Unicode Path extra fields during `fix`.
- **macOS metadata leaks.** `winz` excludes `.DS_Store`, `__MACOSX/`, AppleDouble `._*` files, and other entries listed in [Excluded macOS metadata](#excluded-macos-metadata). It preserves Windows metadata such as `Thumbs.db` and `desktop.ini`.

## Install

You need a Rust toolchain that supports Rust Edition 2024 (`rustc` 1.85 or later and `cargo`).

1. Install `winz` from the `dev` branch using either method.

   Install directly from GitHub:

   ```bash
   cargo install --git https://github.com/plz-zerosugar/winz.git --branch dev
   ```

   Or clone the repository and install locally:

   ```bash
   git clone -b dev https://github.com/plz-zerosugar/winz.git
   cd winz
   cargo install --path .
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

When you omit `-o` with a single directory input, `winz` writes `./project.zip` in the current directory using an NFC-normalized filename. `winz` excludes macOS metadata and encodes every entry in NFC UTF-8 with GPBF bit 11 enabled.

```text
planned: 4, skipped: 2, issues: 0
```

### Repair an existing macOS ZIP

Run `winz fix` on an archive created by Finder, `ditto`, or `zip`.

```bash
winz fix ./finder-archive.zip
```

`winz` leaves the original file untouched and writes `./finder-archive-win.zip` next to it. `winz` removes macOS metadata entries, removes stale `0x7075` extra fields, and rewrites every path in NFC UTF-8.

### Inspect compatibility without modifying files

Run `winz check` on a ZIP archive or a local directory.

```bash
winz check ./finder-archive.zip
```

If `winz` finds compatibility problems, it prints each issue with its severity, code, path, and reason. If one or more errors occur, `winz` exits with code `1`. The `planned` count includes entries without errors (warnings still count toward `planned` in `check` mode).

```text
planned: 1, skipped: 0, issues: 3
[error] missing_utf8_flag (résumé.pdf): non-ASCII ZIP entry is missing the UTF-8 flag (GPBF bit 11)
[error] non_nfc_path (résumé.pdf): filename is not in Unicode NFC form
[warning] macos_metadata (.DS_Store): macOS metadata entry found
```

## Common tasks

### Preview planned changes before writing

Add `--dry-run` to print planned counts, skipped counts, and diagnostics without creating a ZIP file.

```bash
winz pack ./project -o ./release.zip --dry-run
```

### Exclude additional patterns

Pass `--exclude` to skip build artifacts or log files, repeating the flag for multiple patterns. Patterns without `/` match both full paths and individual path segments.

```bash
winz pack ./project --exclude "*.log" --exclude "node_modules" -o ./project.zip
```

### Target legacy Korean Windows tools with CP949

The default UTF-8 mode (GPBF bit 11) works across Windows 10 and 11 tools for Korean, Japanese, accented Latin, and other Unicode filenames. If you must send an archive to a legacy Korean Windows tool that requires CP949, pass `--encoding cp949`.

```bash
winz pack ./한글폴더 --encoding cp949 -o ./legacy_cp949.zip  # Korean folder name
```

If any filename contains a character that CP949 cannot represent, such as an emoji, `winz` fails with an error instead of dropping characters. To convert an existing CP949 archive to UTF-8, pass `--from-encoding cp949`.

```bash
winz fix ./legacy_cp949.zip --from-encoding cp949 --encoding utf8 -o ./converted.zip
```

### Replace an existing archive in place

By default, `winz` does not overwrite an existing output file and fails with an error. Pass `--force` to allow replacement. `winz` writes to a temporary file in the same directory (`.winz-tmp-...`), flushes it to disk, and renames it atomically. If an error occurs mid-run, the original file stays intact.

```bash
winz fix ./finder-archive.zip -o ./finder-archive.zip --force
```

### Enforce strict checks in scripts and CI

Pass `--strict` to fail on warnings (exit code `2`) and `--json` to print JSON output.

```bash
winz check --strict --json ./project.zip
```

```json
{"planned":4,"skipped":0,"issues":[]}
```

## Command reference

Global options: `-h, --help`, `-V, --version`, and `winz help <pack|fix|check>`. All subcommands accept `--option=value` syntax and `--` before filenames that start with `-`.

### `winz pack`

```text
winz pack <PATH>... [OPTIONS]
```

| Option | Default | Description |
|---|---|---|
| `-o, --output <FILE>` | `<NFC-dir>.zip` (one directory), `<NFC-stem>.zip` (one file), or `archive.zip` (multiple inputs), in the current directory | Output ZIP path. |
| `--encoding <utf8\|cp949>` | `utf8` | Target filename encoding. |
| `--level <0..9>` | `6` | Deflate compression level. Level `0` writes uncompressed `Store` entries. |
| `--exclude <PATTERN>` | None | Additional glob exclude pattern. Repeat as needed. |
| `--keep-metadata` | Off | Keep macOS metadata files instead of excluding them. |
| `--symlinks <skip\|deref\|error>` | `skip` | Skip symlinks with a warning (`skip`), pack the linked regular file (`deref`), or record an error (`error`). |
| `--dry-run` | Off | Print counts and diagnostics without writing a ZIP file. |
| `--strict` | Off | Treat warnings as failure (exit code `2`). |
| `--force` | Off | Overwrite an existing output file. |
| `--json` | Off | Print JSON output. |

### `winz fix`

```text
winz fix <INPUT.zip> [OPTIONS]
```

| Option | Default | Description |
|---|---|---|
| `-o, --output <FILE>` | `<NFC-stem>-win.zip` next to `<INPUT.zip>` | Output ZIP path. |
| `--from-encoding <auto\|utf8\|cp949>` | `auto` | Source encoding for entries without GPBF bit 11. `auto` tries strict UTF-8 first, then falls back to CP949. |
| `--encoding <utf8\|cp949>` | `utf8` | Target filename encoding. |
| `--level <0..9>` | `6` | Deflate compression level. Level `0` writes uncompressed `Store` entries. |
| `--keep-metadata` | Off | Keep macOS metadata entries instead of removing them. |
| `--symlinks <skip\|deref\|error>` | `skip` | Skip symlink entries with a warning (`skip`), store the symlink entry as a regular file containing the target path text (`deref`), or record an error (`error`). |
| `--dry-run` | Off | Print counts and diagnostics without writing a ZIP file. |
| `--strict` | Off | Treat warnings as failure (exit code `2`). |
| `--force` | Off | Overwrite an existing output file. |
| `--json` | Off | Print JSON output. |

### `winz check`

```text
winz check <TARGET> [OPTIONS]
```

`<TARGET>` accepts either a ZIP archive or a local directory.

| Option | Default | Description |
|---|---|---|
| `--encoding <utf8\|cp949>` | `utf8` | Target filename encoding to validate against. |
| `--strict` | Off | Treat warnings as failure (exit code `2`). |
| `--json` | Off | Print JSON output. |

### Excluded macOS metadata

Unless you pass `--keep-metadata`, `winz` excludes these entries. `winz` preserves Windows metadata files (`Thumbs.db` and `desktop.ini`) by default.

| Match rule | Excluded entries |
|---|---|
| Exact filename | `.DS_Store`, `.VolumeIcon.icns`, `.apdisk`, `Icon\r` (ends with carriage return `U+000D`). |
| Filename prefix | `._*` (AppleDouble). |
| Directory segment | `__MACOSX`, `.Spotlight-V100`, `.Trashes`, `.fseventsd`, `.TemporaryItems`. |

### Compatibility checks and severity

`winz` scans all entries and classifies compatibility checks into errors and warnings.

| Severity | Checked conditions |
|---|---|
| Error (exits with code `1`) | Windows forbidden characters (`<`, `>`, `:`, `"`, `\`, `\|`, `?`, `*`, control characters `0x00` to `0x1F`), Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1` to `COM9`, `LPT1` to `LPT9`, including names with extensions), trailing space or dot in any path segment, unsafe paths (leading `/`, `\`, `.` or `..` segments, empty segments, NUL bytes), NTFS case-insensitive collisions, duplicate paths after NFC normalization, undecodable source filenames, compression methods other than `Store` and `Deflate`, encrypted entries, characters that cannot be encoded in CP949, symlinks when `--symlinks error` is set, and in `check` mode: non-ASCII ZIP entries missing GPBF bit 11 (under `--encoding utf8`) and non-NFC filenames. |
| Warning (exits with code `2` with `--strict`) | Paths of 260 characters or longer (`MAX_PATH`), symlinks under `--symlinks skip`, and in `check` mode: macOS metadata entries and `0x7075` extra field mismatches. |

### Exit codes

| Code | Meaning |
|---|---|
| `0` | Command succeeded or compatibility check passed with no errors. |
| `1` | Compatibility error, I/O error, or execution failure occurred. |
| `2` | Warnings found with `--strict` enabled and no errors present. |
| `64` | Invalid CLI arguments or usage error. |

## Limitations

Version `0.1.0` has these limitations:

- `winz` does not create or convert encrypted ZIP archives. If an input archive contains an encrypted entry, `winz` fails with an error.
- `winz` does not read multi-disk ZIP archives.
- `winz` does not write single entries whose compressed or uncompressed size reaches `0xFFFF_FFFF` bytes (4 GiB minus 1 byte). Archives with 65,535 or more entries, or with a Central Directory offset or size reaching `0xFFFF_FFFF` bytes, write ZIP64 records in the Central Directory and EOCD.

## Development and design docs

Run formatting checks, lint, and tests from the repository root.

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Read these documents for architecture and repository conventions:

- [Architecture and CLI specification (Korean)](doc/architecture.md)
- [Repository development guide (Korean)](AGENTS.md)

## License

`winz` is licensed under the [MIT License](LICENSE).
