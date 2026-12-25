pub mod codec;
pub mod fs_source;
pub mod zip_format;
pub mod zip_source;
pub mod zip_writer;

use std::fmt;
use std::io::Read;
use std::path::PathBuf;

use crate::domain::entry::RawEntry;
use crate::domain::plan::ArchivePlan;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryMetadata {
    pub dos_time: u16,
    pub dos_date: u16,
}

impl Default for EntryMetadata {
    fn default() -> Self {
        Self {
            dos_time: zip_format::DEFAULT_DOS_TIME,
            dos_date: zip_format::DEFAULT_DOS_DATE,
        }
    }
}

#[derive(Debug)]
pub enum AdapterError {
    Io(std::io::Error),
    InvalidArchive(String),
    OutputExists(PathBuf),
    InvalidPattern(String),
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::InvalidArchive(msg) => write!(f, "invalid ZIP archive: {msg}"),
            Self::OutputExists(path) => {
                write!(
                    f,
                    "output file already exists: {} (use --force to overwrite)",
                    path.display()
                )
            }
            Self::InvalidPattern(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for AdapterError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::InvalidArchive(_) | Self::OutputExists(_) | Self::InvalidPattern(_) => None,
        }
    }
}

impl From<std::io::Error> for AdapterError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

pub trait ArchiveSource {
    fn read_entries(&self) -> Result<Vec<RawEntry>, AdapterError>;

    fn open_entry(&self, source_index: usize) -> Result<Box<dyn Read + '_>, AdapterError>;

    fn entry_metadata(&self, source_index: usize) -> Option<EntryMetadata>;

    fn validate_plan(&self, _plan: &ArchivePlan) -> Result<(), AdapterError> {
        Ok(())
    }
}

pub trait ArchiveWriter {
    fn write_plan(
        &self,
        plan: &ArchivePlan,
        source: &dyn ArchiveSource,
    ) -> Result<(), AdapterError>;
}
