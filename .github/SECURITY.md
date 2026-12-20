# Security Policy

## Reporting a vulnerability

Report privately through GitHub Security Advisories:

https://github.com/ifuto-people/flashjson/security/advisories/new

Do not open a public issue for a vulnerability. Include the version, a minimal input, and what you expected to happen.

## Scope

In scope:

- Crashes or panics caused by crafted `.json` or `.jsonbin` input.
- Memory exhaustion or unbounded work triggered by input.
- Incorrect bounds checks in the `.jsonbin`, JustPack, compression, or DS frame decoders.
- Extension API escapes: an addon reaching core internals it should not reach.

Out of scope:

- Denial of service through deliberately huge but well-formed input that stays within the documented limits.
- Issues that require modifying the core source.
- Findings in the language bindings that only reproduce a core issue already reported.

## Supported versions

The latest published minor version receives fixes. Older versions are not maintained.

## Disclosure

We aim to acknowledge within seven days and to ship a fix or a mitigation within thirty days of a confirmed report.
