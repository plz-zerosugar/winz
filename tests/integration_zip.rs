use std::fs;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use winz::adapters::ArchiveSource;
use winz::adapters::zip_format::{
    CDH_SIGNATURE, EOCD_SIGNATURE, EXTRA_ID_UNICODE_PATH, GPBF_DATA_DESCRIPTOR, GPBF_ENCRYPTED,
    GPBF_UTF8, HOST_OS_MACOS_DARWIN, LFH_SIGNATURE, METHOD_STORE, UNICODE_PATH_VERSION,
    ZIP64_U16_SENTINEL, ZIP64_U32_SENTINEL, read_u16_le, read_u32_le,
};
use winz::adapters::zip_source::ZipSource;
use winz::cli::{EXIT_ERROR, EXIT_OK, EXIT_STRICT_WARNING, parse_args, run};
use winz::domain::entry::{EntryKind, RawPath};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("winz-it-{}-{}-{}", std::process::id(), seq, label));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_cli<I, S>(args: I) -> (u8, String, String)
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let cmd = parse_args(args).expect("CLI arguments should parse");
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run(cmd, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8(stdout).expect("stdout UTF-8"),
        String::from_utf8(stderr).expect("stderr UTF-8"),
    )
}

#[derive(Debug)]
struct RawZipEntryHeader {
    lfh_gpbf: u16,
    cdh_gpbf: u16,
    method: u16,
    lfh_name_bytes: Vec<u8>,
    cdh_name_bytes: Vec<u8>,
    lfh_extra_ids: Vec<u16>,
    cdh_extra_ids: Vec<u16>,
}

fn inspect_raw_zip(path: &Path) -> Vec<RawZipEntryHeader> {
    let data = fs::read(path).expect("read ZIP file");
    assert!(data.len() >= 22, "ZIP too small");

    let eocd_pos = (0..=data.len() - 22)
        .rev()
        .find(|&pos| {
            read_u32_le(&data[pos..pos + 4]) == EOCD_SIGNATURE
                && pos + 22 + usize::from(read_u16_le(&data[pos + 20..pos + 22])) == data.len()
        })
        .expect("EOCD not found");

    let total_entries = usize::from(read_u16_le(&data[eocd_pos + 10..eocd_pos + 12]));
    let cd_offset = read_u32_le(&data[eocd_pos + 16..eocd_pos + 20]) as usize;

    let mut pos = cd_offset;
    let mut out = Vec::with_capacity(total_entries);
    for _ in 0..total_entries {
        assert_eq!(read_u32_le(&data[pos..pos + 4]), CDH_SIGNATURE);
        let cdh_gpbf = read_u16_le(&data[pos + 8..pos + 10]);
        let method = read_u16_le(&data[pos + 10..pos + 12]);
        let name_len = usize::from(read_u16_le(&data[pos + 28..pos + 30]));
        let extra_len = usize::from(read_u16_le(&data[pos + 30..pos + 32]));
        let comment_len = usize::from(read_u16_le(&data[pos + 32..pos + 34]));
        let lfh_offset = read_u32_le(&data[pos + 42..pos + 46]) as usize;

        let cdh_name_bytes = data[pos + 46..pos + 46 + name_len].to_vec();
        let cdh_extra = &data[pos + 46 + name_len..pos + 46 + name_len + extra_len];
        let cdh_extra_ids = parse_extra_ids(cdh_extra);

        assert_eq!(
            read_u32_le(&data[lfh_offset..lfh_offset + 4]),
            LFH_SIGNATURE
        );
        let lfh_gpbf = read_u16_le(&data[lfh_offset + 6..lfh_offset + 8]);
        let lfh_name_len = usize::from(read_u16_le(&data[lfh_offset + 26..lfh_offset + 28]));
        let lfh_extra_len = usize::from(read_u16_le(&data[lfh_offset + 28..lfh_offset + 30]));
        let lfh_name_bytes = data[lfh_offset + 30..lfh_offset + 30 + lfh_name_len].to_vec();
        let lfh_extra =
            &data[lfh_offset + 30 + lfh_name_len..lfh_offset + 30 + lfh_name_len + lfh_extra_len];
        let lfh_extra_ids = parse_extra_ids(lfh_extra);

        out.push(RawZipEntryHeader {
            lfh_gpbf,
            cdh_gpbf,
            method,
            lfh_name_bytes,
            cdh_name_bytes,
            lfh_extra_ids,
            cdh_extra_ids,
        });

        pos += 46 + name_len + extra_len + comment_len;
    }

    out
}

fn parse_extra_ids(extra: &[u8]) -> Vec<u16> {
    let mut ids = Vec::new();
    let mut cursor = 0;
    while cursor + 4 <= extra.len() {
        let id = read_u16_le(&extra[cursor..cursor + 2]);
        let len = usize::from(read_u16_le(&extra[cursor + 2..cursor + 4]));
        ids.push(id);
        cursor += 4 + len;
    }
    ids
}

struct SyntheticEntry<'a> {
    name_bytes: &'a [u8],
    gpbf: u16,
    data: &'a [u8],
    crc32_override: Option<u32>,
    extra: &'a [u8],
}

