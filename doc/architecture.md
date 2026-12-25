# winz Architecture & CLI Specification

## 1. 목표와 범위

`winz`는 macOS 환경에서 생성하거나 받은 ZIP 파일이 Windows 환경에서 정상적으로 압축 해제되지 않거나, 한글 파일명이 NFD로 자소 분리되거나, macOS 메타데이터 파일이 섞여 전달되는 문제를 해결하는 CLI 도구입니다.

### MVP 포함 범위
- `winz pack`: 로컬 파일·디렉터리를 Windows 호환 ZIP으로 압축 생성
- `winz fix`: 기존 macOS ZIP을 읽어 메타데이터 제거, 인코딩/NFC 정규화, `0x7075` Extra Field 정리를 거쳐 Windows 호환 ZIP으로 재생성
- `winz check`: 파일을 수정하지 않고 Windows 호환성 문제점을 진단 보고 (사람용 텍스트 및 `--json`, 명확한 종료 코드)

### MVP 제외 범위 (후속 확장)
- GUI 및 Finder 빠른 동작(Quick Action) 래퍼
- 암호화 ZIP 생성 및 변환 (ZipCrypto / AES 호환성 이슈)
- `unpack` (안전 압축 해제)
- 분할 압축

---

## 2. 아키텍처 비교 및 채택안

| 구분 | 채택안: 단일 정규화 파이프라인 | 기각안: 명령어별 독립 파이프라인 |
|---|---|---|
| 규칙 소유권 | `src/domain/` 한 곳에서 메타데이터·NFC·Windows 규칙·충돌 판단 | `pack`, `fix`, `check`에 각각 규칙이 복제됨 |
| 드리프트 위험 | 낮음 (`PlanMode::{Transform, Check}`로 차이만 명시) | 높음 (규칙 추가 시 명령어 간 불일치 발생) |
| 테스트 가능성 | 순수 함수 단위 테스트로 디스크 I/O 없이 모든 경계 조건 검증 | 실제 파일/ZIP 생성에 의존하는 느린 테스트 증가 |
| 확장성 | 새 입력 어댑터나 인코더를 포트 트레이트로 교체 가능 | 어댑터 로직과 규칙 로직이 강하게 결합됨 |

### 데이터 흐름

```text
[CLI Shell: src/cli/]
   │  CLI 인자 파싱 -> Command + Policy
   ▼
[Source Adapter: src/adapters/]
   │  FsSource / ZipSource -> Vec<RawEntry>
   ▼
[Pure Domain: src/domain/]
   │  plan_entries(&[RawEntry], &Policy, PlanMode, &DomainServices)
   │   ├─ 1. macOS 메타데이터 판별 (Transform: 제외 / Check: 경고 보고)
   │   ├─ 2. 심볼릭 링크 정책 적용 (Transform 기본: SkipWarn / Check: 경고 후 후속 검사 유지)
   │   ├─ 3. 압축 방식·암호화 호환성 검사 (Store/Deflate 외 오류)
   │   ├─ 4. 경로 디코딩 + NFC 정규화 + 0x7075 불일치 검사 (Check + CP949: 원시 바이트·bit 11 검증)
   │   ├─ 5. NormalizedPath 생성 (Zip Slip, 절대 경로, 제어 문자 차단)
   │   ├─ 6. Windows 경로 규칙 검사 (금지 문자, 예약 이름, 후행 공백/점, 경로 길이)
   │   ├─ 7. 정규화 후 중복, NTFS 대소문자 충돌, 파일-암묵적 상위 디렉터리 충돌 감지
   │   └─ 8. 대상 인코딩 변환 가능성 확인 (UTF-8 bit 11 또는 CP949; 불가 시 오류 중단)
   ▼
ArchivePlan { entries: Vec<PlannedEntry>, skipped: Vec<SkippedEntry>, issues: Vec<Issue> }
   │
   ├─ check / --dry-run -> 보고서 출력 (텍스트 / JSON) + 종료 코드 반환
   └─ pack / fix        -> [Writer Adapter: WinZipWriter] -> 임시 파일 작성 후 원자적 교체
```

---

## 3. 모듈 구조 및 핵심 타입 계약

