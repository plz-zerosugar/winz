use std::path::{Path, PathBuf};

use crate::adapters::{AdapterError, ArchiveSource};
use crate::domain::entry::RawEntry;

#[derive(Debug, Clone)]
pub struct ZipSource {
    path: PathBuf,
}

impl ZipSource {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ArchiveSource for ZipSource {
    fn read_entries(&self) -> Result<Vec<RawEntry>, AdapterError> {
        Err(AdapterError::NotImplemented("ZipSource::read_entries"))
    }
}
