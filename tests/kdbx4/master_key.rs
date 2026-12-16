// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only
// Copyright (C) 2026 KeePassXC Team <team@keepassxc.org>
// Port of TestKdbx4Format::testUpgradeMasterKeyIntegrity and its data table,
// from the KeePassXC revision identified in ../kdbx4.rs.

use keepassxcr::{
    Credentials, Database, Entry, Group, KdbxFile,
    crypto::{KdfConfig, KdfType, KeyFile},
    format::{KdbxVersion, VariantValue, write_variant_map},
    model::RawElement,
};
use papamo_sms::vault::save_new;
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn custom_data() -> RawElement {
    RawElement::new(
        "CustomData".into(),
        "<CustomData><Item><Key>abc</Key><Value>def</Value></Item></CustomData>".into(),
    )
}

fn aes(legacy: bool) -> KdfConfig {
    KdfConfig::Aes {
        seed: vec![0; 32],
        rounds: 10,
        legacy,
    }
}

fn apply_action(action: &str, file: &mut KdbxFile) {
    match action {
        "none" => (),
        "meta-customdata" => file.database.meta_mut().extra_mut().push(custom_data()),
        "kdf-aes-kdbx3" => file.kdf = aes(true),
        "kdf-aes-kdbx4" => file.kdf = aes(false),
        "kdf-argon2" => {
            file.kdf = KdfConfig::Argon2 {
                kind: KdfType::Argon2d,
                salt: vec![0; 32],
                iterations: 1,
                memory_kib: 8,
                parallelism: 1,
                version: 0x13,
            }
        }
        "public-customdata" => {
            let mut bytes = Vec::new();
            write_variant_map(
                &mut bytes,
                &[("abc".into(), VariantValue::String("def".into()))].into(),
            )
            .unwrap();
            file.public_custom_data = Some(bytes);
        }
        "rootgroup-customdata" => file.database.root_mut().extra_mut().push(custom_data()),
        "group-customdata" => {
            let mut group = Group::new("Group".into());
            group.extra_mut().push(custom_data());
            file.database.root_mut().groups_mut().push(group);
        }
        "rootentry-customdata" | "entry-customdata" => {
            let mut entry = Entry::new("Entry".into());
            entry.extra_mut().push(custom_data());
            let root = file.database.root_mut();
            if action == "entry-customdata" {
                let mut group = Group::new("Group".into());
                group.entries_mut().push(entry);
                root.groups_mut().push(group);
            } else {
                root.entries_mut().push(entry);
            }
        }
        _ => unreachable!("unknown upstream action"),
    }
}

fn cli_unlock(cli: &Path, path: &Path, keyfile: &Path, slot: Option<&str>) -> bool {
    let mut command = Command::new(cli);
    if let Some(slot) = slot {
        command.args(["db-info", "--yubikey", slot]);
    } else {
        command.arg("db-info");
    }
    let mut child = command
        .args(["--quiet", "--key-file"])
        .arg(keyfile)
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"test\n").unwrap();
    child.wait().unwrap().success()
}

