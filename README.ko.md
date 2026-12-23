# `sync-safe-vault` (v1.1.0)

> **Languages:** [English](./README.md) · [简体中文](./README.zh-CN.md) · [日本語](./README.ja.md) · **한국어** · [Español](./README.es.md)

Obsidian 볼트, WPS/Office 초안, CapCut 프로젝트, 스캔 PDF 및 클라우드 동기화 폴더를 무음 연결 끊김, 편집 중 충돌, 대량 실수 삭제에서 보호하는 로컬 우선·무구독 **데스크톱 앱(`SyncSafeVault`, Tauri v2 + Preact/Vite)**, 데몬(`ssvd`), CLI(`ssv`), Rust 코어(`sync-safe-core`), 임베디드 C-ABI SDK(`sync-safe-ffi`), Obsidian 플러그인(`v1.0.0`)입니다.

- **자동 감지 및 폴더별 토글:** **13개 큐레이션 레시피**와 사용자 지정 폴더를 지원하며 설정 화면에서 원클릭으로 `ssv`를 `PATH`에 연결할 수 있습니다.
- **5개 언어 및 5개 테마:** `English`, `简体中文`, `日本語`, `한국어`, `Español` · `Follow System`, `Warm Stone`, `Archival Slate`, `Manuscript Sepia`, `Evergreen Night`.
- **클라우드 계정 없음 · 자격 증명 위탁 없음 · 기본 빌드 HTTP/TLS 의존성 및 네트워크 권한 제로.**

## 목적

iCloud/OneDrive/Dropbox 같은 동기화 도구는 조용히 연결이 끊기거나 오프라인 편집 충돌로 노트를 덮어쓰거나 대량 삭제 후 복구가 까다로운 문제가 있습니다. **`sync-safe-vault`** 는 FastCDC + BLAKE3 + zstd 스냅샷(`SSVC` v1), 3-way 병합 충돌 격리, 커서 페이지네이션 대량 복원, 선택형 암호화 복제본(`SSVE` v1)으로 GUI나 벤더 서버 없이도 영구 오프라인 복구를 보장합니다.

## 사용 사례

1. **로컬 앱 자동 감지 및 원클릭 보호:** 13개 노트/오피스/크리에이티브/클라우드 드라이브 레시피를 스캔해 원하는 폴더만 켜고 끄기.
2. **무음 동기화 중단 감지:** 하트비트와 클라우드 전용(dataless) 파일을 모니터링하고 장애 시 직전 스냅샷을 자동 고정.
3. **데이터 손실 없는 충돌 해결:** 충돌 복사본을 `.ssv-conflicts/`에 격리하고 Obsidian 딥링크(`sync-safe-vault://conflicts/<id>`)로 3-way 병합 화면에 바로 이동.
4. **대량 삭제 파일 빠른 복원:** macOS 휴지통, Windows 휴지통, Linux FreeDesktop Trash 및 스냅샷 차이를 `OFFSET` 없는 커서 페이지네이션(`15,000+`개)으로 검색·프리셋 저장·BLAKE3 검증 복원.
5. **제로 지식 오프사이트 암호화 백업:** `XChaCha20-Poly1305`(`SSVE` v1) 복제본을 로컬/NAS/USB(기본) 또는 R2/B2/S3/WebDAV(선택 `--features s3-replica`, `5 MiB` 멀티파트 이어받기)로 전송.
6. **벤더 독립적 재해 복구:** `ssv recover-standalone` 또는 외부 의존성 없는 Python 검증 스크립트([`scripts/verify_ssve_standalone.py`](scripts/verify_ssve_standalone.py))와 `replica.key`만으로 전체 복원.

## 큐레이션 앱 레시피(13개 자동 감지 + 사용자 지정)

