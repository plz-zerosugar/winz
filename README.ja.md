# winz

[English](README.md) | [한국어](README.ko.md) | 日本語

`winz` は、macOS で作成した ZIP ファイルを Windows 環境で問題なく展開できるように生成および修復する Rust 製 CLI ツールです。Windows での展開エラーや Unicode NFD の文字分解（濁点・半濁点の分離、ハングルの字母分離、欧文アクセント記号の分離）を防ぎ、不要な macOS メタデータを除外します。

新規アーカイブの作成には `pack`、既存の macOS 製 ZIP の修復には `fix`、ファイルを変更せず互換性のみを検査するには `check` を使用します。

## 解決する問題

macOS で作成した ZIP ファイルが Windows で不具合を起こす主な原因は次の 3 点です。

- **UTF-8 フラグの欠落と Windows パス制約。** macOS 標準ツールでは、ZIP の General Purpose Bit Flag（GPBF）bit 11（`0x0800`）を立てずに UTF-8 ファイル名を記録する場合があります。`winz` は既定で bit 11 を有効にし、Windows 禁止文字、予約デバイス名、末尾の空白やドット、大文字・小文字の衝突、Zip Slip パス、非対応の圧縮方式を検出します。
- **Unicode NFD によるファイル名の分解。** macOS の NFD 形式により、Windows 上で日本語の濁点・半濁点（`パ` が `ハ゜` に分離）、ハングル（`한` が `ㅎㅏㄴ` に分離）、アクセント付き文字（`café` が `café` に分離）が崩れる問題が起きます。`winz` はすべてのパスを Unicode NFC に正規化し、`fix` 実行時に競合し得る古い `0x7075`（Info-ZIP Unicode Path）拡張フィールドも除去します。
- **macOS メタデータの混入。** `.DS_Store`、`__MACOSX/`、AppleDouble の `._*` などを既定で除外します。Windows メタデータである `Thumbs.db` と `desktop.ini` は保持します。

## インストール

ビルドとインストールには、Rust Edition 2024 に対応した Rust ツールチェーン（`rustc` 1.85 以上と `cargo`）が必要です。

1. リポジトリをクローンし、ローカルパスからインストールします。

   ```bash
   git clone -b dev https://github.com/plz-zerosugar/winz.git
   cd winz
   cargo install --path .
   ```

   クローンせずに GitHub から直接インストールする場合は、次のコマンドを実行します。

   ```bash
   cargo install --git https://github.com/plz-zerosugar/winz.git --branch dev
   ```

2. `PATH` 上で `winz` が動作することを確認します。

   ```bash
   winz --version
   ```

   正常にインストールされていれば `winz 0.1.0` と表示されます。コマンドが見つからない場合は、`~/.cargo/bin` がシェルの `PATH` に含まれているか確認してください。

## クイックスタート

以下の例では、カレントディレクトリに `資料フォルダ` と `finder-archive.zip` が存在することを前提としています。

### Windows 互換の ZIP を新規作成する

ローカルのファイルやディレクトリを圧縮するには `winz pack` を実行します。

```bash
winz pack ./資料フォルダ
```

`-o` を省略した場合、単一ディレクトリ入力では NFC 正規化された `./資料フォルダ.zip` を出力します。macOS メタデータは除外され、すべてのファイル名が NFC UTF-8 および GPBF bit 11 付きで書き込まれます。

```text
planned: 4, skipped: 2, issues: 0
```

### 既存の macOS 製 ZIP を修復する

Finder の圧縮機能や macOS の `ditto`、標準の `zip` コマンドで作成済みのアーカイブを Windows 互換形式へ再構築するには `winz fix` を実行します。

```bash
winz fix ./finder-archive.zip
```

元のファイルは変更せず、同じディレクトリに `./finder-archive-win.zip` を生成します。変換時に macOS メタデータと古い `0x7075` 拡張フィールドを除去し、ファイル名を NFC UTF-8 で書き直します。

### ファイルを変更せずに Windows 互換性を検査する

ZIP ファイルまたはディレクトリを検査するには `winz check` を実行します。

```bash
winz check ./finder-archive.zip
```

互換性の問題が見つかると、深刻度、コード、パス、理由を出力し、終了コード `1` で終了します。

