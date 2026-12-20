# FlashJson for VS Code

Syntax highlighting for `.json` written in FlashJson syntax, diagnostics, formatting, and decoding of `.jsonbin` files.

## Features

- Highlights comments, directives, generators, tagged strings, units, anchors, and `as` type annotations.
- Reports parse errors while you type.
- `FlashJson: Format document` rewrites the buffer as plain JSON.
- Opening a `.jsonbin` file shows the decoded JSON in a preview tab.
- `FlashJson: Open .jsonbin as text` decodes the active binary file.

## Notes

This extension uses the JavaScript reader from the FlashJson repository. It reads `.jsonbin` payloads that use compression ID `0` (none), `1` (zstd), `2` (LZ4), or `3` (deflate).

## License

FlashJson License 1.0. Use as published. Do not modify Core or ship a modified copy.
