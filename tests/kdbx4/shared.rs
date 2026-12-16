// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only
// Copyright (C) 2026 KeePassXC Team <team@keepassxc.org>
// Ported from the revision pinned in tests/kdbx4.rs.
use super::*;
use keepassxcr::{
    crypto::KeyFile,
    format::{Compression, read_kdbx_bytes, write_kdbx_bytes, write_to},
    model::Attachment,
    secrecy::ExposeSecret,
};
#[derive(Clone, Copy)]
enum Factor {
    Empty,
    Full1,
    Full2,
    Password1,
    Password2,
    File1,
    File2,
    Challenge1,
    Challenge2,
    NoPassword,
    NoFile,
    NoChallenge,
}
use Factor::*;
const CHANGES: [(Factor, Factor); 38] = [
    (Empty, Full1),
    (Full1, Empty),
    (Full1, Full2),
    (Password1, Empty),
    (Empty, Password1),
    (Full1, Password1),
    (Full1, Password2),
    (Password1, Full1),
    (Password2, Full1),
    (Password1, Password2),
    (File1, Empty),
    (Empty, File1),
    (Full1, File1),
    (Full1, File2),
    (File1, Full1),
    (File2, Full1),
    (File1, File2),
    (Challenge1, Empty),
    (Empty, Challenge1),
    (Full1, Challenge1),
    (Full1, Challenge2),
    (Challenge1, Full1),
    (Challenge2, Full1),
    (Challenge1, Challenge2),
    (Password1, File1),
    (File1, Password1),
    (Password1, File1),
    (File1, Password1),
    (Password1, Challenge1),
    (Challenge1, Password1),
    (File1, Challenge1),
    (Challenge1, File1),
    (Full1, NoPassword),
    (NoPassword, Full1),
    (Full1, NoFile),
    (NoFile, Full1),
    (Full1, NoChallenge),
    (NoChallenge, Full1),
];
const NON_ASCII: &str = "ä��ü電紅";

