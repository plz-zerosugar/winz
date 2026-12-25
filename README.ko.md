# winz

[English](README.md) | 한국어 | [日本語](README.ja.md)

`winz`는 macOS 작업 환경에서 만든 ZIP 파일을 Windows에서 문제없이 열 수 있게 생성하고 복구하며 점검하는 Rust CLI 도구입니다. Windows 압축 해제 실패와 Unicode NFD 분리(한글 자소 분리 `한` → `ㅎㅏㄴ`, 일본어 탁점·반탁점 분리 `ガ` → `カ゛`·`パ` → `ハ゜`, 유럽어 악센트 분리 `café` → `cafe` + `U+0301`)를 방지하고, 불필요한 macOS 메타데이터를 제외합니다.

새 압축 파일을 만들 때는 `pack`을, 기존 macOS ZIP 파일을 고칠 때는 `fix`를 사용합니다. 파일을 변경하지 않고 호환성만 점검할 때는 `check`를 실행합니다.

## 설치

`winz`를 빌드하고 설치하려면 Rust Edition 2024를 지원하는 Rust 툴체인(`rustc` 1.85 이상과 `cargo`)이 필요합니다.

1. `dev` 브랜치에서 두 가지 방법 가운데 하나를 선택해 설치합니다.

   GitHub에서 바로 설치하는 방법:

   ```bash
   cargo install --git https://github.com/plz-zerosugar/winz.git --branch dev
   ```

   저장소를 복제한 뒤 로컬 경로에서 설치하는 방법:

   ```bash
   git clone -b dev https://github.com/plz-zerosugar/winz.git
   cd winz
   cargo install --path .
   ```

2. 설치한 바이너리가 `PATH`에서 실행되는지 확인합니다.

   ```bash
   winz --version
   ```

   설치가 정상적으로 끝났다면 `winz 0.1.0`이 출력됩니다. `winz` 명령어를 찾지 못한다면 `~/.cargo/bin`을 셸의 `PATH`에 추가하십시오.

## 빠른 시작

가장 자주 쓰는 세 가지 작업입니다. 모든 예시는 `한글폴더`와 `파인더압축.zip`이 현재 디렉터리에 있다고 가정합니다.

### 새 Windows 호환 ZIP 만들기

로컬 파일이나 폴더를 압축하려면 `winz pack`을 실행합니다.

```bash
winz pack ./한글폴더
```

`-o`를 생략하고 단일 폴더를 지정하면 현재 작업 디렉터리에 NFC 정규화된 이름인 `./한글폴더.zip`을 생성합니다. `winz`는 macOS 메타데이터를 제외하고 모든 파일명을 GPBF bit 11이 설정된 NFC UTF-8로 기록합니다.

```text
planned: 4, skipped: 2, issues: 0
```

### 기존 macOS ZIP 파일 복구하기

Finder의 압축 기능이나 macOS `ditto`, 일반 `zip` 명령어로 이미 압축된 파일을 Windows 호환 형식으로 다시 만들려면 `winz fix`를 실행합니다.

```bash
winz fix ./파인더압축.zip
```

원본 파일은 변경하지 않고 입력 파일과 같은 디렉터리에 `./파인더압축-win.zip`을 생성합니다. 이 과정에서 macOS 메타데이터와 충돌 가능성이 있는 오래된 `0x7075` Extra Field를 제거하고 파일명을 NFC UTF-8로 다시 기록합니다.

### 전달 전에 Windows 호환성만 점검하기

ZIP 파일이나 디렉터리를 수정하지 않고 문제점만 확인하려면 `winz check`를 실행합니다.

```bash
winz check ./파인더압축.zip
```

호환성 문제가 발견되면 각 항목의 심각도, 오류 코드, 경로, 설명을 출력합니다. 오류가 1건 이상이면 종료 코드 `1`로 종료합니다. `planned` 건수에는 오류가 없는 엔트리(`check` 모드에서는 경고만 있는 엔트리 포함)가 집계됩니다.

