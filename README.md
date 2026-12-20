# FlashJson

FlashJson は JSON を拡張したテキスト形式と、`.jsonbin` のバイナリ形式を扱う。

![FlashJson](logo.svg)

テキストの拡張子は `.json`、バイナリの拡張子は `.jsonbin`。

## 使い方

```rust
let doc = flashjson::from_str("{\"a\":1}")?;
let text = flashjson::to_json(&doc)?;
```

各言語の実装は `libs/` にある。VS Code 拡張は `editors/vscode`。

## ライセンス

MIT または Apache-2.0。
