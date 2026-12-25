#!/usr/bin/env bash
set -euo pipefail

if [ "$(uname -s)" != "Darwin" ]; then
  echo "error: scripts/verify_macos.sh must run on macOS" >&2
  exit 1
fi

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release

WINZ_BIN="$ROOT_DIR/target/release/winz"
WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

python3 - "$WORK_DIR" <<'PY'
import hashlib
import json
import os
import sys
import unicodedata

work_dir = sys.argv[1]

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
with open(os.path.join(work_dir, "manifest.json"), "w", encoding="utf-8") as f:
    json.dump(manifest, f, ensure_ascii=False, indent=2)
PY

FIXTURE_DIR="$(python3 -c 'import os, sys, unicodedata; print(os.path.join(sys.argv[1], unicodedata.normalize("NFD", "샘플_프로젝트")))' "$WORK_DIR")"

"$WINZ_BIN" pack "$FIXTURE_DIR" -o "$WORK_DIR/packed-utf8.zip"
"$WINZ_BIN" check --strict "$WORK_DIR/packed-utf8.zip"

"$WINZ_BIN" pack "$FIXTURE_DIR" --encoding cp949 -o "$WORK_DIR/packed-cp949.zip"
"$WINZ_BIN" check --strict --encoding cp949 "$WORK_DIR/packed-cp949.zip"

DITTO_ZIP="$WORK_DIR/macos-ditto.zip"
/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$FIXTURE_DIR" "$DITTO_ZIP"

set +e
"$WINZ_BIN" check --strict "$DITTO_ZIP"
DITTO_CHECK_STATUS=$?
set -e
if [ "$DITTO_CHECK_STATUS" -eq 0 ]; then
  echo "error: expected raw macOS ditto archive to fail winz check --strict" >&2
  exit 1
fi

"$WINZ_BIN" fix "$DITTO_ZIP" -o "$WORK_DIR/fixed-from-ditto.zip"
"$WINZ_BIN" check --strict "$WORK_DIR/fixed-from-ditto.zip"

/usr/bin/unzip -t "$WORK_DIR/packed-utf8.zip" >/dev/null
/usr/bin/unzip -t "$WORK_DIR/packed-cp949.zip" >/dev/null
/usr/bin/unzip -t "$WORK_DIR/fixed-from-ditto.zip" >/dev/null

python3 - "$WORK_DIR" <<'PY'
import hashlib
import json
import os
import sys
import unicodedata
import zipfile

work_dir = sys.argv[1]
with open(os.path.join(work_dir, "manifest.json"), "r", encoding="utf-8") as f:
    expected = json.load(f)["files"]

for archive_name in ("packed-utf8.zip", "fixed-from-ditto.zip"):
    archive_path = os.path.join(work_dir, archive_name)
    with zipfile.ZipFile(archive_path, "r") as zf:
        found = {}
        for info in zf.infolist():
            assert (info.flag_bits & 0x800) != 0, f"{archive_name}: missing UTF-8 flag on {info.filename}"
            assert unicodedata.is_normalized("NFC", info.filename), f"{archive_name}: non-NFC {info.filename!r}"
            assert ".DS_Store" not in info.filename and "__MACOSX" not in info.filename
            if not info.is_dir():
                found[info.filename] = hashlib.sha256(zf.read(info.filename)).hexdigest()
        assert found == expected, f"{archive_name}: manifest mismatch: {found} != {expected}"

cp949_path = os.path.join(work_dir, "packed-cp949.zip")
with zipfile.ZipFile(cp949_path, "r") as zf:
    found_cp949 = {}
    for info in zf.infolist():
        assert (info.flag_bits & 0x800) == 0, f"packed-cp949.zip: unexpected UTF-8 flag on {info.filename}"
        decoded = info.filename.encode("cp437").decode("cp949")
        assert unicodedata.is_normalized("NFC", decoded), f"packed-cp949.zip: non-NFC {decoded!r}"
        if not info.is_dir():
            found_cp949[decoded] = hashlib.sha256(zf.read(info.filename)).hexdigest()
    assert found_cp949 == expected, f"packed-cp949.zip: manifest mismatch: {found_cp949} != {expected}"

print("macOS local verification passed (UTF-8, CP949, real ditto fix, unzip -t, SHA-256).")
PY
