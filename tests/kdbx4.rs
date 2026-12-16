// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only
// Copyright (C) 2026 KeePassXC Team <team@keepassxc.org>
// Rust ports of testFormat400, testFormat400Upgrade and testFormat410Upgrade from tests/TestKdbx4.cpp.
// The test and tests/data/Format400.kdbx come from keepassxreboot/keepassxc
// at ba978178bff93bec369849239b098b264c97b870. See fixtures/keepassxc/COPYING.

use keepass::{Database, DatabaseKey, DatabaseVersion};

#[test]
fn reads_keepassxc_format400_fixture() {
    let mut fixture = include_bytes!("fixtures/keepassxc/Format400.kdbx").as_slice();
    let key = DatabaseKey::new().with_password("t");
    let db = Database::open(&mut fixture, key).expect("open upstream KDBX4 fixture");

    assert_eq!(db.config.version, DatabaseVersion::KDB4(0));
    let root = db.root();
    assert!(root.name == "Format400");
    assert!(db.meta.database_name.as_deref() == Some("Format400"));

    let mut entries = root.entries();
    let entry = entries.next().expect("one root entry");
    assert!(entries.next().is_none());
    assert!(entry.get_title() == Some("Format400"));
    assert!(entry.get_username() == Some("Format400"));
    assert_eq!(entry.fields.len(), 6);
    assert!(entry.get("Format400") == Some("Format400"));

    let mut attachments = entry.attachments_named();
    let (name, attachment) = attachments.next().expect("one named attachment");
    assert!(attachments.next().is_none());
    assert!(name == "Format400");
    assert!(attachment.data.get().as_slice() == b"Format400\n");
}

// Optional interoperability check with an installed, independently built KeePassXC.
fn check_with_keepassxc(path: &std::path::Path) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let Some(cli) = std::env::var_os("PVAULT_TEST_KEEPASSXC_CLI") else {
        return;
    };
    let mut process = Command::new(cli)
        .arg("db-info")
        .arg("--quiet")
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start KeePassXC compatibility check");
    process
        .stdin
        .take()
        .unwrap()
        .write_all(b"test\n")
        .expect("provide fixture credentials");
    assert!(
        process.wait().unwrap().success(),
        "KeePassXC rejected writer output"
    );
}

mod format400_upgrade {
    use super::*;
    use keepass::config::OuterCipherConfig;
    use keepass::db::CustomDataValue;
    use keepassxcr::{
        Credentials, KdbxFile,
        crypto::{CipherId, KdfConfig, KdfType},
        format::KdbxVersion,
        model::RawElement,
    };
    use papamo_sms::vault::save_new;

    fn custom_data(key: &str, value: &str) -> RawElement {
        RawElement::new(
            "CustomData".into(),
            format!("<CustomData><Item><Key>{key}</Key><Value>{value}</Value></Item></CustomData>"),
        )
    }

