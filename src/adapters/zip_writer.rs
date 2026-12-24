use std::path::{Path, PathBuf};

use crate::adapters::{AdapterError, ArchiveWriter};
use crate::domain::plan::ArchivePlan;

#[derive(Debug, Clone)]
pub struct WinZipWriter {
    output: PathBuf,
    level: u8,
    force: bool,
}

impl WinZipWriter {
    pub fn new(output: PathBuf, level: u8, force: bool) -> Self {
        Self {
            output,
            level,
            force,
        }
    }

    pub fn output(&self) -> &Path {
        &self.output
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn force(&self) -> bool {
        self.force
    }
}

impl ArchiveWriter for WinZipWriter {
    fn write_plan(&self, _plan: &ArchivePlan) -> Result<(), AdapterError> {
        Err(AdapterError::NotImplemented("WinZipWriter::write_plan"))
    }
}