| 분류 | 레시피 ID | 앱 / 폴더 |
| :--- | :--- | :--- |
| **노트** (4) | `obsidian`, `notion-local`, `logseq`, `typora` | Obsidian Vault, Notion Local Exports, Logseq Graph, Typora Markdown |
| **오피스** (2) | `wps-office`, `ms-office` | WPS Office Recovery & Drafts, Microsoft Office AutoRecovery |
| **크리에이티브** (2) | `capcut-cn`, `blender` | CapCut CN / 剪映专业版, Blender Projects & Autosaves |
| **클라우드** (4) | `icloud-drive`, `google-drive`, `onedrive`, `dropbox` | iCloud Drive, Google Drive, OneDrive, Dropbox |
| **사용자 지정** (1) | `scan-folder` | 스캔 PDF 및 문서 폴더(임의 경로 추가 가능) |

## 스크린샷

| 데스크톱 앱(`SyncSafeVault` v1.1.0): 자동 감지 앱 및 폴더별 토글 | 데스크톱 앱: 개요·상태, 저장소 점유율 및 알림 |
| :---: | :---: |
| ![SyncSafeVault 데스크톱 앱 및 폴더 화면](docs/screenshots/desktop-apps.png) | ![SyncSafeVault 데스크톱 개요 및 상태 화면](docs/screenshots/desktop-overview.png) |

| 트레이 팝오버(알림, 저장소 점유율, 검증 리마인더) | 충돌 격리(Obsidian 딥링크 → 3-way 병합 뷰) |
| :---: | :---: |
| ![SyncSafeVault 트레이 팝오버](docs/screenshots/tray-popover.png) | ![SyncSafeVault 충돌 격리 화면](docs/screenshots/conflict-quarantine.png) |

| 대량 복원 창(저장된 프리셋, 확장자 필터, 15,000개 인덱스) |
| :---: |
| ![SyncSafeVault 대량 복원 창](docs/screenshots/bulk-restore-presets.png) |

## 예제

```bash
# 1. 앱 레시피 목록, 자동 감지 및 적용
ssv recipe list
ssv recipe detect
ssv recipe apply obsidian

# 2. 폴더 감시, 스냅샷 생성 및 복원 프리셋 저장
ssv --store /tmp/ssv-demo/store doctor
WID=$(ssv --store /tmp/ssv-demo/store --json watch add ~/Obsidian/MainVault --profile obsidian | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
SID=$(ssv --store /tmp/ssv-demo/store --json snapshot create "$WID" --pin | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
ssv --store /tmp/ssv-demo/store restore --source "snapshot:$SID" --ext md --dry-run --save-preset "quick-md"

# 3. 로컬/NAS 암호화 복제 및 독립 재해 복구
ssv --store /tmp/ssv-demo/store replica configure --backend local --path /Volumes/NAS/ssv-backup --passphrase "..."
ssv --store /tmp/ssv-demo/store replica push
ssv --store /tmp/ssv-demo/store replica verify
ssv recover-standalone --replica /Volumes/NAS/ssv-backup --key-file /tmp/ssv-demo/store/replica.key --verify-all --dest /tmp/ssv-demo/recovered

# 4. 순수 Python 표준 라이브러리 독립 검증
python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1

# 5. 선택형 S3/R2 복제(--features s3-replica 빌드)
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" --bucket my-vault --prefix macbook
```

## 다운로드(`v1.1.0`)

[GitHub Releases](https://github.com/qjx12388/sync-safe-vault/releases)에서 `SyncSafeVault-1.1.0-arm64.dmg`, `x86_64.dmg`, `windows-x64.zip`, `linux-x86_64.tar.gz`, `SHA256SUMS.txt`를 받을 수 있습니다.

## 검증 및 문서

```bash
cargo test --workspace
cargo tree -p sync-safe-core -e normal
cargo test --workspace --features s3-replica
cargo test -p sync-safe-core --features chaos-test --test chaos_50pt
cargo build --release --workspace
strings target/release/ssv target/release/ssvd | grep -c SSV_CHAOS_POINT || true
```

- 포맷 동결/재해 복구: [`FORMAT_SPEC.md`](FORMAT_SPEC.md) · [`docs/DISASTER_RECOVERY.md`](docs/DISASTER_RECOVERY.md)
- 보안/지원: [`SECURITY.md`](SECURITY.md) · [`SUPPORT.md`](SUPPORT.md) · [`CHANGELOG.md`](CHANGELOG.md)
