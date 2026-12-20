# flashjson

JavaScript 向けの FlashJson です。JSON テキストの解析と、`.jsonbin`（JustPack、圧縮 ID `0` 無圧縮 / `1` zstd / `2` LZ4 / `3` deflate）の読み書きができます。

本体の型システムと Extension API は Rust crate [flashjson](https://crates.io/crates/flashjson) にあります。

## Install

```text
npm install flashjson
```

## Usage

```js
const fj = require("flashjson");

const value = fj.parse('{"a":1}');
const text = fj.toJson(value);
const blob = fj.encodeJsonbin(value, 0);
const again = fj.decodeJsonbin(blob);
```

`parse` は通常の JSON に加え、行コメント・ブロックコメントと一部のタグ付き文字列を受け付けます。

## License

[FlashJson License 1.0](LICENSE). Use as published. Do not modify Core or ship a modified copy.
