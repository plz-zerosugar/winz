use std::fmt;

use crate::domain::path::NormalizedPath;
use crate::domain::policy::{SourceEncoding, TargetEncoding};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFilename {
    pub bytes: Vec<u8>,
    pub set_utf8_flag: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    Unencodable {
        encoding: TargetEncoding,
        detail: String,
    },
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unencodable { encoding, detail } => {
                write!(f, "path cannot be encoded as {encoding:?}: {detail}")
            }
        }
    }
}

impl std::error::Error for EncodeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    InvalidUtf8,
    InvalidCp949,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 => write!(f, "ZIP filename bytes are not valid UTF-8"),
            Self::InvalidCp949 => write!(f, "ZIP filename bytes are not valid CP949"),
        }
    }
}

impl std::error::Error for DecodeError {}

pub trait PathNormalizer {
    fn normalize(&self, input: &str) -> String;
}

pub trait FilenameEncoder {
    fn encode(
        &self,
        path: &NormalizedPath,
        encoding: TargetEncoding,
    ) -> Result<EncodedFilename, EncodeError>;
}

pub trait FilenameDecoder {
    fn decode(
        &self,
        raw_bytes: &[u8],
        utf8_flag: bool,
        source_encoding: SourceEncoding,
    ) -> Result<String, DecodeError>;
}

pub trait ExcludeMatcher {
    fn is_excluded(&self, path: &str) -> bool;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoExcludes;

impl ExcludeMatcher for NoExcludes {
    fn is_excluded(&self, _path: &str) -> bool {
        false
    }
}

pub struct DomainServices<'a> {
    pub normalizer: &'a dyn PathNormalizer,
    pub encoder: &'a dyn FilenameEncoder,
    pub decoder: &'a dyn FilenameDecoder,
    pub excludes: &'a dyn ExcludeMatcher,
}
