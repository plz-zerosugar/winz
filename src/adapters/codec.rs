use std::borrow::Cow;

use globset::{Glob, GlobSet, GlobSetBuilder};
use unicode_normalization::UnicodeNormalization;

use crate::adapters::AdapterError;
use crate::domain::path::NormalizedPath;
use crate::domain::policy::{SourceEncoding, TargetEncoding};
use crate::domain::ports::{
    DecodeError, EncodeError, EncodedFilename, ExcludeMatcher, FilenameDecoder, FilenameEncoder,
    PathNormalizer,
};

#[derive(Debug, Default, Clone, Copy)]
pub struct UnicodeNfcNormalizer;

impl PathNormalizer for UnicodeNfcNormalizer {
    fn normalize(&self, input: &str) -> String {
        input.nfc().collect()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsFilenameCodec;

impl FilenameEncoder for WindowsFilenameCodec {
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
            TargetEncoding::Cp949 => {
                let (encoded, _, had_errors) = encoding_rs::EUC_KR.encode(path.as_str());
                if had_errors {
                    let detail = match find_first_unencodable_cp949(path.as_str()) {
                        Some(ch) => format!(
                            "character '{ch}' (U+{:04X}) cannot be encoded in CP949",
                            ch as u32
                        ),
                        None => "contains characters that cannot be encoded in CP949".to_owned(),
                    };
                    return Err(EncodeError::Unencodable {
                        encoding: TargetEncoding::Cp949,
                        detail,
                    });
                }
                Ok(EncodedFilename {
                    bytes: encoded.into_owned(),
                    set_utf8_flag: false,
                })
            }
        }
    }
}

impl FilenameDecoder for WindowsFilenameCodec {
    fn decode(
        &self,
        raw_bytes: &[u8],
        utf8_flag: bool,
        source_encoding: SourceEncoding,
    ) -> Result<String, DecodeError> {
        if utf8_flag || source_encoding == SourceEncoding::Utf8 {
            return std::str::from_utf8(raw_bytes)
                .map(ToOwned::to_owned)
                .map_err(|_| DecodeError::InvalidUtf8);
        }

        match source_encoding {
            SourceEncoding::Cp949 => encoding_rs::EUC_KR
                .decode_without_bom_handling_and_without_replacement(raw_bytes)
                .map(Cow::into_owned)
                .ok_or(DecodeError::InvalidCp949),
            SourceEncoding::Auto => {
                if let Ok(valid) = std::str::from_utf8(raw_bytes) {
                    return Ok(valid.to_owned());
                }
                encoding_rs::EUC_KR
                    .decode_without_bom_handling_and_without_replacement(raw_bytes)
                    .map(Cow::into_owned)
                    .ok_or(DecodeError::InvalidCp949)
            }
            SourceEncoding::Utf8 => unreachable!(),
        }
    }
}

fn find_first_unencodable_cp949(input: &str) -> Option<char> {
    let mut buf = [0u8; 4];
    input.chars().find(|&ch| {
        let ch_str = ch.encode_utf8(&mut buf);
        let (_, _, had_errors) = encoding_rs::EUC_KR.encode(ch_str);
        had_errors
    })
}

#[derive(Debug, Clone)]
pub struct GlobExcludeMatcher {
    full_path_set: GlobSet,
    segment_set: GlobSet,
    is_empty: bool,
}

impl GlobExcludeMatcher {
    pub fn new(patterns: &[String]) -> Result<Self, AdapterError> {
        let mut full_builder = GlobSetBuilder::new();
        let mut segment_builder = GlobSetBuilder::new();

        for pattern in patterns {
            let nfc_pattern: String = pattern.nfc().collect();
            let glob = Glob::new(&nfc_pattern).map_err(|err| {
                AdapterError::InvalidPattern(format!("invalid exclude pattern '{pattern}': {err}"))
            })?;
            full_builder.add(glob.clone());
            if !nfc_pattern.contains('/') {
                segment_builder.add(glob);
            }
        }

        let full_path_set = full_builder
            .build()
            .map_err(|err| AdapterError::InvalidPattern(err.to_string()))?;
        let segment_set = segment_builder
            .build()
            .map_err(|err| AdapterError::InvalidPattern(err.to_string()))?;

        Ok(Self {
            full_path_set,
            segment_set,
            is_empty: patterns.is_empty(),
        })
    }
}

impl ExcludeMatcher for GlobExcludeMatcher {
    fn is_excluded(&self, path: &str) -> bool {
        if self.is_empty {
            return false;
        }
        if self.full_path_set.is_match(path) {
            return true;
        }
        path.split(['/', '\\'])
            .filter(|segment| !segment.is_empty())
            .any(|segment| self.segment_set.is_match(segment))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfc_normalizer_composes_hangul_nfd() {
        let nfd = "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}.txt";
        assert_eq!(UnicodeNfcNormalizer.normalize(nfd), "한글.txt");
    }

    #[test]
    fn codec_roundtrips_cp949_and_rejects_emoji() {
        let codec = WindowsFilenameCodec;
        let ok_path = NormalizedPath::parse("뷁_한글.txt").unwrap();
        let encoded = codec.encode(&ok_path, TargetEncoding::Cp949).unwrap();
        assert!(!encoded.set_utf8_flag);
        assert_ne!(encoded.bytes, ok_path.as_str().as_bytes());

        let decoded = codec
            .decode(&encoded.bytes, false, SourceEncoding::Cp949)
            .unwrap();
        assert_eq!(decoded, "뷁_한글.txt");

        let auto_decoded = codec
            .decode(&encoded.bytes, false, SourceEncoding::Auto)
            .unwrap();
        assert_eq!(auto_decoded, "뷁_한글.txt");

        let bad_path = NormalizedPath::parse("보고서_🚀.txt").unwrap();
        let err = codec.encode(&bad_path, TargetEncoding::Cp949).unwrap_err();
        assert!(matches!(err, EncodeError::Unencodable { .. }));
        assert!(err.to_string().contains('🚀'));
    }

    #[test]
    fn glob_exclude_matcher_handles_segments_paths_and_invalid_syntax() {
        let matcher = GlobExcludeMatcher::new(&["*.log".to_owned(), "build/*".to_owned()]).unwrap();
        assert!(matcher.is_excluded("app.log"));
        assert!(matcher.is_excluded("a/b/app.log"));
        assert!(matcher.is_excluded("build/out.o"));
        assert!(!matcher.is_excluded("src/main.rs"));

        assert!(GlobExcludeMatcher::new(&["[unclosed".to_owned()]).is_err());
    }
}