fn write_synthetic_store_zip(path: &Path, entries: &[SyntheticEntry<'_>]) {
    let mut out = Vec::new();
    let mut cd = Vec::new();

    for entry in entries {
        let lfh_offset = out.len() as u32;
        let crc = entry
            .crc32_override
            .unwrap_or_else(|| crc32fast::hash(entry.data));
        let size = entry.data.len() as u32;
        let name_len = entry.name_bytes.len() as u16;
        let extra_len = entry.extra.len() as u16;

        out.extend_from_slice(&LFH_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&entry.gpbf.to_le_bytes());
        out.extend_from_slice(&METHOD_STORE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&((1u16 << 5) | 1).to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&extra_len.to_le_bytes());
        out.extend_from_slice(entry.name_bytes);
        out.extend_from_slice(entry.extra);
        out.extend_from_slice(entry.data);

        cd.extend_from_slice(&CDH_SIGNATURE.to_le_bytes());
        cd.extend_from_slice(&0x0314u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&entry.gpbf.to_le_bytes());
        cd.extend_from_slice(&METHOD_STORE.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&((1u16 << 5) | 1).to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&extra_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&((0o100_644u32 << 16) | 0x20).to_le_bytes());
        cd.extend_from_slice(&lfh_offset.to_le_bytes());
        cd.extend_from_slice(entry.name_bytes);
        cd.extend_from_slice(entry.extra);
    }

    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&cd);

    out.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    fs::write(path, out).expect("write synthetic ZIP");
}

