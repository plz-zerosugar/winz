# winz Repository Guide

이 문서는 `repos/winz` 저장소에서 작업할 때 따라야 하는 개발 규칙과 아키텍처 경계를 정의합니다.

## 프로젝트 개요

- **언어**: Rust (Edition 2024)
- **목적**: macOS → Windows ZIP 호환성 문제 해결 CLI (`pack`, `fix`, `check`)
- **설계 기준 문서**: `doc/architecture.md`

## 아키텍처 경계 (필수 준수)

1. **순수 도메인 격리 (`src/domain/`)**:
   - `src/domain/` 아래 모듈은 파일시스템, 네트워크, CLI 프레임워크에 의존하지 않는 순수 로직만 둡니다.
   - `pack`, `fix`, `check`의 필터링, 정규화, Windows 규칙 검사, 충돌 감지는 반드시 `domain::plan::plan_entries`를 단일 진입점으로 사용합니다. 명령어별로 규칙을 복제하지 않습니다.
2. **타입 안전성**:
   - 검증과 정규화가 끝난 아카이브 내부 경로는 반드시 `NormalizedPath` 타입으로 표현합니다.
   - 경고와 오류는 문자열 대신 `IssueCode`와 `Severity` 열거형으로 모델링합니다.
3. **안전 기본값 유지**:
   - 심볼릭 링크: 기본값은 건너뛰기 + 경고(`SymlinkPolicy::SkipWarn`).
   - 대소문자 충돌 및 NFC 정규화 후 중복 경로: 기본값은 오류 중단(`CollisionPolicy::Error`).
   - CP949 변환 불가 문자: 기본값은 오류 중단(`UnencodablePolicy::Error`).
   - `fix` 명령은 원본을 바로 덮어쓰지 않고 `<원본>-win.zip` 생성 또는 원자적 임시 파일 교체를 원칙으로 합니다.

## 검증 기준

코드 변경 후에는 다음 검증을 실행하여 실제 결과를 확인합니다.

```bash
cargo test
cargo run -- --help
```

- 테스트는 내부 구현 세부사항이 아니라 사용자가 관찰하는 동작(반환된 `ArchivePlan`, `IssueCode`, 종료 코드, 실제 생성된 ZIP 바이트)을 검증합니다.
- 아키텍처나 CLI 인터페이스가 바뀌면 `doc/architecture.md`를 함께 갱신합니다.