    fn round_trip(
        kdf: KdfType,
        cipher: CipherId,
        group_data: bool,
    ) -> Result<DatabaseVersion, &'static str> {
        let mut file = KdbxFile::new(keepassxcr::Database::new("Format upgrade test".into()));
        file.version = KdbxVersion::V3_1;
        file.kdf = match kdf {
            KdfType::Argon2d | KdfType::Argon2id => KdfConfig::Argon2 {
                kind: kdf,
                salt: vec![0; 32],
                iterations: 1,
                memory_kib: 8,
                parallelism: 1,
                version: 0x13,
            },
            KdfType::AesKdbx3 | KdfType::AesKdbx4 => KdfConfig::Aes {
                rounds: 10,
                seed: vec![0; 32],
                legacy: kdf == KdfType::AesKdbx3,
            },
        };
        file.cipher = cipher;
        file.database
            .meta_mut()
            .extra_mut()
            .push(custom_data("CustomPublicData", "metadata value"));
        if group_data {
            file.database
                .root_mut()
                .extra_mut()
                .push(custom_data("CustomGroupData", "group value"));
        }
        let directory = tempfile::tempdir().expect("test directory");
        let path = directory.path().join("output.kdbx");
        save_new(file, &Credentials::password("test"), &path)?;
        check_with_keepassxc(&path);
        let mut input = std::fs::File::open(path).expect("saved vault");
        let reopened = Database::open(&mut input, DatabaseKey::new().with_password("test"))
            .map_err(|_| "independent reader failed")?;
        assert!(reopened.meta.database_name.as_deref() == Some("Format upgrade test"));
        let expected_cipher = match cipher {
            CipherId::Aes256 => OuterCipherConfig::AES256,
            CipherId::ChaCha20 => OuterCipherConfig::ChaCha20,
            CipherId::Twofish => OuterCipherConfig::Twofish,
            _ => unreachable!("cipher outside the upstream matrix"),
        };
        assert_eq!(reopened.config.outer_cipher_config, expected_cipher);
        assert!(
            reopened.meta.custom_data["CustomPublicData"].value
                == Some(CustomDataValue::String("metadata value".into()))
        );
        let root = reopened.root();
        if group_data {
            assert!(
                root.custom_data["CustomGroupData"].value
                    == Some(CustomDataValue::String("group value".into()))
            );
        } else {
            assert!(!root.custom_data.contains_key("CustomGroupData"));
        }
        Ok(reopened.config.version)
    }

    #[test]
    fn matches_keepassxc_format400_upgrade() {
        let mut failures = Vec::new();
        for cipher in [CipherId::Aes256, CipherId::ChaCha20, CipherId::Twofish] {
            for kdf in [
                KdfType::Argon2d,
                KdfType::Argon2id,
                KdfType::AesKdbx4,
                KdfType::AesKdbx3,
            ] {
                for group_data in [false, true] {
                    let expected = if matches!(kdf, KdfType::AesKdbx3) && !group_data {
                        DatabaseVersion::KDB3(1)
                    } else {
                        DatabaseVersion::KDB4(0)
                    };
                    let actual = round_trip(kdf, cipher, group_data);
                    if actual.as_ref() != Ok(&expected) {
                        failures.push(format!("{cipher:?}/{kdf:?}/group_data={group_data}: expected {expected}, got {actual:?}"));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}

#[test]
fn publishing_a_vault_preserves_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.kdbx");
    let original = include_bytes!("fixtures/keepassxc/Format400.kdbx");
    std::fs::write(&path, original).unwrap();
    let file = keepassxcr::KdbxFile::new(keepassxcr::Database::new("Test".into()));
    assert!(
        papamo_sms::vault::save_new(file, &keepassxcr::Credentials::password("test"), &path)
            .is_err()
    );
    assert!(std::fs::read(path).unwrap() == original.as_slice());
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[test]
fn matches_keepassxc_format410_upgrade() {
    use DatabaseVersion::{KDB3, KDB4};
    use keepassxcr::crypto::KdfType;
    use keepassxcr::{
        Credentials, Entry, Group, KdbxFile, crypto::KdfConfig, format::KdbxVersion,
        model::RawElement,
    };

    let mut file = KdbxFile::new(keepassxcr::Database::new("Upgrade".into()));
    file.version = KdbxVersion::V3_1;
    file.kdf = KdfConfig::Aes {
        seed: vec![0; 32],
        rounds: 10,
        legacy: true,
    };
    assert_eq!(file.kdf.uuid(), KdfType::AesKdbx3.uuid());

    let verify = |file: &KdbxFile, expected| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upgrade.kdbx");
        papamo_sms::vault::save_new(file.clone(), &Credentials::password("test"), &path).unwrap();
        let db = Database::open(
            &mut std::fs::File::open(&path).unwrap(),
            DatabaseKey::new().with_password("test"),
        )
        .expect("reopen upgrade case");
        assert_eq!(db.config.version, expected);
        assert_eq!(
            db.config.kdf_config,
            keepass::config::KdfConfig::Aes { rounds: 10 }
        );
        check_with_keepassxc(&path);
    };
    verify(&file, KDB3(1));

    let mut first = Group::new("First".into());
    first.entries_mut().push(Entry::new("Login".into()));
    let second = Group::new("Second".into());
    let other = second.uuid();
    file.database
        .root_mut()
        .groups_mut()
        .extend([first, second]);
    fn group(file: &mut KdbxFile) -> &mut Group {
        &mut file.database.root_mut().groups_mut()[0]
    }
    fn entry(file: &mut KdbxFile) -> &mut Entry {
        &mut group(file).entries_mut()[0]
    }

    group(&mut file).set_tags("tag".into());
    verify(&file, KDB4(1));
    group(&mut file).set_tags(String::new());
    verify(&file, KDB3(1));

    for (flag, version) in [("False", KDB4(1)), ("True", KDB3(1))] {
        *entry(&mut file).extra_mut() = vec![RawElement::new(
            "QualityCheck".into(),
            format!("<QualityCheck>{flag}</QualityCheck>"),
        )];
        verify(&file, version);
    }

    group(&mut file).set_previous_parent_group(Some(other));
    assert_eq!(group(&mut file).previous_parent_group(), Some(other));
    verify(&file, KDB4(1));
    group(&mut file).set_previous_parent_group(None);
    verify(&file, KDB3(1));
    entry(&mut file).set_previous_parent_group(Some(other));
    assert_eq!(entry(&mut file).previous_parent_group(), Some(other));
    verify(&file, KDB4(1));
    entry(&mut file).set_previous_parent_group(None);
    verify(&file, KDB3(1));

    let icon = |metadata: &str| {
        RawElement::new(
            "Icon".into(),
            format!(
                "<Icon><UUID>AQIDBAUGBwgJCgsMDQ4PEA==</UUID><Data>iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgYGAAAAAEAAH2FzhVAAAAAElFTkSuQmCC</Data>{metadata}</Icon>"
            ),
        )
    };
    file.database.meta_mut().custom_icons_mut().push(icon(""));
    verify(&file, KDB3(1));
    file.database.meta_mut().custom_icons_mut()[0] = icon("<Name>abc</Name>");
    verify(&file, KDB4(1));
    file.database.meta_mut().custom_icons_mut().clear();
    verify(&file, KDB3(1));
    file.database.meta_mut().custom_icons_mut().push(icon(
        "<LastModificationTime>APeRdw4AAAA=</LastModificationTime>",
    ));
    verify(&file, KDB4(1));
}

#[path = "kdbx4/master_key.rs"]
mod master_key;

#[path = "kdbx4/records.rs"]
mod records;

#[path = "kdbx4/compat.rs"]
mod compat;