#[test]
fn pack_normalizes_nfd_hangul_filters_macos_metadata_keeps_thumbs_and_cross_verifies() {
    let temp = TempDir::new("pack-nfd");
    // NFD "문서" (ㅁㅜㄴㅅㅓ) and NFD "보고서.txt" (ㅂㅗㄱㅗㅅㅓ.txt)
    let nfd_dir_name = "\u{1106}\u{116E}\u{11AB}\u{1109}\u{1165}";
    let nfd_file_name = "\u{1107}\u{1169}\u{1100}\u{1169}\u{1109}\u{1165}.txt";
    let nfc_dir_name = "문서";
    let nfc_file_name = "보고서.txt";

    let root = temp.path().join(nfd_dir_name);
    fs::create_dir_all(root.join("__MACOSX")).unwrap();
    fs::write(root.join(nfd_file_name), "안녕하세요 Windows ZIP!\n").unwrap();
    fs::write(root.join("empty.txt"), b"").unwrap();
    fs::write(root.join(".DS_Store"), b"finder-meta").unwrap();
    fs::write(root.join("._appledouble"), b"appledouble").unwrap();
    fs::write(root.join("__MACOSX/junk"), b"junk").unwrap();
    fs::write(root.join("Thumbs.db"), b"windows-thumbs").unwrap();

    let output_zip = temp.path().join("packed.zip");
    let (code, stdout, stderr) = run_cli([
        "pack",
        root.to_str().unwrap(),
        "-o",
        output_zip.to_str().unwrap(),
    ]);
    assert_eq!(
        code, EXIT_OK,
        "pack failed: stdout={stdout} stderr={stderr}"
    );
    assert!(stderr.is_empty());
    assert!(output_zip.exists());

    // Raw ZIP header byte-level verification
    let headers = inspect_raw_zip(&output_zip);
    let expected_names = vec![
        format!("{nfc_dir_name}/"),
        format!("{nfc_dir_name}/Thumbs.db"),
        format!("{nfc_dir_name}/empty.txt"),
        format!("{nfc_dir_name}/{nfc_file_name}"),
    ];
    let mut actual_names: Vec<String> = Vec::new();
    for h in &headers {
        assert_eq!(h.lfh_gpbf & GPBF_UTF8, GPBF_UTF8);
        assert_eq!(h.cdh_gpbf & GPBF_UTF8, GPBF_UTF8);
        assert_eq!(h.lfh_gpbf & GPBF_DATA_DESCRIPTOR, 0);
        assert_eq!(h.cdh_gpbf & GPBF_DATA_DESCRIPTOR, 0);
        assert_eq!(h.lfh_name_bytes, h.cdh_name_bytes);
        assert!(!h.lfh_extra_ids.contains(&EXTRA_ID_UNICODE_PATH));
        assert!(!h.cdh_extra_ids.contains(&EXTRA_ID_UNICODE_PATH));
        assert!(h.lfh_extra_ids.is_empty());
        assert!(h.cdh_extra_ids.is_empty());

        let name = String::from_utf8(h.cdh_name_bytes.clone()).unwrap();
        if name.ends_with('/') || name.ends_with("empty.txt") {
            assert_eq!(h.method, METHOD_STORE);
        }
        actual_names.push(name);
    }
    actual_names.sort();
    assert_eq!(actual_names, expected_names);

    // ZipSource roundtrip content check
    let source = ZipSource::open(&output_zip).unwrap();
    let entries = source.read_entries().unwrap();
    assert_eq!(entries.len(), 4);
    for (idx, entry) in entries.iter().enumerate() {
        let RawPath::ZipBytes {
            raw_bytes,
            utf8_flag,
            unicode_extra_path,
        } = &entry.path
        else {
            panic!("expected ZipBytes");
        };
        assert!(*utf8_flag);
        assert!(unicode_extra_path.is_none());
        if raw_bytes == format!("{nfc_dir_name}/{nfc_file_name}").as_bytes() {
            let mut content = String::new();
            source
                .open_entry(idx)
                .unwrap()
                .read_to_string(&mut content)
                .unwrap();
            assert_eq!(content, "안녕하세요 Windows ZIP!\n");
        }
    }

    // `winz check --strict` passes with exit 0
    let (check_code, check_out, check_err) =
        run_cli(["check", "--strict", output_zip.to_str().unwrap()]);
    assert_eq!(
        check_code, EXIT_OK,
        "check failed: stdout={check_out} stderr={check_err}"
    );

    #[cfg(target_os = "macos")]
    {
        let unzip_status = Command::new("/usr/bin/unzip")
            .args(["-t", output_zip.to_str().unwrap()])
            .output()
            .expect("run /usr/bin/unzip -t");
        assert!(
            unzip_status.status.success(),
            "unzip -t failed: {}",
            String::from_utf8_lossy(&unzip_status.stderr)
        );
    }

    let py_script = r#"
import sys, unicodedata, zipfile
with zipfile.ZipFile(sys.argv[1], 'r') as zf:
    names = sorted(zf.namelist())
    expected = sorted(['문서/', '문서/Thumbs.db', '문서/empty.txt', '문서/보고서.txt'])
    assert names == expected, f"names mismatch: {names} != {expected}"
    for info in zf.infolist():
        assert (info.flag_bits & 0x800) != 0, f"missing utf8 flag on {info.filename}"
        assert unicodedata.is_normalized('NFC', info.filename), f"not NFC: {info.filename!r}"
    assert zf.read('문서/보고서.txt').decode('utf-8') == '안녕하세요 Windows ZIP!\n'
    assert zf.read('문서/Thumbs.db') == b'windows-thumbs'
    assert zf.read('문서/empty.txt') == b''
"#;
    let python_bin = if cfg!(windows) { "python" } else { "python3" };
    let py_out = Command::new(python_bin)
        .args(["-c", py_script, output_zip.to_str().unwrap()])
        .output()
        .expect("run python zipfile verification");
    assert!(
        py_out.status.success(),
        "python zipfile check failed: {}",
        String::from_utf8_lossy(&py_out.stderr)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn real_macos_ditto_archive_is_flagged_by_check_and_repaired_by_fix() {
    let temp = TempDir::new("ditto-fix");
    let nfd_dir = "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}";
    let nfd_file = "\u{1100}\u{1161}\u{1102}\u{1161}.txt";

    let src_dir = temp.path().join(nfd_dir);
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join(nfd_file), "ditto payload 한글 데이터").unwrap();
    fs::write(src_dir.join(".DS_Store"), b"ds-store-bytes").unwrap();

    let ditto_zip = temp.path().join("macos_ditto.zip");
    let ditto_out = Command::new("/usr/bin/ditto")
        .args([
            "-c",
            "-k",
            "--sequesterRsrc",
            "--keepParent",
            src_dir.to_str().unwrap(),
            ditto_zip.to_str().unwrap(),
        ])
        .output()
        .expect("run /usr/bin/ditto");
    assert!(
        ditto_out.status.success(),
        "ditto failed: {}",
        String::from_utf8_lossy(&ditto_out.stderr)
    );

    // `winz check` catches macOS ditto issues (missing UTF-8 flag / NFD / metadata)
    let (check_before, before_out, _) = run_cli(["check", "--strict", ditto_zip.to_str().unwrap()]);
    assert_ne!(
        check_before, EXIT_OK,
        "expected ditto ZIP to have compatibility issues, got: {before_out}"
    );

    // `winz fix` rebuilds into a Windows-compatible ZIP
    let fixed_zip = temp.path().join("fixed.zip");
    let (fix_code, fix_out, fix_err) = run_cli([
        "fix",
        ditto_zip.to_str().unwrap(),
        "-o",
        fixed_zip.to_str().unwrap(),
    ]);
    assert_eq!(
        fix_code, EXIT_OK,
        "fix failed: stdout={fix_out} stderr={fix_err}"
    );

    // `winz check --strict` now returns 0
    let (check_after, after_out, after_err) =
        run_cli(["check", "--strict", fixed_zip.to_str().unwrap()]);
    assert_eq!(
        check_after, EXIT_OK,
        "fixed ZIP failed check: stdout={after_out} stderr={after_err}"
    );

    let headers = inspect_raw_zip(&fixed_zip);
    let names: Vec<String> = headers
        .iter()
        .map(|h| {
            assert_eq!(h.cdh_gpbf & GPBF_UTF8, GPBF_UTF8);
            assert!(h.cdh_extra_ids.is_empty());
            String::from_utf8(h.cdh_name_bytes.clone()).unwrap()
        })
        .collect();
    assert!(names.contains(&"한글/가나.txt".to_owned()));
    assert!(!names.iter().any(|n| n.contains(".DS_Store")));
    assert!(!names.iter().any(|n| n.contains("__MACOSX")));

    // Verify exact payload preserved
    let source = ZipSource::open(&fixed_zip).unwrap();
    let entries = source.read_entries().unwrap();
    let idx = entries
        .iter()
        .position(|e| {
            matches!(&e.path, RawPath::ZipBytes { raw_bytes, .. } if raw_bytes == "한글/가나.txt".as_bytes())
        })
        .expect("fixed Hangul entry not found");
    let mut content = String::new();
    source
        .open_entry(idx)
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "ditto payload 한글 데이터");
}