```text
planned: 1, skipped: 0, issues: 3
[error] missing_utf8_flag (한글.txt): non-ASCII ZIP entry is missing the UTF-8 flag (GPBF bit 11)
[error] non_nfc_path (한글.txt): filename is not in Unicode NFC form
[warning] macos_metadata (.DS_Store): macOS metadata entry found
```

## 상황별 사용 방법

### 압축 전에 포함 및 제외 건수 미리 보기

실제 ZIP 파일을 쓰지 않고 대상 건수, 제외 건수, 진단 결과만 먼저 확인하려면 `--dry-run`을 붙입니다.

```bash
winz pack ./프로젝트 -o ./전달용.zip --dry-run
```

### 특정 파일 패턴 추가로 제외하기

빌드 산출물이나 로그 파일을 제외하려면 `--exclude`를 지정합니다(여러 번 반복 가능). 슬래시(`/`)가 없는 패턴은 전체 경로와 개별 경로 세그먼트에 모두 매칭됩니다.

```bash
winz pack ./프로젝트 --exclude "*.log" --exclude "node_modules" -o ./프로젝트.zip
```

### 구형 Windows 도구용 CP949 인코딩으로 압축하기

기본 UTF-8 모드(GPBF bit 11)는 Windows 10과 11에서 한글, 일본어, 유럽어 등 모든 Unicode 파일명을 정상 처리합니다. UTF-8 플래그를 지원하지 않는 구형 한국어 Windows 프로그램에 전달해야 할 때만 `--encoding cp949`를 지정합니다.

```bash
winz pack ./한글폴더 --encoding cp949 -o ./전달용_cp949.zip
```

CP949로 표현할 수 없는 문자(이모지나 일부 확장 문자)가 파일명에 포함되어 있으면 데이터 손실을 막기 위해 오류로 종료합니다. 반대로 CP949로 인코딩된 기존 ZIP을 UTF-8로 변환하려면 `--from-encoding cp949`를 사용합니다.

```bash
winz fix ./전달용_cp949.zip --from-encoding cp949 --encoding utf8 -o ./변환완료.zip
```

### 원본 ZIP 파일을 제자리에서 안전하게 교체하기

출력 파일이 이미 존재하면 `winz`는 기본적으로 덮어쓰지 않고 오류로 종료합니다. 덮어쓰기를 허용하려면 `--force`를 지정합니다. `winz`는 출력 파일과 같은 디렉터리에 임시 파일(`.winz-tmp-...`)을 먼저 작성해 디스크에 반영한 뒤 원자적으로 이름을 바꿉니다. 작업 도중 오류가 발생해도 원본 파일은 손상되지 않습니다.

```bash
winz fix ./파인더압축.zip -o ./파인더압축.zip --force
```

### 스크립트나 CI에서 엄격하게 검사하기

경고 항목도 실패(종료 코드 `2`)로 처리하려면 `--strict`를 지정합니다. 기계가 파싱할 수 있는 출력이 필요하면 `--json`을 지정합니다.

```bash
winz check --strict --json ./한글폴더.zip
```

```json
{"planned":4,"skipped":0,"issues":[]}
```

## 명령어 및 정책 참조

전역 옵션으로 `-h, --help`, `-V, --version`, `winz help <pack|fix|check>`를 사용할 수 있습니다. 모든 서브커맨드는 `--option=value` 형식과 `-`로 시작하는 파일명을 구분하는 `--` 구분자를 지원합니다.

### `winz pack`

```text
winz pack <PATH>... [OPTIONS]
```

