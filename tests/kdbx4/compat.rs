// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only
// Copyright (C) 2026 KeePassXC Team <team@keepassxc.org>
// Shared TestKeePass2Format setup, TestKdbx3, and KDF changes in TestKdbx4.
use keepassxcr::{
    Credentials, Database, Entry, Group, KdbxFile,
    crypto::{KdfConfig, KdfType},
    format::KdbxVersion,
    model::RawElement,
};
use pvault_store::{change_kdf, save_new};

#[path = "legacy.rs"]
mod legacy;
#[path = "shared.rs"]
mod shared;
#[path = "xml.rs"]
mod xml;

pub(super) fn aes(legacy: bool) -> KdfConfig {
    KdfConfig::Aes {
        seed: vec![0; 32],
        rounds: 10,
        legacy,
    }
}
fn argon() -> KdfConfig {
    KdfConfig::Argon2 {
        kind: KdfType::Argon2d,
        salt: vec![0; 32],
        iterations: 1,
        memory_kib: 8,
        parallelism: 1,
        version: 0x13,
    }
}
fn formats() -> [KdfConfig; 3] {
    [aes(true), aes(false), argon()]
}
fn save_and_open(file: KdbxFile) -> KdbxFile {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compat.kdbx");
    let key = Credentials::password("test");
    save_new(file, &key, &path).unwrap();
    super::check_with_keepassxc(&path);
    KdbxFile::open(path, &key).unwrap()
}

#[test]
fn minor_version_mismatch_after_set_kdf() {
    let mut f = KdbxFile::new(Database::new("Version".into()));
    for raw in [0x40002, 0x40001] {
        f.version = KdbxVersion::from_u32(raw).unwrap();
        f.kdf = argon();
        assert_eq!(f.version.as_u32(), raw);
        assert_eq!(f.version.has_minor_version_mismatch(), raw > 0x40001);
        if f.version.has_minor_version_mismatch() {
            assert!(change_kdf(&mut f, aes(true)).is_err());
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("unsupported.kdbx");
            assert!(save_new(f.clone(), &Credentials::password("test"), &path).is_err());
            assert!(!path.exists());
        }
    }
}
#[test]
fn change_kdf_downgrades_to_kdbx3() {
    let mut f = KdbxFile::new(Database::new("KDF".into()));
    change_kdf(&mut f, argon()).unwrap();
    assert_eq!(f.version, KdbxVersion::V4_0);
    change_kdf(&mut f, aes(true)).unwrap();
    assert_eq!(f.version, KdbxVersion::V3_1);
    let mut f = save_and_open(f);
    assert_eq!(f.version, KdbxVersion::V3_1);
    assert!(matches!(f.kdf, KdfConfig::Aes { legacy: true, .. }));
    f.database.root_mut().set_tags("retained".into());
    change_kdf(&mut f, aes(true)).unwrap();
    assert_eq!(f.version, KdbxVersion::V4_1);
    assert!(matches!(f.kdf, KdfConfig::Aes { legacy: false, .. }));
}
