use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use walkdir::WalkDir;

use crate::adapters::zip_format::system_time_to_dos;
use crate::adapters::{AdapterError, ArchiveSource, EntryMetadata};
use crate::domain::entry::{CompressionMethod, EntryKind, RawEntry, RawPath};
use crate::domain::plan::ArchivePlan;

#[derive(Debug, Clone)]
struct FsItem {
    disk_path: PathBuf,
    rel_path: String,
    raw_entry: RawEntry,
    metadata: EntryMetadata,
    is_symlink: bool,
}

#[derive(Debug, Clone)]
pub struct FsSource {
    items: Vec<FsItem>,
}

impl FsSource {
    pub fn scan(inputs: &[PathBuf], exclude_output: Option<&Path>) -> Result<Self, AdapterError> {
        let excluded_canon = exclude_output.and_then(canonical_path_identity);
        let excluded_entry = exclude_output.and_then(entry_path_identity);
        let mut items = Vec::new();

        for input in inputs {
            let meta = fs::symlink_metadata(input)?;
            let file_type = meta.file_type();

            if file_type.is_symlink() || file_type.is_file() {
                if is_same_path_identity(input, excluded_canon.as_deref()) {
                    return Err(AdapterError::Io(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "input path '{}' cannot be the same as the output path",
                            input.display()
                        ),
                    )));
                }
                let name = path_file_name_utf8(input)?;
                let kind = if file_type.is_symlink() {
                    EntryKind::Symlink
                } else {
                    EntryKind::File
                };
                let metadata = meta
                    .modified()
                    .ok()
                    .map(system_time_to_dos)
                    .unwrap_or_default();

                items.push(FsItem {
                    disk_path: input.clone(),
                    rel_path: name.clone(),
                    raw_entry: RawEntry {
                        path: RawPath::Text(name),
                        kind,
                        compression: CompressionMethod::Deflate,
                        encrypted: false,
                    },
                    metadata,
                    is_symlink: file_type.is_symlink(),
                });
                continue;
            }

            if !file_type.is_dir() {
                return Err(AdapterError::Io(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unsupported filesystem entry: {}", input.display()),
                )));
            }

            scan_dir_into(input, excluded_entry.as_deref(), &mut items)?;
        }

        items.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        Ok(Self { items })
    }

    pub fn scan_directory(dir: &Path) -> Result<Self, AdapterError> {
        let mut items = Vec::new();
        scan_dir_into(dir, None, &mut items)?;
        items.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        Ok(Self { items })
    }
}

impl ArchiveSource for FsSource {
    fn read_entries(&self) -> Result<Vec<RawEntry>, AdapterError> {
        Ok(self.items.iter().map(|i| i.raw_entry.clone()).collect())
    }

    fn open_entry(&self, source_index: usize) -> Result<Box<dyn Read + '_>, AdapterError> {
        let item = self.items.get(source_index).ok_or_else(|| {
            AdapterError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                format!("source entry index {source_index} out of bounds"),
            ))
        })?;

        if item.is_symlink {
            validate_deref_symlink(&item.disk_path)?;
        }

        let file = fs::File::open(&item.disk_path)?;
        Ok(Box::new(file))
    }

    fn entry_metadata(&self, source_index: usize) -> Option<EntryMetadata> {
        self.items.get(source_index).map(|item| item.metadata)
    }

    fn validate_plan(&self, plan: &ArchivePlan) -> Result<(), AdapterError> {
        for entry in &plan.entries {
            let item = self.items.get(entry.source_index).ok_or_else(|| {
                AdapterError::Io(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("source entry index {} out of bounds", entry.source_index),
                ))
            })?;
            if item.is_symlink {
                validate_deref_symlink(&item.disk_path)?;
            }
        }
        Ok(())
    }
}

