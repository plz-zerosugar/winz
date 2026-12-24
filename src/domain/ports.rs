use std::fmt;

use crate::domain::path::NormalizedPath;
use crate::domain::policy::TargetEncoding;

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
