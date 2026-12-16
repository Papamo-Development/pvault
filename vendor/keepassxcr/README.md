# KDBX codec

Library-only build of [keepassxcr 0.3.1](https://crates.io/crates/keepassxcr/0.3.1), GPL-3.0-or-later. The upstream CLI is omitted. The registry crate keeps the XML reader and byte-stream writer private and does not accept KDBX 3.0. pVault needs to test its production reader and writer against KeePassXC fixtures, including strict XML errors, history repair and failed writes.

The checked-in Rust files are generated from the original crate and `pvault.patch`. To verify them, run `python3 vendor/keepassxcr/generate.py /path/to/keepassxcr-0.3.1.crate --check`. Omit `--check` to regenerate. The script verifies the registry checksum before reading the archive. Keep the patch and generated sources together. CodeInt classifies the output as generated so Cargo dependencies remain visible. The codec has its own locked unit tests and Clippy job.

The desktop and CLI require credentials. The integration test build alone enables `compat-fixtures` and `software-yubikey` for synthetic empty keys and challenge-response devices. Never ship either feature. KeePass XML repair is explicit. Encrypted file opens use strict parsing. Newer 4.x versions are identified but rejected before editing to avoid silently removing unknown fields.
