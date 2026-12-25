#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <path-to-winz-bin> <output-dir>" >&2
  exit 64
fi

WINZ_BIN="$1"
OUT_DIR="$2"

if [ ! -x "$WINZ_BIN" ]; then
  echo "error: winz binary not executable: $WINZ_BIN" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"
WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

python3 - "$WORK_DIR" "$OUT_DIR/manifest.json" "$WORK_DIR/macos-style.zip" <<'PY'
import hashlib
import json
import os
import struct
import sys
import unicodedata
import zlib

work_dir = sys.argv[1]
manifest_path = sys.argv[2]
synthetic_zip_path = sys.argv[3]

def nfd(text: str) -> str:
    return unicodedata.normalize("NFD", text)

def nfc(text: str) -> str:
    return unicodedata.normalize("NFC", text)

root_name = "샘플_프로젝트"
sub_name = "하위_폴더"

root_dir = os.path.join(work_dir, nfd(root_name))
sub_dir = os.path.join(root_dir, nfd(sub_name))
macos_dir = os.path.join(root_dir, "__MACOSX")
os.makedirs(sub_dir, exist_ok=True)
os.makedirs(macos_dir, exist_ok=True)

expected_files = {
    f"{root_name}/한글_보고서.txt": "안녕하세요 Windows 호환 ZIP 테스트입니다.\n".encode("utf-8"),
    f"{root_name}/{sub_name}/뷁_확장한글.txt": "CP949 확장 한글(뷁) 포함 본문\n".encode("utf-8"),
    f"{root_name}/empty.txt": b"",
    f"{root_name}/Thumbs.db": b"windows-thumbs-metadata-must-stay",
}

for rel_nfc, payload in expected_files.items():
    parts = [nfd(part) for part in rel_nfc.split("/")]
    disk_path = os.path.join(work_dir, *parts)
    os.makedirs(os.path.dirname(disk_path), exist_ok=True)
    with open(disk_path, "wb") as f:
        f.write(payload)

# macOS metadata files that winz must exclude
with open(os.path.join(root_dir, ".DS_Store"), "wb") as f:
    f.write(b"fake-ds-store")
with open(os.path.join(sub_dir, "._" + nfd("뷁_확장한글.txt")), "wb") as f:
    f.write(b"fake-appledouble")
with open(os.path.join(macos_dir, "junk.txt"), "wb") as f:
    f.write(b"fake-macosx-resource")

manifest = {
    "files": {
        nfc(path): hashlib.sha256(payload).hexdigest()
        for path, payload in sorted(expected_files.items())
    }
}
with open(manifest_path, "w", encoding="utf-8") as f:
    json.dump(manifest, f, ensure_ascii=False, indent=2)
    f.write("\n")

# Build a macOS ditto/Info-ZIP style archive with:
# - NFD UTF-8 filenames without GPBF bit 11
# - Data Descriptor flag (bit 3) with zeroed LFH crc/sizes
# - Stale 0x7075 Info-ZIP Unicode Path extra field containing NFD
# - __MACOSX/, .DS_Store, and ._* AppleDouble metadata entries
def make_unicode_extra(name_bytes: bytes, unicode_text: str) -> bytes:
    name_crc = zlib.crc32(name_bytes) & 0xFFFFFFFF
    body = struct.pack("<BI", 1, name_crc) + unicode_text.encode("utf-8")
    return struct.pack("<HH", 0x7075, len(body)) + body

synthetic_entries = [
    (nfd(f"{root_name}/"), b"", True, False),
    (nfd(f"{root_name}/{sub_name}/"), b"", True, False),
    (nfd(f"{root_name}/한글_보고서.txt"), expected_files[f"{root_name}/한글_보고서.txt"], False, True),
    (nfd(f"{root_name}/{sub_name}/뷁_확장한글.txt"), expected_files[f"{root_name}/{sub_name}/뷁_확장한글.txt"], False, True),
    (nfd(f"{root_name}/empty.txt"), b"", False, False),
    (nfd(f"{root_name}/Thumbs.db"), expected_files[f"{root_name}/Thumbs.db"], False, False),
    (nfd(f"{root_name}/.DS_Store"), b"fake-ds-store", False, False),
    (nfd(f"__MACOSX/{root_name}/._한글_보고서.txt"), b"fake-appledouble", False, False),
    (nfd(f"{root_name}/__MACOSX/junk.txt"), b"fake-macosx-resource", False, False),
]

