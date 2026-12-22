# zmd-rs

**ZMD（ZIP Multi Disc）のRust製リファレンス実装 - _One Game, One File._**

`zmd-rs` は [ZMD規格草案](https://github.com/mao2009/zmd-spec) を実装する。
ZMDは、ゲーム媒体・メタデータ・説明書・画像・関連文書を格納するオープンな
ZIP/ZIP64ベースのアーカイブ規格である。既存の媒体形式（CHD、BIN/CUE、ISO、
ROMなど）を変換せずに保持し、アーカイブ全体を展開せずにSTOREエントリへ
境界付きランダムアクセスを提供する。

> **状態:** 製品バージョン **0.1.1**（セキュリティリリース）。実装対象はZMD草案
> **0.1.0-draft**（zmd-specコミット
> `ed669be41c0a029be0ad73a1d1be49ab763722c1`）。正式制定されたZMD 1.0への
> 適合を主張するものではない。

## ワークスペース

| クレート | 役割 |
| --- | --- |
| `zmd-core` | Manifestモデル、Reader、Writer、Editor、検証、安全な展開、整合性検証 |
| `zmd-cli` | `zmdtool` コマンドラインインターフェース |
| `zmd-ffi` | エミュレーター・フロントエンド向けの実験的C ABI（`libzmd`） |

## 主な機能

- ZIP/ZIP64の読み書き（4GiB超のアーカイブ・エントリを含む）。
- Manifestの必須項目、暫定任意項目、未知フィールドの保持。
- 媒体と関連ファイルはSTORE。その他のエントリはDEFLATEを許可。
- STOREエントリへの境界付き `Read + Seek`。エントリ境界を越えた読み取りは行わない。
- 媒体容量に依存しないメモリ使用量（保持するのは中央ディレクトリとManifestのみ）。
- 安全な展開（パストラバーサル、シンボリックリンク親、名前衝突、上書き制御）。
- ZIP構造監査（重複名、ローカル/中央ヘッダー整合性、範囲重複、暗号化、分割ZIP、特殊ファイル）。
- 設定可能なリソース制限、厳密なJSON解析（重複キー、ネスト深さ）。
- CRC32とSHA-256の検証。
- アーカイブ作成・編集のアトミック化（一時ファイル + rename）。
- `zmdtool`（人間向け出力と `--json`）。
- 実験的C ABI（opaque handle設計、Cテスト付き）。

## ビルド

Rust 1.88以降が必要。Linuxを主開発環境とする。

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## CLI

```sh
# 作成
zmdtool create game.zmd --manifest manifest.json \
  --file media/disc1.chd=disc1.chd \
  --file media/disc2/disc.cue=disc2/disc.cue \
  --file media/disc2/disc.bin=disc2/disc.bin

# 調査
zmdtool probe game.zmd
zmdtool probe game.zmd --json
zmdtool info game.zmd
zmdtool list game.zmd

# 検証（CRC32 + SHA-256）
zmdtool validate game.zmd
zmdtool verify game.zmd --json

# 展開（安全・既定では上書きしない）
zmdtool extract game.zmd out/

# 編集（再構築 + アトミック置換）
zmdtool add game.zmd --manifest manifest2.json --file docs/guide.pdf=guide.pdf
zmdtool update game.zmd --title en="New Title" --platform ps1
zmdtool remove game.zmd docs/guide.pdf --manifest manifest3.json
```

終了コード：`0` 成功、`1` I/O・使用方法、`2` 不正なZMD、`3` 整合性失敗、
`4` 安全上の理由による拒否。

## ライブラリ

```rust
use zmd_core::ZmdArchive;

fn main() -> zmd_core::Result<()> {
    let mut archive = ZmdArchive::open("game.zmd")?;
    let probe = archive.probe();
    println!("{} ({} media)", probe.title, probe.media_count);

    // 2352バイトのセクタを1つだけ読む。
    let mut sector = [0u8; 2352];
    let n = archive.read_at("media/disc1.bin", 2048 * 16, &mut sector)?;
    println!("read {n} bytes");
    Ok(())
}
```

詳細は `docs/api.md` を参照。

## C ABI

ヘッダーは `crates/zmd-ffi/include/zmd.h`、テストは
`crates/zmd-ffi/tests/c_abi_test.c`。

```sh
cargo build -p zmd-ffi --release
cc -I crates/zmd-ffi/include crates/zmd-ffi/tests/c_abi_test.c \
   target/release/libzmd.a -lpthread -ldl -lm -o c_abi_test
./c_abi_test game.zmd media/disc1.bin
```

ABIは0.1.x系では実験的である。`docs/ffi.md` を参照。

## プラットフォーム対応

| ターゲット | 状態 |
| --- | --- |
| Linux x86_64 | ビルド・テスト・ベンチマーク実施 |
| Windows x86_64 | `cargo check` + `windows-latest` CIでの実行テスト（エミュレーター/GUI検証なし） |
| macOS x86_64 | `cargo check` のみ（実行検証なし） |
| Android arm64 | `cargo check` のみ（NDKリンク・実機・エミュレーター検証なし） |

クロスコンパイル成功は実行時動作の確認とは異なる。`docs/platforms.md` を参照。

## 規格ベースライン

- 規格：ZMD `0.1.0-draft`（英語原文が規範的）
- zmd-specコミット：`ed669be41c0a029be0ad73a1d1be49ab763722c1`
- 製品バージョン：`0.1.1`

適合状況は `docs/conformance.md` で管理する。

## 既知の制約

- ManifestのJSON Schema、媒体・プラットフォーム識別子レジストリ、ダイジェスト格納方法、
  拡張ネゴシエーションは草案で未定義。zmd-rsは草案が定義する範囲を検証し、
  それ以外は保持する。
- 非seekable入力はダイレクトアクセスの対象外（草案の保証範囲外）。
- Android、Windows、macOSの実行時動作は未検証。
- C ABIは実験的。

詳細は `docs/known-limitations.md` を参照。

## ライセンス

MIT。[LICENSE](LICENSE) を参照。
