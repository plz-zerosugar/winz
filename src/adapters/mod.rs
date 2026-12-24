pub mod codec;
pub mod fs_source;
pub mod zip_source;
pub mod zip_writer;

use std::fmt;

use crate::domain::entry::RawEntry;
use crate::domain::plan::ArchivePlan;

#[derive(Debug)]
pub enum AdapterError {
    NotImplemented(&'static str),
    Io(std::io::Error),
    InvalidPattern(String),
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented(feature) => write!(f, "not implemented yet: {feature}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::InvalidPattern(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for AdapterError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotImplemented(_) | Self::InvalidPattern(_) => None,
            Self::Io(err) => Some(err),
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
}

pub trait ArchiveWriter {
    fn write_plan(&self, plan: &ArchivePlan) -> Result<(), AdapterError>;
}
