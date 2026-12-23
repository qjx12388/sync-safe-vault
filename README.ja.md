# `sync-safe-vault` (v1.1.0)

> **Languages:** [English](./README.md) · [简体中文](./README.zh-CN.md) · **日本語** · [한국어](./README.ko.md) · [Español](./README.es.md)

Obsidian 保管庫、Office 下書き、CapCut プロジェクト、スキャン PDF、クラウド同期フォルダをサイレント切断・編集中クラッシュ・大量誤削除から守る、ローカルファーストかつサブスクリプション不要の **デスクトップアプリ（`SyncSafeVault`、Tauri v2 + Preact/Vite）**・常駐デーモン（`ssvd`）・CLI（`ssv`）・Rust コア（`sync-safe-core`）・C-ABI SDK（`sync-safe-ffi`）・Obsidian プラグイン（`v1.0.0`）です。

- **自動検出とフォルダ単位のオン/オフ：** **13 種の厳選レシピ** とカスタムフォルダに対応。設定画面から `ssv` を `PATH` へワンクリックでリンク可能。
- **5 言語・5 テーマ対応：** `English` / `简体中文` / `日本語` / `한국어` / `Español` · `Follow System` / `Warm Stone` / `Archival Slate` / `Manuscript Sepia` / `Evergreen Night`。
- **クラウドアカウント不要・認証情報預託ゼロ・デフォルトビルドの HTTP/TLS 依存・ネットワーク権限ゼロ。**

## 目的

iCloud / OneDrive / Dropbox などの同期クライアントは、サイレント切断やオフライン競合による上書き、一括削除後の復元作業の手間が課題です。**`sync-safe-vault`** は FastCDC + BLAKE3 + zstd スナップショット（`SSVC` v1）、3-way マージ付き競合隔離、カーソルページング一括復元、任意の暗号化レプリカ（`SSVE` v1）により、GUI やベンダーサーバーがなくても永久にオフライン復元できる安全網を提供します。

## ユースケース

1. **ローカルアプリの自動検出とワンクリック監視：** 13 種のノート・オフィス・制作・クラウドドライブレシピを検出し、保護対象をフォルダ単位で選択。
2. **Obsidian / Office のサイレント切断検知：** ハートビートとクラウド専用（dataless）ファイルを監視し、異常発生時に事故前スナップショットを自動ピン留め。
3. **編集内容を失わない競合解決：** 競合コピーを `.ssv-conflicts/` に隔離し、Obsidian のディープリンク（`sync-safe-vault://conflicts/<id>`）から差分確認と 3-way マージを実施。
4. **大量削除ファイルの一括復元：** macOS ゴミ箱・Windows ごみ箱・Linux FreeDesktop Trash・スナップショット差分をカーソルページング（`15,000+` 件、OFFSET ゼロ）で横断し、プリセット保存と BLAKE3 検証に対応。
5. **ゼロ知識のオフサイト暗号化バックアップ：** `XChaCha20-Poly1305`（`SSVE` v1）レプリカをローカル/NAS/USB（デフォルト）や R2 / B2 / S3 / WebDAV（任意 `--features s3-replica`、`5 MiB` 再開可能マルチパート）へ保存。
6. **ベンダー非依存の単独災害復旧：** `ssv recover-standalone` または純 Python 検証スクリプト（[`scripts/verify_ssve_standalone.py`](scripts/verify_ssve_standalone.py)）と `replica.key` のみで完全復旧。

## 厳選アプリレシピ（13 種自動検出 + カスタム）

| カテゴリ | レシピ ID | 対象アプリ / フォルダ |
| :--- | :--- | :--- |
| **ノート**（4） | `obsidian`, `notion-local`, `logseq`, `typora` | Obsidian Vault, Notion Local Exports, Logseq Graph, Typora Markdown |
| **オフィス**（2） | `wps-office`, `ms-office` | WPS Office Recovery & Drafts, Microsoft Office AutoRecovery |
| **制作**（2） | `capcut-cn`, `blender` | CapCut CN / 剪映専門版, Blender Projects & Autosaves |
| **クラウド**（4） | `icloud-drive`, `google-drive`, `onedrive`, `dropbox` | iCloud Drive, Google Drive, OneDrive, Dropbox |
| **カスタム**（1） | `scan-folder` | スキャン PDF & ドキュメント（任意のパスも追加可） |

