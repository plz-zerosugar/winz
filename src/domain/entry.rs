#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEntry {
    pub path: RawPath,
    pub kind: EntryKind,
    pub compression: CompressionMethod,
    pub encrypted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawPath {
    Text(String),
    ZipBytes {
        raw_bytes: Vec<u8>,
        utf8_flag: bool,
        unicode_extra_path: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink { target: Option<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionMethod {
    Store,
    Deflate,
    Unsupported(u16),
}
