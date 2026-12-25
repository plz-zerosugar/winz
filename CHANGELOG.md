# Changelog

All notable changes to `winz` are documented in this file.

## [0.1.0] - 2026-12-26

### Added
- `winz pack` command to create Windows-compatible ZIP archives from local files and directories with NFC UTF-8 filenames (GPBF bit 11), optional CP949 encoding (`--encoding cp949`), Deflate/Store compression levels (`--level 0..9`), glob exclusions (`--exclude`), symlink policies (`--symlinks skip|deref|error`), `--dry-run`, `--strict`, `--force`, and `--json`.
- `winz fix` command to rebuild existing macOS ZIP archives (including Finder / `ditto` Data Descriptor archives), removing macOS metadata entries and stale `0x7075` Info-ZIP Unicode Path extra fields while preserving originals by default (`<stem>-win.zip`) or replacing safely via atomic temporary-file rename (`--force`).
- `winz check` command to inspect ZIP archives or local directories without modifying files, reporting errors and warnings with deterministic exit codes (`0`, `1`, `2`, `64`).
- Pure `std`-only domain validation engine checking Windows forbidden characters, reserved device names, trailing spaces or dots, Zip Slip and unsafe path syntax, NTFS case-insensitive collisions, post-NFC duplicate collisions, 260-character `MAX_PATH` warnings, unsupported compression methods, encrypted entries, and macOS metadata (`.DS_Store`, `__MACOSX/`, `._*`, `.Spotlight-V100/`, `.Trashes/`, `.fseventsd/`, `.TemporaryItems/`, `.VolumeIcon.icns`, `.apdisk`, `Icon\r`) while preserving `Thumbs.db` and `desktop.ini`.
- GitHub Actions CI verifying Linux and Windows builds plus real Windows NTFS extraction via PowerShell `Expand-Archive`, .NET `System.IO.Compression.ZipFile` (UTF-8 and CP949), and 7-Zip, alongside a local macOS real-`ditto` verification script (`scripts/verify_macos.sh`).
- English (`README.md`), Korean (`README.ko.md`), and Japanese (`README.ja.md`) documentation and MIT License (`LICENSE`).