#[test]
fn matches_keepassxc_upgrade_master_key_integrity() {
    // Isolate the synthetic challenge secret and exclude forwarded hardware
    // sockets from the test. Never mutate another parallel test's environment.
    const CHILD: &str = "PVAULT_MASTER_KEY_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let mut child = Command::new(std::env::current_exe().unwrap());
        let this_thread = std::thread::current();
        child
            .env_clear()
            .env(CHILD, "1")
            .args(["--exact", this_thread.name().unwrap()]);
        if let Some(slot) = std::env::var_os("PVAULT_TEST_YUBIKEY_SLOT") {
            child.env("PVAULT_TEST_YUBIKEY_SLOT", slot);
        } else {
            child.env("KEEPASSXCR_SOFTWARE_YUBIKEY", "42".repeat(20));
        }
        for name in [
            "PVAULT_TEST_KEEPASSXC_CLI",
            "SystemRoot",
            "TMP",
            "TEMP",
            "TMPDIR",
            "PATH",
        ] {
            if let Some(value) = std::env::var_os(name) {
                child.env(name, value);
            }
        }
        assert!(
            child.status().unwrap().success(),
            "isolated master-key test failed"
        );
        return;
    }
    let hardware = std::env::var("PVAULT_TEST_YUBIKEY_SLOT").ok();
    assert!(
        hardware.is_some()
            || std::env::var("KEEPASSXCR_SOFTWARE_YUBIKEY").is_ok_and(|v| v == "42".repeat(20))
    );
    let dir = tempfile::tempdir().unwrap();
    let key_path = dir.path().join("fixture.key");
    std::fs::write(&key_path, b"synthetic non-XML file key fixture").unwrap();
    let key_file = KeyFile::load(&key_path).unwrap();
    let slot = hardware.as_deref().unwrap_or("2").parse().unwrap();
    let two = Credentials::builder()
        .password("test")
        .key_file(key_file.clone())
        .build();
    let full = Credentials::builder()
        .password("test")
        .key_file(key_file.clone())
        .yubikey(slot)
        .build();
    let incomplete = [
        Credentials::builder().build(),
        two.clone(),
        Credentials::builder()
            .password("test")
            .yubikey(slot)
            .build(),
        Credentials::builder()
            .key_file(key_file)
            .yubikey(slot)
            .build(),
    ];
    use KdbxVersion::{V3_1, V4_0};
    let mut initial = KdbxFile::new(Database::new("Integrity".into()));
    initial.version = V3_1;
    initial.kdf = aes(true);
    let baseline = dir.path().join("baseline.kdbx");
    save_new(initial, &full, &baseline).unwrap();
    for (action, expected) in [
        ("none", V3_1),
        ("meta-customdata", V3_1),
        ("kdf-aes-kdbx3", V3_1),
        ("kdf-argon2", V4_0),
        ("kdf-aes-kdbx4", V4_0),
        ("public-customdata", V4_0),
        ("rootgroup-customdata", V4_0),
        ("group-customdata", V4_0),
        ("rootentry-customdata", V4_0),
        ("entry-customdata", V4_0),
    ] {
        let mut file = KdbxFile::open(&baseline, &full).expect("unlock baseline");
        assert_eq!(file.kdf.uuid(), KdfType::AesKdbx3.uuid());
        apply_action(action, &mut file);
        let path = dir.path().join(format!("{action}.kdbx"));
        save_new(file.clone(), &full, &path).expect("save with all three factors");
        for missing in &incomplete {
            assert!(
                KdbxFile::open(&path, missing).is_err(),
                "{action}: incomplete key accepted"
            );
        }
        let reopened = KdbxFile::open(&path, &full).expect("unlock using original composite key");
        assert_eq!(reopened.version, expected, "{action}");
        let expected_kdf = match (action, expected) {
            ("kdf-argon2", _) => KdfType::Argon2d,
            (_, V3_1) => KdfType::AesKdbx3,
            _ => KdfType::AesKdbx4,
        };
        assert_eq!(reopened.kdf.uuid(), expected_kdf.uuid(), "{action}");
        if let Some(cli) = std::env::var_os("PVAULT_TEST_KEEPASSXC_CLI") {
            // The stock CLI cannot use the Rust test emulator. Confirm it
            // rejects the missing third factor, and accepts both remaining
            // factors on a separately written control for this same action.
            let cli = Path::new(&cli);
            assert!(
                !cli_unlock(cli, &path, &key_path, None),
                "{action}: CLI accepted missing hardware factor"
            );
            if let Some(slot) = hardware.as_deref() {
                assert!(
                    cli_unlock(cli, &path, &key_path, Some(slot)),
                    "{action}: CLI rejected full hardware-backed key"
                );
            }
            let control = dir.path().join(format!("{action}-control.kdbx"));
            save_new(file, &two, &control).unwrap();
            assert!(
                cli_unlock(cli, &control, &key_path, None),
                "{action}: CLI rejected control"
            );
        }
    }
}
