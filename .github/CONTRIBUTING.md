# Contributing

FlashJson is Source Available. The core is not open for modification, so pull requests that change core behavior cannot be merged. There are still two useful ways to contribute.

## Addons

Addons live outside this repository and are licensed by their authors. Build them against `flashjson::ext`. See the Extension API section of the docs:

https://flashjson.mintlify.site/extensions/overview

If you want an addon listed, open an issue with the crate name, the slots it registers, and the license.

## Bug reports

Open an issue with:

- The version (`cargo tree -i flashjson` or the package version).
- A minimal input that reproduces the problem.
- The expected and actual output.
- The platform and Rust version.

Security issues go through [SECURITY.md](SECURITY.md), not the issue tracker.

## Documentation

Documentation lives in `docs/` and is published with Mintlify. Fixes to wording, examples, and translations are welcome. Run `mint validate` before opening a pull request.

Translations under `docs/en`, `docs/ko`, `docs/it`, and `docs/fr` are generated from the Japanese source. Edit the Japanese page, then regenerate.

## What will not be merged

- Changes to core source files.
- Reformatting unrelated code.
- New dependencies in the core crate.
- Anything that weakens the Extension API boundary.

## License

By contributing documentation or examples, you agree they are published under the FlashJson License 1.0.