| 옵션 | 기본값 | 설명 |
|---|---|---|
| `-o, --output <FILE>` | 단일 디렉터리 `<NFC-폴더명>.zip`, 단일 파일 `<NFC-확장자제외명>.zip`, 복수 입력 `archive.zip` (모두 현재 작업 디렉터리) | 출력 ZIP 경로를 지정합니다. |
| `--encoding <utf8\|cp949>` | `utf8` | 출력 ZIP 파일명의 인코딩을 지정합니다. |
| `--level <0..9>` | `6` | Deflate 압축 레벨을 지정합니다. `0`은 무압축(`Store`)으로 기록합니다. |
| `--exclude <PATTERN>` | 없음 | 추가로 제외할 글롭 패턴을 지정합니다. 여러 번 사용할 수 있습니다. |
| `--keep-metadata` | 꺼짐 | 기본 macOS 메타데이터 제외를 비활성화합니다. |
| `--symlinks <skip\|deref\|error>` | `skip` | 심볼릭 링크를 경고와 함께 건너뛸지(`skip`), 대상 일반 파일 내용을 복사할지(`deref`), 오류로 기록할지(`error`) 지정합니다. |
| `--dry-run` | 꺼짐 | ZIP 파일을 생성하지 않고 건수와 진단 결과만 출력합니다. |
| `--strict` | 꺼짐 | 오류가 없더라도 경고가 있으면 실패(종료 코드 `2`)로 처리합니다. |
| `--force` | 꺼짐 | 출력 파일이 이미 있을 때 덮어쓰기를 허용합니다. |
| `--json` | 꺼짐 | 실행 결과를 JSON 형식으로 출력합니다. |

### `winz fix`

```text
winz fix <INPUT.zip> [OPTIONS]
```

| 옵션 | 기본값 | 설명 |
|---|---|---|
| `-o, --output <FILE>` | `<NFC-원본확장자제외명>-win.zip` (입력 ZIP과 같은 디렉터리) | 출력 ZIP 경로를 지정합니다. |
| `--from-encoding <auto\|utf8\|cp949>` | `auto` | GPBF bit 11이 꺼진 원본 파일명을 해석할 인코딩 판별 방식을 지정합니다(`auto`는 엄격한 UTF-8을 먼저 시도하고 실패 시 CP949로 폴백합니다). |
| `--encoding <utf8\|cp949>` | `utf8` | 출력 ZIP 파일명의 인코딩을 지정합니다. |
| `--level <0..9>` | `6` | Deflate 압축 레벨을 지정합니다. `0`은 무압축(`Store`)으로 기록합니다. |
| `--keep-metadata` | 꺼짐 | 기본 macOS 메타데이터 제거를 비활성화합니다. |
| `--symlinks <skip\|deref\|error>` | `skip` | 심볼릭 링크를 경고와 함께 건너뛸지(`skip`), 링크 대상 경로 텍스트를 담은 일반 파일로 저장할지(`deref`), 오류로 기록할지(`error`) 지정합니다. |
| `--dry-run` | 꺼짐 | 변환 파일을 생성하지 않고 건수와 진단 결과만 출력합니다. |
| `--strict` | 꺼짐 | 경고가 있으면 실패(종료 코드 `2`)로 처리합니다. |
| `--force` | 꺼짐 | 기존 출력 파일 덮어쓰기를 허용합니다. |
| `--json` | 꺼짐 | 실행 결과를 JSON 형식으로 출력합니다. |

### `winz check`

```text
winz check <TARGET> [OPTIONS]
```

`<TARGET>`에는 ZIP 파일과 로컬 디렉터리 모두 전달할 수 있습니다.

| 옵션 | 기본값 | 설명 |
|---|---|---|
| `--encoding <utf8\|cp949>` | `utf8` | 검증 기준이 되는 대상 파일명 인코딩을 지정합니다. |
| `--strict` | 꺼짐 | 경고가 있으면 실패(종료 코드 `2`)로 처리합니다. |
| `--json` | 꺼짐 | 진단 결과를 JSON 형식으로 출력합니다. |

### 기본 제외 대상 (macOS 메타데이터)