fn credentials(kind: Factor, files: &[KeyFile; 2]) -> Credentials {
    if matches!(kind, Empty) {
        return Credentials::empty_fixture();
    }
    let second = matches!(kind, Full2 | Password2 | File2 | Challenge2);
    let mut key = Credentials::builder();
    if matches!(
        kind,
        Full1 | Full2 | Password1 | Password2 | NoFile | NoChallenge
    ) {
        key = key.password(if second { "def" } else { "abc" });
    }
    if matches!(
        kind,
        Full1 | Full2 | File1 | File2 | NoPassword | NoChallenge
    ) {
        key = key.key_file(files[usize::from(second)].clone());
    }
    if matches!(
        kind,
        Full1 | Full2 | Challenge1 | Challenge2 | NoPassword | NoFile
    ) {
        key = key.yubikey(keepassxcr::yubikey::YubiKeySlot {
            slot: 2,
            serial: Some(0xffff_ff01 + u32::from(second)),
        });
    }
    key.build()
}
fn source(kdf: KdfConfig) -> KdbxFile {
    let mut db = Database::new("TESTDB".into());
    let mut sub = Group::new("TESTGROUP".into());
    sub.extra_mut().push(RawElement::new(
        "Notes".into(),
        "<Notes>I'm a sub group note!</Notes>".into(),
    ));
    db.root_mut().groups_mut().push(sub);
    db.root_mut().extra_mut().push(RawElement::new(
        "Notes".into(),
        "<Notes>I'm a note!</Notes>".into(),
    ));
    let mut e = Entry::new("Test".into());
    e.set_password(NON_ASCII.to_owned().into());
    e.set_custom_field("test".into(), "protectedTest".into(), true);
    for (name, val) in [
        ("myattach.txt", "this is an attachment"),
        ("aaa.txt", "also an attachment"),
    ] {
        e.attachments_mut()
            .push(Attachment::new(name.into(), val.as_bytes().to_vec()));
    }
    db.root_mut().entries_mut().push(e);
    let mut f = KdbxFile::new(db);
    change_kdf(&mut f, kdf).unwrap();
    f
}
fn check(db: &Database) {
    let r = db.root();
    assert!(db.meta().name() == "TESTDB" && r.groups()[0].name() == "TESTGROUP");
    assert!(r.extra().iter().any(|x| x.xml().contains("I'm a note!")));
    assert!(
        r.groups()[0]
            .extra()
            .iter()
            .any(|x| x.xml().contains("I'm a sub group note!"))
    );
    assert_eq!(r.entries().len(), 1);
    let e = &r.entries()[0];
    assert!(e.password().expose_secret() == NON_ASCII);
    assert!(
        e.protected_fields().contains("test")
            && e.custom_fields()["test"].as_str() == "protectedTest"
    );
    assert_eq!(e.attachments().len(), 2);
    for (name, val) in [
        ("myattach.txt", "this is an attachment"),
        ("aaa.txt", "also an attachment"),
    ] {
        assert!(
            e.attachments()
                .iter()
                .any(|x| x.name() == name && x.data() == val.as_bytes())
        );
    }
}
#[test]
fn read_back_basic_protected_attributes_attachments_and_non_ascii_passwords() {
    for kdf in formats() {
        let file = source(kdf);
        let version = file.version;
        let reopened = save_and_open(file);
        assert_eq!(reopened.version, version);
        check(&reopened.database);
    }
}
#[test]
fn key_change_matrix() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["uvw", "xzy"].map(|bytes| {
        let path = dir.path().join(bytes);
        std::fs::write(&path, bytes).unwrap();
        KeyFile::load(&path).unwrap()
    });
    for kdf in formats() {
        let file = source(kdf);
        let uuid = file.database.root().uuid();
        for (first, second) in CHANGES {
            let old = credentials(first, &files);
            let new = credentials(second, &files);
            let initial = write_kdbx_bytes(&file, &old).unwrap();
            let db = read_kdbx_bytes(&initial, &old).unwrap();
            let changed = write_kdbx_bytes(&db, &new).unwrap();
            assert!(read_kdbx_bytes(&changed, &old).is_err());
            let reopened = read_kdbx_bytes(&changed, &new).unwrap();
            assert_eq!(reopened.database.root().uuid(), uuid);
            check(&reopened.database);
        }
    }
}
struct FailDevice(usize);
impl std::io::Write for FailDevice {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.0 == 0 {
            return Err(std::io::Error::other("FAILDEVICE"));
        }
        let n = data.len().min(self.0);
        self.0 -= n;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
#[test]
fn device_failure() {
    for kdf in formats() {
        let mut f = source(kdf);
        f.compression = Compression::None;
        f.database.root_mut().entries_mut()[0]
            .attachments_mut()
            .push(Attachment::new("test".into(), vec![b'Z'; 4096]));
        let mut sink = FailDevice(512);
        let result = write_to(&mut sink, &f, &Credentials::password("test"));
        assert_eq!(sink.0, 0);
        assert!(
            matches!(result, Err(keepassxcr::AppError::Io(err)) if err.to_string()=="FAILDEVICE")
        );
    }
}
#[test]
fn duplicate_attachments() {
    for kdf in formats() {
        let mut f = source(kdf);
        let entries = f.database.root_mut().entries_mut();
        entries.clear();
        for names in [
            &[("a", "abc")][..],
            &[("b1", "abc"), ("b2", "abc"), ("b3", "def"), ("b4", "def")],
            &[("c1", "def"), ("c2", "def"), ("c3", "ghi")],
        ] {
            let mut e = Entry::new("Record".into());
            for &(name, value) in names {
                if name.starts_with('b') && !e.attachments().is_empty() {
                    let mut prev = e.clone();
                    prev.history_mut().clear();
                    e.history_mut().push(prev);
                }
                e.attachments_mut()
                    .push(Attachment::new(name.into(), value.as_bytes().to_vec()));
            }
            entries.push(e);
        }
        let output = save_and_open(f.clone());
        compare_duplicates(&f, &output);
    }
}
fn compare_duplicates(f: &KdbxFile, output: &KdbxFile) {
    let actual = output.database.root().entries();
    assert_eq!(actual.len(), 3);
    for (a, b) in f.database.root().entries().iter().zip(actual) {
        assert_eq!(a.history().len(), b.history().len());
        for (old, new) in std::iter::once((a, b)).chain(a.history().iter().zip(b.history())) {
            assert_eq!(old.attachments().len(), new.attachments().len());
            for x in old.attachments() {
                assert!(
                    new.attachments()
                        .iter()
                        .any(|y| y.name() == x.name() && y.data() == x.data())
                );
            }
        }
    }
}
