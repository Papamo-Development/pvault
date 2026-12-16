// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only
// Copyright (C) 2026 KeePassXC Team <team@keepassxc.org>
// Ported from the revision pinned in tests/kdbx4.rs.
use super::*;
use keepassxcr::{format::Compression, secrecy::ExposeSecret};
fn fixture(name: &str, password: &str) -> keepassxcr::AppResult<KdbxFile> {
    KdbxFile::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/keepassxc")
            .join(name),
        &Credentials::password(password),
    )
}
#[test]
fn format300() {
    let file = fixture("Format300.kdbx", "a").unwrap();
    assert_eq!(file.version, KdbxVersion::V3_0);
    assert!(file.database.root().name() == "Format300");
    assert!(file.database.meta().name() == "Test Database Format 0x00030000");
    let reopened = save_and_open(file);
    assert_eq!(reopened.version, KdbxVersion::V3_1);
}
#[test]
fn non_ascii_and_compressed() {
    for (name, key, expected, compression) in [
        ("NonAscii.kdbx", "Δöض", "NonAsciiTest", Compression::None),
        ("Compressed.kdbx", "", "Compressed", Compression::Gzip),
    ] {
        let f = fixture(name, key).unwrap();
        assert!(f.database.meta().name() == expected);
        assert_eq!(f.compression, compression);
        assert_eq!(save_and_open(f).compression, compression);
    }
}
#[test]
fn protected_strings() {
    let file = fixture("ProtectedStrings.kdbx", "masterpw").unwrap();
    check_protected(&file);
    check_protected(&save_and_open(file));
}
fn check_protected(f: &KdbxFile) {
    assert!(f.database.meta().name() == "Protected Strings Test");
    let e = &f.database.root().entries()[0];
    assert!(e.title() == "Sample Entry" && e.username() == "Protected User Name");
    assert!(e.password().expose_secret() == "ProtectedPassword");
    assert!(e.protected_fields().contains("TestProtected"));
    assert!(!e.protected_fields().contains("TestUnprotected"));
    assert!(
        f.database
            .meta()
            .extra()
            .iter()
            .any(|r| r.xml().contains("<ProtectPassword>True</ProtectPassword>"))
    );
    assert!(e.custom_fields()["TestProtected"].as_str() == "ABC");
    assert!(e.custom_fields()["TestUnprotected"].as_str() == "DEF");
}
#[test]
fn broken_header_hash() {
    assert!(
        matches!(fixture("BrokenHeaderHash.kdbx",""),Err(keepassxcr::AppError::Format(msg)) if msg.contains("header hash mismatch"))
    );
}
