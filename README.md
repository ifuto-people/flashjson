# FlashJson

JSON テキスト（`.json`）と、専用バイナリ（`.jsonbin`）を扱うパーサです。

![FlashJson](logo.svg)

Rust 実装が本体です。型付きの FlashJson 構文、JSON Pointer（RFC 6901）、JCS（RFC 8785）、`.jsonbin`（JustPack と zstd / LZ4 / deflate）、Extension API まで含みます。言語バインディングは JSON と `.jsonbin` の読み書きが中心です。

**Source Available.** ソースは読めますが、オープンソースではありません。公開されたまま使うことはできます。Core の改変と、改変版の再配布はできません。全文は [FlashJson License 1.0](LICENSE) にあります。

## Install

```toml
# Cargo.toml
flashjson = "1.0.1"
```

```text
pip install flashjson
```

```text
npm install flashjson
```

## Rust

```rust
let doc = flashjson::from_str("{\"a\":1}")?;
let text = flashjson::to_json(&doc)?;
let bin = flashjson::to_jsonbin(&doc)?;
let again = flashjson::parse_bytes(&bin, &flashjson::ParseOptions::default())?;
```

ファイルから読むときは拡張子を `.json` か `.jsonbin` にしてください。

```rust
let doc = flashjson::parse_file("data.json")?;
```

`.jsonbin` の圧縮 ID は `0` 無圧縮、`1` zstd、`2` LZ4、`3` deflate です。

```rust
let packed = flashjson::to_jsonbin_with(&doc, 1)?;
```

通常の JSON に加え、FlashJson 構文では `as` による型注釈などが使えます。

```rust
let doc = flashjson::from_str("\"tag:1\" as string")?;
```

## Python

```python
import flashjson

value = flashjson.parse('{"a":1}')
text = flashjson.to_json(value)
blob = flashjson.encode_jsonbin(value, 0)
value = flashjson.decode_jsonbin(blob)
```

## JavaScript

```js
const fj = require("flashjson");

const value = fj.parse('{"a":1}');
const text = fj.toJson(value);
const blob = fj.encodeJsonbin(value, 0);
const again = fj.decodeJsonbin(blob);
```

## Extension API（Rust）

アドオンは `flashjson::ext::install` で登録します。アドオン同士はバス（`emit` / `subscribe`）で話せます。独自型は型名の登録と `custom()` が使えます。

| Slot | 内容 |
| --- | --- |
| Parser | 独自の解析 |
| Formatter | 整形・出力 |
| Validator | 検証 |
| Query | 検索・抽出 |
| Converter | 他形式への変換 |
| Serializer | 独自シリアライズ |
| Optimizer | 後処理 |
| Middleware | 読み書きフック |
| Custom Type | 独自型 |
| Error Handler | エラー書き換え |

できないこと:

- Core 内部の書き換え
- 内部メモリの直接操作
- 非公開関数へのアクセス
- ライセンス表示の変更
- Extension API 自体の差し替え

予約 ID は `flashjson`、`core`、`ext` と、それらで始まる名前です。

## その他の言語

同じリポジトリに Go、C、C++、C#、Java、PHP、Swift 用の読み取り実装があります。パッケージレジストリ向けに出しているのは Rust / Python / JavaScript です。

## ドキュメント

仕様と API は https://flashjson.mintlify.site にあります。ソースは `docs/` です。

## License

[FlashJson License 1.0](LICENSE) — Source Available, not open source. Copyright (c) 2026 ifuto-people
