use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crc32fast::Hasher;
use flate2::Compression;
use flate2::write::DeflateEncoder;

use crate::adapters::zip_format::{
    CDH_SIGNATURE, EOCD_SIGNATURE, EXTRA_ID_ZIP64, GPBF_UTF8, LFH_SIGNATURE, METHOD_DEFLATE,
    METHOD_STORE, ZIP64_EOCD_SIGNATURE, ZIP64_LOCATOR_SIGNATURE, ZIP64_U16_SENTINEL,
    ZIP64_U32_SENTINEL,
};
use crate::adapters::{AdapterError, ArchiveSource, ArchiveWriter, EntryMetadata};
use crate::domain::entry::EntryKind;
use crate::domain::plan::{ArchivePlan, PlannedEntry};

const VERSION_MADE_BY_UNIX_20: u16 = 0x0314;
const VERSION_MADE_BY_UNIX_45: u16 = 0x032D;
const VERSION_NEEDED_20: u16 = 20;
const VERSION_NEEDED_45: u16 = 45;
const EXT_ATTR_DIR: u32 = (0o040_755u32 << 16) | 0x10;
const EXT_ATTR_FILE: u32 = (0o100_644u32 << 16) | 0x20;
const STREAM_BUF_SIZE: usize = 32 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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
    fn write_plan(
        &self,
        plan: &ArchivePlan,
        source: &dyn ArchiveSource,
    ) -> Result<(), AdapterError> {
        if !self.force && self.output.exists() {
            return Err(AdapterError::OutputExists(self.output.clone()));
        }

        let parent_dir = match self.output.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };

        let (temp_file, mut temp_guard) = create_sibling_temp_file(parent_dir)?;
        let mut writer = BufWriter::new(temp_file);
        let mut records = Vec::with_capacity(plan.entries.len());

        for entry in &plan.entries {
            let record = write_single_entry(&mut writer, entry, source, self.level)?;
            records.push(record);
        }

        write_central_directory_and_eocd(&mut writer, &records)?;
        writer.flush()?;

        let file = writer.into_inner().map_err(|err| err.into_error())?;
        file.sync_all()?;
        drop(file);

        fs::rename(&temp_guard.path, &self.output)?;
        temp_guard.disarm();
        Ok(())
    }
}

struct CentralDirRecord {
    name_bytes: Vec<u8>,
    gpbf: u16,
    method: u16,
    metadata: EntryMetadata,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
    external_attr: u32,
}

struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn create_sibling_temp_file(parent_dir: &Path) -> Result<(File, TempFileGuard), AdapterError> {
    let pid = std::process::id();
    for _ in 0..100 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = parent_dir.join(format!(".winz-tmp-{pid}-{seq}.zip"));
        match OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                return Ok((file, TempFileGuard { path, active: true }));
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(AdapterError::Io(err)),
        }
    }
    Err(AdapterError::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "failed to allocate a unique temporary ZIP file",
    )))
}

