use std::path::PathBuf;

use crate::adapters::{AdapterError, ArchiveSource};
use crate::domain::entry::RawEntry;

#[derive(Debug, Clone)]
pub struct FsSource {
    paths: Vec<PathBuf>,
}

impl FsSource {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self { paths }
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

impl ArchiveSource for FsSource {
    fn read_entries(&self) -> Result<Vec<RawEntry>, AdapterError> {
        Err(AdapterError::NotImplemented("FsSource::read_entries"))
    }
}