```text
src/
├── main.rs              # 프로세스 진입점, 종료 코드 반환
├── lib.rs               # 라이브러리 루트
├── cli/
│   ├── mod.rs           # CLI 공개 인터페이스 및 종료 코드 상수
│   ├── args.rs          # CLI 인자 파싱, Command/TransformOptions, 도움말 텍스트
│   ├── report.rs        # 텍스트 및 JSON 진단 보고서 포맷터
│   └── run.rs           # 명령 실행 흐름, 공통 plan_and_report, ExitStatus -> 종료 코드 매핑
├── domain/
│   ├── mod.rs
│   ├── entry.rs         # RawEntry, RawPath, EntryKind, CompressionMethod
│   ├── issue.rs         # Severity, IssueCode, Issue
│   ├── path.rs          # NormalizedPath, Windows 규칙 및 macOS 메타데이터 판별
│   ├── policy.rs        # Policy, PlanMode, TargetEncoding, SymlinkPolicy, CollisionPolicy, UnencodablePolicy
│   ├── ports.rs         # PathNormalizer, FilenameEncoder, FilenameDecoder, ExcludeMatcher, DomainServices
│   └── plan.rs          # ArchivePlan, PlannedEntry, SkippedEntry, SkipReason, plan_entries()
└── adapters/
    ├── mod.rs           # ArchiveSource, ArchiveWriter, EntryMetadata, AdapterError
    ├── codec.rs         # UnicodeNfcNormalizer, WindowsFilenameCodec, GlobExcludeMatcher
    ├── zip_format.rs    # ZIP 시그니처, 플래그, MS-DOS 날짜·시간 변환 유틸리티
    ├── fs_source.rs     # 로컬 파일시스템 탐색 어댑터 (walkdir)
    ├── zip_source.rs    # 기존 ZIP 판독 및 CRC32 검증 스트리밍 어댑터 (flate2, crc32fast)
    └── zip_writer.rs    # Windows 호환 ZIP 바이트 수준 작성기 (원자적 임시 파일 교체)
```

### 핵심 도메인 타입

- **`NormalizedPath`**: 검증과 정규화가 끝난 아카이브 내부 상대 경로를 감싸는 브랜드 타입입니다.
  - 불변식: 비어 있지 않음, 선행 `/` 없음, `\` 없음, 빈 세그먼트(`//`) 없음, `.` 또는 `..` 세그먼트 없음, NUL 바이트 없음.
  - NTFS 대소문자 충돌 비교용 `case_folded_key()` 메서드를 제공합니다.
- **`RawPath`**:
  - `Text(String)`: 로컬 파일시스템에서 읽은 경로
  - `ZipBytes { raw_bytes: Vec<u8>, utf8_flag: bool, unicode_extra_path: Option<String> }`: 기존 ZIP 헤더에서 읽은 원시 바이트와 플래그
- **`Policy`** (확정 기본값):
  - `target_encoding: TargetEncoding::Utf8` (GPBF bit 11 설정)
  - `source_encoding: SourceEncoding::Auto` (`winz fix --from-encoding` 입력 판별 기준, 구현 검토 단계에서 수용)
  - `exclude_macos_metadata: true`
  - `extra_excludes: Vec<String>`
  - `symlink_policy: SymlinkPolicy::SkipWarn`
  - `collision_policy: CollisionPolicy::Error`
  - `unencodable_policy: UnencodablePolicy::Error`
  - `strict: false`
- **`IssueCode`**:
  - `MissingUtf8Flag`, `NonNfcPath`, `InvalidEncoding`, `UnicodeExtraMismatch`
  - `MacOsMetadata`
  - `WindowsForbiddenChar`, `WindowsReservedName`, `TrailingSpaceOrDot`, `PathTooLong`, `UnsafePath`
  - `CaseInsensitiveCollision`, `NormalizedPathCollision`
  - `UnsupportedCompression`, `EncryptedEntry`, `SymlinkEncountered`, `UnencodableForTarget`

### 기본 macOS 메타데이터 제외 목록
- 파일명 일치: `.DS_Store`, `.VolumeIcon.icns`, `.apdisk`, `Icon\r`
- 접두사 일치: `._*` (AppleDouble)
- 디렉터리 세그먼트 일치: `__MACOSX`, `.Spotlight-V100`, `.Trashes`, `.fseventsd`, `.TemporaryItems`
- 참고: `Thumbs.db`와 `desktop.ini`는 Windows 메타데이터이므로 기본 제외 목록에 넣지 않습니다.

---

## 4. CLI 인터페이스 명세

### 서브커맨드