`--keep-metadata`를 지정하지 않으면 아래 표의 항목을 자동으로 제외합니다. Windows 메타데이터인 `Thumbs.db`와 `desktop.ini`는 기본 제외 대상에 포함하지 않습니다.

| 판별 기준 | 제외 대상 |
|---|---|
| 파일명 일치 | `.DS_Store`, `.VolumeIcon.icns`, `.apdisk`, `Icon\r`(끝이 캐리지 리턴 `U+000D`) |
| 파일명 접두사 | `._*` (AppleDouble) |
| 디렉터리 세그먼트 | `__MACOSX`, `.Spotlight-V100`, `.Trashes`, `.fseventsd`, `.TemporaryItems` |

### 기본 안전 및 호환성 검사 규칙

`winz`는 모든 엔트리를 검사한 뒤 아래 기준에 따라 오류와 경고를 구분합니다.

| 심각도 | 검사 항목 |
|---|---|
| 오류 (출력 중단, 종료 코드 `1`) | Windows 금지 문자(`<`, `>`, `:`, `"`, `\`, `\|`, `?`, `*`, 제어 문자 `0x00`~`0x1F`), Windows 예약 장치 이름(`CON`, `PRN`, `AUX`, `NUL`, `COM1`~`COM9`, `LPT1`~`LPT9`, 확장자가 붙은 형태 포함), 세그먼트 끝 공백이나 마침표, 안전하지 않은 경로 구문(선행 `/`, `\`, `.` 또는 `..` 세그먼트, 빈 세그먼트, NUL 바이트), NTFS 대소문자 충돌, NFC 정규화 후 중복 경로, 디코딩할 수 없는 원본 파일명, `Store`와 `Deflate` 외의 압축 방식, 암호화된 엔트리, CP949 변환 불가 문자, `--symlinks error` 설정 시 심볼릭 링크, `check` 모드에서의 비ASCII 엔트리 GPBF bit 11 누락(`--encoding utf8` 시) 및 비NFC 파일명 |
| 경고 (`--strict` 시 종료 코드 `2`) | 260자 이상의 경로 길이(`MAX_PATH`), 기본 `--symlinks skip`의 심볼릭 링크, `check` 모드에서 발견된 macOS 메타데이터 및 `0x7075` Extra Field 불일치 |

### 종료 코드

| 종료 코드 | 의미 |
|---|---|
| `0` | 정상 완료 또는 오류 없이 호환성 검사 통과 |
| `1` | 호환성 오류, I/O 오류 또는 실행 실패 |
| `2` | 오류는 없으나 경고가 존재하며 `--strict`가 활성화된 경우 |
| `64` | 잘못된 CLI 인자 또는 사용법 오류 |

## 제한 사항

현재 버전(`0.1.0`)에는 다음 제한이 있습니다.

- 암호화된 ZIP 파일의 생성과 변환은 지원하지 않으며, 입력 ZIP에 암호화된 엔트리가 있으면 오류를 반환하고 처리를 중단합니다.
- 멀티 디스크(분할) ZIP 파일은 읽지 않습니다.
- 압축 크기 또는 비압축 크기가 `0xFFFF_FFFF`바이트(4 GiB - 1바이트) 이상인 단일 파일은 지원하지 않으며 오류를 반환합니다. 엔트리 수가 65,535개 이상이거나 Central Directory의 오프셋·크기가 `0xFFFF_FFFF`바이트 이상인 아카이브는 Central Directory와 EOCD에 ZIP64 레코드를 기록합니다.

## 개발 및 설계 문서

로컬에서 포맷 검사, 린트, 전체 테스트를 검증하려면 저장소 루트에서 아래 명령어를 실행합니다.

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

내부 아키텍처와 개발 규칙은 아래 문서를 참고하십시오.

- [아키텍처 및 CLI 명세](doc/architecture.md)
- [저장소 개발 가이드](AGENTS.md)

## 라이선스

`winz`는 [MIT 라이선스](LICENSE)로 배포됩니다.