## スクリーンショット

| デスクトップアプリ（`SyncSafeVault` v1.1.0）：アプリ自動検出と個別トグル | デスクトップアプリ：概要・ヘルス・容量内訳・アラート |
| :---: | :---: |
| ![SyncSafeVault デスクトップ アプリ検出画面](docs/screenshots/desktop-apps.png) | ![SyncSafeVault デスクトップ 概要画面](docs/screenshots/desktop-overview.png) |

| トレイポップオーバー（アラート・容量内訳・定期検証通知） | 競合隔離（Obsidian ディープリンク → 3-way マージ） |
| :---: | :---: |
| ![SyncSafeVault トレイポップオーバー](docs/screenshots/tray-popover.png) | ![SyncSafeVault 競合隔離画面](docs/screenshots/conflict-quarantine.png) |

| 一括復元ウィンドウ（保存済みプリセット・拡張子フィルタ・15,000件インデックス） |
| :---: |
| ![SyncSafeVault 一括復元ウィンドウ](docs/screenshots/bulk-restore-presets.png) |

## 使用例

```bash
# 1. アプリレシピ一覧・自動検出・適用
ssv recipe list
ssv recipe detect
ssv recipe apply obsidian

# 2. 監視追加・スナップショット・復元プリセット保存
ssv --store /tmp/ssv-demo/store doctor
WID=$(ssv --store /tmp/ssv-demo/store --json watch add ~/Obsidian/MainVault --profile obsidian | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
SID=$(ssv --store /tmp/ssv-demo/store --json snapshot create "$WID" --pin | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
ssv --store /tmp/ssv-demo/store restore --source "snapshot:$SID" --ext md --dry-run --save-preset "quick-md"

# 3. ローカル/NAS 暗号化レプリカと単独 DR 復旧
ssv --store /tmp/ssv-demo/store replica configure --backend local --path /Volumes/NAS/ssv-backup --passphrase "..."
ssv --store /tmp/ssv-demo/store replica push
ssv --store /tmp/ssv-demo/store replica verify
ssv recover-standalone --replica /Volumes/NAS/ssv-backup --key-file /tmp/ssv-demo/store/replica.key --verify-all --dest /tmp/ssv-demo/recovered

# 4. 外部ライブラリ不要の Python 検証
python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1

# 5. 任意 S3 / R2 レプリカ（--features s3-replica ビルド）
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" --bucket my-vault --prefix macbook
```

## ダウンロード（`v1.1.0`）

[GitHub Releases](https://github.com/qjx12388/sync-safe-vault/releases) から `SyncSafeVault-1.1.0-arm64.dmg` / `x86_64.dmg` / `windows-x64.zip` / `linux-x86_64.tar.gz` と `SHA256SUMS.txt` を取得できます。

## 検証とドキュメント

```bash
cargo test --workspace
cargo tree -p sync-safe-core -e normal
cargo test --workspace --features s3-replica
cargo test -p sync-safe-core --features chaos-test --test chaos_50pt
cargo build --release --workspace
strings target/release/ssv target/release/ssvd | grep -c SSV_CHAOS_POINT || true
```

- 形式仕様・復旧手順：[`FORMAT_SPEC.md`](FORMAT_SPEC.md) · [`docs/DISASTER_RECOVERY.md`](docs/DISASTER_RECOVERY.md)
- セキュリティ・サポート：[`SECURITY.md`](SECURITY.md) · [`SUPPORT.md`](SUPPORT.md) · [`CHANGELOG.md`](CHANGELOG.md)
