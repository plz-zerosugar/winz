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

python3 - "$WORK_DIR" "$OUT_DIR/manifest.json" <<'PY'
import hashlib
import json
import os
import sys
import unicodedata

work_dir = sys.argv[1]
manifest_path = sys.argv[2]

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

# macOS metadata that winz must exclude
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
PY

FIXTURE_DIR="$(python3 -c 'import os, sys, unicodedata; print(os.path.join(sys.argv[1], unicodedata.normalize("NFD", "샘플_프로젝트")))' "$WORK_DIR")"

"$WINZ_BIN" pack "$FIXTURE_DIR" -o "$OUT_DIR/packed-utf8.zip"
"$WINZ_BIN" check --strict "$OUT_DIR/packed-utf8.zip"

"$WINZ_BIN" pack "$FIXTURE_DIR" --encoding cp949 -o "$OUT_DIR/packed-cp949.zip"
"$WINZ_BIN" check --strict --encoding cp949 "$OUT_DIR/packed-cp949.zip"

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

"$WINZ_BIN" fix "$DITTO_ZIP" -o "$OUT_DIR/fixed-from-ditto.zip"
"$WINZ_BIN" check --strict "$OUT_DIR/fixed-from-ditto.zip"

echo "Generated CI artifacts in $OUT_DIR:"
ls -lh "$OUT_DIR"
