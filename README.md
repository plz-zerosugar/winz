# winz

macOS에서 생성하거나 전달받은 ZIP 파일이 Windows 환경에서 겪는 호환성 문제를 해결하는 Rust CLI 도구입니다.

## 해결하는 문제

1. **Windows 압축 해제 실패 방지**: UTF-8 플래그(GPBF bit 11) 누락, Windows 금지 문자 및 예약 장치 이름, 후행 공백·마침표, 대소문자 충돌, Zip Slip 경로, Windows 기본 탐색기 미지원 압축 방식을 사전에 차단하거나 정리합니다.
2. **한글 파일명 NFD 자소 분리 방지**: macOS 파일시스템의 NFD 분해 문자열을 NFC로 정규화하고 UTF-8(GPBF bit 11)로 기록합니다. 구형 도구 대응이 필요한 경우 CP949 모드를 지원하며, 기존 ZIP 변환 시 충돌하는 `0x7075` Extra Field를 정리합니다.
3. **macOS 메타데이터 제거**: `.DS_Store`, `__MACOSX/`, `._*`, `.Spotlight-V100/`, `.Trashes/`, `.fseventsd/`, `.TemporaryItems/`, `.VolumeIcon.icns`, `.apdisk`, `Icon\r` 등을 기본 제외합니다.

## 명령어 개요

```bash
# 파일·폴더를 Windows 호환 ZIP으로 압축
winz pack <PATH>... [-o <OUTPUT.zip>]

# 기존 macOS ZIP을 Windows 호환 ZIP으로 변환·정리
winz fix <INPUT.zip> [-o <OUTPUT.zip>]

# ZIP 또는 디렉터리의 Windows 호환성만 진단
winz check <TARGET> [--json] [--strict]
```

상세 설계, 도메인 타입, 종료 코드 및 단계별 구현 계획은 [doc/architecture.md](doc/architecture.md)를 참고하십시오.
