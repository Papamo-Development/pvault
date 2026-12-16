<h1 align="center"><img src="docs/readme-banner.webp" alt="pVault — SMS archive, passwords and authenticators" width="100%"></h1>

<p align="center"><a href="https://www.papamo.dev/vault">pVault</a> · <a href="#quick-start">Quick start</a> · <a href="docs/guide.md">Guide</a> · <a href="docs/shared-kit-migration.md">Recovery kits</a> · <a href="LICENSE">License</a></p>

pVault stores messages captured by pSMS and encrypted authenticator backups for pAutofill. Its password manager is a **Rust remake of KeePassXC** focused on KDBX compatibility and memory safety. The prototype creates vaults you can open in KeePassXC and can copy an exportable pAutofill authenticator into a protected entry.

## Quick start

From this checkout, create a vault, add a login to a new copy, and list its entries. The CLI prompts privately for passwords.

```sh
cargo run --locked --bin pvault -- create demo.kdbx
cargo run --locked --bin pvault -- add demo.kdbx --output logins.kdbx
cargo run --locked --bin pvault -- list logins.kdbx
```

Open `logins.kdbx` in KeePassXC with the same vault password. For the SMS archive, install pSMS and connect an iPhone Shortcut or the Android app. [SMS setup and downloads](https://www.papamo.dev/sms)

## Recovery

A shared 24-word kit can recover a hosted password backup, SMS archive and synced authenticators. The kit owner re-encrypts existing data locally. An iPhone using the Actions shortcut keeps its original SMS kit. [Migration and recovery guide](docs/shared-kit-migration.md)

## Development

Install Rust and Node.js with npm, then run `lefthook install` to enable the formatting, Clippy and CodeInt pre-commit checks. The guide covers server setup, encrypted uploads, browser integration and the KeePassXC interoperability tests. [Developer and operator guide](docs/guide.md)