```text
planned: 1, skipped: 0, issues: 3
[error] missing_utf8_flag (パソコン.txt): non-ASCII ZIP entry is missing the UTF-8 flag (GPBF bit 11)
[error] non_nfc_path (パソコン.txt): filename is not in Unicode NFC form
[warning] macos_metadata (.DS_Store): macOS metadata entry found
```

## 用途別の使い方

### 書き込む前に結果を確認する

実際の ZIP ファイルを生成せず、対象エントリ、除外件数、診断結果だけを確認するには `--dry-run` を指定します。

```bash
winz pack ./プロジェクト -o ./release.zip --dry-run
```

### 追加のパターンを除外する

ビルド成果物やログファイルを除外するには `--exclude` を複数回指定します。`/` を含まないパターンはフルパスと各パスセグメントの両方に一致します。

```bash
winz pack ./プロジェクト --exclude "*.log" --exclude "node_modules" -o ./プロジェクト.zip
```

### レガシー韓国語 Windows ツール向けに CP949 を指定する

既定の UTF-8 モード（GPBF bit 11）は、Windows 10 および 11 で日本語・韓国語・欧文などの Unicode ファイル名をそのまま扱えます。UTF-8 フラグに対応していない古い韓国語 Windows ツールへ渡す必要がある場合のみ、`--encoding cp949` を指定します。

```bash
winz pack ./한글폴더 --encoding cp949 -o ./legacy_cp949.zip
```

CP949 で表現できない文字（絵文字など）がファイル名に含まれる場合、文字欠落を防ぐためエラーで中断します。逆に、CP949 の既存 ZIP を UTF-8 へ変換する場合は `--from-encoding cp949` を指定します。

```bash
winz fix ./legacy_cp949.zip --from-encoding cp949 --encoding utf8 -o ./converted.zip
```

### 既存の ZIP ファイルをその場で安全に上書きする

出力先ファイルが既に存在する場合、`winz` は既定で上書きを拒否します。置き換えるには `--force` を指定します。出力先と同じディレクトリに一時ファイル（`.winz-tmp-...`）を書き出して `sync_all` で同期してからアトミックにリネームするため、途中失敗しても元ファイルは破損しません。

```bash
winz fix ./finder-archive.zip -o ./finder-archive.zip --force
```

### スクリプトや CI で厳格に検査する

警告（macOS メタデータ、260 文字以上のパス、シンボリックリンク、`0x7075` 拡張フィールドの不一致）も失敗扱いにするには `--strict` を、機械処理向けの出力を得るには `--json` を指定します。

```bash
winz check --strict --json ./release.zip
```

```json
{"planned":4,"skipped":0,"issues":[]}
```

## コマンドとポリシーのリファレンス

### `winz pack`

```text
winz pack <PATH>... [OPTIONS]
```

| オプション | 既定値 | 説明 |
|---|---|---|
| `-o, --output <FILE>` | 単一入力は `<NFC名>.zip`、複数入力は `archive.zip` | 出力先 ZIP のパスを指定します。 |
| `--encoding <utf8\|cp949>` | `utf8` | 出力ファイル名の文字エンコーディングを指定します。 |
| `--level <0..9>` | `6` | Deflate の圧縮レベルを指定します。`0` は無圧縮（`Store`）で記録します。 |
| `--exclude <PATTERN>` | なし | 追加で除外する glob パターンを指定します。繰り返し指定できます。 |
| `--keep-metadata` | 無効 | 既定の macOS メタデータ除外を無効にします。 |
| `--symlinks <skip\|deref\|error>` | `skip` | シンボリックリンクを警告付きでスキップ（`skip`）、リンク先ファイルの内容を格納（`deref`）、またはエラーで中断（`error`）します。 |
| `--dry-run` | 無効 | ZIP を書き出さずに計画と診断結果のみを出力します。 |
| `--strict` | 無効 | エラーがなくても警告があれば失敗（終了コード `2`）とします。 |
| `--force` | 無効 | 既存の出力ファイルの上書きを許可します。 |
| `--json` | 無効 | 実行結果を JSON 形式で出力します。 |

### `winz fix`

```text
winz fix <INPUT.zip> [OPTIONS]
```

