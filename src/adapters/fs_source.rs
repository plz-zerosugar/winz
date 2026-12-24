use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use walkdir::WalkDir;

use crate::adapters::zip_format::system_time_to_dos;
use crate::adapters::{AdapterError, ArchiveSource, EntryMetadata};
use crate::domain::entry::{CompressionMethod, EntryKind, RawEntry, RawPath};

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
        let excluded_canon = exclude_output.and_then(|path| fs::canonicalize(path).ok());
        let mut items = Vec::new();

        for input in inputs {
            let meta = fs::symlink_metadata(input)?;
            let file_type = meta.file_type();

            if file_type.is_symlink() || file_type.is_file() {
                if is_same_canonical_file(input, excluded_canon.as_deref()) {
                    continue;
                }
                let name = path_file_name_utf8(input)?;
                let kind = if file_type.is_symlink() {
                    let target = fs::read_link(input)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned());
                    EntryKind::Symlink { target }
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

                if !entry_type.is_dir()
                    && is_same_canonical_file(entry_path, excluded_canon.as_deref())
                {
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

                let (kind, compression, is_symlink) = if entry_type.is_symlink() {
                    let target = fs::read_link(entry_path)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned());
                    (
                        EntryKind::Symlink { target },
                        CompressionMethod::Deflate,
                        true,
                    )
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
        }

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
            let target_meta = fs::metadata(&item.disk_path)?;
            if !target_meta.is_file() {
                return Err(AdapterError::Io(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "cannot dereference non-file symlink '{}'",
                        item.disk_path.display()
                    ),
                )));
            }
        }

        let file = fs::File::open(&item.disk_path)?;
        Ok(Box::new(file))
    }

    fn entry_metadata(&self, source_index: usize) -> Option<EntryMetadata> {
        self.items.get(source_index).map(|item| item.metadata)
    }
}

fn is_same_canonical_file(path: &Path, excluded_canon: Option<&Path>) -> bool {
    let Some(excluded) = excluded_canon else {
        return false;
    };
    fs::canonicalize(path)
        .map(|canon| canon == excluded)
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