buf = bytearray()
cd_entries = []
for name_str, data, is_dir, add_unicode_extra in synthetic_entries:
    name_bytes = name_str.encode("utf-8")
    extra = make_unicode_extra(name_bytes, name_str) if add_unicode_extra else b""
    offset = len(buf)
    crc = zlib.crc32(data) & 0xFFFFFFFF
    if is_dir or len(data) == 0:
        method = 0
        comp = data
    else:
        method = 8
        compressor = zlib.compressobj(level=6, wbits=-zlib.MAX_WBITS)
        comp = compressor.compress(data) + compressor.flush()

    # Mimic macOS ditto: GPBF bit 3 (Data Descriptor) set, bit 11 (UTF-8) NOT set
    gpbf = 0x0008
    ext_attr = ((0o040755 << 16) | 0x10) if is_dir else ((0o100644 << 16) | 0x20)

    # Local File Header with zeroed crc/sizes (filled in Data Descriptor + Central Directory)
    buf += struct.pack(
        "<IHHHHHIIIHH",
        0x04034B50, 20, gpbf, method, 0, 0x0021, 0, 0, 0, len(name_bytes), len(extra)
    )
    buf += name_bytes + extra + comp
    # Data Descriptor (with optional signature 0x08074b50, same as macOS ditto)
    buf += struct.pack("<IIII", 0x08074B50, crc, len(comp), len(data))

    cd_entries.append((name_bytes, extra, gpbf, method, crc, len(comp), len(data), ext_attr, offset))

cd_offset = len(buf)
for name_bytes, extra, gpbf, method, crc, comp_len, uncomp_len, ext_attr, offset in cd_entries:
    buf += struct.pack(
        "<IHHHHHHIIIHHHHHII",
        0x02014B50, 0x0314, 20, gpbf, method, 0, 0x0021,
        crc, comp_len, uncomp_len, len(name_bytes), len(extra), 0, 0, 0, ext_attr, offset
    )
    buf += name_bytes + extra

cd_size = len(buf) - cd_offset
buf += struct.pack(
    "<IHHHHIIH",
    0x06054B50, 0, 0, len(cd_entries), len(cd_entries), cd_size, cd_offset, 0
)

with open(synthetic_zip_path, "wb") as f:
    f.write(buf)
PY

FIXTURE_DIR="$(python3 -c 'import os, sys, unicodedata; print(os.path.join(sys.argv[1], unicodedata.normalize("NFD", "샘플_프로젝트")))' "$WORK_DIR")"

"$WINZ_BIN" pack "$FIXTURE_DIR" -o "$OUT_DIR/packed-utf8.zip"
"$WINZ_BIN" check --strict "$OUT_DIR/packed-utf8.zip"

"$WINZ_BIN" pack "$FIXTURE_DIR" --encoding cp949 -o "$OUT_DIR/packed-cp949.zip"
"$WINZ_BIN" check --strict --encoding cp949 "$OUT_DIR/packed-cp949.zip"

MACOS_STYLE_ZIP="$WORK_DIR/macos-style.zip"
set +e
"$WINZ_BIN" check --strict "$MACOS_STYLE_ZIP"
CHECK_STATUS=$?
set -e
if [ "$CHECK_STATUS" -eq 0 ]; then
  echo "error: expected macOS-style archive to fail winz check --strict" >&2
  exit 1
fi

"$WINZ_BIN" fix "$MACOS_STYLE_ZIP" -o "$OUT_DIR/fixed-from-ditto.zip"
"$WINZ_BIN" check --strict "$OUT_DIR/fixed-from-ditto.zip"

echo "Generated CI artifacts in $OUT_DIR:"
ls -lh "$OUT_DIR"
