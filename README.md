# FlashJson

FlashJson parses JSON text (`.json`) and the `.jsonbin` binary form.

![FlashJson](logo.svg)

This software is proprietary. See `LICENSE`.

## Usage

```rust
let doc = flashjson::from_str("{\"a\":1}")?;
let text = flashjson::to_json(&doc)?;
```

## Extension API

Addons register through `flashjson::ext::install`. Slots:

| Slot | Role |
| --- | --- |
| Parser | extra JSON parse dialects |
| Formatter | extra emit forms |
| Validator | schema-style checks |
| Query | search and extract |
| Converter | JSON to other encodings |
| Serializer | custom binary codecs |
| Optimizer | post-parse rewrites |
| Middleware | read and write hooks |
| Custom Type | extra type names |
| Error Handler | error rewrite |

Addons may publish on a named bus (`emit` / `subscribe`) and wrap values with `custom`.

These are rejected:

- rewriting Core internals
- touching internal memory
- calling private functions
- changing the license notice
- replacing the Extension API itself

Reserved addon ids: `flashjson`, `core`, `ext`, and any id that starts with those prefixes.