#[test]
fn cp949_pack_check_fix_and_unencodable_emoji_rejection() {
    let temp = TempDir::new("cp949");
    let ok_file = temp.path().join("뷁_한글.txt");
    fs::write(&ok_file, "CP949 compatible content").unwrap();

    let cp949_zip = temp.path().join("cp949.zip");
    let (pack_code, pack_out, pack_err) = run_cli([
        "pack",
        ok_file.to_str().unwrap(),
        "--encoding",
        "cp949",
        "-o",
        cp949_zip.to_str().unwrap(),
    ]);
    assert_eq!(
        pack_code, EXIT_OK,
        "cp949 pack failed: stdout={pack_out} stderr={pack_err}"
    );

    // Raw header must have GPBF bit 11 == 0 and CP949 bytes
    let headers = inspect_raw_zip(&cp949_zip);
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].lfh_gpbf & GPBF_UTF8, 0);
    assert_eq!(headers[0].cdh_gpbf & GPBF_UTF8, 0);
    let (expected_cp949, _, had_errors) = encoding_rs::EUC_KR.encode("뷁_한글.txt");
    assert!(!had_errors);
    assert_eq!(headers[0].cdh_name_bytes, expected_cp949.as_ref());

    // `check --encoding cp949` passes; default `check` (utf8) fails with missing_utf8_flag
    let (cp949_check, _, _) = run_cli([
        "check",
        "--encoding",
        "cp949",
        "--strict",
        cp949_zip.to_str().unwrap(),
    ]);
    assert_eq!(cp949_check, EXIT_OK);

    let (utf8_check, utf8_out, _) = run_cli(["check", cp949_zip.to_str().unwrap()]);
    assert_eq!(utf8_check, EXIT_ERROR);
    assert!(utf8_out.contains("missing_utf8_flag"));

    // `fix --from-encoding cp949 --encoding utf8` converts cleanly to NFC UTF-8 with bit 11
    let utf8_zip = temp.path().join("converted_utf8.zip");
    let (fix_code, fix_out, fix_err) = run_cli([
        "fix",
        cp949_zip.to_str().unwrap(),
        "--from-encoding",
        "cp949",
        "--encoding",
        "utf8",
        "-o",
        utf8_zip.to_str().unwrap(),
    ]);
    assert_eq!(
        fix_code, EXIT_OK,
        "fix cp949->utf8 failed: stdout={fix_out} stderr={fix_err}"
    );

    let utf8_headers = inspect_raw_zip(&utf8_zip);
    assert_eq!(utf8_headers.len(), 1);
    assert_eq!(utf8_headers[0].cdh_gpbf & GPBF_UTF8, GPBF_UTF8);
    assert_eq!(utf8_headers[0].cdh_name_bytes, "뷁_한글.txt".as_bytes());
    let (post_check, _, _) = run_cli(["check", "--strict", utf8_zip.to_str().unwrap()]);
    assert_eq!(post_check, EXIT_OK);

    // Unencodable emoji under `--encoding cp949` fails without writing output
    let emoji_file = temp.path().join("보고서_🚀.txt");
    fs::write(&emoji_file, "emoji").unwrap();
    let bad_zip = temp.path().join("should_not_exist.zip");
    let (bad_code, bad_out, _) = run_cli([
        "pack",
        emoji_file.to_str().unwrap(),
        "--encoding",
        "cp949",
        "-o",
        bad_zip.to_str().unwrap(),
    ]);
    assert_eq!(bad_code, EXIT_ERROR);
    assert!(bad_out.contains("unencodable_for_target"));
    assert!(!bad_zip.exists());
}

#[test]
fn stale_unicode_extra_field_0x7075_warns_in_check_and_is_stripped_by_fix() {
    let temp = TempDir::new("unicode-extra");
    let stale_zip = temp.path().join("stale_7075.zip");

    let header_name = b"actual.txt";
    let stale_extra_name = b"different_name.txt";
    let mut extra_7075 = Vec::new();
    extra_7075.extend_from_slice(&EXTRA_ID_UNICODE_PATH.to_le_bytes());
    extra_7075.extend_from_slice(&((5 + stale_extra_name.len()) as u16).to_le_bytes());
    extra_7075.push(UNICODE_PATH_VERSION);
    extra_7075.extend_from_slice(&crc32fast::hash(header_name).to_le_bytes());
    extra_7075.extend_from_slice(stale_extra_name);

    write_synthetic_store_zip(
        &stale_zip,
        &[SyntheticEntry {
            name_bytes: header_name,
            gpbf: GPBF_UTF8,
            data: b"hello 7075",
            crc32_override: None,
            extra: &extra_7075,
        }],
    );

    let (check_normal, out_normal, _) = run_cli(["check", stale_zip.to_str().unwrap()]);
    assert_eq!(check_normal, EXIT_OK);
    assert!(out_normal.contains("unicode_extra_mismatch"));

    let (check_strict, out_strict, _) = run_cli(["check", "--strict", stale_zip.to_str().unwrap()]);
    assert_eq!(check_strict, EXIT_STRICT_WARNING);
    assert!(out_strict.contains("unicode_extra_mismatch"));

    let cleaned_zip = temp.path().join("cleaned.zip");
    let (fix_code, _, fix_err) = run_cli([
        "fix",
        stale_zip.to_str().unwrap(),
        "-o",
        cleaned_zip.to_str().unwrap(),
    ]);
    assert_eq!(fix_code, EXIT_OK, "fix stderr={fix_err}");

    let headers = inspect_raw_zip(&cleaned_zip);
    assert_eq!(headers.len(), 1);
    assert!(!headers[0].lfh_extra_ids.contains(&EXTRA_ID_UNICODE_PATH));
    assert!(!headers[0].cdh_extra_ids.contains(&EXTRA_ID_UNICODE_PATH));

    let (recheck_strict, _, _) = run_cli(["check", "--strict", cleaned_zip.to_str().unwrap()]);
    assert_eq!(recheck_strict, EXIT_OK);
}