fn write_single_entry<W: Write + Seek>(
    writer: &mut W,
    entry: &PlannedEntry,
    source: &dyn ArchiveSource,
    level: u8,
) -> Result<CentralDirRecord, AdapterError> {
    let is_dir = matches!(entry.kind, EntryKind::Directory);
    let mut name_bytes = entry.encoded.bytes.clone();
    if is_dir && !name_bytes.ends_with(b"/") {
        name_bytes.push(b'/');
    }
    let name_len = u16::try_from(name_bytes.len()).map_err(|_| {
        AdapterError::InvalidArchive(format!(
            "encoded filename exceeds ZIP 65535-byte limit: '{}'",
            entry.path
        ))
    })?;

    let gpbf = if entry.encoded.set_utf8_flag {
        GPBF_UTF8
    } else {
        0
    };
    let metadata = source
        .entry_metadata(entry.source_index)
        .unwrap_or_default();
    let local_header_offset = writer.stream_position()?;

    if is_dir {
        write_lfh(
            writer,
            VERSION_NEEDED_20,
            gpbf,
            METHOD_STORE,
            metadata,
            0,
            0,
            0,
            name_len,
            &name_bytes,
        )?;
        return Ok(CentralDirRecord {
            name_bytes,
            gpbf,
            method: METHOD_STORE,
            metadata,
            crc32: 0,
            compressed_size: 0,
            uncompressed_size: 0,
            local_header_offset,
            external_attr: EXT_ATTR_DIR,
        });
    }

    let mut reader = source.open_entry(entry.source_index)?;
    let mut buf = [0u8; STREAM_BUF_SIZE];
    let first_n = read_first_chunk(&mut reader, &mut buf)?;

    if first_n == 0 {
        write_lfh(
            writer,
            VERSION_NEEDED_20,
            gpbf,
            METHOD_STORE,
            metadata,
            0,
            0,
            0,
            name_len,
            &name_bytes,
        )?;
        return Ok(CentralDirRecord {
            name_bytes,
            gpbf,
            method: METHOD_STORE,
            metadata,
            crc32: 0,
            compressed_size: 0,
            uncompressed_size: 0,
            local_header_offset,
            external_attr: EXT_ATTR_FILE,
        });
    }

    let method = if level == 0 {
        METHOD_STORE
    } else {
        METHOD_DEFLATE
    };

    write_lfh(
        writer,
        VERSION_NEEDED_20,
        gpbf,
        method,
        metadata,
        0,
        0,
        0,
        name_len,
        &name_bytes,
    )?;

    let data_start = writer.stream_position()?;
    let mut hasher = Hasher::new();
    let mut uncompressed_size = 0u64;

    if method == METHOD_STORE {
        writer.write_all(&buf[..first_n])?;
        hasher.update(&buf[..first_n]);
        uncompressed_size += first_n as u64;

        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            uncompressed_size += n as u64;
        }
    } else {
        let mut encoder = DeflateEncoder::new(&mut *writer, Compression::new(u32::from(level)));
        encoder.write_all(&buf[..first_n])?;
        hasher.update(&buf[..first_n]);
        uncompressed_size += first_n as u64;

        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            encoder.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            uncompressed_size += n as u64;
        }
        encoder.finish()?;
    }

    let data_end = writer.stream_position()?;
    let compressed_size = data_end - data_start;
    let crc32 = hasher.finalize();

    if compressed_size >= u64::from(ZIP64_U32_SENTINEL)
        || uncompressed_size >= u64::from(ZIP64_U32_SENTINEL)
    {
        return Err(AdapterError::Io(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "single entry '{}' exceeds 4 GiB standard local header limit",
                entry.path
            ),
        )));
    }

    writer.seek(SeekFrom::Start(local_header_offset + 14))?;
    writer.write_all(&crc32.to_le_bytes())?;
    writer.write_all(&(compressed_size as u32).to_le_bytes())?;
    writer.write_all(&(uncompressed_size as u32).to_le_bytes())?;
    writer.seek(SeekFrom::Start(data_end))?;

    Ok(CentralDirRecord {
        name_bytes,
        gpbf,
        method,
        metadata,
        crc32,
        compressed_size,
        uncompressed_size,
        local_header_offset,
        external_attr: EXT_ATTR_FILE,
    })
}

