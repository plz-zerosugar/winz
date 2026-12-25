use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crc32fast::Hasher;
use flate2::read::DeflateDecoder;

use crate::adapters::zip_format::{
    CDH_SIGNATURE, EOCD_SIGNATURE, EXTRA_ID_UNICODE_PATH, EXTRA_ID_ZIP64, GPBF_ENCRYPTED,
    GPBF_UTF8, HOST_OS_MACOS_DARWIN, HOST_OS_UNIX, LFH_SIGNATURE, METHOD_DEFLATE, METHOD_STORE,
    UNICODE_PATH_VERSION, ZIP64_EOCD_SIGNATURE, ZIP64_LOCATOR_SIGNATURE, ZIP64_U16_SENTINEL,
    ZIP64_U32_SENTINEL, read_u16_le, read_u32_le, read_u64_le,
};
use crate::adapters::{AdapterError, ArchiveSource, EntryMetadata};
use crate::domain::entry::{CompressionMethod, EntryKind, RawEntry, RawPath};

const EOCD_MIN_LEN: usize = 22;
const EOCD_MAX_COMMENT_LEN: usize = 65_535;
const ZIP64_LOCATOR_LEN: usize = 20;
const ZIP64_EOCD_MIN_LEN: usize = 56;
const CDH_FIXED_LEN: usize = 46;
const LFH_FIXED_LEN: usize = 30;

#[derive(Debug, Clone)]
struct ZipEntryRecord {
    raw_entry: RawEntry,
    metadata: EntryMetadata,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
}

#[derive(Debug, Clone)]
pub struct ZipSource {
    path: PathBuf,
    file_len: u64,
    entries: Vec<ZipEntryRecord>,
}