| オプション | 既定値 | 説明 |
|---|---|---|
| `-o, --output <FILE>` | `<NFC元ファイル名>-win.zip` | 出力先 ZIP のパスを指定します。 |
| `--from-encoding <auto\|utf8\|cp949>` | `auto` | GPBF bit 11 が立っていない入力ファイル名の解釈方式を指定します。 |
| `--encoding <utf8\|cp949>` | `utf8` | 出力ファイル名の文字エンコーディングを指定します。 |
| `--level <0..9>` | `6` | Deflate の圧縮レベルを指定します。 |
| `--keep-metadata` | 無効 | 既定の macOS メタデータ除去を無効にします。 |
| `--symlinks <skip\|deref\|error>` | `skip` | シンボリックリンクの処理ポリシーを指定します。 |
| `--dry-run` | 無効 | 変換ファイルを書き出さずに計画と診断結果のみを出力します。 |
| `--strict` | 無効 | 警告があれば失敗（終了コード `2`）とします。 |
| `--force` | 無効 | 既存の出力ファイルの上書きを許可します。 |
| `--json` | 無効 | 実行結果を JSON 形式で出力します。 |

### `winz check`

```text
winz check <TARGET> [OPTIONS]
```

`<TARGET>` には ZIP ファイルとローカルディレクトリのどちらも指定できます。

| オプション | 既定値 | 説明 |
|---|---|---|
| `--encoding <utf8\|cp949>` | `utf8` | 検査基準とするターゲットエンコーディングを指定します。 |
| `--strict` | 無効 | 警告があれば失敗（終了コード `2`）とします。 |
| `--json` | 無効 | 診断結果を JSON 形式で出力します。 |

### 既定で除外される macOS メタデータ

`--keep-metadata` を指定しない場合、下表に該当する項目を自動で除外します。Windows メタデータである `Thumbs.db` と `desktop.ini` は除外対象に含まれません。

| 判定基準 | 除外対象 |
|---|---|
| ファイル名完全一致 | `.DS_Store`, `.VolumeIcon.icns`, `.apdisk`, `Icon\r` |
| ファイル名接頭辞 | `._*`（AppleDouble） |
| ディレクトリセグメント | `__MACOSX`, `.Spotlight-V100`, `.Trashes`, `.fseventsd`, `.TemporaryItems` |

### 互換性チェックの基準

`winz` は Windows での展開失敗を防ぐため、次の基準でエラーと警告を判定します。

| 深刻度 | 検査項目 |
|---|---|
| エラー（即時中断） | Windows 禁止文字（`<`, `>`, `:`, `"`, `\`, `\|`, `?`, `*`, 制御文字 `0x00`〜`0x1F`）、Windows 予約デバイス名（`CON`, `PRN`, `AUX`, `NUL`, `COM1`〜`COM9`, `LPT1`〜`LPT9`、拡張子付きを含む）、セグメント末尾の空白またはドット、絶対パスおよび `..` によるパストラバーサル（Zip Slip）、NTFS の大文字・小文字衝突、NFC 正規化後の重複パス、`Store` と `Deflate` 以外の圧縮方式、暗号化エントリ、CP949 へ変換できない文字 |
| 警告（`--strict` 時は失敗） | 260 文字以上のパス長（`MAX_PATH`）、既定 `--symlinks skip` でのシンボリックリンク、`check` モードで検出された macOS メタデータおよび `0x7075` 拡張フィールドの不一致 |

### 終了コード

| コード | 意味 |
|---|---|
| `0` | 正常終了、または互換性チェック通過 |
| `1` | 互換性エラー、I/O エラー、または実行失敗 |
| `2` | エラーはないが警告が存在し、`--strict` が有効な場合 |
| `64` | CLI 引数の誤りまたは使用方法エラー |

## 制限事項

バージョン `0.1.0` には次の 2 点の制限があります。

- 暗号化 ZIP の作成および変換には対応していません。入力 ZIP に暗号化エントリが含まれる場合はエラーで中断します。
- 単一ファイルサイズが 4 GiB 以上のエントリには未対応で、明示的なエラーを返します。アーカイブ全体が 4 GiB を超える場合やエントリ数が 65,535 件を超える場合は、Central Directory と EOCD に ZIP64 レコードを書き出します。

## 開発と設計ドキュメント

リポジトリルートでフォーマット、リント、全テストを実行できます。

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

内部アーキテクチャおよび開発ルールについては以下のドキュメント（韓国語）を参照してください。

- [アーキテクチャおよび CLI 仕様](doc/architecture.md)
- [リポジトリ開発ガイド](AGENTS.md)