fn scan_dir_into(
    input: &Path,
    excluded_identity: Option<&Path>,
    items: &mut Vec<FsItem>,
) -> Result<(), AdapterError> {
    let root_prefix = match input.file_name() {
        Some(name) => Some(os_str_to_utf8(name, input)?),
        None => None,
    };

    for walked in WalkDir::new(input).follow_links(false) {
        let entry = walked.map_err(|err| {
            let io_err = err
                .into_io_error()
                .unwrap_or_else(|| io::Error::other("directory traversal failed"));
            AdapterError::Io(io_err)
        })?;

        let entry_path = entry.path();
        let entry_type = entry.file_type();

        if !entry_type.is_dir() && is_same_entry_identity(entry_path, excluded_identity) {
            continue;
        }

        let rel_suffix = entry_path.strip_prefix(input).map_err(|err| {
            AdapterError::Io(io::Error::other(format!(
                "failed to compute relative path for '{}': {err}",
                entry_path.display()
            )))
        })?;

        let rel_path = build_archive_rel_path(root_prefix.as_deref(), rel_suffix)?;
        if rel_path.is_empty() {
            continue;
        }

        let (kind, compression, is_symlink) = if entry.depth() == 0 {
            (EntryKind::Directory, CompressionMethod::Store, false)
        } else if entry_type.is_symlink() {
            (EntryKind::Symlink, CompressionMethod::Deflate, true)
        } else if entry_type.is_dir() {
            (EntryKind::Directory, CompressionMethod::Store, false)
        } else if entry_type.is_file() {
            (EntryKind::File, CompressionMethod::Deflate, false)
        } else {
            return Err(AdapterError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsupported filesystem entry: {}", entry_path.display()),
            )));
        };

        let metadata = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .map(system_time_to_dos)
            .unwrap_or_default();

        items.push(FsItem {
            disk_path: entry_path.to_path_buf(),
            rel_path: rel_path.clone(),
            raw_entry: RawEntry {
                path: RawPath::Text(rel_path),
                kind,
                compression,
                encrypted: false,
            },
            metadata,
            is_symlink,
        });
    }

    Ok(())
}

fn validate_deref_symlink(path: &Path) -> Result<(), AdapterError> {
    let target_meta = fs::metadata(path)?;
    if !target_meta.is_file() {
        return Err(AdapterError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("cannot dereference non-file symlink '{}'", path.display()),
        )));
    }
    Ok(())
}

fn entry_path_identity(path: &Path) -> Option<PathBuf> {
    let file_name = path.file_name()?;
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    fs::canonicalize(parent).ok().map(|p| p.join(file_name))
}

fn canonical_path_identity(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path)
        .ok()
        .or_else(|| entry_path_identity(path))
}

fn is_same_path_identity(path: &Path, excluded_identity: Option<&Path>) -> bool {
    let Some(excluded) = excluded_identity else {
        return false;
    };
    canonical_path_identity(path)
        .map(|canon| canon == excluded)
        .unwrap_or(false)
}

fn is_same_entry_identity(path: &Path, excluded_entry: Option<&Path>) -> bool {
    let Some(excluded) = excluded_entry else {
        return false;
    };
    entry_path_identity(path)
        .map(|entry_id| entry_id == excluded)
        .unwrap_or(false)
}

fn path_file_name_utf8(path: &Path) -> Result<String, AdapterError> {
    let Some(name) = path.file_name() else {
        return Err(AdapterError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path has no filename component: {}", path.display()),
        )));
    };
    os_str_to_utf8(name, path)
}

fn os_str_to_utf8(value: &std::ffi::OsStr, path: &Path) -> Result<String, AdapterError> {
    value.to_str().map(ToOwned::to_owned).ok_or_else(|| {
        AdapterError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("non-UTF-8 filename encountered: {}", path.display()),
        ))
    })
}

fn build_archive_rel_path(prefix: Option<&str>, suffix: &Path) -> Result<String, AdapterError> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(root) = prefix {
        parts.push(root.to_owned());
    }
    for component in suffix.components() {
        match component {
            Component::Normal(part) => parts.push(os_str_to_utf8(part, suffix)?),
            Component::CurDir => {}
            _ => {
                return Err(AdapterError::Io(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "unexpected relative path component in '{}'",
                        suffix.display()
                    ),
                )));
            }
        }
    }
    Ok(parts.join("/"))
}