#[cfg(unix)]
#[test]
fn symlink_policies_skip_strict_error_and_deref() {
    let temp = TempDir::new("symlinks");
    let dir = temp.path().join("bundle");
    fs::create_dir_all(&dir).unwrap();
    let target_file = temp.path().join("outside_target.txt");
    fs::write(&target_file, "dereferenced symlink contents").unwrap();
    fs::write(dir.join("regular.txt"), "regular").unwrap();
    symlink(&target_file, dir.join("linked.txt")).unwrap();

    // Default skip: exit 0 without --strict, skips symlink
    let skip_zip = temp.path().join("skip.zip");
    let (skip_code, skip_out, _) = run_cli([
        "pack",
        dir.to_str().unwrap(),
        "-o",
        skip_zip.to_str().unwrap(),
    ]);
    assert_eq!(skip_code, EXIT_OK);
    assert!(skip_out.contains("symlink_encountered"));
    let skip_headers = inspect_raw_zip(&skip_zip);
    assert!(
        !skip_headers
            .iter()
            .any(|h| h.cdh_name_bytes.ends_with(b"linked.txt"))
    );

    // Default skip + --strict: exit 2 and no file written
    let strict_zip = temp.path().join("strict.zip");
    let (strict_code, _, _) = run_cli([
        "pack",
        dir.to_str().unwrap(),
        "--strict",
        "-o",
        strict_zip.to_str().unwrap(),
    ]);
    assert_eq!(strict_code, EXIT_STRICT_WARNING);
    assert!(!strict_zip.exists());

    // --symlinks error: exit 1 and no file written
    let err_zip = temp.path().join("err.zip");
    let (err_code, err_out, _) = run_cli([
        "pack",
        dir.to_str().unwrap(),
        "--symlinks",
        "error",
        "-o",
        err_zip.to_str().unwrap(),
    ]);
    assert_eq!(err_code, EXIT_ERROR);
    assert!(err_out.contains("symlink_encountered"));
    assert!(!err_zip.exists());

    // --symlinks deref: packs target file contents as a regular file
    let deref_zip = temp.path().join("deref.zip");
    let (deref_code, _, deref_err) = run_cli([
        "pack",
        dir.to_str().unwrap(),
        "--symlinks",
        "deref",
        "-o",
        deref_zip.to_str().unwrap(),
    ]);
    assert_eq!(deref_code, EXIT_OK, "deref stderr={deref_err}");
    let source = ZipSource::open(&deref_zip).unwrap();
    let entries = source.read_entries().unwrap();
    let idx = entries
        .iter()
        .position(|e| {
            matches!(&e.path, RawPath::ZipBytes { raw_bytes, .. } if raw_bytes == b"bundle/linked.txt")
        })
        .expect("dereferenced linked.txt missing");
    let mut content = String::new();
    source
        .open_entry(idx)
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "dereferenced symlink contents");
}