```text
winz pack <PATH>... [OPTIONS]
  -o, --output <FILE>           출력 ZIP 경로 (생략 시 단일 입력 기준 <NFC-이름>.zip)
  --encoding <utf8|cp949>       대상 파일명 인코딩 (기본: utf8)
  --level <0..9>                Deflate 압축 레벨 (기본: 6)
  --exclude <PATTERN>           추가 제외 패턴 (반복 지정 가능)
  --keep-metadata               macOS 메타데이터 제외 비활성화
  --symlinks <skip|deref|error> 심볼릭 링크 처리 정책 (기본: skip)
  --dry-run                     실제 ZIP을 생성하지 않고 계획과 진단 결과만 출력
  --strict                      경고가 있으면 실패 처리
  --force                       기존 출력 파일 덮어쓰기 허용
  --json                        진단 및 실행 결과를 JSON으로 출력

winz fix <INPUT.zip> [OPTIONS]
  -o, --output <FILE>           출력 ZIP 경로 (기본: <원본>-win.zip)
  --from-encoding <auto|utf8|cp949> 원본 파일명 인코딩 판별 방식 (기본: auto)
  --encoding <utf8|cp949>       대상 파일명 인코딩 (기본: utf8)
  --level <0..9>                Deflate 압축 레벨 (기본: 6)
  --keep-metadata               macOS 메타데이터 제거 비활성화
  --symlinks <skip|deref|error> 심볼릭 링크 처리 정책 (기본: skip)
  --dry-run                     실제 변환 없이 계획과 진단 결과만 출력
  --strict                      경고가 있으면 실패 처리
  --force                       기존 출력 파일 덮어쓰기 허용
  --json                        결과를 JSON으로 출력

winz check <TARGET> [OPTIONS]
  --encoding <utf8|cp949>       검사 기준 대상 인코딩 (기본: utf8)
  --strict                      경고가 있으면 실패 처리
  --json                        진단 결과를 JSON으로 출력
```

### 종료 코드

| 코드 | 의미 |
|---|---|
| `0` | 정상 완료 또는 호환성 검사 통과 |
| `1` | 호환성 오류 또는 실행 오류 발생 |
| `2` | 오류는 없으나 경고가 존재하며 `--strict` 옵션이 활성화된 경우 |
| `64` | 잘못된 CLI 인자 또는 사용법 오류 |

---

## 5. 단계별 구현 계획 및 의존성 전략

### Phase 1 (완료): `std` 전용 순수 도메인 및 CLI 계약
- 외부 크레이트 없이 즉시 컴파일·테스트 가능한 상태로 `src/domain/`, `src/adapters/`, `src/cli.rs` 골격과 핵심 규칙(메타데이터 판별, Windows 경로 규칙, 충돌 감지, `plan_entries`, CLI 파서/종료 코드)을 구축했습니다.

### Phase 2 (완료): 실기능 I/O 및 외부 크레이트 연동
- `unicode-normalization`: 전체 Unicode NFC 정규화 (`UnicodeNfcNormalizer`)
- `encoding_rs`: CP949(EUC-KR/UHC) 및 UTF-8 인코딩·디코딩 (`WindowsFilenameCodec`)
- `flate2` + `crc32fast`: 직접 바이트 수준 ZIP 헤더 제어(GPBF bit 11, `0x7075` 제거, ZIP64, Data Descriptor 판독, CRC32 무결성 검증, 원자적 임시 파일 교체)
- `walkdir`, `globset`: 로컬 디렉터리 탐색(`FsSource`) 및 `--exclude` 글롭 매칭(`GlobExcludeMatcher`)

### Phase 3 (완료): 실환경 검증
- 로컬 macOS 실환경 검증 (`scripts/verify_macos.sh`): `cargo fmt`/`clippy`/`test`, 실제 `/usr/bin/ditto` 압축본 복구, GPBF bit 11 및 CP949 원시 바이트, `0x7075` 부재, 메타데이터 제거, `/usr/bin/unzip -t` 및 Python `zipfile` SHA-256 교차 검증
- GitHub Actions `ubuntu-latest` 및 `windows-latest` CI (`.github/workflows/ci.yml`): PowerShell `Expand-Archive`, .NET `System.IO.Compression.ZipFile`(UTF-8 및 CP949), 7-Zip으로 실제 NTFS 압축 해제 후 NFC 파일명과 SHA-256 해시 일치 확인