fn read_first_chunk(reader: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match reader.read(buf) {
            Ok(n) => return Ok(n),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_lfh<W: Write>(
    writer: &mut W,
    version_needed: u16,
    gpbf: u16,
    method: u16,
    metadata: EntryMetadata,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    name_len: u16,
    name_bytes: &[u8],
) -> io::Result<()> {
    writer.write_all(&LFH_SIGNATURE.to_le_bytes())?;
    writer.write_all(&version_needed.to_le_bytes())?;
    writer.write_all(&gpbf.to_le_bytes())?;
    writer.write_all(&method.to_le_bytes())?;
    writer.write_all(&metadata.dos_time.to_le_bytes())?;
    writer.write_all(&metadata.dos_date.to_le_bytes())?;
    writer.write_all(&crc32.to_le_bytes())?;
    writer.write_all(&compressed_size.to_le_bytes())?;
    writer.write_all(&uncompressed_size.to_le_bytes())?;
    writer.write_all(&name_len.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // extra field length = 0
    writer.write_all(name_bytes)?;
    Ok(())
}

fn write_central_directory_and_eocd<W: Write + Seek>(
    writer: &mut W,
    records: &[CentralDirRecord],
) -> io::Result<()> {
    let cd_offset = writer.stream_position()?;

    for rec in records {
        let need_uncomp64 = rec.uncompressed_size >= u64::from(ZIP64_U32_SENTINEL);
        let need_comp64 = rec.compressed_size >= u64::from(ZIP64_U32_SENTINEL);
        let need_offset64 = rec.local_header_offset >= u64::from(ZIP64_U32_SENTINEL);
        let needs_zip64 = need_uncomp64 || need_comp64 || need_offset64;

        let mut zip64_extra = Vec::new();
        if needs_zip64 {
            let mut payload = Vec::new();
            if need_uncomp64 {
                payload.extend_from_slice(&rec.uncompressed_size.to_le_bytes());
            }
            if need_comp64 {
                payload.extend_from_slice(&rec.compressed_size.to_le_bytes());
            }
            if need_offset64 {
                payload.extend_from_slice(&rec.local_header_offset.to_le_bytes());
            }
            zip64_extra.extend_from_slice(&EXTRA_ID_ZIP64.to_le_bytes());
            zip64_extra.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            zip64_extra.extend_from_slice(&payload);
        }

        let version_made_by = if needs_zip64 {
            VERSION_MADE_BY_UNIX_45
        } else {
            VERSION_MADE_BY_UNIX_20
        };
        let version_needed = if needs_zip64 {
            VERSION_NEEDED_45
        } else {
            VERSION_NEEDED_20
        };

        let comp32 = if need_comp64 {
            ZIP64_U32_SENTINEL
        } else {
            rec.compressed_size as u32
        };
        let uncomp32 = if need_uncomp64 {
            ZIP64_U32_SENTINEL
        } else {
            rec.uncompressed_size as u32
        };
        let offset32 = if need_offset64 {
            ZIP64_U32_SENTINEL
        } else {
            rec.local_header_offset as u32
        };

        writer.write_all(&CDH_SIGNATURE.to_le_bytes())?;
        writer.write_all(&version_made_by.to_le_bytes())?;
        writer.write_all(&version_needed.to_le_bytes())?;
        writer.write_all(&rec.gpbf.to_le_bytes())?;
        writer.write_all(&rec.method.to_le_bytes())?;
        writer.write_all(&rec.metadata.dos_time.to_le_bytes())?;
        writer.write_all(&rec.metadata.dos_date.to_le_bytes())?;
        writer.write_all(&rec.crc32.to_le_bytes())?;
        writer.write_all(&comp32.to_le_bytes())?;
        writer.write_all(&uncomp32.to_le_bytes())?;
        writer.write_all(&(rec.name_bytes.len() as u16).to_le_bytes())?;
        writer.write_all(&(zip64_extra.len() as u16).to_le_bytes())?;
        writer.write_all(&0u16.to_le_bytes())?; // comment len
        writer.write_all(&0u16.to_le_bytes())?; // disk start
        writer.write_all(&0u16.to_le_bytes())?; // internal attr
        writer.write_all(&rec.external_attr.to_le_bytes())?;
        writer.write_all(&offset32.to_le_bytes())?;
        writer.write_all(&rec.name_bytes)?;
        writer.write_all(&zip64_extra)?;
    }

    let cd_end = writer.stream_position()?;
    let cd_size = cd_end - cd_offset;
    let entry_count = records.len() as u64;

    let needs_zip64_eocd = entry_count >= u64::from(ZIP64_U16_SENTINEL)
        || cd_size >= u64::from(ZIP64_U32_SENTINEL)
        || cd_offset >= u64::from(ZIP64_U32_SENTINEL);

    if needs_zip64_eocd {
        let zip64_eocd_offset = writer.stream_position()?;
        writer.write_all(&ZIP64_EOCD_SIGNATURE.to_le_bytes())?;
        writer.write_all(&44u64.to_le_bytes())?;
        writer.write_all(&VERSION_MADE_BY_UNIX_45.to_le_bytes())?;
        writer.write_all(&VERSION_NEEDED_45.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?; // disk num
        writer.write_all(&0u32.to_le_bytes())?; // cd disk
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&cd_size.to_le_bytes())?;
        writer.write_all(&cd_offset.to_le_bytes())?;

        writer.write_all(&ZIP64_LOCATOR_SIGNATURE.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?;
        writer.write_all(&zip64_eocd_offset.to_le_bytes())?;
        writer.write_all(&1u32.to_le_bytes())?;
    }

    let eocd_entries = entry_count.min(u64::from(ZIP64_U16_SENTINEL)) as u16;
    let eocd_cd_size = cd_size.min(u64::from(ZIP64_U32_SENTINEL)) as u32;
    let eocd_cd_offset = cd_offset.min(u64::from(ZIP64_U32_SENTINEL)) as u32;

    writer.write_all(&EOCD_SIGNATURE.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // disk num
    writer.write_all(&0u16.to_le_bytes())?; // cd disk
    writer.write_all(&eocd_entries.to_le_bytes())?;
    writer.write_all(&eocd_entries.to_le_bytes())?;
    writer.write_all(&eocd_cd_size.to_le_bytes())?;
    writer.write_all(&eocd_cd_offset.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // comment len
    Ok(())
}