#[test]
fn safety_guarantees_dry_run_overwrite_inplace_fix_corrupt_crc_and_glob_exclude() {
    let temp = TempDir::new("safety");
    let work = temp.path().join("proj");
    fs::create_dir_all(work.join("logs")).unwrap();
    fs::write(work.join("keep.txt"), "keep me").unwrap();
    fs::write(work.join("debug.log"), "root log").unwrap();
    fs::write(work.join("logs/app.log"), "nested log").unwrap();

    // 1. --dry-run writes no file
    let dry_zip = temp.path().join("dry.zip");
    let (dry_code, dry_out, _) = run_cli([
        "pack",
        work.to_str().unwrap(),
        "--exclude",
        "*.log",
        "--dry-run",
        "-o",
        dry_zip.to_str().unwrap(),
    ]);
    assert_eq!(dry_code, EXIT_OK);
    assert!(dry_out.contains("skipped: 2"));
    assert!(!dry_zip.exists());

    // 2. --exclude "*.log" skips matching files in real archive
    let real_zip = temp.path().join("real.zip");
    let (pack_code, _, pack_err) = run_cli([
        "pack",
        work.to_str().unwrap(),
        "--exclude",
        "*.log",
        "-o",
        real_zip.to_str().unwrap(),
    ]);
    assert_eq!(pack_code, EXIT_OK, "pack stderr={pack_err}");
    let names: Vec<String> = inspect_raw_zip(&real_zip)
        .into_iter()
        .map(|h| String::from_utf8(h.cdh_name_bytes).unwrap())
        .collect();
    assert!(names.contains(&"proj/keep.txt".to_owned()));
    assert!(!names.iter().any(|n| n.ends_with(".log")));

    // 3. Existing output without --force fails without modifying existing file
    let existing = temp.path().join("existing.zip");
    fs::write(&existing, b"sentinel-do-not-overwrite").unwrap();
    let (no_force_code, _, no_force_err) = run_cli([
        "pack",
        work.to_str().unwrap(),
        "-o",
        existing.to_str().unwrap(),
    ]);
    assert_eq!(no_force_code, EXIT_ERROR);
    assert!(no_force_err.contains("already exists"));
    assert_eq!(fs::read(&existing).unwrap(), b"sentinel-do-not-overwrite");

    // 4. `fix same.zip -o same.zip --force` atomically replaces in place
    let inplace_zip = temp.path().join("same.zip");
    write_synthetic_store_zip(
        &inplace_zip,
        &[SyntheticEntry {
            name_bytes: "\u{1100}\u{1161}.txt".as_bytes(), // NFD without bit 11
            gpbf: 0,
            data: b"in-place payload",
            crc32_override: None,
            extra: &[],
        }],
    );
    let (inplace_code, _, inplace_err) = run_cli([
        "fix",
        inplace_zip.to_str().unwrap(),
        "-o",
        inplace_zip.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(inplace_code, EXIT_OK, "in-place fix stderr={inplace_err}");
    let inplace_headers = inspect_raw_zip(&inplace_zip);
    assert_eq!(inplace_headers.len(), 1);
    assert_eq!(inplace_headers[0].cdh_gpbf & GPBF_UTF8, GPBF_UTF8);
    assert_eq!(inplace_headers[0].cdh_name_bytes, "가.txt".as_bytes());
    let source = ZipSource::open(&inplace_zip).unwrap();
    let mut payload = Vec::new();
    source
        .open_entry(0)
        .unwrap()
        .read_to_end(&mut payload)
        .unwrap();
    assert_eq!(payload, b"in-place payload");

    // 5. Corrupted CRC32 fails cleanly during `fix` without leaving partial output or temp files
    let corrupt_dir = temp.path().join("corrupt_case");
    fs::create_dir_all(&corrupt_dir).unwrap();
    let corrupt_zip = corrupt_dir.join("corrupt.zip");
    write_synthetic_store_zip(
        &corrupt_zip,
        &[SyntheticEntry {
            name_bytes: b"broken.txt",
            gpbf: GPBF_UTF8,
            data: b"corrupted payload",
            crc32_override: Some(0xDEAD_BEEF),
            extra: &[],
        }],
    );
    let corrupt_out = corrupt_dir.join("out.zip");
    let (corrupt_code, _, corrupt_err) = run_cli([
        "fix",
        corrupt_zip.to_str().unwrap(),
        "-o",
        corrupt_out.to_str().unwrap(),
    ]);
    assert_eq!(corrupt_code, EXIT_ERROR);
    assert!(corrupt_err.contains("CRC32 mismatch"));
    assert!(!corrupt_out.exists());
    let leftover_temps: Vec<_> = fs::read_dir(&corrupt_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(".winz-tmp-"))
        .collect();
    assert!(
        leftover_temps.is_empty(),
        "found leftover temp files: {leftover_temps:?}"
    );
}

#[test]
fn check_inspects_directory_directly_and_binary_runs_end_to_end() {
    let temp = TempDir::new("dir-check-bin");
    let dir = temp.path().join("sample");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("\u{1100}\u{1161}.txt"), "nfd file").unwrap();
    fs::write(dir.join(".DS_Store"), "meta").unwrap();

    let bin = env!("CARGO_BIN_EXE_winz");
    let check_dir = Command::new(bin)
        .args(["check", "--json", dir.to_str().unwrap()])
        .output()
        .expect("run winz binary");
    assert_eq!(check_dir.status.code(), Some(1));
    let out = String::from_utf8(check_dir.stdout).unwrap();
    assert!(out.contains("non_nfc_path"));
    assert!(out.contains("macos_metadata"));
}

#[test]
fn cp949_check_roundtrips_ambiguous_hangul_and_rejects_utf8_archives() {
    let temp = TempDir::new("cp949-bidir");

    // "트.txt" in CP949 (0xC6 0xAE) overlaps valid UTF-8 U+01AE ("Ʈ")
    let cp949_src = temp.path().join("트.txt");
    fs::write(&cp949_src, "ambiguous cp949").unwrap();
    let cp949_zip = temp.path().join("cp949_t.zip");
    let (pack_code, _, pack_err) = run_cli([
        "pack",
        cp949_src.to_str().unwrap(),
        "--encoding",
        "cp949",
        "-o",
        cp949_zip.to_str().unwrap(),
    ]);
    assert_eq!(pack_code, EXIT_OK, "pack stderr={pack_err}");

    let (check_cp949, check_out, check_err) = run_cli([
        "check",
        "--encoding",
        "cp949",
        "--strict",
        cp949_zip.to_str().unwrap(),
    ]);
    assert_eq!(
        check_cp949, EXIT_OK,
        "cp949 check false positive: stdout={check_out} stderr={check_err}"
    );

    let utf8_src = temp.path().join("한글.txt");
    fs::write(&utf8_src, "utf8 flagged").unwrap();
    let utf8_zip = temp.path().join("utf8_flagged.zip");
    let (utf8_pack, _, _) = run_cli([
        "pack",
        utf8_src.to_str().unwrap(),
        "-o",
        utf8_zip.to_str().unwrap(),
    ]);
    assert_eq!(utf8_pack, EXIT_OK);
    let (utf8_as_cp949, utf8_out, _) = run_cli([
        "check",
        "--encoding",
        "cp949",
        "--strict",
        utf8_zip.to_str().unwrap(),
    ]);
    assert_eq!(utf8_as_cp949, EXIT_ERROR);
    assert!(utf8_out.contains("invalid_encoding"));

    let unflagged_utf8 = temp.path().join("utf8_unflagged.zip");
    write_synthetic_store_zip(
        &unflagged_utf8,
        &[SyntheticEntry {
            name_bytes: "한글.txt".as_bytes(),
            gpbf: 0,
            data: b"raw utf8",
            crc32_override: None,
            extra: &[],
        }],
    );
    let (unflagged_code, unflagged_out, _) = run_cli([
        "check",
        "--encoding",
        "cp949",
        "--strict",
        unflagged_utf8.to_str().unwrap(),
    ]);
    assert_eq!(unflagged_code, EXIT_ERROR);
    assert!(unflagged_out.contains("invalid_encoding"));
}

#[test]
fn pack_same_input_and_output_path_fails_without_destroying_original() {
    let temp = TempDir::new("pack-same-path");
    let archive = temp.path().join("archive.zip");
    let original = vec![b'X'; 2000];
    fs::write(&archive, &original).unwrap();

    let (code, _, stderr) = run_cli([
        "pack",
        archive.to_str().unwrap(),
        "-o",
        archive.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(code, EXIT_ERROR);
    assert!(stderr.contains("cannot be the same as the output path"));
    assert_eq!(fs::read(&archive).unwrap(), original);

    let bin = env!("CARGO_BIN_EXE_winz");
    let out = Command::new(bin)
        .current_dir(temp.path())
        .args(["pack", "./archive.zip", "--force"])
        .output()
        .expect("run winz pack on same default output");
    assert_eq!(out.status.code(), Some(i32::from(EXIT_ERROR)));
    assert_eq!(fs::read(&archive).unwrap(), original);
}

#[test]
fn check_detects_file_vs_implicit_parent_directory_collision() {
    let temp = TempDir::new("implicit-dir-collision");
    let zip_path = temp.path().join("collision.zip");
    write_synthetic_store_zip(
        &zip_path,
        &[
            SyntheticEntry {
                name_bytes: b"FOO",
                gpbf: GPBF_UTF8,
                data: b"file",
                crc32_override: None,
                extra: &[],
            },
            SyntheticEntry {
                name_bytes: b"foo/bar.txt",
                gpbf: GPBF_UTF8,
                data: b"nested",
                crc32_override: None,
                extra: &[],
            },
        ],
    );

    let (code, stdout, _) = run_cli(["check", "--strict", zip_path.to_str().unwrap()]);
    assert_eq!(code, EXIT_ERROR);
    assert!(stdout.contains("case_insensitive_collision"));
}

#[test]
fn check_enforces_security_on_symlinks_and_recognizes_macos_darwin_host_os() {
    let temp = TempDir::new("darwin-symlink-sec");
    let zip_path = temp.path().join("darwin_symlinks.zip");

    let mut out = Vec::new();
    let mut cd = Vec::new();
    let specs: &[(&[u8], u16)] = &[
        (b"../../etc/passwd", GPBF_UTF8),
        (b"secret_link.txt", GPBF_UTF8 | GPBF_ENCRYPTED),
    ];
    for &(name_bytes, gpbf) in specs {
        let lfh_offset = out.len() as u32;
        let data = b"/etc/passwd";
        let crc = crc32fast::hash(data);
        let size = data.len() as u32;
        let name_len = name_bytes.len() as u16;

        out.extend_from_slice(&LFH_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&gpbf.to_le_bytes());
        out.extend_from_slice(&METHOD_STORE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&((1u16 << 5) | 1).to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        cd.extend_from_slice(&CDH_SIGNATURE.to_le_bytes());
        cd.extend_from_slice(&((HOST_OS_MACOS_DARWIN << 8) | 20).to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&gpbf.to_le_bytes());
        cd.extend_from_slice(&METHOD_STORE.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&((1u16 << 5) | 1).to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&(0o120_777u32 << 16).to_le_bytes());
        cd.extend_from_slice(&lfh_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(specs.len() as u16).to_le_bytes());
    out.extend_from_slice(&(specs.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    fs::write(&zip_path, out).unwrap();

    let source = ZipSource::open(&zip_path).unwrap();
    let raw_entries = source.read_entries().unwrap();
    assert!(raw_entries.iter().all(|e| e.kind == EntryKind::Symlink));

    let (code, stdout, _) = run_cli(["check", zip_path.to_str().unwrap()]);
    assert_eq!(code, EXIT_ERROR);
    assert!(stdout.contains("symlink_encountered"));
    assert!(stdout.contains("unsafe_path"));
    assert!(stdout.contains("encrypted_entry"));
}

#[test]
fn zip_source_rejects_malformed_zip64_sentinels_and_multidisk_headers() {
    let temp = TempDir::new("zip64-multidisk");

    let mut eocd_disk_ffff = Vec::new();
    eocd_disk_ffff.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    eocd_disk_ffff.extend_from_slice(&ZIP64_U16_SENTINEL.to_le_bytes());
    eocd_disk_ffff.extend_from_slice(&0u16.to_le_bytes());
    eocd_disk_ffff.extend_from_slice(&0u16.to_le_bytes());
    eocd_disk_ffff.extend_from_slice(&0u16.to_le_bytes());
    eocd_disk_ffff.extend_from_slice(&0u32.to_le_bytes());
    eocd_disk_ffff.extend_from_slice(&0u32.to_le_bytes());
    eocd_disk_ffff.extend_from_slice(&0u16.to_le_bytes());
    let p1 = temp.path().join("disk_ffff.zip");
    fs::write(&p1, eocd_disk_ffff).unwrap();
    assert!(ZipSource::open(&p1).is_err());

    let mut eocd_mismatch = Vec::new();
    eocd_mismatch.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    eocd_mismatch.extend_from_slice(&0u16.to_le_bytes());
    eocd_mismatch.extend_from_slice(&0u16.to_le_bytes());
    eocd_mismatch.extend_from_slice(&0u16.to_le_bytes());
    eocd_mismatch.extend_from_slice(&1u16.to_le_bytes());
    eocd_mismatch.extend_from_slice(&0u32.to_le_bytes());
    eocd_mismatch.extend_from_slice(&0u32.to_le_bytes());
    eocd_mismatch.extend_from_slice(&0u16.to_le_bytes());
    let p2 = temp.path().join("disk_entries_mismatch.zip");
    fs::write(&p2, eocd_mismatch).unwrap();
    assert!(ZipSource::open(&p2).is_err());

    let p3 = temp.path().join("cdh_sentinel_no_extra.zip");
    write_synthetic_store_zip(
        &p3,
        &[SyntheticEntry {
            name_bytes: b"big.bin",
            gpbf: GPBF_UTF8,
            data: b"abc",
            crc32_override: None,
            extra: &[],
        }],
    );
    let mut bytes = fs::read(&p3).unwrap();
    let cd_pos = bytes
        .windows(4)
        .position(|w| w == CDH_SIGNATURE.to_le_bytes())
        .unwrap();
    bytes[cd_pos + 24..cd_pos + 28].copy_from_slice(&ZIP64_U32_SENTINEL.to_le_bytes());
    fs::write(&p3, bytes).unwrap();
    let err = ZipSource::open(&p3).unwrap_err().to_string();
    assert!(err.contains("0x0001"), "unexpected error: {err}");
}

#[test]
fn unicode_extra_field_0x7075_ignores_mismatched_name_crc32() {
    let temp = TempDir::new("unicode-extra-crc");
    let zip_path = temp.path().join("wrong_crc_7075.zip");

    let header_name = b"actual.txt";
    let stale_name = b"old_name.txt";
    let mut extra_7075 = Vec::new();
    extra_7075.extend_from_slice(&EXTRA_ID_UNICODE_PATH.to_le_bytes());
    extra_7075.extend_from_slice(&((5 + stale_name.len()) as u16).to_le_bytes());
    extra_7075.push(UNICODE_PATH_VERSION);
    extra_7075.extend_from_slice(&crc32fast::hash(stale_name).to_le_bytes());
    extra_7075.extend_from_slice(stale_name);

    write_synthetic_store_zip(
        &zip_path,
        &[SyntheticEntry {
            name_bytes: header_name,
            gpbf: GPBF_UTF8,
            data: b"hello",
            crc32_override: None,
            extra: &extra_7075,
        }],
    );

    let (code, stdout, _) = run_cli(["check", "--strict", zip_path.to_str().unwrap()]);
    assert_eq!(code, EXIT_OK, "unexpected issues: {stdout}");
    assert!(!stdout.contains("unicode_extra_mismatch"));
}

#[cfg(unix)]
#[test]
fn broken_symlink_output_dir_symlink_check_and_deref_dry_run_consistency() {
    let temp = TempDir::new("unix-symlink-edges");

    let src_file = temp.path().join("plain.txt");
    fs::write(&src_file, "hello").unwrap();
    let broken_out = temp.path().join("broken_out.zip");
    symlink(temp.path().join("does_not_exist"), &broken_out).unwrap();
    let (no_force, _, no_force_err) = run_cli([
        "pack",
        src_file.to_str().unwrap(),
        "-o",
        broken_out.to_str().unwrap(),
    ]);
    assert_eq!(no_force, EXIT_ERROR);
    assert!(no_force_err.contains("already exists"));
    assert!(
        broken_out
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );

    let clean_dir = temp.path().join("clean_dir");
    fs::create_dir_all(&clean_dir).unwrap();
    fs::write(clean_dir.join("ok.txt"), "clean").unwrap();
    let clean_link = temp.path().join("clean_link");
    symlink(&clean_dir, &clean_link).unwrap();
    let (clean_code, clean_out, clean_err) =
        run_cli(["check", "--strict", clean_link.to_str().unwrap()]);
    assert_eq!(
        clean_code, EXIT_OK,
        "clean dir symlink check failed: stdout={clean_out} stderr={clean_err}"
    );

    let real_dir = temp.path().join("real_dir");
    fs::create_dir_all(&real_dir).unwrap();
    fs::write(real_dir.join("CON.txt"), "reserved").unwrap();
    let dir_link = temp.path().join("dir_link");
    symlink(&real_dir, &dir_link).unwrap();

    let (check_link_code, check_link_out, _) = run_cli(["check", dir_link.to_str().unwrap()]);
    assert_eq!(check_link_code, EXIT_ERROR);
    assert!(check_link_out.contains("windows_reserved_name"));

    let pack_root = temp.path().join("pack_root");
    let sub_target = temp.path().join("sub_target");
    fs::create_dir_all(&pack_root).unwrap();
    fs::create_dir_all(&sub_target).unwrap();
    symlink(&sub_target, pack_root.join("sub_link")).unwrap();

    let deref_out = temp.path().join("deref_dir.zip");
    let (dry_code, dry_out, dry_err) = run_cli([
        "pack",
        pack_root.to_str().unwrap(),
        "--symlinks",
        "deref",
        "--dry-run",
        "--json",
        "-o",
        deref_out.to_str().unwrap(),
    ]);
    assert_eq!(dry_code, EXIT_ERROR);
    assert!(dry_out.is_empty());
    assert!(dry_err.contains("cannot dereference non-file symlink"));
    assert!(!deref_out.exists());
}
