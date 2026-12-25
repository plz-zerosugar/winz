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
./scripts/verify_macos.sh  # macOS 실환경 ditto·인코딩·SHA-256 로컬 검증
```

- 테스트는 내부 구현 세부사항이 아니라 사용자가 관찰하는 동작(반환된 `ArchivePlan`, `IssueCode`, 종료 코드, 실제 생성된 ZIP 바이트)을 검증합니다.
- 아키텍처나 CLI 인터페이스가 바뀌면 `doc/architecture.md`를 함께 갱신합니다.

## Git 브랜치 전략 (Git Flow)

이 저장소는 짧은 브랜치 이름(`main`, `dev`) 기준의 Git Flow 전략을 따릅니다.

- **영구 브랜치**:
  - `main`: 릴리즈가 끝난 안정 코드만 유지합니다. `main`에 직접 커밋하거나 푸시하지 않습니다.
  - `dev`: 다음 릴리즈를 위한 통합 개발 브랜치이자 기본 작업 기준점입니다. 일반 작업도 가급적 `dev`에 직접 커밋하지 않고 작업 브랜치를 분기하여 병합합니다.
- **작업 브랜치**:
  - 기능 추가, 버그 수정, 문서 갱신, 리팩터링, 테스트 보강 등은 `dev`에서 짧은 접두사(`feat/<주제>`, `fix/<주제>`, `docs/<주제>`, `refactor/<주제>`, `test/<주제>`, `chore/<주제>`, `ci/<주제>`)로 분기합니다.
  - 작업과 검증이 끝나면 `dev`로 병합하고(`--no-ff` 권장) 완료된 작업 브랜치를 정리합니다.
- **릴리즈 브랜치 (`release/<버전>`)**:
  - 배포 준비 시 `dev`에서 분기하여 버전 갱신, 문서 마무리, 최종 검증을 진행합니다.
  - 준비가 끝나면 `main`과 `dev` 양쪽에 병합하고, `main`에 버전 태그(`v<버전>`)를 부여합니다.
- **긴급 수정 브랜치 (`hotfix/<주제>`)**:
  - 릴리즈된 코드에 긴급 수정이 필요하면 `main`에서 분기하여 수정한 뒤 `main`과 `dev` 양쪽에 병합하고, `main`에 패치 버전 태그를 부여합니다.
