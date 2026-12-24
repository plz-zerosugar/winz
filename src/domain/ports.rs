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
    UnsupportedEncoding(TargetEncoding),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unencodable { encoding, detail } => {
                write!(f, "path cannot be encoded as {encoding:?}: {detail}")
            }
            Self::UnsupportedEncoding(encoding) => {
                write!(
                    f,
                    "target encoding {encoding:?} is not supported by this encoder"
                )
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

pub struct DomainServices<'a> {
    pub normalizer: &'a dyn PathNormalizer,
    pub encoder: &'a dyn FilenameEncoder,
    pub decoder: &'a dyn FilenameDecoder,
    pub excludes: Option<&'a dyn ExcludeMatcher>,
}

impl DomainServices<'static> {
    pub fn std_default() -> Self {
        Self {
            normalizer: &IdentityNormalizer,
            encoder: &Utf8OnlyEncoder,
            decoder: &Utf8OnlyDecoder,
            excludes: None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityNormalizer;

impl PathNormalizer for IdentityNormalizer {
    fn normalize(&self, input: &str) -> String {
        input.to_owned()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Utf8OnlyEncoder;

impl FilenameEncoder for Utf8OnlyEncoder {
    fn encode(
        &self,
        path: &NormalizedPath,
        encoding: TargetEncoding,
    ) -> Result<EncodedFilename, EncodeError> {
        match encoding {
            TargetEncoding::Utf8 => Ok(EncodedFilename {
                bytes: path.as_str().as_bytes().to_vec(),
                set_utf8_flag: true,
            }),
            TargetEncoding::Cp949 => Err(EncodeError::UnsupportedEncoding(TargetEncoding::Cp949)),
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Utf8OnlyDecoder;

impl FilenameDecoder for Utf8OnlyDecoder {
    fn decode(
        &self,
        raw_bytes: &[u8],
        utf8_flag: bool,
        source_encoding: SourceEncoding,
    ) -> Result<String, DecodeError> {
        if utf8_flag {
            return std::str::from_utf8(raw_bytes)
                .map(ToOwned::to_owned)
                .map_err(|_| DecodeError::InvalidUtf8);
        }

        match source_encoding {
            SourceEncoding::Cp949 => Err(DecodeError::InvalidCp949),
            SourceEncoding::Auto | SourceEncoding::Utf8 => std::str::from_utf8(raw_bytes)
                .map(ToOwned::to_owned)
                .map_err(|_| DecodeError::InvalidUtf8),
        }
    }
}
