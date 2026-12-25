# winz

[English](README.md) | [한국어](README.ko.md) | 日本語

`winz` は、macOS 上で Windows 互換の ZIP ファイルを作成・修復・検査する Rust 製 CLI ツールです。Windows での展開エラーや Unicode NFD による文字分解（濁点・半濁点の分離、ハングルの字母分離、欧文アクセント記号の分離）を防ぎ、macOS 固有のメタデータを除外します。

新規 ZIP ファイルの作成には `pack`、macOS で作成した既存 ZIP ファイルの修復には `fix`、ファイルを変更せずに互換性を検査するには `check` を使用します。

## 解決する問題

macOS で作成した ZIP ファイルが Windows で不具合を起こす主な原因は次の 4 点です。

- **UTF-8 フラグの欠落**: macOS 標準ツールは、ZIP の General Purpose Bit Flag（GPBF）bit 11（`0x0800`）を立てずに UTF-8 ファイル名を記録する場合があります。`winz` は既定で bit 11 を有効にします。
- **Windows パス制約と ZIP 形式の不備**: Windows の禁止文字、予約デバイス名、末尾の空白やドット、大文字・小文字の衝突、パストラバーサル（Zip Slip）、非対応の圧縮方式を検出します。
- **Unicode NFD によるファイル名の分解**: macOS の NFD 形式により、Windows 上で日本語の濁点・半濁点（`ガ` が `カ゛`、`パ` が `ハ゜` に分離）、ハングル（`한` が `ㅎㅏㄴ` に分離）、欧文アクセント付き文字（`café` が `e` + `´` に分離）が文字化けします。`winz` はすべてのパスを Unicode NFC に正規化し、`fix` 実行時に古い `0x7075`（Info-ZIP Unicode Path）拡張フィールドも除去します。
- **macOS メタデータの混入**: `.DS_Store`、`__MACOSX/`、AppleDouble の `._*` を含む macOS 固有のメタデータを既定で除外します（一覧は[既定で除外される macOS メタデータ](#既定で除外される-macos-メタデータ)を参照）。Windows のメタデータ（`Thumbs.db`、`desktop.ini`）は保持します。

## インストール

ビルドとインストールには、Rust Edition 2024 に対応した Rust ツールチェーン（`rustc` 1.85 以上と `cargo`）が必要です。

1. `dev` ブランチからいずれかの方法で `winz` をインストールします。

   GitHub から直接インストールする場合:

   ```bash
   cargo install --git https://github.com/plz-zerosugar/winz.git --branch dev
   ```

   リポジトリをクローンしてローカルからインストールする場合:

   ```bash
   git clone -b dev https://github.com/plz-zerosugar/winz.git
   cd winz
   cargo install --path .
   ```

2. `PATH` 上で `winz` が動作することを確認します。

   ```bash
   winz --version
   ```

   正常にインストールされていれば `winz 0.1.0` と表示されます。コマンドが見つからない場合は、`~/.cargo/bin` をシェルの `PATH` に追加してください。

## クイックスタート

以下の例では、カレントディレクトリに `資料フォルダ` と `finder-archive.zip` が存在することを前提としています。

### Windows 互換の ZIP を新規作成する

ローカルのファイルやディレクトリを圧縮するには `winz pack` を実行します。

```bash
winz pack ./資料フォルダ
```

`-o` を省略して単一のディレクトリを指定した場合、NFC 正規化した `./資料フォルダ.zip` をカレントディレクトリに作成します。このとき macOS メタデータを除外し、すべてのファイル名を GPBF bit 11 を有効にした NFC UTF-8 で記録します。

```text
planned: 4, skipped: 2, issues: 0
```

### macOS で作成した既存の ZIP を修復する

Finder の圧縮機能や macOS の `ditto`、標準の `zip` コマンドで作成した ZIP ファイルを Windows 互換形式へ再構築するには、`winz fix` を実行します。

```bash
winz fix ./finder-archive.zip
```

元のファイルは変更せず、同じディレクトリに `./finder-archive-win.zip` を作成します。変換時に macOS メタデータと古い `0x7075` 拡張フィールドを除去し、ファイル名を NFC UTF-8 で書き直します。

### ファイルを変更せずに Windows 互換性を検査する

ZIP ファイルまたはディレクトリを検査するには `winz check` を実行します。

```bash
winz check ./finder-archive.zip
```

互換性の問題が見つかると、各問題の深刻度、コード、パス、理由を出力します。エラーが 1 件以上ある場合は終了コード `1` で終了します。`planned` の件数にはエラーのないエントリ（`check` モードでは警告のみのエントリを含む）が数えられます。

```text
planned: 1, skipped: 0, issues: 3
[error] missing_utf8_flag (パソコン.txt): non-ASCII ZIP entry is missing the UTF-8 flag (GPBF bit 11)
[error] non_nfc_path (パソコン.txt): filename is not in Unicode NFC form
[warning] macos_metadata (.DS_Store): macOS metadata entry found
```

## 用途別の使い方

### 書き込む前に結果を確認する

実際の ZIP ファイルを書き出さずに、対象件数、除外件数、診断結果だけを確認するには `--dry-run` を指定します。

```bash
winz pack ./プロジェクト -o ./release.zip --dry-run
```

### 追加のパターンを除外する

ビルド成果物やログファイルを除外するには、`--exclude` を指定します（複数回指定できます）。`/` を含まないパターンはフルパスと各パスセグメントの両方に一致します。

```bash
winz pack ./プロジェクト --exclude "*.log" --exclude "node_modules" -o ./プロジェクト.zip
```

### 配布前に濁点・半濁点を含む日本語ファイル名を検証する

`パソコン.txt` や `データ定義.xlsx` のような濁点・半濁点を含む日本語ファイル名は、既定の UTF-8 モード（GPBF bit 11）と NFC 正規化により、Windows 10 および 11 で文字化けせずに展開できます。作成後に `winz check --strict` を実行しておくと、配布前の不備を防げます。

```bash
winz pack ./パソコン資料 -o ./配布用.zip
winz check --strict ./配布用.zip
```

### 既存の ZIP ファイルを安全に上書きする

出力先ファイルが既に存在する場合、`winz` は既定では上書きせずエラーで終了します。置き換えるには `--force` を指定します。出力先と同じディレクトリに一時ファイル（`.winz-tmp-...`）を書き出してディスクへ同期してからアトミックにリネームするため、処理の途中で失敗しても元のファイルは破損しません。

```bash
winz fix ./finder-archive.zip -o ./finder-archive.zip --force
```

### スクリプトや CI で厳格に検査する

警告も失敗（終了コード `2`）として扱うには `--strict` を指定します。スクリプトや CI で解析しやすい JSON 出力を得るには `--json` を指定します。

```bash
winz check --strict --json ./資料フォルダ.zip
```

```json
{"planned":4,"skipped":0,"issues":[]}
```

## コマンドとポリシーのリファレンス

グローバルオプションとして `-h, --help`、`-V, --version`、`winz help <pack|fix|check>` を使用できます。すべてのサブコマンドで `--option=value` 形式と、`-` で始まるファイル名を指定するための `--` 区切りに対応しています。

### `winz pack`

```text
winz pack <PATH>... [OPTIONS]
```

| オプション | 既定値 | 説明 |
|---|---|---|
| `-o, --output <FILE>` | 単一入力は `<NFCディレクトリ名>.zip`（単一ファイルは拡張子を除く `<NFCベース名>.zip`）、複数入力は `archive.zip`（いずれもカレントディレクトリ） | 出力先 ZIP のパスを指定します。 |
| `--encoding <utf8\|cp949>` | `utf8` | 出力ファイル名の文字エンコーディングを指定します。日本語環境を含む通常の Windows 10/11 では既定の `utf8` を使用します（`cp949` は UTF-8 非対応の旧韓国語版 Windows ツール向けで、CP932 / Shift_JIS は対象外）。 |
| `--level <0..9>` | `6` | Deflate の圧縮レベルを指定します。`0` は無圧縮（`Store`）で記録します。 |
| `--exclude <PATTERN>` | なし | 追加で除外する glob パターンを指定します。繰り返し指定できます。 |
| `--keep-metadata` | 無効 | 既定の macOS メタデータ除外を無効にします。 |
| `--symlinks <skip\|deref\|error>` | `skip` | シンボリックリンクを警告付きでスキップ（`skip`）、リンク先の通常ファイルの内容を格納（`deref`）、またはエラーとして記録（`error`）します。 |
| `--dry-run` | 無効 | ZIP を書き出さずに処理対象件数・除外件数と診断結果のみを出力します。 |
| `--strict` | 無効 | エラーがなくても警告があれば失敗（終了コード `2`）とします。 |
| `--force` | 無効 | 既存の出力ファイルの上書きを許可します。 |
| `--json` | 無効 | 実行結果を JSON 形式で出力します。 |

### `winz fix`

```text
winz fix <INPUT.zip> [OPTIONS]
```

| オプション | 既定値 | 説明 |
|---|---|---|
| `-o, --output <FILE>` | `<NFC元のベース名>-win.zip`（入力と同じディレクトリ） | 出力先 ZIP のパスを指定します。 |
| `--from-encoding <auto\|utf8\|cp949>` | `auto` | GPBF bit 11 が立っていない入力ファイル名の解釈方式を指定します（`auto` は厳密な UTF-8 を先に試し、失敗時に CP949 で解釈します）。 |
| `--encoding <utf8\|cp949>` | `utf8` | 出力ファイル名の文字エンコーディングを指定します。日本語環境を含む通常の Windows 10/11 では既定の `utf8` を使用します（`cp949` は UTF-8 非対応の旧韓国語版 Windows ツール向けで、CP932 / Shift_JIS は対象外）。 |
| `--level <0..9>` | `6` | Deflate の圧縮レベルを指定します。`0` は無圧縮（`Store`）で記録します。 |
| `--keep-metadata` | 無効 | 既定の macOS メタデータ除去を無効にします。 |
| `--symlinks <skip\|deref\|error>` | `skip` | シンボリックリンクを警告付きでスキップ（`skip`）、リンク先パスの文字列を格納した通常ファイルとして保存（`deref`）、またはエラーとして記録（`error`）します。 |
| `--dry-run` | 無効 | ZIP を書き出さずに処理対象件数・除外件数と診断結果のみを出力します。 |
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
| `--encoding <utf8\|cp949>` | `utf8` | 検証基準とするファイル名の文字エンコーディングを指定します。 |
| `--strict` | 無効 | 警告があれば失敗（終了コード `2`）とします。 |
| `--json` | 無効 | 診断結果を JSON 形式で出力します。 |

### 既定で除外される macOS メタデータ

`--keep-metadata` を指定しない場合、次の表に該当する項目を自動で除外します。Windows のメタデータ（`Thumbs.db`、`desktop.ini`）は除外対象に含まれません。

| 判定基準 | 除外対象 |
|---|---|
| ファイル名完全一致 | `.DS_Store`、`.VolumeIcon.icns`、`.apdisk`、`Icon\r`（末尾がキャリッジリターン `U+000D`） |
| ファイル名接頭辞 | `._*`（AppleDouble） |
| ディレクトリセグメント | `__MACOSX`、`.Spotlight-V100`、`.Trashes`、`.fseventsd`、`.TemporaryItems` |

### 互換性チェックの基準

`winz` はすべてのエントリを検査し、次の基準でエラーと警告を判定します。

| 深刻度 | 検査項目 |
|---|---|
| エラー（出力を中止・終了コード `1`） | Windows の禁止文字（`<`、`>`、`:`、`"`、`\`、`\|`、`?`、`*`、制御文字 `0x00`〜`0x1F`）、Windows の予約デバイス名（`CON`、`PRN`、`AUX`、`NUL`、`COM1`〜`COM9`、`LPT1`〜`LPT9`、拡張子付きを含む）、セグメント末尾の空白またはドット、不正なパス構文（先頭 `/`、バックスラッシュ `\`、空セグメント、`.`、`..` による Zip Slip、NUL バイト）、NTFS の大文字・小文字衝突、NFC 正規化後の重複パス、デコード不能なファイル名、`Store` と `Deflate` 以外の圧縮方式、暗号化エントリ、CP949 へ変換できない文字、`--symlinks error` 時のシンボリックリンク、`check` モードでの非 ASCII エントリの UTF-8 フラグ欠落（`--encoding utf8` 時）および非 NFC ファイル名 |
| 警告（`--strict` 時は終了コード `2`） | 260 文字以上のパス長（`MAX_PATH`）、既定の `--symlinks skip` におけるシンボリックリンク、`check` モードで検出された macOS メタデータおよび `0x7075` 拡張フィールドの不一致 |

### 終了コード

| コード | 意味 |
|---|---|
| `0` | 正常終了（`check` でエラーなし） |
| `1` | 互換性エラー、I/O エラー、または実行失敗 |
| `2` | エラーがなく警告があり、`--strict` が有効 |
| `64` | CLI 引数またはコマンド構文の誤り |

## 制限事項

バージョン `0.1.0` には次の制限があります。

- 暗号化 ZIP の作成および変換には対応していません。入力 ZIP に暗号化エントリが含まれる場合はエラーを返して処理を中止します。
- マルチディスク（分割）ZIP の読み込みには対応していません。
- 圧縮後または展開後のサイズが `0xFFFF_FFFF` バイト（4 GiB マイナス 1 バイト）以上の単一エントリには未対応で、エラーを返します。エントリ数が 65,535 件以上、または Central Directory のオフセットやサイズが `0xFFFF_FFFF` バイト以上のアーカイブでは、Central Directory と EOCD に ZIP64 レコードを書き出します。

## 開発と設計ドキュメント

リポジトリルートでフォーマットチェック、リント、全テストを実行できます。

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

内部アーキテクチャおよび開発ルールについては以下のドキュメントを参照してください。

- [アーキテクチャおよび CLI 仕様（韓国語）](doc/architecture.md)
- [リポジトリ開発ガイド（韓国語）](AGENTS.md)

## ライセンス

`winz` は [MIT ライセンス](LICENSE)の下で提供されています。