impl ZipSource {
    pub fn open(path: &Path) -> Result<Self, AdapterError> {
        let mut file = File::open(path)?;
        let file_len = file.metadata()?.len();
        if file_len < EOCD_MIN_LEN as u64 {
            return Err(AdapterError::InvalidArchive(
                "file is too small to be a ZIP archive".to_owned(),
            ));
        }

        let (eocd_offset, eocd_bytes) = find_eocd(&mut file, file_len)?;
        let disk_num = read_u16_le(&eocd_bytes[4..6]);
        let cd_disk = read_u16_le(&eocd_bytes[6..8]);
        let disk_entries = read_u16_le(&eocd_bytes[8..10]);
        let eocd_total_entries = read_u16_le(&eocd_bytes[10..12]);
        let eocd_cd_size = read_u32_le(&eocd_bytes[12..16]);
        let eocd_cd_offset = read_u32_le(&eocd_bytes[16..20]);

        let mut total_entries = u64::from(eocd_total_entries);
        let mut cd_size = u64::from(eocd_cd_size);
        let mut cd_offset = u64::from(eocd_cd_offset);
        let mut found_zip64_locator = false;
        let mut is_multi_disk = false;

        if eocd_offset >= ZIP64_LOCATOR_LEN as u64 {
            let mut locator = [0u8; ZIP64_LOCATOR_LEN];
            file.seek(SeekFrom::Start(eocd_offset - ZIP64_LOCATOR_LEN as u64))?;
            file.read_exact(&mut locator)?;
            if read_u32_le(&locator[0..4]) == ZIP64_LOCATOR_SIGNATURE {
                found_zip64_locator = true;
                let locator_disk = read_u32_le(&locator[4..8]);
                let zip64_eocd_offset = read_u64_le(&locator[8..16]);
                let total_disks = read_u32_le(&locator[16..20]);
                if zip64_eocd_offset
                    .checked_add(ZIP64_EOCD_MIN_LEN as u64)
                    .is_none_or(|end| end > file_len)
                {
                    return Err(AdapterError::InvalidArchive(
                        "ZIP64 EOCD offset is out of bounds".to_owned(),
                    ));
                }
                let mut z64 = [0u8; ZIP64_EOCD_MIN_LEN];
                file.seek(SeekFrom::Start(zip64_eocd_offset))?;
                file.read_exact(&mut z64)?;
                if read_u32_le(&z64[0..4]) != ZIP64_EOCD_SIGNATURE {
                    return Err(AdapterError::InvalidArchive(
                        "invalid ZIP64 EOCD signature".to_owned(),
                    ));
                }
                let z64_disk = read_u32_le(&z64[16..20]);
                let z64_cd_disk = read_u32_le(&z64[20..24]);
                let z64_disk_entries = read_u64_le(&z64[24..32]);
                total_entries = read_u64_le(&z64[32..40]);
                cd_size = read_u64_le(&z64[40..48]);
                cd_offset = read_u64_le(&z64[48..56]);
                is_multi_disk = locator_disk != 0
                    || total_disks > 1
                    || z64_disk != 0
                    || z64_cd_disk != 0
                    || z64_disk_entries != total_entries;
            }
        }

        if !found_zip64_locator {
            if disk_num != 0 || cd_disk != 0 || disk_entries != eocd_total_entries {
                is_multi_disk = true;
            } else if eocd_total_entries == ZIP64_U16_SENTINEL
                || eocd_cd_size == ZIP64_U32_SENTINEL
                || eocd_cd_offset == ZIP64_U32_SENTINEL
            {
                return Err(AdapterError::InvalidArchive(
                    "ZIP64 sentinel present without ZIP64 EOCD locator".to_owned(),
                ));
            }
        }

        if is_multi_disk {
            return Err(AdapterError::InvalidArchive(
                "multi-disk ZIP archives are not supported".to_owned(),
            ));
        }

        if cd_offset
            .checked_add(cd_size)
            .is_none_or(|end| end > file_len)
        {
            return Err(AdapterError::InvalidArchive(
                "Central Directory range exceeds archive size".to_owned(),
            ));
        }

        let cd_size_usize = usize::try_from(cd_size).map_err(|_| {
            AdapterError::InvalidArchive("Central Directory is too large".to_owned())
        })?;
        let mut cd_buf = vec![0u8; cd_size_usize];
        file.seek(SeekFrom::Start(cd_offset))?;
        file.read_exact(&mut cd_buf)?;

        let entries = parse_central_directory(&cd_buf, total_entries)?;
        Ok(Self {
            path: path.to_path_buf(),
            file_len,
            entries,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ArchiveSource for ZipSource {
    fn read_entries(&self) -> Result<Vec<RawEntry>, AdapterError> {
        Ok(self.entries.iter().map(|e| e.raw_entry.clone()).collect())
    }

    fn open_entry(&self, source_index: usize) -> Result<Box<dyn Read + '_>, AdapterError> {
        let record = self.entries.get(source_index).ok_or_else(|| {
            AdapterError::InvalidArchive(format!("ZIP entry index {source_index} out of bounds"))
        })?;

        if record.raw_entry.encrypted {
            return Err(AdapterError::InvalidArchive(
                "cannot read encrypted ZIP entry".to_owned(),
            ));
        }

        let mut file = File::open(&self.path)?;
        if record
            .local_header_offset
            .checked_add(LFH_FIXED_LEN as u64)
            .is_none_or(|end| end > self.file_len)
        {
            return Err(AdapterError::InvalidArchive(
                "Local File Header offset is out of bounds".to_owned(),
            ));
        }

        file.seek(SeekFrom::Start(record.local_header_offset))?;
        let mut lfh = [0u8; LFH_FIXED_LEN];
        file.read_exact(&mut lfh)?;
        if read_u32_le(&lfh[0..4]) != LFH_SIGNATURE {
            return Err(AdapterError::InvalidArchive(
                "invalid Local File Header signature".to_owned(),
            ));
        }

        let local_name_len = u64::from(read_u16_le(&lfh[26..28]));
        let local_extra_len = u64::from(read_u16_le(&lfh[28..30]));
        let data_offset = record
            .local_header_offset
            .checked_add(LFH_FIXED_LEN as u64)
            .and_then(|v| v.checked_add(local_name_len))
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or_else(|| {
                AdapterError::InvalidArchive("Local File Header size overflow".to_owned())
            })?;

        if data_offset
            .checked_add(record.compressed_size)
            .is_none_or(|end| end > self.file_len)
        {
            return Err(AdapterError::InvalidArchive(
                "compressed entry payload exceeds archive size".to_owned(),
            ));
        }

        file.seek(SeekFrom::Start(data_offset))?;
        let limited = file.take(record.compressed_size);

        match record.raw_entry.compression {
            CompressionMethod::Store => Ok(Box::new(Crc32VerifyReader::new(
                limited,
                record.crc32,
                record.uncompressed_size,
            ))),
            CompressionMethod::Deflate => Ok(Box::new(Crc32VerifyReader::new(
                DeflateDecoder::new(limited),
                record.crc32,
                record.uncompressed_size,
            ))),
            CompressionMethod::Unsupported(id) => Err(AdapterError::InvalidArchive(format!(
                "unsupported ZIP compression method ({id})"
            ))),
        }
    }

    fn entry_metadata(&self, source_index: usize) -> Option<EntryMetadata> {
        self.entries.get(source_index).map(|entry| entry.metadata)
    }
}

fn find_eocd(file: &mut File, file_len: u64) -> Result<(u64, [u8; EOCD_MIN_LEN]), AdapterError> {
    let window_size = file_len.min((EOCD_MIN_LEN + EOCD_MAX_COMMENT_LEN) as u64) as usize;
    let window_start = file_len - window_size as u64;
    let mut tail = vec![0u8; window_size];
    file.seek(SeekFrom::Start(window_start))?;
    file.read_exact(&mut tail)?;

    for pos in (0..=tail.len() - EOCD_MIN_LEN).rev() {
        if read_u32_le(&tail[pos..pos + 4]) == EOCD_SIGNATURE {
            let comment_len = usize::from(read_u16_le(&tail[pos + 20..pos + 22]));
            if pos + EOCD_MIN_LEN + comment_len == tail.len() {
                let mut eocd = [0u8; EOCD_MIN_LEN];
                eocd.copy_from_slice(&tail[pos..pos + EOCD_MIN_LEN]);
                return Ok((window_start + pos as u64, eocd));
            }
        }
    }

    Err(AdapterError::InvalidArchive(
        "End of Central Directory (EOCD) record not found".to_owned(),
    ))
}

struct Zip64HeaderFields {
    uncompressed_size: u64,
    compressed_size: u64,
    local_header_offset: u64,
}

fn parse_central_directory(
    cd: &[u8],
    expected_entries: u64,
) -> Result<Vec<ZipEntryRecord>, AdapterError> {
    let mut entries = Vec::new();
    let mut pos = 0usize;

    for idx in 0..expected_entries {
        if pos + CDH_FIXED_LEN > cd.len() {
            return Err(AdapterError::InvalidArchive(format!(
                "Central Directory truncated before entry {idx}"
            )));
        }

        let header = &cd[pos..pos + CDH_FIXED_LEN];
        if read_u32_le(&header[0..4]) != CDH_SIGNATURE {
            return Err(AdapterError::InvalidArchive(format!(
                "invalid Central Directory header signature at entry {idx}"
            )));
        }

        let version_made_by = read_u16_le(&header[4..6]);
        let gpbf = read_u16_le(&header[8..10]);
        let method_raw = read_u16_le(&header[10..12]);
        let dos_time = read_u16_le(&header[12..14]);
        let dos_date = read_u16_le(&header[14..16]);
        let crc32 = read_u32_le(&header[16..20]);
        let comp32 = read_u32_le(&header[20..24]);
        let uncomp32 = read_u32_le(&header[24..28]);
        let name_len = usize::from(read_u16_le(&header[28..30]));
        let extra_len = usize::from(read_u16_le(&header[30..32]));
        let comment_len = usize::from(read_u16_le(&header[32..34]));
        let external_attr = read_u32_le(&header[38..42]);
        let offset32 = read_u32_le(&header[42..46]);

        let name_start = pos + CDH_FIXED_LEN;
        let extra_start = name_start + name_len;
        let comment_start = extra_start + extra_len;
        let next_pos = comment_start + comment_len;
        if next_pos > cd.len() {
            return Err(AdapterError::InvalidArchive(format!(
                "Central Directory variable fields truncated at entry {idx}"
            )));
        }

        let raw_bytes = cd[name_start..extra_start].to_vec();
        let extra = &cd[extra_start..comment_start];

        let mut fields = Zip64HeaderFields {
            uncompressed_size: u64::from(uncomp32),
            compressed_size: u64::from(comp32),
            local_header_offset: u64::from(offset32),
        };
        let unicode_extra_path = parse_extra_fields(extra, &raw_bytes, &mut fields)?;

        let compression = match method_raw {
            METHOD_STORE => CompressionMethod::Store,
            METHOD_DEFLATE => CompressionMethod::Deflate,
            other => CompressionMethod::Unsupported(other),
        };

        let host_os = version_made_by >> 8;
        let is_unix_host = matches!(host_os, HOST_OS_UNIX | HOST_OS_MACOS_DARWIN);
        let unix_file_type = (external_attr >> 16) & 0o170_000;
        let kind = if is_unix_host && unix_file_type == 0o120_000 {
            EntryKind::Symlink
        } else if raw_bytes.ends_with(b"/")
            || (external_attr & 0x10) != 0
            || (is_unix_host && unix_file_type == 0o040_000)
        {
            EntryKind::Directory
        } else {
            EntryKind::File
        };

        entries.push(ZipEntryRecord {
            raw_entry: RawEntry {
                path: RawPath::ZipBytes {
                    raw_bytes,
                    utf8_flag: (gpbf & GPBF_UTF8) != 0,
                    unicode_extra_path,
                },
                kind,
                compression,
                encrypted: (gpbf & GPBF_ENCRYPTED) != 0,
            },
            metadata: EntryMetadata { dos_time, dos_date },
            crc32,
            compressed_size: fields.compressed_size,
            uncompressed_size: fields.uncompressed_size,
            local_header_offset: fields.local_header_offset,
        });

        pos = next_pos;
    }

    Ok(entries)
}

fn parse_extra_fields(
    extra: &[u8],
    raw_name: &[u8],
    fields: &mut Zip64HeaderFields,
) -> Result<Option<String>, AdapterError> {
    let sentinel = u64::from(ZIP64_U32_SENTINEL);
    let need_uncomp64 = fields.uncompressed_size == sentinel;
    let need_comp64 = fields.compressed_size == sentinel;
    let need_offset64 = fields.local_header_offset == sentinel;
    let needs_zip64 = need_uncomp64 || need_comp64 || need_offset64;
    let mut found_zip64 = false;
    let mut unicode_extra_path = None;

    let mut cursor = 0usize;
    while cursor + 4 <= extra.len() {
        let header_id = read_u16_le(&extra[cursor..cursor + 2]);
        let data_len = usize::from(read_u16_le(&extra[cursor + 2..cursor + 4]));
        let data_start = cursor + 4;
        let data_end = data_start + data_len;
        if data_end > extra.len() {
            return Err(AdapterError::InvalidArchive(
                "truncated ZIP extra field".to_owned(),
            ));
        }
        let data = &extra[data_start..data_end];

        match header_id {
            EXTRA_ID_ZIP64 => {
                found_zip64 = true;
                let mut zpos = 0usize;
                if need_uncomp64 {
                    if zpos + 8 > data.len() {
                        return Err(AdapterError::InvalidArchive(
                            "truncated ZIP64 uncompressed size".to_owned(),
                        ));
                    }
                    fields.uncompressed_size = read_u64_le(&data[zpos..zpos + 8]);
                    zpos += 8;
                }
                if need_comp64 {
                    if zpos + 8 > data.len() {
                        return Err(AdapterError::InvalidArchive(
                            "truncated ZIP64 compressed size".to_owned(),
                        ));
                    }
                    fields.compressed_size = read_u64_le(&data[zpos..zpos + 8]);
                    zpos += 8;
                }
                if need_offset64 {
                    if zpos + 8 > data.len() {
                        return Err(AdapterError::InvalidArchive(
                            "truncated ZIP64 local header offset".to_owned(),
                        ));
                    }
                    fields.local_header_offset = read_u64_le(&data[zpos..zpos + 8]);
                }
            }
            EXTRA_ID_UNICODE_PATH => {
                if data.len() >= 5
                    && data[0] == UNICODE_PATH_VERSION
                    && read_u32_le(&data[1..5]) == crc32fast::hash(raw_name)
                    && let Ok(text) = std::str::from_utf8(&data[5..])
                {
                    unicode_extra_path = Some(text.to_owned());
                }
            }
            _ => {}
        }

        cursor = data_end;
    }

    if needs_zip64 && !found_zip64 {
        return Err(AdapterError::InvalidArchive(
            "CDH contains ZIP64 sentinel without 0x0001 ZIP64 extra field".to_owned(),
        ));
    }

    Ok(unicode_extra_path)
}

struct Crc32VerifyReader<R> {
    inner: R,
    hasher: Hasher,
    expected_crc: u32,
    expected_size: u64,
    bytes_read: u64,
    verified: bool,
}

impl<R> Crc32VerifyReader<R> {
    fn new(inner: R, expected_crc: u32, expected_size: u64) -> Self {
        Self {
            inner,
            hasher: Hasher::new(),
            expected_crc,
            expected_size,
            bytes_read: 0,
            verified: false,
        }
    }
}

impl<R: Read> Read for Crc32VerifyReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        let n = self.inner.read(buf)?;
        if n > 0 {
            self.hasher.update(&buf[..n]);
            self.bytes_read += n as u64;
            if self.bytes_read > self.expected_size {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "ZIP entry exceeded declared uncompressed size ({} bytes)",
                        self.expected_size
                    ),
                ));
            }
            return Ok(n);
        }

        if !self.verified {
            self.verified = true;
            if self.bytes_read != self.expected_size {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "ZIP entry size mismatch: expected {} bytes, got {}",
                        self.expected_size, self.bytes_read
                    ),
                ));
            }
            let actual_crc = self.hasher.clone().finalize();
            if actual_crc != self.expected_crc {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "ZIP entry CRC32 mismatch: expected 0x{:08x}, got 0x{:08x}",
                        self.expected_crc, actual_crc
                    ),
                ));
            }
        }

        Ok(0)
    }
}
